//! Updates from the project's GitHub releases: whether a newer version is out, and putting its
//! exe in place of the running one.

use crate::config;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::System::Threading::CreateMutexW;

/// Where the releases are published.
pub const REPO: &str = "Maximus657/ableton-skin-lab";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The exe attached to every release.
const ASSET: &str = "AbletonSkinLab.exe";
/// Periodic background check interval for automatic updates.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(4 * 3600);

/// True when running straight out of Cargo's `target/debug` or `target/release` directory, so
/// auto-updating never overwrites a local development build.
pub fn in_build_dir() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    exe.parent()
        .and_then(|p| p.file_name())
        .is_some_and(|n| n.eq_ignore_ascii_case("debug") || n.eq_ignore_ascii_case("release"))
        && exe
            .parent()
            .and_then(Path::parent)
            .and_then(|p| p.file_name())
            .is_some_and(|n| n.eq_ignore_ascii_case("target"))
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    url: String,
    size: u64,
    sha256: Option<String>,
}

/// The newest release, when it is newer than this build.
pub fn check() -> Result<Option<Release>, String> {
    let body = get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))?;
    let v: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let version = v["tag_name"].as_str().ok_or("the release has no version")?.trim_start_matches(['v', 'V']).to_string();
    if !newer(&version, VERSION) {
        return Ok(None);
    }
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(ASSET))))
        .ok_or_else(|| format!("release {version} has no {ASSET}"))?;
    let sha256 = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(str::to_lowercase);
    Ok(Some(Release {
        notes: v["body"].as_str().unwrap_or_default().to_string(),
        url: asset["browser_download_url"].as_str().ok_or("no download link")?.to_string(),
        size: asset["size"].as_u64().unwrap_or(0),
        sha256,
        version,
    }))
}

/// Whether version `a` ("1.2.0") is newer than `b`.
fn newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| {
        let mut n = [0u64; 3];
        for (i, part) in v.split('.').take(3).enumerate() {
            n[i] = part.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
        }
        n
    };
    parse(a) > parse(b)
}

struct UpdateLock(HANDLE);

impl Drop for UpdateLock {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn try_lock_update() -> Option<UpdateLock> {
    unsafe {
        let h = CreateMutexW(None, true, w!("Local\\SkinLabUpdating")).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(UpdateLock(h))
    }
}

/// Downloads the release and swaps it in for the running exe, whose path it returns. Windows lets
/// a running exe be renamed but not overwritten, so the old one moves aside as `<name>.old.exe`
/// until nothing runs it any more.
pub fn install(r: &Release) -> Result<PathBuf, String> {
    let _lock = try_lock_update().ok_or_else(|| "another update is already in progress".to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Some(want) = r.sha256.as_deref() {
        if let Ok(existing) = std::fs::read(&exe) {
            if existing.starts_with(b"MZ") && sha256_hex(&existing) == want {
                config::log(&format!("{} is already staged at {}", r.version, exe.display()));
                return Ok(exe);
            }
        }
    }
    let bytes = get(&r.url)?;
    if (r.size > 0 && bytes.len() as u64 != r.size)
        || !bytes.starts_with(b"MZ")
        || r.sha256.as_deref().is_some_and(|want| sha256_hex(&bytes) != want)
    {
        return Err(format!("the download is broken ({} bytes)", bytes.len()));
    }
    let new = beside(&exe, "new");
    std::fs::write(&new, &bytes).map_err(|e| format!("{}: {e}", new.display()))?;
    let mut moved_to = None;
    let mut last_err = None;
    for tag in ["old", "old2", "old3"] {
        let old = beside(&exe, tag);
        let _ = std::fs::remove_file(&old);
        match std::fs::rename(&exe, &old) {
            Ok(()) => {
                moved_to = Some(old);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let Some(old) = moved_to else {
        let _ = std::fs::remove_file(&new);
        return Err(format!("{}: {}", exe.display(), last_err.map(|e| e.to_string()).unwrap_or_default()));
    };
    if let Err(e) = std::fs::rename(&new, &exe) {
        let _ = std::fs::rename(&old, &exe);
        let _ = std::fs::remove_file(&new);
        return Err(format!("{}: {e}", exe.display()));
    }
    config::log(&format!("installed {} as {}", r.version, exe.display()));
    Ok(exe)
}

/// After `install`: the old engine quits and the new exe takes over, as the editor (which starts
/// its own engine) when `editor`, otherwise as the engine if one was running. The caller closes
/// the old editor.
pub fn restart(exe: &Path, editor: bool) {
    let engine = config::engine_running();
    config::stop_engine(Duration::from_secs(5));
    if editor {
        config::spawn(exe, &["--updated"]);
    } else if engine {
        config::spawn(exe, &["--background"]);
    }
}

/// Removes what an update left behind. True when nothing is left; the old exe can only go once
/// nothing runs it.
pub fn tidy() -> bool {
    let Ok(exe) = std::env::current_exe() else { return true };
    ["old", "old2", "old3", "new"].iter().all(|tag| {
        let p = beside(&exe, tag);
        !p.exists() || std::fs::remove_file(&p).is_ok()
    })
}

/// Retries `tidy()` in the background for up to a minute until any exiting previous process lets
/// go of its `.old.exe`.
pub fn spawn_tidy() {
    std::thread::spawn(|| {
        for _ in 0..60 {
            if tidy() {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

fn beside(exe: &Path, tag: &str) -> PathBuf {
    let stem = exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "AbletonSkinLab".into());
    exe.with_file_name(format!("{stem}.{tag}.exe"))
}

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// An HTTPS GET with Windows' own HTTP stack (proxy settings included), following redirects.
fn get(url: &str) -> Result<Vec<u8>, String> {
    let rest = url.strip_prefix("https://").ok_or("not an https link")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let fail = |what: &str| format!("{what}: {}", windows::core::Error::from_win32());
    unsafe {
        let session = Handle(WinHttpOpen(w!("AbletonSkinLab-updater"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return Err(fail("WinHttpOpen"));
        }
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 90_000);
        let connect = Handle(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0));
        if connect.0.is_null() {
            return Err(fail(host));
        }
        let object = HSTRING::from(format!("/{path}"));
        let request = Handle(WinHttpOpenRequest(connect.0, w!("GET"), &object, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
        if request.0.is_null() {
            return Err(fail("WinHttpOpenRequest"));
        }
        let headers: Vec<u16> = "Accept: application/vnd.github+json\r\n".encode_utf16().collect();
        let headers = if host == "api.github.com" { Some(headers.as_slice()) } else { None };
        WinHttpSendRequest(request.0, headers, None, 0, 0, 0).map_err(|e| format!("{host}: {e}"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| format!("{host}: {e}"))?;
        let (mut status, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut core::ffi::c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(|e| e.to_string())?;
        if status != 200 {
            return Err(format!("{host}: HTTP {status}"));
        }
        let mut out = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut avail).map_err(|e| e.to_string())?;
            if avail == 0 {
                return Ok(out);
            }
            let start = out.len();
            out.resize(start + avail as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(request.0, out[start..].as_mut_ptr().cast(), avail, &mut read).map_err(|e| e.to_string())?;
            out.truncate(start + read as usize);
        }
    }
}

/// SHA-256 as 64 lowercase hex digits (FIPS 180-4), for verifying GitHub release asset digests.
pub(crate) fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bits = (data.len() as u64) * 8;
    let mut buf = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    buf.extend_from_slice(data);
    buf.push(0x80);
    while buf.len() % 64 != 56 {
        buf.push(0);
    }
    buf.extend_from_slice(&bits.to_be_bytes());
    for chunk in buf.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, b) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (hv, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *hv = hv.wrapping_add(v);
        }
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_compare_by_number() {
        assert!(super::newer("1.0.10", "1.0.9"));
        assert!(super::newer("1.1", "1.0.5"));
        assert!(!super::newer("1.0", "1.0.0"));
        assert!(!super::newer("0.9.9", "1.0.0"));
    }

    #[test]
    fn sha256_matches_standard_vectors() {
        assert_eq!(super::sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(super::sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            super::sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }
}
