//! Settings shared by the editor and the engine, and the small bits of process plumbing around
//! them: where the files live, telling the engine to reload, autostart, the log.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_APP, WM_CLOSE};

use crate::lang::t;
use crate::workshop::WorkshopSkin;

pub const APP_NAME: &str = "Ableton Skin Lab";
/// the editor's window: winit's class and our title
pub const EDITOR_CLASS: PCWSTR = w!("Window Class");
pub const EDITOR_TITLE: PCWSTR = w!("Ableton Skin Lab");
pub const ENGINE_CLASS: PCWSTR = w!("SkinLabEngine");
pub const WM_RELOAD: u32 = WM_APP + 1;
pub const WM_SNAPSHOT: u32 = WM_APP + 2;
/// the engine quits without touching Live's theme (an update is taking its place)
pub const WM_EXIT: u32 = WM_APP + 3;

/// Where a picture can go: Live's panels, and the whole window. A picture is cut to its panel.
pub const ZONES: [&str; 6] = ["window", "browser", "lanes", "tracks", "device", "side"];

pub fn zone_name(id: &str) -> &'static str {
    match id {
        "window" => t("Всё окно", "Whole window"),
        "browser" => t("Браузер", "Browser"),
        "lanes" => t("Аранжировка и клипы", "Arrangement and clips"),
        "tracks" => t("Дорожки и микшер", "Tracks and mixer"),
        "device" => t("Устройства", "Devices"),
        "side" => t("Справка справа", "Help panel on the right"),
        _ => "?",
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Fit {
    /// fills the panel, cropping what sticks out
    Cover,
    /// the whole picture is visible; the rest of the panel is filled from its blurred edges
    Contain,
    /// a sticker: just the picture, `zoom` times the largest size that fits the panel
    Free,
}

/// One picture in a skin. Pictures are drawn bottom to top, each cut to its panel.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Layer {
    pub picture: String,
    pub zone: String,
    pub fit: Fit,
    /// where it sits in the panel: 0 = against the left/top edge, 1 = against the right/bottom
    /// one (beyond that it sticks out and is cut off); keeps its place when the panel resizes
    pub anchor: [f32; 2],
    pub zoom: f32,
    pub mirror: bool,
    /// quarter turns clockwise
    pub rotate: u8,
    /// blur radius in screen pixels
    pub blur: f32,
    pub brightness: f32,
    pub opacity: f32,
    /// soft edge, as a share of the picture
    pub soft: f32,
    /// line art: only the lines stay, in `ink_color`; the paper goes transparent
    pub ink: bool,
    pub ink_color: [u8; 3],
    /// black takes the panel's colour: a dark picture background melts into the panel
    pub screen: bool,
    pub hidden: bool,
}

impl Default for Layer {
    fn default() -> Self {
        Layer {
            picture: String::new(),
            zone: "window".into(),
            fit: Fit::Cover,
            anchor: [0.5, 0.5],
            zoom: 1.0,
            mirror: false,
            rotate: 0,
            blur: 0.0,
            brightness: 0.6,
            opacity: 1.0,
            soft: 0.15,
            ink: false,
            ink_color: [224, 224, 224],
            screen: false,
            hidden: false,
        }
    }
}

/// Per-panel settings.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Panel {
    /// how much of the whole-window backgrounds shows in this panel: 1 = all, 0 = plain colour
    pub backdrop: f32,
}

impl Default for Panel {
    fn default() -> Self {
        Panel { backdrop: 1.0 }
    }
}

/// Interface colours. The greys of Live's stock dark theme keep their lightness and take `hue`
/// with strength `tint`; Live's orange and cyan accents become `accent1` and `accent2`.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Colors {
    /// degrees
    pub hue: f32,
    /// OKLCH chroma of the greys, 0..0.06
    pub tint: f32,
    pub accent1: [u8; 3],
    pub accent2: [u8; 3],
    /// darker backgrounds: 0 = Live's own, 1 = nearly black (text keeps its lightness)
    pub depth: f32,
    /// how colourful the rest of Live stays (meters, play and record, automation): 0 = grey
    pub saturation: f32,
    /// the picture's main colours and their shares, only for showing
    pub palette: Vec<([u8; 3], f32)>,
    /// file name of the picture the colours came from
    pub from: Option<String>,
    /// set by hand: a new picture no longer replaces them
    pub manual: bool,
}

impl Default for Colors {
    fn default() -> Self {
        Colors {
            hue: 0.0,
            tint: 0.0,
            accent1: [0xff, 0xad, 0x56],
            accent2: [0x03, 0xc3, 0xd5],
            depth: 0.0,
            saturation: 1.0,
            palette: Vec::new(),
            from: None,
            manual: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Skin {
    pub name: String,
    pub colors: Colors,
    /// bottom first
    pub layers: Vec<Layer>,
    pub panels: BTreeMap<String, Panel>,
    /// 0..1: how much the pictures give way to the plain panel colour right around Live's text
    /// and icons, so they stay readable on a light picture
    pub readable: f32,
    /// colours being tried in the editor; Live keeps `colors` until they are applied
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<Colors>,
    /// id of its copy in the Workshop, when it was installed from there or published there
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workshop: Option<String>,
}

impl Default for Skin {
    fn default() -> Self {
        Skin::new(t("Мой скин", "My skin"))
    }
}

impl Skin {
    pub fn new(name: &str) -> Self {
        Skin { name: name.to_string(), colors: Colors::default(), layers: Vec::new(), panels: BTreeMap::new(), readable: 1.0, draft: None, workshop: None }
    }

    /// The colours the editor shows: the draft, if any.
    pub fn wanted(&self) -> &Colors {
        self.draft.as_ref().unwrap_or(&self.colors)
    }
}

/// Default localhost port for the optional AI REST + MCP server.
pub const DEFAULT_AI_API_PORT: u16 = 47831;

/// Settings for the local AI control API (strictly bound to 127.0.0.1).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct AiApiConfig {
    pub enabled: bool,
    pub port: u16,
    pub api_key: String,
}

impl Default for AiApiConfig {
    fn default() -> Self {
        AiApiConfig { enabled: false, port: DEFAULT_AI_API_PORT, api_key: String::new() }
    }
}

/// Written by the editor (and the tray menu), read by the engine.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    pub active: usize,
    pub skins: Vec<Skin>,
    /// interface language: "ru", "en", or empty for the language of Windows
    pub lang: String,
    /// remembered author nickname for sharing skins in the Workshop
    pub author: String,
    /// Workshop skin IDs saved to favourites / liked
    pub favorites: Vec<String>,
    /// Per-skin secret owner tokens returned on Workshop upload (skin_id -> token)
    pub owned_skins: BTreeMap<String, String>,
    /// The skins know their Workshop copies by id. False in settings from the versions that went by
    /// the name; `link_workshop` then finds the ids once.
    #[serde(default)]
    pub workshop_linked: bool,
    /// Optional local AI API + MCP server settings
    pub ai_api: AiApiConfig,
    /// Silently download and apply new GitHub releases automatically
    pub auto_update: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            active: 0,
            skins: Vec::new(),
            lang: String::new(),
            author: String::new(),
            favorites: Vec::new(),
            owned_skins: BTreeMap::new(),
            workshop_linked: true,
            ai_api: AiApiConfig::default(),
            auto_update: true,
        }
    }
}

impl Config {
    /// The skin that was installed from, or published as, the Workshop skin `id`.
    pub fn workshop_copy(&self, id: &str) -> Option<usize> {
        self.skins.iter().position(|s| s.workshop.as_deref() == Some(id))
    }

    /// Gives the skins of an older version the ids of the Workshop skins they share the name with.
    /// Not the first skin everybody starts with: its name says nothing.
    pub fn link_workshop(&mut self, catalogue: &[WorkshopSkin]) {
        if std::mem::replace(&mut self.workshop_linked, true) {
            return;
        }
        for skin in self.skins.iter_mut().filter(|s| s.workshop.is_none() && !["Мой скин", "My skin"].contains(&s.name.as_str())) {
            let name = skin.name.to_lowercase();
            skin.workshop = catalogue.iter().find(|item| item.name.to_lowercase() == name).map(|item| item.id.clone());
        }
    }

    /// The last one stays. The skin that is on stays on, unless it is the one removed.
    pub fn remove_skin(&mut self, i: usize) {
        if self.skins.len() < 2 {
            return;
        }
        self.skins.remove(i);
        if i < self.active || self.active == self.skins.len() {
            self.active -= 1;
        }
    }

    pub fn active_skin(&self) -> Option<&Skin> {
        self.skins.get(self.active).or(self.skins.first())
    }
}

/// Written only by the engine: what it did to Live.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct State {
    /// Live's theme before Skin Lab took over, put back when the skin is switched off
    pub user_theme: Option<String>,
    /// our theme file (without .ask) currently selected in Live, and a hash of its contents
    pub slot: Option<String>,
    pub hash: u64,
    /// Live's Themes folder, found from the running Live
    pub themes_dir: Option<String>,
    /// why Live does not show the theme it should, for the editor to tell
    pub problem: Option<String>,
}

/// A frame of the running Live (raw, without pictures) with its panels, for the editor's preview.
/// The pixels (BGRA rows) are in a file next to this one.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Snapshot {
    pub size: [u32; 2],
    /// panel background of the skin theme the engine draws for
    pub key: [u8; 3],
    /// that theme is selected in Live (otherwise the frame shows another theme)
    pub theme_ok: bool,
    /// the colours of that theme
    pub colors: Option<Colors>,
    /// panels in frame pixels (x, y, w, h)
    pub zones: BTreeMap<String, [i32; 4]>,
}

pub fn dir() -> PathBuf {
    let d = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("SkinLab");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn config_path() -> PathBuf {
    dir().join("config.json")
}

pub fn state_path() -> PathBuf {
    dir().join("state.json")
}

pub fn snapshot_paths() -> (PathBuf, PathBuf) {
    (dir().join("live.json"), dir().join("live.raw"))
}

pub fn pictures_dir() -> PathBuf {
    let d = dir().join("pictures");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn workshop_cache_dir() -> PathBuf {
    let d = dir().join("workshop_cache");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Random anonymous install identifier (32 lowercase hex chars), kept in `%APPDATA%\SkinLab\install.id`.
pub fn install_id() -> String {
    let path = dir().join("install.id");
    if let Ok(s) = std::fs::read_to_string(&path) {
        let s = s.trim().to_ascii_lowercase();
        if s.len() >= 16 && s.len() <= 64 && s.chars().all(|c| c.is_ascii_hexdigit()) {
            return s;
        }
    }
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let r = || {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(0x51a7_cafe_babe_d00d);
        h.finish()
    };
    let id = format!("{:016x}{:016x}", r(), r());
    let _ = std::fs::write(&path, &id);
    id
}

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(h_algorithm: *mut core::ffi::c_void, pb_buffer: *mut u8, cb_buffer: u32, dw_flags: u32) -> i32;
}

/// Cryptographically random API key (`asl_` + 48 lowercase hex chars = 192 bits of entropy)
/// generated via Windows CNG `BCryptGenRandom`.
pub fn generate_api_key() -> String {
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let mut bytes = [0u8; 24];
    let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status != 0 {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        for chunk in bytes.chunks_mut(8) {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0));
            let v = h.finish().to_le_bytes();
            chunk.copy_from_slice(&v[..chunk.len()]);
        }
    }
    let mut out = String::with_capacity(4 + bytes.len() * 2);
    out.push_str("asl_");
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    Parse(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "{e}"),
            LoadError::Parse(e) => write!(f, "{e}"),
        }
    }
}

fn is_transient(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

/// The file's contents (the defaults when there is no file), or `Err` when the file is there but
/// cannot be read or understood. A file that will not parse is kept as `<name>.bad.json`: the next
/// save would otherwise be the end of everything in it.
pub fn load_checked<T: DeserializeOwned + Default>(path: &Path) -> Result<T, LoadError> {
    let mut bytes = None;
    for attempt in 0..5 {
        match std::fs::read(path) {
            Ok(b) => {
                bytes = Some(b);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
            Err(e) if attempt < 4 && is_transient(&e) => std::thread::sleep(std::time::Duration::from_millis(15)),
            Err(e) => {
                log(&format!("{} could not be read ({e})", path.display()));
                return Err(LoadError::Io(e));
            }
        }
    }
    let bytes = bytes.expect("read loop exited without result");
    serde_json::from_slice(&bytes).map_err(|e| {
        let kept = path.with_extension("bad.json");
        if !bytes.iter().all(u8::is_ascii_whitespace) {
            let _ = std::fs::write(&kept, &bytes);
        }
        log(&format!("{} is unreadable ({e}), kept as {}", path.display(), kept.display()));
        LoadError::Parse(e.to_string())
    })
}

pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    load_checked(path).unwrap_or_default()
}

/// Write-then-rename, so a reader never sees half a file.
pub fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    for attempt in 0..5 {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < 4 && is_transient(&e) => std::thread::sleep(std::time::Duration::from_millis(15)),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        }
    }
    unreachable!()
}

pub fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Stores raw picture bytes in Skin Lab's own folder (deduplicated by content hash).
pub fn import_picture_bytes(stem: &str, ext: &str, bytes: &[u8]) -> Result<String, String> {
    let stem: String = stem
        .replace(' ', "_")
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .take(40)
        .collect();
    let ext: String = ext.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
    let ext = if ext.is_empty() { "png".to_string() } else { ext };
    let dst = pictures_dir().join(format!("{stem}-{:08x}.{ext}", fnv(bytes) as u32));
    if !dst.exists() {
        std::fs::write(&dst, bytes).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    Ok(dst.to_string_lossy().into_owned())
}

/// Copies a picture into Skin Lab's own folder, so skins survive the original being moved.
pub fn import_picture(src: &Path) -> Result<String, String> {
    if src.starts_with(pictures_dir()) {
        return Ok(src.to_string_lossy().into_owned());
    }
    let bytes = std::fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?;
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = src.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_else(|| "png".into());
    import_picture_bytes(&stem, &ext, &bytes)
}

/// A skin made from one picture: it covers the whole window and gives the colours.
pub fn new_skin_from_picture(name: &str, src: &Path) -> Result<(), String> {
    let pic = import_picture(src)?;
    let img = crate::theme::open_image(Path::new(&pic))?;
    let file = src.file_name().map(|f| f.to_string_lossy().into_owned());
    let mut skin = Skin::new(name);
    skin.colors = crate::theme::colors_from_image(&img, file);
    let mut layer = crate::theme::suggest_layer(&img, 2.5);
    layer.picture = pic;
    skin.layers.push(layer);

    let mut cfg: Config = load_checked(&config_path()).map_err(|e| e.to_string())?;
    match cfg.skins.iter().position(|s| s.name == name) {
        Some(i) => {
            cfg.skins[i] = skin;
            cfg.active = i;
        }
        None => {
            cfg.skins.push(skin);
            cfg.active = cfg.skins.len() - 1;
        }
    }
    cfg.enabled = true;
    save(&config_path(), &cfg).map_err(|e| e.to_string())
}

pub fn engine_running() -> bool {
    unsafe { FindWindowW(ENGINE_CLASS, PCWSTR::null()).is_ok() }
}

/// Asks a running engine to re-read the settings. False when no engine is running.
pub fn notify_engine() -> bool {
    unsafe {
        match FindWindowW(ENGINE_CLASS, PCWSTR::null()) {
            Ok(h) => PostMessageW(Some(h), WM_RELOAD, WPARAM(0), LPARAM(0)).is_ok(),
            Err(_) => false,
        }
    }
}

/// Asks the engine to save a snapshot of Live for the preview.
pub fn request_snapshot() -> bool {
    unsafe {
        match FindWindowW(ENGINE_CLASS, PCWSTR::null()) {
            Ok(h) => PostMessageW(Some(h), WM_SNAPSHOT, WPARAM(0), LPARAM(0)).is_ok(),
            Err(_) => false,
        }
    }
}

/// Asks a running engine to quit (leaving Live's theme as it is) and waits up to `wait` for it
/// to be gone. True when no engine runs any more.
pub fn stop_engine(wait: std::time::Duration) -> bool {
    unsafe {
        if let Ok(h) = FindWindowW(ENGINE_CLASS, PCWSTR::null()) {
            let _ = PostMessageW(Some(h), WM_EXIT, WPARAM(0), LPARAM(0));
        }
    }
    let until = Instant::now() + wait;
    loop {
        if !engine_running() {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

pub fn editor_open() -> bool {
    unsafe { FindWindowW(EDITOR_CLASS, EDITOR_TITLE).is_ok() }
}

/// Asks an open editor window to close.
pub fn close_editor() {
    unsafe {
        if let Ok(h) = FindWindowW(EDITOR_CLASS, EDITOR_TITLE) {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn start_engine() {
    spawn_self(&["--background"]);
}

pub fn start_editor() {
    spawn_self(&[]);
}

pub fn spawn_self(args: &[&str]) {
    if let Ok(exe) = std::env::current_exe() {
        spawn(&exe, args);
    }
}

pub fn spawn(exe: &Path, args: &[&str]) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x8;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    // leave the parent's job object if we may, so closing a terminal does not take us along
    let ok = std::process::Command::new(exe)
        .args(args)
        .creation_flags(DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB)
        .spawn()
        .is_ok();
    if !ok {
        let _ = std::process::Command::new(exe).args(args).creation_flags(DETACHED_PROCESS).spawn();
    }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("SkinLab");

fn run_command() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    format!("\"{}\" --background", exe.display())
}

/// Whether Windows starts this very exe's engine at logon.
pub fn autostart() -> bool {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
    };
    if r.is_err() {
        return false;
    }
    let n = (size as usize / 2).saturating_sub(1).min(buf.len());
    String::from_utf16_lossy(&buf[..n]).eq_ignore_ascii_case(&run_command())
}

pub fn set_autostart(on: bool) {
    unsafe {
        if on {
            let cmd = HSTRING::from(run_command());
            let bytes = (cmd.len() + 1) * 2;
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, REG_SZ.0, Some(cmd.as_ptr().cast()), bytes as u32);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
        }
    }
}

static ROLE: OnceLock<&'static str> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();

pub fn set_role(role: &'static str) {
    let _ = ROLE.set(role);
    START.get_or_init(Instant::now);
    if role == "engine" {
        let p = dir().join("skinlab.log");
        if p.metadata().map(|m| m.len() > 512 * 1024).unwrap_or(false) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

pub fn log(msg: &str) {
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f32();
    let role = ROLE.get().copied().unwrap_or("?");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir().join("skinlab.log")) {
        let _ = writeln!(f, "[{role} {t:8.3}] {msg}");
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::config::log(&format!($($t)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A config.json that would not parse was read as "no skins" and saved over: the skins were gone.
    #[test]
    fn removing_a_skin_leaves_the_active_one_on() {
        let mut cfg = Config { skins: ["a", "b", "c"].map(Skin::new).to_vec(), active: 1, ..Config::default() };
        cfg.remove_skin(0);
        assert_eq!(cfg.skins[cfg.active].name, "b");
        cfg.remove_skin(1);
        assert_eq!(cfg.skins[cfg.active].name, "b");
    }

    #[test]
    fn unreadable_settings_are_kept_aside() {
        let path = std::env::temp_dir().join(format!("skinlab-test-{}.json", std::process::id()));
        let written = br#"{"skins":[{"name":"mine","layers":[{"fit":"Tile"}]}]}"#;
        std::fs::write(&path, written).unwrap();
        assert!(matches!(load_checked::<Config>(&path), Err(LoadError::Parse(_))));
        let kept = path.with_extension("bad.json");
        assert_eq!(std::fs::read(&kept).unwrap(), written);
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(kept);
    }

    /// An I/O error reading config.json must not look like a missing file and must not touch bad.json.
    #[test]
    fn io_errors_are_not_treated_as_missing_settings() {
        let path = std::env::temp_dir().join(format!("skinlab-test-dir-{}.json", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        assert!(matches!(load_checked::<Config>(&path), Err(LoadError::Io(_))));
        assert!(!path.with_extension("bad.json").exists());
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn save_roundtrip_leaves_no_temp_file() {
        let path = std::env::temp_dir().join(format!("skinlab-test-save-{}.json", std::process::id()));
        let cfg = Config {
            enabled: false,
            active: 0,
            skins: vec![Skin::new("Test")],
            lang: "en".into(),
            author: String::new(),
            favorites: Vec::new(),
            owned_skins: BTreeMap::from([("abc123".into(), "deadbeef".into())]),
            workshop_linked: true,
            ai_api: AiApiConfig::default(),
            auto_update: true,
        };
        save(&path, &cfg).unwrap();
        assert!(!path.with_extension(format!("{}.tmp", std::process::id())).exists());
        assert_eq!(load_checked::<Config>(&path).unwrap(), cfg);
        let _ = std::fs::remove_file(path);
    }

    /// Everybody's first skin has the name of a skin in the Workshop, which then looked installed.
    #[test]
    fn a_skin_of_the_same_name_is_not_the_workshops() {
        let item = |id: &str, name: &str| -> WorkshopSkin {
            serde_json::from_value(serde_json::json!({ "id": id, "name": name, "author": "a", "preview_url": "", "download_url": "" })).unwrap()
        };
        let catalogue = [item("1", "Мой скин"), item("2", "Neon"), item("3", "Rain")];
        let mut cfg: Config = serde_json::from_str(r#"{"skins":[{"name":"Мой скин"},{"name":"neon"}]}"#).unwrap();
        cfg.link_workshop(&catalogue);
        assert_eq!((cfg.workshop_copy("1"), cfg.workshop_copy("2")), (None, Some(1)));
        // one made later is the user's own, whatever its name
        cfg.skins.push(Skin::new("Rain"));
        cfg.link_workshop(&catalogue);
        assert_eq!(cfg.workshop_copy("3"), None);
    }

    #[test]
    fn legacy_config_defaults_auto_update_to_true() {
        let legacy: Config = serde_json::from_str(r#"{"enabled":true,"active":0,"skins":[]}"#).unwrap();
        assert!(legacy.auto_update);
        let disabled: Config = serde_json::from_str(r#"{"auto_update":false}"#).unwrap();
        assert!(!disabled.auto_update);
    }
}
