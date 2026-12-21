//! Online Workshop client (Cloudflare Workers + R2 + D1): browsing approved skins, caching
//! previews locally, installing `.skinlab` packages with SHA-256 checks, uploading skins for
//! moderation, reporting skins, and sending an anonymous install ping.

use crate::config;
use crate::lang::t;
use crate::update;
use serde::Deserialize;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts, WinHttpWriteData,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};

pub const DEFAULT_URL: &str = "https://ableton-skin-lab-workshop.ableton-skin-lab.workers.dev";

pub fn base_url() -> String {
    std::env::var("SKINLAB_WORKSHOP_URL")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_URL.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    New,
    Popular,
    Liked,
}

impl Sort {
    /// The order the server lists in, so a list can be reordered without asking it.
    pub fn order(self, a: &WorkshopSkin, b: &WorkshopSkin) -> std::cmp::Ordering {
        let new = b.created_at.cmp(&a.created_at);
        let installs = b.downloads.cmp(&a.downloads);
        let likes = b.likes.cmp(&a.likes);
        match self {
            Sort::New => new,
            Sort::Popular => installs.then(likes).then(new),
            Sort::Liked => likes.then(installs).then(new),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct WorkshopSkin {
    pub id: String,
    pub name: String,
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: String,
    #[serde(default)]
    pub colors: Vec<[u8; 3]>,
    pub preview_url: String,
    pub download_url: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub likes: u64,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Deserialize)]
struct ListResponse {
    skins: Vec<WorkshopSkin>,
}

/// Sends an anonymous install/active ping once on editor startup and returns the live approved skin count.
pub fn ping(lang: &str) -> Option<u64> {
    let body = serde_json::json!({
        "install_id": config::install_id(),
        "version": update::VERSION,
        "lang": lang,
    });
    let bytes = serde_json::to_vec(&body).ok()?;
    let url = format!("{}/api/ping", base_url());
    let resp = request("POST", &url, Some("application/json"), Some(&bytes), 8_000).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&resp).ok()?;
    v["approved"].as_u64()
}

pub fn fetch_list(query: &str, sort: Sort) -> Result<Vec<WorkshopSkin>, String> {
    let s = match sort {
        Sort::New => "new",
        Sort::Popular => "popular",
        Sort::Liked => "liked",
    };
    let mut url = format!("{}/api/skins?sort={s}&limit=250", base_url());
    let q = query.trim();
    if !q.is_empty() {
        url.push_str("&q=");
        url.push_str(&url_encode(q));
    }
    let body = request("GET", &url, None, None, 15_000)?;
    let parsed: ListResponse = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    Ok(parsed.skins)
}

/// Returns preview image bytes for a Workshop skin, caching them in `%APPDATA%\SkinLab\workshop_cache`.
pub fn fetch_preview(id: &str, url: &str) -> Result<Vec<u8>, String> {
    let safe_id: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).take(32).collect();
    let url_sig = config::fnv(url.as_bytes()) as u32;
    let cache = config::workshop_cache_dir().join(format!("{safe_id}_{url_sig:08x}.img"));
    if !safe_id.is_empty() {
        if let Ok(bytes) = std::fs::read(&cache) {
            if bytes.len() > 32 {
                return Ok(bytes);
            }
        }
    }
    let bytes = request("GET", url, None, None, 20_000)?;
    if !safe_id.is_empty() && bytes.len() > 32 {
        let _ = std::fs::write(&cache, &bytes);
    }
    Ok(bytes)
}

pub fn download_skin(item: &WorkshopSkin) -> Result<Vec<u8>, String> {
    let bytes = request("GET", &item.download_url, None, None, 60_000)?;
    if !item.sha256.is_empty() && update::sha256_hex(&bytes) != item.sha256.to_ascii_lowercase() {
        return Err(t("Файл скина повреждён при загрузке (не совпала контрольная сумма)", "Skin download is corrupted (checksum mismatch)").into());
    }
    Ok(bytes)
}

pub fn upload_skin(
    name: &str,
    author: &str,
    description: &str,
    tags: &str,
    colors: &[[u8; 3]],
    package_bytes: &[u8],
    preview_jpeg: &[u8],
) -> Result<(String, String), String> {
    let colors_json = serde_json::to_string(colors).unwrap_or_else(|_| "[]".into());
    let (content_type, body) = build_multipart(
        &[
            ("name", name),
            ("author", author),
            ("description", description),
            ("tags", tags),
            ("colors", &colors_json),
        ],
        &[
            ("package", "skin.skinlab", "application/octet-stream", package_bytes),
            ("preview", "preview.jpg", "image/jpeg", preview_jpeg),
        ],
    );
    let url = format!("{}/api/upload", base_url());
    let resp = request("POST", &url, Some(&content_type), Some(&body), 60_000)?;
    let v: serde_json::Value = serde_json::from_slice(&resp).map_err(|e| e.to_string())?;
    Ok((
        v["id"].as_str().unwrap_or_default().to_string(),
        v["owner_token"].as_str().unwrap_or_default().to_string(),
    ))
}

pub fn edit_skin(
    skin_id: &str,
    owner_token: &str,
    name: &str,
    description: &str,
    tags: &str,
) -> Result<(String, String, String), String> {
    let body = serde_json::to_vec(&serde_json::json!({
        "skin_id": skin_id,
        "owner_token": owner_token,
        "name": name,
        "description": description,
        "tags": tags,
    }))
    .map_err(|e| e.to_string())?;
    let url = format!("{}/api/skin/edit", base_url());
    let resp = request("POST", &url, Some("application/json"), Some(&body), 15_000)?;
    let v: serde_json::Value = serde_json::from_slice(&resp).map_err(|e| e.to_string())?;
    let s = &v["skin"];
    Ok((
        s["name"].as_str().unwrap_or(name).to_string(),
        s["description"].as_str().unwrap_or(description).to_string(),
        s["tags"].as_str().unwrap_or(tags).to_string(),
    ))
}

pub fn delete_skin(skin_id: &str, owner_token: &str) -> Result<(), String> {
    let body = serde_json::to_vec(&serde_json::json!({
        "skin_id": skin_id,
        "owner_token": owner_token,
    }))
    .map_err(|e| e.to_string())?;
    let url = format!("{}/api/skin/delete", base_url());
    let _ = request("POST", &url, Some("application/json"), Some(&body), 15_000)?;
    Ok(())
}

pub fn set_like(skin_id: &str, like: bool) -> Result<u64, String> {
    let body = serde_json::to_vec(&serde_json::json!({
        "skin_id": skin_id,
        "install_id": config::install_id(),
        "like": like,
    }))
    .map_err(|e| e.to_string())?;
    let url = format!("{}/api/like", base_url());
    let resp = request("POST", &url, Some("application/json"), Some(&body), 10_000)?;
    let v: serde_json::Value = serde_json::from_slice(&resp).map_err(|e| e.to_string())?;
    Ok(v["likes"].as_u64().unwrap_or(0))
}

pub fn report_skin(skin_id: &str, reason: &str) -> Result<(), String> {
    let body = serde_json::to_vec(&serde_json::json!({
        "skin_id": skin_id,
        "reason": reason,
    }))
    .map_err(|e| e.to_string())?;
    let url = format!("{}/api/report", base_url());
    let _ = request("POST", &url, Some("application/json"), Some(&body), 15_000)?;
    Ok(())
}

/// Downloads an image from a public HTTP(S) URL with SSRF protection, byte limit, and format check.
pub fn download_public_image(url: &str, max_bytes: usize) -> Result<(Vec<u8>, String), String> {
    let (_https, host, _port, path) = parse_url(url)?;
    if is_blocked_host(&host) {
        return Err("private or local image URLs are not allowed; use a local file path or public https URL".into());
    }
    let bytes = request_limited("GET", url, None, None, 25_000, max_bytes)?;
    let fmt = image::guess_format(&bytes).map_err(|_| "downloaded URL is not a supported image (PNG/JPG/WebP/GIF/BMP)".to_string())?;
    let ext = fmt.extensions_str().first().copied().unwrap_or("png").to_string();
    let _ = path;
    Ok((bytes, ext))
}

fn is_blocked_host(host: &str) -> bool {
    let h = host.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if h.is_empty() || h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h == "::1" || h.starts_with("fe80:") || h.starts_with("fc") || h.starts_with("fd") {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast();
    }
    false
}

fn build_multipart(fields: &[(&str, &str)], files: &[(&str, &str, &str, &[u8])]) -> (String, Vec<u8>) {
    let boundary = format!("----SkinLabBoundary{:016x}", config::fnv(fields.first().map(|f| f.1.as_bytes()).unwrap_or(b"skin")) ^ std::process::id() as u64);
    let mut out = Vec::new();
    for (k, v) in fields {
        out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    for (field, filename, mime, bytes) in files {
        out.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes(),
        );
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), out)
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn parse_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("invalid workshop URL".into());
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| "invalid port")?),
        None => (authority.to_string(), if https { 443 } else { 80 }),
    };
    Ok((https, host, port, format!("/{path}")))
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

fn request(method: &str, url: &str, content_type: Option<&str>, body: Option<&[u8]>, timeout_ms: i32) -> Result<Vec<u8>, String> {
    request_limited(method, url, content_type, body, timeout_ms, 64 * 1024 * 1024)
}

fn request_limited(
    method: &str,
    url: &str,
    content_type: Option<&str>,
    body: Option<&[u8]>,
    timeout_ms: i32,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let (https, host, port, path) = parse_url(url)?;
    let fail = |what: &str| format!("{what}: {}", windows::core::Error::from_win32());
    unsafe {
        let session = Handle(WinHttpOpen(w!("AbletonSkinLab-workshop"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return Err(fail("WinHttpOpen"));
        }
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, timeout_ms, timeout_ms);
        let connect = Handle(WinHttpConnect(session.0, &HSTRING::from(&host), port, 0));
        if connect.0.is_null() {
            return Err(fail(&host));
        }
        let flags = if https { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let req = Handle(WinHttpOpenRequest(
            connect.0,
            &HSTRING::from(method),
            &HSTRING::from(&path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ));
        if req.0.is_null() {
            return Err(fail("WinHttpOpenRequest"));
        }
        let header_buf: Option<Vec<u16>> = content_type.map(|ct| format!("Content-Type: {ct}\r\n").encode_utf16().collect());
        let headers = header_buf.as_deref();
        let total_len = body.map(|b| b.len() as u32).unwrap_or(0);
        WinHttpSendRequest(req.0, headers, None, 0, total_len, 0).map_err(|e| format!("{host}: {e}"))?;
        if let Some(bytes) = body {
            let mut off = 0usize;
            while off < bytes.len() {
                let chunk = &bytes[off..(off + 65_536).min(bytes.len())];
                let mut written = 0u32;
                WinHttpWriteData(req.0, Some(chunk.as_ptr().cast()), chunk.len() as u32, &mut written)
                    .map_err(|e| format!("{host}: {e}"))?;
                if written == 0 {
                    break;
                }
                off += written as usize;
            }
        }
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| format!("{host}: {e}"))?;
        let (mut status, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut core::ffi::c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(req.0, &mut avail).map_err(|e| e.to_string())?;
            if avail == 0 {
                break;
            }
            if out.len().saturating_add(avail as usize) > max_bytes {
                return Err(format!("response exceeds {} MB limit", max_bytes / (1024 * 1024)));
            }
            let start = out.len();
            out.resize(start + avail as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(req.0, out[start..].as_mut_ptr().cast(), avail, &mut read).map_err(|e| e.to_string())?;
            out.truncate(start + read as usize);
        }
        if !(200..300).contains(&status) {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out) {
                if let Some(err) = v["error"].as_str() {
                    return Err(err.to_string());
                }
            }
            return Err(format!("{host}: HTTP {status}"));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_encoding_handles_cyrillic_and_spaces() {
        assert_eq!(url_encode("hello world"), "hello%20world");
        assert_eq!(url_encode("манга"), "%D0%BC%D0%B0%D0%BD%D0%B3%D0%B0");
    }

    #[test]
    fn parses_https_and_local_urls() {
        assert_eq!(
            parse_url("https://ableton-skin-lab-workshop.ableton-skin-lab.workers.dev/api/skins?sort=new").unwrap(),
            (true, "ableton-skin-lab-workshop.ableton-skin-lab.workers.dev".into(), 443, "/api/skins?sort=new".into())
        );
        assert_eq!(parse_url("http://127.0.0.1:8787/api/health").unwrap(), (false, "127.0.0.1".into(), 8787, "/api/health".into()));
    }

    #[test]
    fn builds_valid_multipart_body() {
        let (ct, body) = build_multipart(&[("name", "Neon")], &[("package", "a.skinlab", "application/octet-stream", b"PK\x03\x04")]);
        assert!(ct.starts_with("multipart/form-data; boundary="));
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"name\"\r\n\r\nNeon\r\n"));
        assert!(text.contains("filename=\"a.skinlab\""));
    }
}
