//! The editor window: which pictures go into which of Live's panels and how they look, and the
//! interface colours, over a preview of Live drawn with the overlay's own shader. Changes are
//! saved as they happen; the background engine picks them up and shows them in Live.

use crate::ai_api::{self, AiServer, ApiCommand, ApiPayload, ApiRequest};
use crate::anim::{self, Spring};
use crate::config::{self, Colors, Config, Fit, Layer, Skin, Snapshot, APP_NAME, ZONES};
use crate::engine::scene;
use crate::glass::{self, Glass, Icon, NavTab};
use crate::lang::{self, t};
use crate::palette::{self, pal, Fade, Glow, Pal};
use crate::preview::{self, theme_sig, Preview};
use crate::update::{self, Release};
use crate::workshop::{self, WorkshopSkin};
use crate::{live, log, package, theme};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, ColorImage, CornerRadius, CursorIcon, Event, FontData, FontDefinitions,
    FontFamily, FontId, Id, Key, LayerId, Layout, Margin, Modifiers, MouseWheelUnit, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, TextStyle, TextureHandle, TextureOptions, UiBuilder,
};
use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, POINT};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetCursorPos, GetSystemMetrics, IsIconic, SetForegroundWindow, ShowWindow, SM_CXSCREEN, SM_CYSCREEN,
    SW_RESTORE,
};

const EXTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "bmp", "gif"];

/// `updated`: started by an update, as the old version's editor closes.
pub fn run(updated: bool) {
    // SKINLAB_SHOT=out.png: draw the window off-screen, save a picture of it and quit (no settings
    // are written, the engine is not touched); SKINLAB_LANG=en|ru picks the language for it
    let shot = std::env::var_os("SKINLAB_SHOT").map(PathBuf::from);
    let lang_env = std::env::var("SKINLAB_LANG").ok().filter(|_| shot.is_some());
    lang::set(&lang_env.unwrap_or_else(|| config::load::<Config>(&config::config_path()).lang));
    if shot.is_none() {
        if !first_instance(if updated { Duration::from_secs(15) } else { Duration::ZERO }) {
            return;
        }
        if !config::config_path().exists() {
            // the very first start: a skin to fill, and Skin Lab starts with Windows from now on
            let mut cfg = Config::default();
            cfg.skins.push(Skin::default());
            let _ = config::save(&config::config_path(), &cfg);
            if !update::in_build_dir() {
                config::set_autostart(true);
            }
        }
        if updated {
            // the old version's engine may still be on its way out
            config::stop_engine(Duration::from_secs(3));
        }
        if !config::engine_running() {
            config::start_engine();
        }
        // the old exe can go once nothing runs it any more
        update::spawn_tidy();
    }
    let icon = egui::IconData { rgba: crate::icon::rgba(64), width: 64, height: 64 };
    let size = if shot.is_some() {
        std::env::var("SKINLAB_SHOT_SIZE")
            .ok()
            .and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])))
            .unwrap_or([1600.0, 900.0])
    } else {
        window_size()
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_inner_size(size)
        .with_min_inner_size([980.0, 620.0])
        .with_icon(Arc::new(icon))
        .with_drag_and_drop(true);
    if shot.is_some() {
        viewport = viewport.with_position([-30000.0, -30000.0]).with_active(false).with_taskbar(false);
    }
    let options = eframe::NativeOptions { viewport, centered: shot.is_none(), ..Default::default() };
    if let Err(e) = eframe::run_native(APP_NAME, options, Box::new(move |cc| Ok(Box::new(Editor::new(cc, shot, updated))))) {
        log!("editor failed: {e}");
    }
}

/// One editor at a time: a second start brings the open one forward instead. Waits up to `wait`
/// for an editor that is closing.
fn first_instance(wait: Duration) -> bool {
    let until = Instant::now() + wait;
    unsafe {
        loop {
            match CreateMutexW(None, false, w!("Local\\SkinLabEditor")) {
                Ok(m) if GetLastError() == ERROR_ALREADY_EXISTS => {
                    let _ = CloseHandle(m);
                }
                // the mutex stays open as long as the editor runs
                _ => return true,
            }
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if let Ok(h) = FindWindowW(config::EDITOR_CLASS, config::EDITOR_TITLE) {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
        }
        false
    }
}

/// Most of the main screen, in points: Live's window is wide, and so is its preview.
fn window_size() -> [f32; 2] {
    let (w, h, dpi) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), GetDpiForSystem()) };
    let s = dpi.max(96) as f32 / 96.0;
    [(w as f32 / s * 0.82).clamp(980.0, 2300.0), (h as f32 / s * 0.8).clamp(620.0, 1150.0)]
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let mut load = |name: &str, file: &str| -> bool {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            fonts.font_data.insert(name.to_string(), Arc::new(FontData::from_owned(bytes)));
            true
        } else {
            false
        }
    };
    let has_segoe = load("segoe", "segoeui.ttf");
    let has_sym = load("segoe-symbol", "seguisym.ttf");
    let has_mono = load("consolas", "consola.ttf");
    // Jost (OFL): geometric, close to the Futura Ableton itself uses; Segoe stays as fallback for symbols
    fonts.font_data.insert(
        "jost".to_string(),
        Arc::new(FontData::from_static(include_bytes!("../assets/fonts/Jost-Regular.ttf"))),
    );
    fonts.font_data.insert(
        "jost-medium".to_string(),
        Arc::new(FontData::from_static(include_bytes!("../assets/fonts/Jost-Medium.ttf"))),
    );

    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    if has_sym {
        prop.insert(0, "segoe-symbol".into());
    }
    if has_segoe {
        prop.insert(0, "segoe".into());
    }
    prop.insert(0, "jost-medium".into());

    // the "italic" family is used for small secondary captions: regular weight, no serif
    let mut italic_chain: Vec<String> = vec!["jost".into()];
    if has_segoe {
        italic_chain.push("segoe".into());
    }
    if has_sym {
        italic_chain.push("segoe-symbol".into());
    }
    fonts.families.insert(FontFamily::Name("italic".into()), italic_chain);

    let mono = fonts.families.entry(FontFamily::Monospace).or_default();
    if has_sym {
        mono.insert(0, "segoe-symbol".into());
    }
    if has_segoe {
        mono.insert(0, "segoe".into());
    }
    if has_mono {
        mono.insert(0, "consolas".into());
    }

    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        let mut v = egui::Visuals::dark();
        v.slider_trailing_fill = true;
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(8);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(7);
        }
        s.visuals = v;
        s.spacing.item_spacing = vec2(8.0, 7.0);
        s.spacing.button_padding = vec2(10.0, 4.0);
        s.spacing.slider_width = 164.0;
        s.spacing.interact_size.y = 26.0;
        s.spacing.combo_width = 186.0;
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(18.0));
    });
}

fn italic_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("italic".into()))
}

fn mono_font(size: f32) -> FontId {
    FontId::monospace(size)
}

/// A frame of Live for the preview.
struct Frame {
    /// `key`: the panel colour these pixels really show
    snap: Snapshot,
    /// BGRA rows
    px: Arc<Vec<u8>>,
    /// the colours of the skin theme it shows, if it is one of ours
    from: Option<Colors>,
    /// a screenshot that ships with Skin Lab: Live has never been seen here
    stand_in: bool,
    gen: u64,
    /// theme signature of the version given to the preview (0: as captured)
    uploaded: Option<u64>,
    /// the version asked of the repainting thread
    asked: Option<u64>,
    taken: Option<SystemTime>,
}

/// A frame to repaint into the skin's theme, on the worker thread.
struct Job {
    gen: u64,
    sig: u64,
    px: Arc<Vec<u8>>,
    from_key: [u8; 3],
    from: Option<Colors>,
    to: Colors,
    to_key: [u8; 3],
}

struct Done {
    gen: u64,
    sig: u64,
    px: Vec<u8>,
    key: [u8; 3],
}

/// Pictures are moved and resized in frame pixels.
#[derive(Clone, Copy)]
enum Drag {
    Move { layer: usize, start: Pos2, anchor: [f32; 2], denom: [f32; 2] },
    Resize { layer: usize, fixed: Pos2, left: bool, top: bool, aspect: f32, zoom: f32, width: f32 },
}

enum Dialog {
    New(String),
    Rename(String),
    Delete,
}

enum Act {
    Select(usize),
    Remove(usize),
    Swap(usize, usize),
    Hide(usize),
    Replace(usize),
    ColorsFrom(usize),
    Duplicate(usize),
}

struct Shot {
    path: PathBuf,
    asked: bool,
    started: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShelfTab {
    Mine,
    Workshop,
}

#[derive(Clone, Copy, PartialEq)]
enum Upd {
    Idle,
    /// `true`: asked for by a click (an automatic check stays quiet)
    Checking(bool),
    Downloading,
    Restarting,
}

enum UpdMsg {
    Checked(Result<Option<Release>, String>),
    /// the exe the release was installed as
    Installed(Result<PathBuf, String>),
    Restarted,
}

const AUTHOR_URL: &str = "https://www.youtube.com/@blueberry.4677";

/// Release notes as plain text in the interface language: the English part comes first, the
/// Russian one after a `<!-- ru -->` line.
fn notes_text(notes: &str) -> String {
    let text = match notes.split_once("<!-- ru -->") {
        Some((en, ru)) => if lang::english() { en } else { ru },
        None => notes,
    };
    let lines: Vec<String> = text
        .lines()
        .filter(|l| !(l.trim().len() >= 3 && l.trim().chars().all(|c| c == '-')))
        .map(|l| {
            let l = l.trim_start_matches('#').trim_start().replace("**", "").replace('`', "");
            match l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
                Some(rest) => format!("• {rest}"),
                None => l,
            }
        })
        .collect();
    lines.join("\n").trim().to_string()
}

struct DecodedWsPreview {
    ci: ColorImage,
    rgb: Arc<image::RgbImage>,
    key: u64,
    glow: Vec<[f32; 3]>,
}

enum WsMsg {
    ApprovedCount(u64),
    List(u64, Result<Vec<WorkshopSkin>, String>),
    Preview(String, Option<DecodedWsPreview>),
    Installed(String, Result<Skin, String>),
    Liked(String, Result<u64, String>),
    Uploaded(Result<(String, String), String>),
    Edited(String, Result<(String, String, String), String>),
    Deleted(String, Result<(), String>),
    Reported(Result<(), String>),
}

struct ShareDraft {
    name: String,
    author: String,
    description: String,
    tags: String,
    submitting: bool,
    error: Option<String>,
}

struct EditDraft {
    skin_id: String,
    name: String,
    description: String,
    tags: String,
    submitting: bool,
    error: Option<String>,
}

struct DeleteDraft {
    skin_id: String,
    skin_name: String,
    submitting: bool,
    error: Option<String>,
}

struct ReportDraft {
    skin_id: String,
    skin_name: String,
    reason: String,
    submitting: bool,
    error: Option<String>,
}

enum WsPreview {
    Loading,
    Failed,
    Ready {
        tex: TextureHandle,
        rgb: Arc<image::RgbImage>,
        key: u64,
        glow: Vec<[f32; 3]>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum ColorBucket {
    Mono,
    Red,
    Amber,
    Green,
    Blue,
    Violet,
    Pink,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum SizeBucket {
    Small,
    Medium,
    Large,
}

struct WorkshopUi {
    open: bool,
    approved_count: Option<u64>,
    query: String,
    search_due: Option<Instant>,
    sort: workshop::Sort,
    filter_open: bool,
    only_favorites: bool,
    only_mine: bool,
    only_installed: bool,
    only_featured: bool,
    color_filters: HashSet<ColorBucket>,
    size_filters: HashSet<SizeBucket>,
    included_tags: HashSet<String>,
    excluded_tags: HashSet<String>,
    match_all_tags: bool,
    tag_search: String,
    sec_colors_open: bool,
    sec_tags_open: bool,
    sec_size_open: bool,
    items: Vec<WorkshopSkin>,
    /// Full unfiltered snapshot used for stable tag & colour counts in the sidebar
    catalogue: Vec<WorkshopSkin>,
    /// All tags discovered from the catalogue: `(display_name, count)`
    quick_tags: Vec<(String, usize)>,
    /// Precomputed sidebar colour & size bucket counts (rebuilt only when catalogue changes)
    color_counts: [usize; 7],
    size_counts: [usize; 3],
    selected: Option<String>,
    scroll_top: bool,
    loading: bool,
    error: Option<String>,
    req_id: u64,
    loaded_once: bool,
    previews: HashMap<String, WsPreview>,
    preview_inflight: usize,
    installing: Option<String>,
    installed_ids: HashSet<String>,
    zoom: Option<WorkshopSkin>,
    share: Option<ShareDraft>,
    edit: Option<EditDraft>,
    delete: Option<DeleteDraft>,
    report: Option<ReportDraft>,
    tx: Sender<WsMsg>,
    rx: Receiver<WsMsg>,
}

impl WorkshopUi {
    fn new() -> WorkshopUi {
        let (tx, rx) = channel();
        WorkshopUi {
            open: false,
            approved_count: None,
            query: String::new(),
            search_due: None,
            sort: workshop::Sort::New,
            filter_open: true,
            only_favorites: false,
            only_mine: false,
            only_installed: false,
            only_featured: false,
            color_filters: HashSet::new(),
            size_filters: HashSet::new(),
            included_tags: HashSet::new(),
            excluded_tags: HashSet::new(),
            match_all_tags: false,
            tag_search: String::new(),
            sec_colors_open: true,
            sec_tags_open: true,
            sec_size_open: false,
            items: Vec::new(),
            catalogue: Vec::new(),
            quick_tags: Vec::new(),
            color_counts: [0; 7],
            size_counts: [0; 3],
            selected: None,
            scroll_top: false,
            loading: false,
            error: None,
            req_id: 0,
            loaded_once: false,
            previews: HashMap::new(),
            preview_inflight: 0,
            installing: None,
            installed_ids: HashSet::new(),
            zoom: None,
            share: None,
            edit: None,
            delete: None,
            report: None,
            tx,
            rx,
        }
    }

    fn active_filter_count(&self) -> usize {
        usize::from(self.only_favorites)
            + usize::from(self.only_mine)
            + usize::from(self.only_installed)
            + usize::from(self.only_featured)
            + self.color_filters.len()
            + self.size_filters.len()
            + self.included_tags.len()
            + self.excluded_tags.len()
    }

    fn reset_filters(&mut self) {
        self.only_favorites = false;
        self.only_mine = false;
        self.only_installed = false;
        self.only_featured = false;
        self.color_filters.clear();
        self.size_filters.clear();
        self.included_tags.clear();
        self.excluded_tags.clear();
        self.tag_search.clear();
    }

    /// Recomputes cached sidebar tags, colour bucket counts, and size bucket counts once per catalogue update.
    fn rebuild_catalogue_stats(&mut self) {
        let pool: &[WorkshopSkin] = if !self.catalogue.is_empty() {
            &self.catalogue
        } else {
            &self.items
        };
        self.quick_tags = collect_top_tags(pool);
        self.color_counts = ALL_COLOR_BUCKETS.map(|b| pool.iter().filter(|s| skin_matches_color(s, b)).count());
        self.size_counts = [SizeBucket::Small, SizeBucket::Medium, SizeBucket::Large]
            .map(|b| pool.iter().filter(|s| skin_matches_size(s, b)).count());
    }
}

struct AiUi {
    open: bool,
    show_key: bool,
    server: Option<AiServer>,
    tx: Sender<ApiRequest>,
    rx: Receiver<ApiRequest>,
    error: Option<String>,
    /// Ring buffer of recent AI / MCP tool calls (`summary, ok, timestamp`) for the affectui-style trace panel
    activity_log: Vec<(String, bool, Instant)>,
    copied: Option<(&'static str, Instant)>,
}

impl AiUi {
    fn new() -> AiUi {
        let (tx, rx) = channel();
        AiUi {
            open: false,
            show_key: false,
            server: None,
            tx,
            rx,
            error: None,
            activity_log: Vec::new(),
            copied: None,
        }
    }
}

struct Editor {
    cfg: Config,
    /// the selected picture: index into the active skin's layers
    sel: Option<usize>,
    /// the panel new pictures go to
    zone: String,
    pv: Result<Preview, String>,
    frame: Option<Frame>,
    gens: u64,
    skin_hash: u64,
    tex: Option<TextureHandle>,
    last_preview: Option<image::RgbaImage>,
    rendered: u64,
    /// where the preview was drawn (screen points) and its points per frame pixel
    stage: Option<(Rect, f32)>,
    jobs: Sender<Job>,
    done: Receiver<Done>,
    thumbs: HashMap<String, Option<TextureHandle>>,
    thumb_budget: u32,
    drag: Option<Drag>,
    dialog: Option<Dialog>,
    focus_dialog: bool,
    toast: Option<(String, Instant)>,
    /// hash of the settings as last saved (or read)
    saved: u64,
    saved_sig: u64,
    save_due: Option<Instant>,
    cfg_mtime: Option<SystemTime>,
    snap_mtime: Option<SystemTime>,
    next_poll: Instant,
    next_status: Instant,
    next_snapshot: Instant,
    snapshot_due: Option<Instant>,
    focused: bool,
    live_open: bool,
    engine_on: bool,
    autostart: bool,
    /// why Live does not show the theme it should, from the engine
    problem: Option<String>,
    shot: Option<Shot>,
    frames: u64,
    /// the window's own colours on their way to the skin's
    fade: Fade,
    glow: Option<Glow>,
    editor_glow: Option<Vec<[f32; 3]>>,
    /// a newer version, once a check found one
    release: Option<Release>,
    update_open: bool,
    update: Upd,
    update_error: Option<String>,
    update_tx: Sender<UpdMsg>,
    update_rx: Receiver<UpdMsg>,
    next_update_check: Instant,
    auto_update_attempted: bool,
    brand_icon: TextureHandle,
    ws: WorkshopUi,
    ai: AiUi,
    shelf_open: bool,
    shelf_tab: ShelfTab,
    shelf_query: String,
    shelf_sort: workshop::Sort,
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn retheme_worker(rx: Receiver<Job>, tx: Sender<Done>, ctx: egui::Context) {
    while let Ok(mut job) = rx.recv() {
        // only the newest wish counts
        while let Ok(newer) = rx.try_recv() {
            job = newer;
        }
        let mut px = job.px.as_ref().clone();
        preview::retheme(&mut px, job.from_key, job.from.as_ref(), &job.to, job.to_key);
        if tx.send(Done { gen: job.gen, sig: job.sig, px, key: job.to_key }).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

/// The name a person gave the picture: its file name without our "-1a2b3c4d" suffix.
fn picture_name(path: &str) -> String {
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = match stem.rsplit_once('-') {
        Some((name, hash)) if hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()) && !name.is_empty() => name.to_string(),
        _ => stem,
    };
    name.replace('_', " ")
}

fn is_picture(p: &Path) -> bool {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).is_some_and(|e| EXTS.contains(&e.as_str()))
}

fn is_skinlab(p: &Path) -> bool {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).is_some_and(|e| e == package::EXT)
}

fn pick_files() -> Vec<PathBuf> {
    rfd::FileDialog::new().set_title(t("Картинки для скина", "Pictures for the skin")).add_filter(t("Картинки", "Pictures"), &EXTS).pick_files().unwrap_or_default()
}

fn pick_file() -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(t("Другая картинка", "Another picture")).add_filter(t("Картинки", "Pictures"), &EXTS).pick_file()
}

fn pick_skinlab_import() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(t("Импорт скина (.skinlab)", "Import skin (.skinlab)"))
        .add_filter("Ableton Skin Lab", &[package::EXT])
        .pick_file()
}

fn pick_skinlab_export(skin_name: &str) -> Option<PathBuf> {
    let safe: String = skin_name
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
        .take(48)
        .collect();
    let base = if safe.trim().is_empty() { "skin" } else { safe.trim() };
    rfd::FileDialog::new()
        .set_title(t("Экспорт скина (.skinlab)", "Export skin (.skinlab)"))
        .set_file_name(format!("{base}.{}", package::EXT))
        .add_filter("Ableton Skin Lab", &[package::EXT])
        .save_file()
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} {}", bytes as f64 / (1024.0 * 1024.0), t("МБ", "MB"))
    } else {
        format!("{} {}", (bytes / 1024).max(1), t("КБ", "KB"))
    }
}

fn inside(r: [f32; 4], p: Pos2) -> bool {
    p.x >= r[0] && p.y >= r[1] && p.x < r[0] + r[2] && p.y < r[1] + r[3]
}

/// Cover cannot leave a gap in its panel; the others may stick out a long way.
fn clamp_layer(l: &mut Layer) {
    if l.fit == Fit::Cover {
        l.zoom = l.zoom.clamp(1.0, 6.0);
        l.anchor = l.anchor.map(|a| a.clamp(0.0, 1.0));
    } else {
        l.zoom = l.zoom.clamp(0.05, 6.0);
        l.anchor = l.anchor.map(|a| a.clamp(-1.0, 2.0));
    }
}

/// The anchor that puts a picture at `pl` (x, y, w, h) in panel `r`.
fn anchor_for(r: [f32; 4], pl: [f32; 4], old: [f32; 2]) -> [f32; 2] {
    let a = |k: usize| {
        let d = r[k + 2] - pl[k + 2];
        if d.abs() > 0.5 {
            (pl[k] - r[k]) / d
        } else {
            old[k]
        }
    };
    [a(0), a(1)]
}

/// The part of a texture that fills `rect` without stretching.
fn cover_uv(size: [usize; 2], rect: Rect) -> Rect {
    let ta = size[0] as f32 / size[1].max(1) as f32;
    let ra = rect.width() / rect.height().max(1.0);
    if ta > ra {
        let w = ra / ta;
        Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = ta / ra;
        Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
    }
}

/// Fits `size` completely inside `bounds` preserving aspect ratio (zero cropping),
/// snapped to integer offsets relative to `bounds.min` so Liquid Glass cache keys stay scroll-invariant.
fn contain_rect(size: [usize; 2], bounds: Rect) -> Rect {
    let tw = size[0].max(1) as f32;
    let th = size[1].max(1) as f32;
    let scale = (bounds.width() / tw).min(bounds.height() / th);
    let w = (tw * scale).round().max(1.0);
    let h = (th * scale).round().max(1.0);
    let ox = ((bounds.width() - w) * 0.5).floor();
    let oy = ((bounds.height() - h) * 0.5).floor();
    Rect::from_min_size(pos2(bounds.left() + ox, bounds.top() + oy), vec2(w, h))
}

/// Paints a clean, full-bleed uncropped Workshop skin preview inside `card_rect` on a pure
/// Void obsidian backing — returning the exact fitted artwork rect for `.clear` Liquid Glass refraction.
fn paint_skin_card_preview(
    ui: &egui::Ui,
    card_rect: Rect,
    tex: &TextureHandle,
    radius: u8,
) -> Rect {
    let full_uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let well_bg = Color32::from_rgb(9, 9, 13);
    ui.painter().rect_filled(card_rect, CornerRadius::same(radius), well_bg);

    let fitted = contain_rect(tex.size(), card_rect);
    let touches_top = (fitted.top() - card_rect.top()).abs() <= 3.0;
    let touches_bot = (card_rect.bottom() - fitted.bottom()).abs() <= 3.0;
    let touches_left = (fitted.left() - card_rect.left()).abs() <= 3.0;
    let touches_right = (card_rect.right() - fitted.right()).abs() <= 3.0;
    let inner_r = CornerRadius {
        nw: if touches_top && touches_left { radius } else { 6 },
        ne: if touches_top && touches_right { radius } else { 6 },
        sw: if touches_bot && touches_left { radius } else { 6 },
        se: if touches_bot && touches_right { radius } else { 6 },
    };
    paint_rounded_image(ui, fitted, tex, full_uv, inner_r);
    fitted
}

/// Paints a crisp miniature Ableton Live preview for a local skin using its exact OKLCH theme colours
/// and attached layer thumbnails mapped into their real Live panel zones (`browser`, `lanes`, `tracks`, `device`).
fn paint_mini_ableton_skin(
    ui: &egui::Ui,
    card_rect: Rect,
    radius: u8,
    wanted: &Colors,
    layers: &[(String, TextureHandle, f32, f32)],
) {
    let sp = Pal::of(wanted);
    let painter = ui.painter();
    let cr = CornerRadius::same(radius);
    let base_bg = sp.deep;
    painter.rect_filled(card_rect, cr, base_bg);

    let w = card_rect.width();
    let h = card_rect.height();
    let top_h = (h * 0.10).max(8.0);
    let dev_h = (h * 0.17).max(14.0);
    let br_w = (w * 0.18).max(24.0);
    let tr_w = (w * 0.15).max(22.0);
    let mid_top = card_rect.top() + top_h;
    let mid_bot = (card_rect.bottom() - dev_h).max(mid_top + 12.0);
    let br_r = Rect::from_min_max(pos2(card_rect.left(), mid_top), pos2(card_rect.left() + br_w, mid_bot));
    let tr_r = Rect::from_min_max(pos2(card_rect.right() - tr_w, mid_top), pos2(card_rect.right(), mid_bot));
    let ln_r = Rect::from_min_max(pos2(br_r.right(), mid_top), pos2(tr_r.left(), mid_bot));
    let dv_r = Rect::from_min_max(pos2(card_rect.left(), mid_bot), card_rect.max);
    let sd_r = Rect::from_min_max(pos2(card_rect.left(), mid_bot - (mid_bot - mid_top) * 0.34), pos2(br_r.right(), mid_bot));

    // Subtle panel shading matching Ableton Live's anatomy
    painter.rect_filled(
        Rect::from_min_max(card_rect.min, pos2(card_rect.right(), mid_top)),
        CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 },
        sp.top,
    );
    painter.rect_filled(br_r, 0.0, sp.side);
    painter.rect_filled(ln_r, 0.0, sp.row);
    painter.rect_filled(tr_r, 0.0, sp.side);
    painter.rect_filled(dv_r, CornerRadius { nw: 0, ne: 0, sw: radius, se: radius }, sp.window);

    // Paint each layer thumbnail directly into its corresponding Ableton panel rect
    for (zone, tex, opacity, brightness) in layers {
        let target = match zone.as_str() {
            "browser" => br_r,
            "lanes" => ln_r,
            "tracks" => tr_r,
            "device" => dv_r,
            "side" => sd_r,
            _ => card_rect,
        };
        if target.width() < 2.0 || target.height() < 2.0 {
            continue;
        }
        let uv = cover_uv(tex.size(), target);
        let b = (brightness.clamp(0.18, 1.0) * 255.0).round() as u8;
        let a = (opacity.clamp(0.10, 1.0) * 255.0).round() as u8;
        let tint = Color32::from_rgba_unmultiplied(b, b, b, a);
        let layer_cr = if zone == "window" || !matches!(zone.as_str(), "browser" | "lanes" | "tracks" | "device" | "side") {
            cr
        } else if zone == "device" {
            CornerRadius { nw: 0, ne: 0, sw: radius, se: radius }
        } else {
            CornerRadius::ZERO
        };
        painter.add(egui::Shape::Rect(
            egui::epaint::RectShape::filled(target, layer_cr, tint).with_texture(tex.id(), uv),
        ));
    }

    // Subtle Ableton Arrangement vertical beat grid (keeps artwork clean without blocky fake clips)
    let grid_col = Color32::from_white_alpha(12);
    let cols_n = 8;
    for i in 1..cols_n {
        let gx = ln_r.left() + ln_r.width() * (i as f32 / cols_n as f32);
        painter.line_segment([pos2(gx, ln_r.top()), pos2(gx, ln_r.bottom())], Stroke::new(1.0, grid_col));
    }

    // Subtle panel divider seams
    let seam = Color32::from_black_alpha(115);
    painter.line_segment([pos2(card_rect.left(), mid_top), pos2(card_rect.right(), mid_top)], Stroke::new(1.0, seam));
    painter.line_segment([pos2(card_rect.left(), mid_bot), pos2(card_rect.right(), mid_bot)], Stroke::new(1.0, seam));
    painter.line_segment([pos2(br_r.right(), mid_top), pos2(br_r.right(), mid_bot)], Stroke::new(1.0, seam));
    painter.line_segment([pos2(tr_r.left(), mid_top), pos2(tr_r.left(), mid_bot)], Stroke::new(1.0, seam));
}

/// Hardware-style pill toggle switch (`label` on left, sleek rounded pill on right).
/// Uses a single exact allocation so it renders identically in both left-to-right and right-to-left rows.
fn pill_toggle(ui: &mut egui::Ui, value: &mut bool, label: &str) -> egui::Response {
    let p = pal();
    let col = if *value { p.text } else { p.weak };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(12.5), col);
    let pill_w = 32.0;
    let pill_h = 18.0;
    let gap = 7.0;
    let total_w = galley.size().x + gap + pill_w;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(total_w, 22.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    let text_pos = pos2(rect.left(), rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(text_pos, galley, col);
    let pill_r = Rect::from_min_size(pos2(rect.right() - pill_w, rect.center().y - pill_h * 0.5), vec2(pill_w, pill_h));
    let r = pill_h * 0.5;
    let bg = if *value { Color32::from_rgb(38, 39, 48) } else { p.deep };
    let border = if resp.hovered() {
        Color32::from_white_alpha(120)
    } else if *value {
        Color32::from_white_alpha(78)
    } else {
        p.line
    };
    ui.painter().rect_filled(pill_r, r, bg);
    ui.painter().rect_stroke(pill_r, r, Stroke::new(1.0, border), StrokeKind::Inside);
    let knob_x = if *value { pill_r.right() - r } else { pill_r.left() + r };
    let knob_col = if *value { Color32::from_rgb(246, 246, 250) } else { Color32::from_rgb(104, 104, 118) };
    ui.painter().circle_filled(pos2(knob_x, pill_r.center().y), r - 3.5, knob_col);
    resp
}

/// Swiss numbered section header (`01  Pictures` + optional Georgia Italic subtitle).
fn swiss_section(ui: &mut egui::Ui, num: &str, title: &str, italic_sub: Option<&str>) {
    let p = pal();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new(num).font(mono_font(13.0)).color(p.weak));
        ui.label(RichText::new(title).size(15.0).strong().color(p.title));
    });
    if let Some(sub) = italic_sub {
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            ui.label(RichText::new(sub).font(italic_font(12.0)).color(p.weak));
        });
    }
    ui.add_space(7.0);
}

fn swiss_divider(ui: &mut egui::Ui) {
    ui.add_space(10.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment([pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)], Stroke::new(1.0, pal().line));
    ui.add_space(10.0);
}

/// Precision thin-track hardware slider matching the Prism Studio aesthetic:
/// left label + bright numeric readout, right thin 2.5px track (or rainbow spectrum for Hue)
/// with a crisp dark-centered white-ring circular thumb.
fn prism_slider(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    value_text: String,
    val: &mut f32,
    range: RangeInclusive<f32>,
    rainbow: bool,
) -> bool {
    let p = pal();
    let (lo, hi) = (*range.start(), *range.end());
    let span = (hi - lo).max(1e-6);
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let total_w = ui.available_width();
        let label_w = (total_w * 0.42).clamp(112.0, 152.0);
        ui.allocate_ui_with_layout(vec2(label_w, 24.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(RichText::new(label).size(12.5).color(p.weak));
            ui.label(RichText::new(value_text).size(12.5).strong().color(p.strong));
        });
        let track_w = (ui.available_width()).max(72.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(track_w, 24.0), Sense::click_and_drag());
        let id = ui.make_persistent_id(("psl", id_salt));
        let _ = id;
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let pad = 7.0;
        let x0 = rect.left() + pad;
        let x1 = (rect.right() - pad).max(x0 + 1.0);
        if (resp.clicked() || resp.dragged()) && resp.interact_pointer_pos().is_some() {
            let px = resp.interact_pointer_pos().unwrap().x;
            let t = ((px - x0) / (x1 - x0)).clamp(0.0, 1.0);
            let next = lo + t * span;
            if (next - *val).abs() > 1e-4 {
                *val = next;
                changed = true;
            }
        }
        let t = ((*val - lo) / span).clamp(0.0, 1.0);
        let knob_x = x0 + t * (x1 - x0);
        let cy = rect.center().y;
        let track_h = if rainbow { 3.0 } else { 2.0 };
        let full_track = Rect::from_min_max(pos2(x0, cy - track_h * 0.5), pos2(x1, cy + track_h * 0.5));
        if rainbow {
            const STOPS: [Color32; 7] = [
                Color32::from_rgb(255, 68, 68),
                Color32::from_rgb(255, 200, 56),
                Color32::from_rgb(76, 224, 112),
                Color32::from_rgb(56, 214, 240),
                Color32::from_rgb(66, 118, 255),
                Color32::from_rgb(198, 86, 255),
                Color32::from_rgb(255, 68, 128),
            ];
            strip(ui.painter(), full_track, &STOPS);
        } else {
            ui.painter().rect_filled(full_track, 1.0, Color32::from_rgb(46, 46, 58));
            let active_track = Rect::from_min_max(pos2(x0, cy - track_h * 0.5), pos2(knob_x, cy + track_h * 0.5));
            ui.painter().rect_filled(active_track, 1.0, Color32::from_rgb(218, 218, 230));
        }
        let hot = resp.hovered() || resp.dragged();
        let rad = if hot { 6.6 } else { 5.8 };
        ui.painter().circle_filled(pos2(knob_x, cy), rad, Color32::from_rgb(14, 14, 19));
        let ring = if rainbow {
            let [r, g, b] = theme::lch(0.76, 0.16, (*val as f64).to_radians());
            if hot { Color32::WHITE } else { Color32::from_rgb(r, g, b) }
        } else if hot {
            Color32::WHITE
        } else {
            Color32::from_rgb(228, 228, 238)
        };
        ui.painter().circle_stroke(pos2(knob_x, cy), rad, Stroke::new(1.8, ring));
    });
    changed
}

/// Prism-style joined 6-block colour strip (`Void · Deep · Accent 1 · Ice · Accent 2 · Paper`)
/// reflecting the skin's live theme colours.
fn prism_palette_strip(ui: &mut egui::Ui, c: &Colors) {
    let p = pal();
    let [dr, dg, db] = theme::lch(0.19 * (1.0 - 0.3 * c.depth.clamp(0.0, 1.0) as f64), (c.tint as f64).max(0.025), (c.hue as f64).to_radians());
    let (_, c1, h1) = theme::to_lch(c.accent1);
    let [ir, ig, ib] = theme::lch(0.88, (c1 * 0.42).min(0.075), h1);
    let stops: [(&str, Color32); 6] = [
        ("Void", Color32::from_rgb(9, 9, 12)),
        (t("Фон", "Deep"), Color32::from_rgb(dr, dg, db)),
        (t("Акцент 1", "Accent 1"), Color32::from_rgb(c.accent1[0], c.accent1[1], c.accent1[2])),
        (t("Свет", "Ice"), Color32::from_rgb(ir, ig, ib)),
        (t("Акцент 2", "Accent 2"), Color32::from_rgb(c.accent2[0], c.accent2[1], c.accent2[2])),
        (t("Бумага", "Paper"), Color32::from_rgb(243, 242, 238)),
    ];
    let w = ui.available_width();
    let (bar, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    let n = stops.len();
    for (i, (label, col)) in stops.iter().enumerate() {
        let x0 = (bar.left() + bar.width() * i as f32 / n as f32).round();
        let x1 = (bar.left() + bar.width() * (i + 1) as f32 / n as f32).round();
        let seg = Rect::from_min_max(pos2(x0, bar.top()), pos2(x1, bar.bottom()));
        let cr = CornerRadius {
            nw: if i == 0 { 7 } else { 0 },
            sw: if i == 0 { 7 } else { 0 },
            ne: if i + 1 == n { 7 } else { 0 },
            se: if i + 1 == n { 7 } else { 0 },
        };
        ui.painter().rect_filled(seg, cr, *col);
        let sr = ui.interact(seg, ui.make_persistent_id(("ppal", i)), Sense::hover());
        let _ = sr.on_hover_text(format!("{label}  #{:02x}{:02x}{:02x}", col.r(), col.g(), col.b()));
    }
    ui.painter().rect_stroke(bar, 7.0, Stroke::new(1.0, Color32::from_white_alpha(28)), StrokeKind::Inside);
    ui.add_space(4.0);
    let legend = stops.iter().map(|(l, _)| *l).collect::<Vec<_>>().join("  ·  ");
    ui.label(RichText::new(legend).size(11.0).color(p.weak));
}

/// Primary button in Accent 1 (`+ Add picture`, etc.).
fn primary(text: &str, height: f32) -> impl egui::Widget + '_ {
    move |ui: &mut egui::Ui| {
        let p = pal();
        let r = ui.add(
            egui::Button::new(RichText::new(text).strong().color(p.on_fill))
                .fill(p.fill)
                .stroke(Stroke::NONE)
                .corner_radius(7.0)
                .min_size(vec2(0.0, height)),
        );
        if r.hovered() {
            ui.painter().rect_stroke(r.rect, 7.0, Stroke::new(1.2, Color32::from_white_alpha(170)), StrokeKind::Inside);
        }
        r
    }
}

/// Secondary hero button in Accent 2 (`Apply to Live`).
fn primary2(text: &str, height: f32) -> impl egui::Widget + '_ {
    move |ui: &mut egui::Ui| {
        let p = pal();
        let r = ui.add(
            egui::Button::new(RichText::new(text).strong().color(p.on_fill2))
                .fill(p.fill2)
                .stroke(Stroke::NONE)
                .corner_radius(7.0)
                .min_size(vec2(0.0, height)),
        );
        if r.hovered() {
            ui.painter().rect_stroke(r.rect, 7.0, Stroke::new(1.2, Color32::from_white_alpha(180)), StrokeKind::Inside);
        }
        r
    }
}

fn hairline_btn(text: &str, height: f32) -> impl egui::Widget + '_ {
    move |ui: &mut egui::Ui| {
        let p = pal();
        ui.add(
            egui::Button::new(RichText::new(text).color(p.text))
                .fill(p.row)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(7.0)
                .min_size(vec2(0.0, height)),
        )
    }
}

/// A strip going through `stops` from left to right.
fn strip(painter: &egui::Painter, r: Rect, stops: &[Color32]) {
    let mut m = egui::Mesh::default();
    for (i, c) in stops.iter().enumerate() {
        let x = r.left() + r.width() * i as f32 / (stops.len() - 1) as f32;
        m.colored_vertex(pos2(x, r.top()), *c);
        m.colored_vertex(pos2(x, r.bottom()), *c);
        if i > 0 {
            let n = i as u32 * 2;
            m.add_triangle(n - 2, n - 1, n);
            m.add_triangle(n - 1, n, n + 1);
        }
    }
    painter.add(m);
}

fn paint_rounded_image(ui: &egui::Ui, rect: Rect, tex: &TextureHandle, uv: Rect, radius: CornerRadius) {
    egui::Image::new((tex.id(), rect.size())).uv(uv).corner_radius(radius).paint_at(ui, rect);
}

/// Seamless joined horizontal color-palette ribbon with rounded outer ends.
fn paint_color_ribbon(painter: &egui::Painter, rect: Rect, colors: &[[u8; 3]]) {
    let n = colors.len().min(6);
    if n == 0 {
        return;
    }
    let rad = (rect.height() * 0.5).round().clamp(3.0, 6.0) as u8;
    for (i, rgb) in colors.iter().take(n).enumerate() {
        let x0 = rect.left() + rect.width() * i as f32 / n as f32;
        let x1 = rect.left() + rect.width() * (i + 1) as f32 / n as f32;
        let seg = Rect::from_min_max(pos2(x0, rect.top()), pos2(x1, rect.bottom()));
        let cr = match (i == 0, i + 1 == n) {
            (true, true) => CornerRadius::same(rad),
            (true, false) => CornerRadius { nw: rad, sw: rad, ne: 0, se: 0 },
            (false, true) => CornerRadius { nw: 0, sw: 0, ne: rad, se: rad },
            (false, false) => CornerRadius::ZERO,
        };
        painter.rect_filled(seg, cr, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
    }
    painter.rect_stroke(rect, CornerRadius::same(rad), Stroke::new(1.0, Color32::from_white_alpha(36)), StrokeKind::Inside);
}

#[derive(Default)]
struct BentoActions {
    select: Option<(String, bool)>,
    install: Option<WorkshopSkin>,
    toggle_like: Option<String>,
    edit: Option<WorkshopSkin>,
    delete: Option<(String, String)>,
    report: Option<(String, String)>,
    zoom: Option<WorkshopSkin>,
    tag_click: Option<String>,
    fetch_previews: Vec<(String, String)>,
}

const HEART_COLOR: Color32 = Color32::from_rgb(244, 63, 114);

/// Normalizes any colour into a vivid jewel-glass tone (`L = 0.60, C = 0.19..0.24`, like `#0a84ff` on
/// `liquidglass.dev`) so `<lg-button tone="tinted">` glows cleanly over refracted pixels.
fn jewel_accent(fallback: Color32) -> Color32 {
    let [r, g, b, _] = fallback.to_array();
    let (_, c, h) = theme::to_lch([r, g, b]);
    if c >= 0.045 {
        let [jr, jg, jb] = theme::lch(0.60, c.clamp(0.19, 0.245), h);
        Color32::from_rgb(jr, jg, jb)
    } else {
        // Classic `liquidglass.dev` `--lg-accent: #0a84ff`
        Color32::from_rgb(10, 132, 255)
    }
}

/// Selects a vivid jewel-glass accent from a Workshop skin's palette for `<lg-button tone="tinted">`.
fn cta_accent_for_skin(s: &WorkshopSkin, fallback: Color32) -> Color32 {
    let best = s
        .colors
        .iter()
        .copied()
        .map(|rgb| {
            let (_, c, h) = theme::to_lch(rgb);
            (c, h)
        })
        .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    match best {
        Some((c, h)) if c >= 0.045 => {
            let [r, g, b] = theme::lch(0.60, c.clamp(0.19, 0.245), h);
            Color32::from_rgb(r, g, b)
        }
        _ => jewel_accent(fallback),
    }
}

fn workshop_skin_colors(s: &WorkshopSkin) -> Colors {
    let a1 = s.colors.first().copied().unwrap_or([160, 120, 255]);
    let a2 = s.colors.get(1).copied().unwrap_or(a1);
    let (_, c1, h1) = theme::to_lch(a1);
    let mono = c1 < 0.035;
    Colors {
        hue: if mono { 0.0 } else { h1.to_degrees().rem_euclid(360.0) as f32 },
        tint: if mono { 0.0 } else { (0.014 + c1 * 0.14).min(0.035) as f32 },
        accent1: a1,
        accent2: a2,
        depth: if mono { 0.45 } else { 0.08 },
        manual: true,
        ..Colors::default()
    }
}

fn collect_top_tags(items: &[WorkshopSkin]) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, (usize, String)> = HashMap::new();
    for item in items {
        let mut seen_on_skin = HashSet::new();
        for raw in item.tags.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let key = raw.to_lowercase();
            if seen_on_skin.insert(key.clone()) {
                let entry = counts.entry(key).or_insert_with(|| (0, raw.to_string()));
                entry.0 += 1;
            }
        }
    }
    let mut pairs: Vec<(usize, String)> = counts.into_values().collect();
    pairs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    pairs.into_iter().take(36).map(|(n, tag)| (tag, n)).collect()
}

const ALL_COLOR_BUCKETS: [ColorBucket; 7] = [
    ColorBucket::Mono,
    ColorBucket::Red,
    ColorBucket::Amber,
    ColorBucket::Green,
    ColorBucket::Blue,
    ColorBucket::Violet,
    ColorBucket::Pink,
];

impl ColorBucket {
    fn label(self) -> &'static str {
        match self {
            Self::Mono => t("ЧБ / Тёмные", "Monochrome"),
            Self::Red => t("Красные / Бордо", "Red & Coral"),
            Self::Amber => t("Тёплые / Золото", "Amber & Gold"),
            Self::Green => t("Зелёные / Неон", "Green & Neon"),
            Self::Blue => t("Синие / Циан", "Blue & Cyan"),
            Self::Violet => t("Фиолетовые", "Violet & Purple"),
            Self::Pink => t("Розовые", "Pink & Rose"),
        }
    }

    fn swatch(self) -> Color32 {
        match self {
            Self::Mono => Color32::from_rgb(184, 188, 202),
            Self::Red => Color32::from_rgb(242, 84, 108),
            Self::Amber => Color32::from_rgb(246, 190, 72),
            Self::Green => Color32::from_rgb(78, 224, 130),
            Self::Blue => Color32::from_rgb(56, 189, 248),
            Self::Violet => Color32::from_rgb(168, 85, 247),
            Self::Pink => Color32::from_rgb(244, 114, 182),
        }
    }
}

fn classify_rgb_bucket([r, g, b]: [u8; 3]) -> Option<ColorBucket> {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let sat = if max > 1e-4 { d / max } else { 0.0 };
    if d < 0.085 || sat < 0.16 || max < 0.12 {
        return None;
    }
    let hue = if (max - rf).abs() < 1e-5 {
        60.0 * (((gf - bf) / d).rem_euclid(6.0))
    } else if (max - gf).abs() < 1e-5 {
        60.0 * (((bf - rf) / d) + 2.0)
    } else {
        60.0 * (((rf - gf) / d) + 4.0)
    };
    Some(if !(22.0..342.0).contains(&hue) {
        ColorBucket::Red
    } else if hue < 68.0 {
        ColorBucket::Amber
    } else if hue < 166.0 {
        ColorBucket::Green
    } else if hue < 252.0 {
        ColorBucket::Blue
    } else if hue < 304.0 {
        ColorBucket::Violet
    } else {
        ColorBucket::Pink
    })
}

fn skin_matches_color(s: &WorkshopSkin, bucket: ColorBucket) -> bool {
    let mut chromatic = false;
    for &rgb in &s.colors {
        if let Some(b) = classify_rgb_bucket(rgb) {
            chromatic = true;
            if b == bucket {
                return true;
            }
        }
    }
    let tl = s.tags.to_lowercase();
    match bucket {
        ColorBucket::Mono => {
            !chromatic
                || tl.contains("black and white")
                || tl.contains("gray")
                || tl.contains("grey")
                || tl.contains("graphite")
                || tl.contains("mono")
        }
        ColorBucket::Red => tl.contains("red") || tl.contains("crimson") || tl.contains("burgundy") || tl.contains("coral"),
        ColorBucket::Amber => tl.contains("gold") || tl.contains("yellow") || tl.contains("orange") || tl.contains("warm"),
        ColorBucket::Green => tl.contains("green") || tl.contains("neon") || tl.contains("lime"),
        ColorBucket::Blue => tl.contains("blue") || tl.contains("cyan") || tl.contains("ice"),
        ColorBucket::Violet => tl.contains("purple") || tl.contains("violet"),
        ColorBucket::Pink => tl.contains("pink") || tl.contains("rose") || tl.contains("magenta"),
    }
}

fn skin_matches_size(s: &WorkshopSkin, bucket: SizeBucket) -> bool {
    const MB: u64 = 1024 * 1024;
    match bucket {
        SizeBucket::Small => s.size < MB,
        SizeBucket::Medium => (MB..=3 * MB).contains(&s.size),
        SizeBucket::Large => s.size > 3 * MB,
    }
}

/// Wallpaper-Engine-style Liquid Glass checkbox row (`state`: `0` = unchecked, `1` = checked, `-1` = excluded).
/// Returns `(left_clicked, right_clicked)`.
#[allow(clippy::too_many_arguments)]
fn ws_checkbox_row(
    ui: &mut egui::Ui,
    state: i8,
    accent: Color32,
    lead_icon: Option<(Icon, Color32)>,
    swatch: Option<Color32>,
    label: &str,
    count: Option<usize>,
    tip: Option<&str>,
) -> (bool, bool) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter().rect_filled(rect, 6.0, Color32::from_white_alpha(14));
    }

    let box_sz = 15.0;
    let box_r = Rect::from_center_size(pos2(rect.left() + 4.0 + box_sz * 0.5, rect.center().y), vec2(box_sz, box_sz));
    let cr = CornerRadius::same(4);
    match state {
        1 => {
            ui.painter().rect_filled(box_r, cr, accent);
            ui.painter().rect_stroke(box_r, cr, Stroke::new(1.0, Color32::from_white_alpha(135)), StrokeKind::Inside);
            glass::paint_icon(ui.ctx(), ui.painter(), box_r.shrink(2.2), Icon::Check, Color32::WHITE);
        }
        -1 => {
            let excl = Color32::from_rgb(218, 52, 82);
            ui.painter().rect_filled(box_r, cr, excl);
            ui.painter().rect_stroke(box_r, cr, Stroke::new(1.0, Color32::from_white_alpha(120)), StrokeKind::Inside);
            glass::paint_icon(ui.ctx(), ui.painter(), box_r.shrink(2.4), Icon::Minus, Color32::WHITE);
        }
        _ => {
            let fill = if hovered {
                Color32::from_rgba_unmultiplied(255, 255, 255, 20)
            } else {
                Color32::from_rgba_unmultiplied(6, 6, 11, 165)
            };
            ui.painter().rect_filled(box_r, cr, fill);
            ui.painter().rect_stroke(
                box_r,
                cr,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, if hovered { 105 } else { 46 })),
                StrokeKind::Inside,
            );
        }
    }

    let mut x = box_r.right() + 7.5;
    if let Some(sw) = swatch {
        let c = pos2(x + 4.2, rect.center().y);
        ui.painter().circle_filled(c, 4.2, sw);
        ui.painter().circle_stroke(c, 4.2, Stroke::new(1.0, Color32::from_white_alpha(64)));
        x += 13.5;
    } else if let Some((ic, ic_col)) = lead_icon {
        let ir = Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(12.0, 12.0));
        glass::paint_icon(ui.ctx(), ui.painter(), ir, ic, ic_col);
        x += 16.5;
    }

    let count_w = if let Some(n) = count {
        let cg = ui.painter().layout_no_wrap(
            n.to_string(),
            mono_font(10.5),
            if state != 0 { Color32::from_white_alpha(215) } else { Color32::from_white_alpha(110) },
        );
        let cw = cg.size().x;
        ui.painter().galley(pos2(rect.right() - 4.0 - cw, rect.center().y - cg.size().y * 0.5), cg, Color32::WHITE);
        cw + 10.0
    } else {
        4.0
    };

    let max_lbl_w = (rect.right() - count_w - x).max(24.0);
    let fg = match state {
        1 => Color32::WHITE,
        -1 => Color32::from_rgb(255, 146, 162),
        _ if hovered => Color32::WHITE,
        _ => Color32::from_white_alpha(206),
    };
    let mut job = egui::text::LayoutJob::single_section(
        label.to_string(),
        egui::TextFormat {
            font_id: FontId::proportional(12.5),
            color: fg,
            strikethrough: if state < 0 { Stroke::new(1.0, fg) } else { Stroke::NONE },
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_lbl_w,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = ui.fonts(|f| f.layout_job(job));
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y * 0.5), galley, fg);

    let left = resp.clicked();
    let right = resp.secondary_clicked();
    if let Some(t_str) = tip {
        let _ = resp.on_hover_text(t_str);
    }
    (left, right)
}

/// Collapsible Wallpaper-Engine-style category header (`▾ / ▸ Title` + optional active badge).
fn ws_accordion_header(ui: &mut egui::Ui, open: &mut bool, title: &str, active_count: usize, accent: Color32) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter().rect_filled(rect, 6.0, Color32::from_white_alpha(12));
    }
    if resp.clicked() {
        *open = !*open;
    }
    let chev = if *open { Icon::ChevronDown } else { Icon::ChevronRight };
    let chev_r = Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), vec2(12.5, 12.5));
    glass::paint_icon(
        ui.ctx(),
        ui.painter(),
        chev_r,
        chev,
        if hovered || *open { Color32::WHITE } else { Color32::from_white_alpha(160) },
    );
    let tg = ui.painter().layout_no_wrap(
        title.to_string(),
        FontId::proportional(13.0),
        if hovered { Color32::WHITE } else { Color32::from_white_alpha(235) },
    );
    ui.painter().galley(pos2(rect.left() + 20.0, rect.center().y - tg.size().y * 0.5), tg, Color32::WHITE);

    if active_count > 0 {
        let badge_txt = active_count.to_string();
        let bg = ui.painter().layout_no_wrap(badge_txt, mono_font(10.5), Color32::WHITE);
        let bw = (bg.size().x + 11.0).max(18.0);
        let br = Rect::from_center_size(pos2(rect.right() - 4.0 - bw * 0.5, rect.center().y), vec2(bw, 17.0));
        ui.painter().rect_filled(br, 8.5, accent);
        ui.painter().galley(pos2(br.center().x - bg.size().x * 0.5, br.center().y - bg.size().y * 0.5), bg, Color32::WHITE);
    }
}

fn icon(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, tip: &str) -> egui::Response {
    ui.add(egui::Button::new(text).frame(false).min_size(vec2(24.0, 24.0))).on_hover_text(tip)
}

fn zone_combo(ui: &mut egui::Ui, id: &str, zone: &mut String) -> bool {
    let mut changed = false;
    let w = (ui.available_width() - 6.0).clamp(116.0, 190.0);
    egui::ComboBox::from_id_salt(id).selected_text(config::zone_name(zone)).width(w).show_ui(ui, |ui| {
        for z in ZONES {
            if ui.selectable_label(zone.as_str() == z, config::zone_name(z)).clicked() && zone.as_str() != z {
                *zone = z.to_string();
                changed = true;
            }
        }
    });
    changed
}

fn pill(painter: &egui::Painter, at: Pos2, text: &str) {
    let galley = painter.layout_no_wrap(text.to_string(), FontId::proportional(13.5), Color32::WHITE);
    let r = Rect::from_min_size(at, galley.size() + vec2(14.0, 8.0));
    painter.rect_filled(r, 7.0, Color32::from_black_alpha(190));
    painter.galley(r.min + vec2(7.0, 4.0), galley, Color32::WHITE);
}

impl Editor {
    fn new(cc: &eframe::CreationContext<'_>, shot: Option<PathBuf>, updated: bool) -> Editor {
        setup_style(&cc.egui_ctx);
        let loaded = config::load_checked::<Config>(&config::config_path());
        let (mut cfg, load_err) = match loaded {
            Ok(cfg) => (cfg, None),
            Err(e) => (Config::default(), Some(e)),
        };
        let io_err = matches!(load_err, Some(config::LoadError::Io(_)));
        let mut saved = config::fnv(&serde_json::to_vec(&cfg).unwrap_or_default());
        if cfg.skins.is_empty() {
            cfg.skins.push(Skin::default());
        }
        cfg.active = cfg.active.min(cfg.skins.len() - 1);
        if io_err {
            // do not overwrite a config.json that merely failed to open
            saved = config::fnv(&serde_json::to_vec(&cfg).unwrap_or_default());
        }
        let colors = Pal::of(cfg.skins[cfg.active].wanted());
        palette::wear(&cc.egui_ctx, colors, shot.is_none());
        let (jobs, job_rx) = channel();
        let (done_tx, done) = channel();
        let (update_tx, update_rx) = channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || retheme_worker(job_rx, done_tx, ctx));
        let brand_rgba = crate::icon::rgba(64);
        let brand_icon = cc.egui_ctx.load_texture(
            "brand_icon",
            ColorImage::from_rgba_unmultiplied([64, 64], &brand_rgba),
            TextureOptions::LINEAR,
        );
        let now = Instant::now();
        let mut e = Editor {
            cfg,
            sel: None,
            zone: "window".into(),
            pv: Preview::new(),
            frame: None,
            gens: 0,
            skin_hash: 0,
            tex: None,
            last_preview: None,
            rendered: 0,
            stage: None,
            jobs,
            done,
            thumbs: HashMap::new(),
            thumb_budget: 0,
            drag: None,
            dialog: None,
            focus_dialog: false,
            toast: None,
            saved,
            saved_sig: 0,
            save_due: None,
            cfg_mtime: mtime(&config::config_path()),
            snap_mtime: None,
            next_poll: now,
            next_status: now,
            next_snapshot: now + Duration::from_secs(20),
            snapshot_due: None,
            focused: false,
            live_open: false,
            engine_on: false,
            autostart: false,
            problem: None,
            shot: shot.map(|path| Shot { path, asked: false, started: now }),
            frames: 0,
            fade: Fade::new(colors),
            glow: None,
            editor_glow: None,
            release: None,
            update_open: false,
            update: Upd::Idle,
            update_error: None,
            update_tx,
            update_rx,
            next_update_check: now + update::CHECK_INTERVAL,
            auto_update_attempted: false,
            brand_icon,
            ws: WorkshopUi::new(),
            ai: AiUi::new(),
            shelf_open: true,
            shelf_tab: ShelfTab::Workshop,
            shelf_query: String::new(),
            shelf_sort: workshop::Sort::New,
        };
        if e.cfg.skins.len() > 1 {
            e.shelf_tab = ShelfTab::Mine;
        }
        e.saved_sig = theme_sig(&e.skin().colors);
        e.load_frame();
        if let Some(i) = std::env::var("SKINLAB_SHOT_SEL").ok().and_then(|s| s.parse::<usize>().ok()) {
            e.select(i);
        }
        if e.shot.is_some() {
            match std::env::var("SKINLAB_SHOT_VIEW").ok().as_deref() {
                Some("workshop") | Some("workshop_filters") => {
                    e.open_workshop(&cc.egui_ctx);
                    e.ws.filter_open = true;
                    if std::env::var("SKINLAB_SHOT_DEMO_FILTERS").ok().as_deref() == Some("1") {
                        e.ws.color_filters.insert(ColorBucket::Violet);
                        e.ws.included_tags.insert("anime".into());
                        e.ws.excluded_tags.insert("dark".into());
                    }
                }
                Some("workshop_collapsed") => {
                    e.open_workshop(&cc.egui_ctx);
                    e.ws.filter_open = false;
                }
                Some("editor_workshop_shelf") => {
                    e.shelf_tab = ShelfTab::Workshop;
                    e.refresh_workshop(&cc.egui_ctx);
                }
                Some("share") => e.open_share(),
                Some("ai") => {
                    if e.cfg.ai_api.api_key.is_empty() {
                        e.cfg.ai_api.api_key = config::generate_api_key();
                    }
                    e.cfg.ai_api.enabled = true;
                    e.ai.open = true;
                }
                _ => {
                    e.refresh_workshop(&cc.egui_ctx);
                }
            }
        }
        if e.shot.is_none() {
            if e.cfg.ai_api.enabled {
                e.sync_ai_server(&cc.egui_ctx);
            }
            e.ask_snapshot();
            e.refresh_workshop(&cc.egui_ctx);
            if updated {
                e.toast(format!("{} {}", t("Ableton Skin Lab обновлён до версии", "Ableton Skin Lab is updated to version"), update::VERSION));
            }
            if !update::in_build_dir() {
                e.check_update(false, &cc.egui_ctx);
                let lang_code = if lang::english() { "en" } else { "ru" };
                let tx = e.ws.tx.clone();
                let ctx = cc.egui_ctx.clone();
                std::thread::spawn(move || {
                    if let Some(n) = workshop::ping(lang_code) {
                        let _ = tx.send(WsMsg::ApprovedCount(n));
                        ctx.request_repaint();
                    }
                });
            }
            match load_err {
                Some(config::LoadError::Parse(_)) => {
                    e.toast(t(
                        "Настройки не прочитались, начинаю с чистых. Старый файл лежит рядом: config.bad.json",
                        "The settings could not be read, so this is a fresh start. The old file is kept next to them: config.bad.json",
                    ));
                }
                Some(config::LoadError::Io(err)) => {
                    e.toast(format!("{}: {err}", t("Не получилось открыть настройки", "Could not open the settings")));
                }
                None => {}
            }
        }
        e
    }

    fn skin(&self) -> &Skin {
        &self.cfg.skins[self.cfg.active]
    }

    fn skin_mut(&mut self) -> &mut Skin {
        let i = self.cfg.active;
        &mut self.cfg.skins[i]
    }

    fn cfg_hash(&self) -> u64 {
        config::fnv(&serde_json::to_vec(&self.cfg).unwrap_or_default())
    }

    fn toast(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        log!("{m}");
        self.toast = Some((m, Instant::now()));
    }

    fn select(&mut self, i: usize) {
        let zone = self.skin().layers.get(i).map(|l| l.zone.clone());
        if let Some(z) = zone {
            self.zone = z;
            self.sel = Some(i);
        }
    }

    // ---- the frame of Live under the preview ----

    fn load_frame(&mut self) {
        self.snap_mtime = mtime(&config::snapshot_paths().0);
        let (snap, px, stand_in) = match preview::load_snapshot() {
            Some((snap, px)) => (snap, px, false),
            None if self.frame.is_none() => {
                let (snap, px) = preview::stand_in();
                (snap, px, true)
            }
            None => return,
        };
        self.gens += 1;
        self.frame = Some(Frame {
            from: snap.colors.clone().filter(|_| snap.theme_ok),
            snap,
            px: Arc::new(px),
            stand_in,
            gen: self.gens,
            uploaded: None,
            asked: None,
            taken: if stand_in { None } else { self.snap_mtime },
        });
    }

    /// Hands the skin and a frame in its theme to the preview: the captured frame if Live
    /// already shows this theme, otherwise a repainted copy (made on the worker thread; the
    /// frame as captured stands in meanwhile).
    fn sync_preview(&mut self) {
        let Ok(pv) = &mut self.pv else { return };
        let skin = &self.cfg.skins[self.cfg.active];
        let h = config::fnv(&serde_json::to_vec(skin).unwrap_or_default());
        if h != self.skin_hash {
            // the preview shows the colours being tried
            let mut shown = skin.clone();
            if let Some(d) = shown.draft.take() {
                shown.colors = d;
            }
            pv.set_skin(&shown);
            self.skin_hash = h;
        }
        let to_key = pv.skin_key();
        let sig = theme_sig(skin.wanted());
        let Some(f) = &mut self.frame else { return };
        let want = if to_key.is_some() { sig } else { 0 };
        if f.uploaded == Some(want) {
            return;
        }
        let in_theme = want == 0 || (f.from.as_ref().map(theme_sig) == Some(sig) && Some(f.snap.key) == to_key);
        if in_theme || f.uploaded.is_none() {
            match pv.set_frame(f.snap.clone(), &f.px) {
                Ok(()) => f.uploaded = Some(if in_theme { want } else { 0 }),
                Err(e) => {
                    log!("preview frame: {e}");
                    return;
                }
            }
        }
        if let (false, Some(to_key)) = (in_theme, to_key) {
            if f.asked != Some(want) {
                let job = Job { gen: f.gen, sig: want, px: f.px.clone(), from_key: f.snap.key, from: f.from.clone(), to: skin.wanted().clone(), to_key };
                let _ = self.jobs.send(job);
                f.asked = Some(want);
            }
        }
    }

    fn receive_done(&mut self) {
        while let Ok(d) = self.done.try_recv() {
            let (Ok(pv), Some(f)) = (&mut self.pv, &mut self.frame) else { continue };
            if d.gen != f.gen {
                continue;
            }
            let snap = Snapshot { key: d.key, ..f.snap.clone() };
            if pv.set_frame(snap, &d.px).is_ok() {
                f.uploaded = Some(d.sig);
            }
        }
    }

    /// Renders the preview at a stable crisp resolution so resizing the window never triggers
    /// per-pixel D3D11 GPU readbacks or CPU palette rescans (egui's GPU sampler scales smoothly).
    fn render_preview(&mut self, ctx: &egui::Context, width_px: f32) {
        let Ok(pv) = &mut self.pv else { return };
        let (Some(fs), Some(f)) = (pv.frame_size(), &self.frame) else { return };
        let bucket_w = if width_px > 1800.0 { fs[0] as f32 } else { (fs[0] as f32).min(1600.0) };
        let scale = (fs[0] as f32 / bucket_w.max(64.0)).max(1.0);
        let key = config::fnv(
            &[self.skin_hash, f.gen, f.uploaded.unwrap_or(0), scale.to_bits() as u64].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>(),
        );
        if key == self.rendered && self.tex.is_some() {
            return;
        }
        self.rendered = key;
        match pv.render(scale) {
            Ok(img) => {
                let ci = ColorImage::from_rgba_premultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                match &mut self.tex {
                    Some(t) => t.set(ci, TextureOptions::LINEAR),
                    None => self.tex = Some(ctx.load_texture("preview", ci, TextureOptions::LINEAR)),
                }
                let cells = palette::glow_of(&img);
                self.editor_glow = Some(cells.clone());
                if !self.ws.open {
                    match &mut self.glow {
                        Some(g) => g.want = cells,
                        None => self.glow = Some(Glow::new(ctx, cells)),
                    }
                }
                self.last_preview = Some(img);
            }
            Err(e) => log!("preview: {e}"),
        }
    }

    fn zone_rect(&self, zone: &str) -> Option<[f32; 4]> {
        let f = self.frame.as_ref()?;
        if zone == "window" {
            return Some([0.0, 0.0, f.snap.size[0] as f32, f.snap.size[1] as f32]);
        }
        f.snap.zones.get(zone).map(|r| r.map(|v| v as f32)).filter(|r| r[2] > 0.0 && r[3] > 0.0)
    }

    /// The smallest panel under a frame point.
    fn zone_at(&self, p: Pos2) -> Option<String> {
        let f = self.frame.as_ref()?;
        f.snap
            .zones
            .iter()
            .filter(|(_, r)| inside(r.map(|v| v as f32), p))
            .min_by_key(|(_, r)| r[2] as i64 * r[3] as i64)
            .map(|(id, _)| id.clone())
    }

    /// Where picture `i` is drawn and its panel, in frame pixels.
    fn placed(&self, i: usize) -> Option<([f32; 4], [f32; 4])> {
        let l = self.skin().layers.get(i)?;
        let r = self.zone_rect(&l.zone)?;
        let (pw, ph) = self.pv.as_ref().ok()?.pic_size(&l.picture)?;
        Some((scene::place(r, l, pw, ph), r))
    }

    /// The topmost visible picture at a frame point.
    fn layer_at(&self, p: Pos2) -> Option<usize> {
        let layers = &self.skin().layers;
        (0..layers.len()).rev().filter(|&i| !layers[i].hidden).find(|&i| self.placed(i).is_some_and(|(pl, r)| inside(pl, p) && inside(r, p)))
    }

    // ---- editing ----

    fn add_picture(&mut self, src: &Path, zone: &str) {
        if let Err(e) = self.try_add_picture(src, zone) {
            self.toast(format!("{} {}: {e}", t("Не получилось добавить", "Could not add"), src.display()));
        }
    }

    fn try_add_picture(&mut self, src: &Path, zone: &str) -> Result<(), String> {
        let pic = config::import_picture(src)?;
        let img = theme::open_image(Path::new(&pic))?;
        let aspect = self.zone_rect(zone).map(|r| r[2] / r[3].max(1.0)).unwrap_or(2.5);
        let mut layer = theme::suggest_layer(&img, aspect);
        layer.picture = pic;
        layer.zone = zone.to_string();
        let name = picture_name(&src.to_string_lossy());
        let skin = self.skin_mut();
        if layer.fit != Fit::Free && skin.layers.iter().any(|l| l.zone == zone && l.fit != Fit::Free && !l.hidden) {
            // the panel already has a background picture: this one goes on top as a sticker
            layer.fit = Fit::Free;
            layer.zoom = 0.75;
            layer.anchor = [0.92, 0.95];
            layer.soft = layer.soft.max(0.12);
        }
        let auto = !skin.wanted().manual && (skin.layers.is_empty() || zone == "window");
        skin.layers.push(layer);
        let i = skin.layers.len() - 1;
        if auto {
            self.set_draft(theme::colors_from_image(&img, Some(name)));
        }
        self.select(i);
        Ok(())
    }

    /// New interface colours wait in the draft until they are applied: a new theme brings Live
    /// to the front.
    fn set_draft(&mut self, c: Colors) {
        let s = self.skin_mut();
        s.draft = (c != s.colors).then_some(c);
    }

    fn apply_colors(&mut self) {
        let s = self.skin_mut();
        if let Some(d) = s.draft.take() {
            s.colors = d;
        }
    }

    fn remove_layer(&mut self, i: usize) {
        let skin = self.skin_mut();
        if i < skin.layers.len() {
            skin.layers.remove(i);
        }
        self.sel = match self.sel {
            Some(s) if s == i => None,
            Some(s) if s > i => Some(s - 1),
            s => s,
        };
        self.drag = None;
    }

    fn duplicate_layer(&mut self, i: usize) {
        let skin = self.skin_mut();
        let Some(mut l) = skin.layers.get(i).cloned() else { return };
        if l.fit == Fit::Free {
            // a little aside, so that the copy shows
            l.anchor[0] = (l.anchor[0] - 0.1).max(-1.0);
        }
        skin.layers.insert(i + 1, l);
        self.select(i + 1);
    }

    fn swap_layers(&mut self, a: usize, b: usize) {
        let skin = self.skin_mut();
        if a < skin.layers.len() && b < skin.layers.len() {
            skin.layers.swap(a, b);
            if self.sel == Some(a) {
                self.sel = Some(b);
            } else if self.sel == Some(b) {
                self.sel = Some(a);
            }
        }
    }

    fn colors_from(&mut self, path: &str) {
        match theme::open_image(Path::new(path)) {
            Ok(img) => {
                let name = picture_name(path);
                self.set_draft(theme::colors_from_image(&img, Some(name)));
            }
            Err(e) => self.toast(format!("{}: {e}", t("Не открылась картинка", "The picture did not open"))),
        }
    }

    fn apply(&mut self, a: Act) {
        match a {
            Act::Select(i) => {
                if self.sel == Some(i) {
                    self.sel = None;
                } else {
                    self.select(i);
                }
            }
            Act::Remove(i) => self.remove_layer(i),
            Act::Swap(a, b) => self.swap_layers(a, b),
            Act::Hide(i) => {
                if let Some(l) = self.skin_mut().layers.get_mut(i) {
                    l.hidden = !l.hidden;
                }
            }
            Act::Replace(i) => {
                if let Some(f) = pick_file() {
                    match config::import_picture(&f) {
                        Ok(p) => {
                            if let Some(l) = self.skin_mut().layers.get_mut(i) {
                                l.picture = p;
                            }
                        }
                        Err(e) => self.toast(e),
                    }
                }
            }
            Act::ColorsFrom(i) => {
                if let Some(p) = self.skin().layers.get(i).map(|l| l.picture.clone()) {
                    self.colors_from(&p);
                }
            }
            Act::Duplicate(i) => self.duplicate_layer(i),
        }
    }

    fn start_drag(&mut self, p: Pos2, corner: Option<usize>) {
        if let (Some(i), Some(c)) = (self.sel, corner) {
            if let Some((pl, _)) = self.placed(i) {
                let (left, top) = (c % 2 == 0, c < 2);
                let fixed = pos2(if left { pl[0] + pl[2] } else { pl[0] }, if top { pl[1] + pl[3] } else { pl[1] });
                let zoom = self.skin().layers[i].zoom;
                self.drag = Some(Drag::Resize { layer: i, fixed, left, top, aspect: pl[2] / pl[3].max(1e-3), zoom, width: pl[2] });
                return;
            }
        }
        let Some(i) = self.layer_at(p) else { return };
        self.select(i);
        let Some((pl, r)) = self.placed(i) else { return };
        let anchor = self.skin().layers[i].anchor;
        self.drag = Some(Drag::Move { layer: i, start: p, anchor, denom: [r[2] - pl[2], r[3] - pl[3]] });
    }

    fn update_drag(&mut self, p: Pos2) {
        let Some(drag) = self.drag else { return };
        match drag {
            Drag::Move { layer, start, anchor, denom } => {
                let d = [p.x - start.x, p.y - start.y];
                let Some(l) = self.skin_mut().layers.get_mut(layer) else { return };
                for k in 0..2 {
                    if denom[k].abs() > 0.5 {
                        l.anchor[k] = anchor[k] + d[k] / denom[k];
                    }
                }
                clamp_layer(l);
            }
            Drag::Resize { layer, fixed, left, top, aspect, zoom, width } => {
                let Some(r) = self.skin().layers.get(layer).and_then(|l| self.zone_rect(&l.zone)) else { return };
                let w = (p.x - fixed.x).abs().max((p.y - fixed.y).abs() * aspect).max(12.0);
                let h = w / aspect;
                let x = if left { fixed.x - w } else { fixed.x };
                let y = if top { fixed.y - h } else { fixed.y };
                let Some(l) = self.skin_mut().layers.get_mut(layer) else { return };
                l.zoom = zoom * w / width;
                l.anchor = anchor_for(r, [x, y, w, h], l.anchor);
                clamp_layer(l);
            }
        }
    }

    /// Scales picture `i` by `factor` around the frame point `p`.
    fn zoom_at(&mut self, i: usize, p: Pos2, factor: f32) {
        let Some((pl, r)) = self.placed(i) else { return };
        let Some(l) = self.skin_mut().layers.get_mut(i) else { return };
        let old = l.zoom;
        l.zoom *= factor;
        clamp_layer(l);
        let f = l.zoom / old;
        let (w, h) = (pl[2] * f, pl[3] * f);
        let u = [(p.x - pl[0]) / pl[2], (p.y - pl[1]) / pl[3]];
        l.anchor = anchor_for(r, [p.x - u[0] * w, p.y - u[1] * h, w, h], l.anchor);
        clamp_layer(l);
    }

    fn nudge(&mut self, i: usize, d: [f32; 2]) {
        let Some((pl, r)) = self.placed(i) else { return };
        let Some(l) = self.skin_mut().layers.get_mut(i) else { return };
        l.anchor = anchor_for(r, [pl[0] + d[0], pl[1] + d[1], pl[2], pl[3]], l.anchor);
        clamp_layer(l);
    }

    fn unique_name(&self, base: &str) -> String {
        let base = base.trim();
        let base = if base.is_empty() { t("Скин", "Skin") } else { base };
        let taken = |n: &str| self.cfg.skins.iter().any(|s| s.name == n);
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).unwrap_or_default()
    }

    fn copy_skin(&mut self) {
        let mut s = self.skin().clone();
        s.name = self.unique_name(&format!("{} {}", s.name, t("(копия)", "(copy)")));
        self.cfg.skins.insert(self.cfg.active + 1, s);
        self.cfg.active += 1;
        self.sel = None;
    }

    fn thumb(&mut self, ctx: &egui::Context, path: &str) -> Option<TextureHandle> {
        if let Some(t) = self.thumbs.get(path) {
            return t.clone();
        }
        // a few per frame, so that a long list does not freeze the window
        if self.thumb_budget == 0 {
            ctx.request_repaint();
            return None;
        }
        self.thumb_budget -= 1;
        let t = theme::open_image(Path::new(path)).ok().map(|img| {
            let small = img.thumbnail(160, 160).to_rgba8();
            let ci = ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw());
            ctx.load_texture(format!("thumb:{path}"), ci, TextureOptions::LINEAR)
        });
        self.thumbs.insert(path.to_string(), t.clone());
        t
    }

    // ---- outside world ----

    fn ask_snapshot(&mut self) {
        let now = Instant::now();
        self.next_snapshot = now + Duration::from_secs(20);
        // the engine may still be starting
        self.snapshot_due = if config::request_snapshot() { None } else { Some(now + Duration::from_secs(3)) };
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(i.focused));
        if self.shot.is_none() && focused && !self.focused {
            self.ask_snapshot();
        }
        self.focused = focused;
        if now < self.next_poll {
            return;
        }
        self.next_poll = now + Duration::from_millis(700);
        // settings changed elsewhere (the tray menu)
        let m = mtime(&config::config_path());
        if self.shot.is_none() && m != self.cfg_mtime && self.save_due.is_none() {
            if let Ok(mut cfg) = config::load_checked::<Config>(&config::config_path()) {
                self.cfg_mtime = m;
                if !cfg.skins.is_empty() && cfg != self.cfg {
                    cfg.active = cfg.active.min(cfg.skins.len() - 1);
                    if cfg.active != self.cfg.active {
                        self.sel = None;
                    }
                    self.cfg = cfg;
                    self.saved = self.cfg_hash();
                    self.saved_sig = theme_sig(&self.skin().colors);
                    if self.sel.is_some_and(|i| i >= self.skin().layers.len()) {
                        self.sel = None;
                    }
                    self.sync_ai_server(ctx);
                }
            }
        }
        if mtime(&config::snapshot_paths().0) != self.snap_mtime {
            self.load_frame();
        }
        if now >= self.next_status {
            self.next_status = now + Duration::from_secs(2);
            self.engine_on = config::engine_running();
            self.live_open = live::find().is_some();
            self.autostart = config::autostart();
            if let Ok(state) = config::load_checked::<config::State>(&config::state_path()) {
                self.problem = state.problem;
            }
            if self.pv.as_ref().is_ok_and(|p| p.lost()) {
                // a lost graphics device never comes back: a new preview on a new one
                log!("preview: graphics device lost");
                self.pv = Preview::new();
                self.skin_hash = 0;
                self.rendered = 0;
                if let Some(f) = &mut self.frame {
                    f.uploaded = None;
                    f.asked = None;
                }
            }
        }
        if self.shot.is_none() && ((focused && now >= self.next_snapshot) || self.snapshot_due.is_some_and(|t| now >= t)) {
            self.ask_snapshot();
        }
        if self.shot.is_none() && !update::in_build_dir() && now >= self.next_update_check && self.update == Upd::Idle {
            self.next_update_check = now + update::CHECK_INTERVAL;
            self.check_update(false, ctx);
        }
    }

    /// `now_please`: right away (the window is closing)
    fn save_if_changed(&mut self, ctx: &egui::Context, now_please: bool) {
        if self.shot.is_some() {
            return;
        }
        let h = self.cfg_hash();
        if h == self.saved {
            self.save_due = None;
            return;
        }
        // at most four times a second while something is being dragged
        let now = Instant::now();
        let due = *self.save_due.get_or_insert(now + Duration::from_millis(250));
        if now < due && !now_please {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.save_due = None;
        match config::save(&config::config_path(), &self.cfg) {
            Ok(()) => {
                self.saved = h;
                self.cfg_mtime = mtime(&config::config_path());
                config::notify_engine();
                // once Live shows the new theme, a fresh look at it
                let sig = theme_sig(&self.skin().colors);
                if sig != self.saved_sig {
                    self.saved_sig = sig;
                    self.snapshot_due = Some(now + Duration::from_millis(4500));
                }
            }
            Err(e) => self.toast(format!("{}: {e}", t("Не сохранилось", "Could not save"))),
        }
    }

    // ---- updates ----

    fn can_auto_update_now(&self) -> bool {
        self.shot.is_none()
            && self.drag.is_none()
            && self.dialog.is_none()
            && self.ws.share.is_none()
            && self.ws.edit.is_none()
            && self.ws.delete.is_none()
            && self.ws.report.is_none()
            && self.ws.installing.is_none()
            && !self.ai.open
            && self.ai.server.is_none()
    }

    fn check_update(&mut self, asked: bool, ctx: &egui::Context) {
        match self.update {
            Upd::Idle => {
                self.update = Upd::Checking(asked);
                let tx = self.update_tx.clone();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(UpdMsg::Checked(update::check()));
                    ctx.request_repaint();
                });
            }
            // the check at start is still running: its answer is shown now
            Upd::Checking(_) if asked => self.update = Upd::Checking(true),
            _ => {}
        }
    }

    fn install_update(&mut self, r: Release, ctx: &egui::Context) {
        self.update = Upd::Downloading;
        self.update_error = None;
        let tx = self.update_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(UpdMsg::Installed(update::install(&r)));
            ctx.request_repaint();
        });
    }

    fn receive_update(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.update_rx.try_recv() {
            match m {
                UpdMsg::Checked(found) => {
                    let asked = self.update == Upd::Checking(true);
                    self.update = Upd::Idle;
                    match found {
                        Ok(Some(r)) => {
                            log!("update {} is out", r.version);
                            if self.release.as_ref().map(|prev| prev.version.as_str()) != Some(r.version.as_str()) {
                                self.auto_update_attempted = false;
                            }
                            self.release = Some(r.clone());
                            if asked {
                                self.update_open = true;
                            } else if self.cfg.auto_update
                                && !update::in_build_dir()
                                && !self.auto_update_attempted
                                && self.can_auto_update_now()
                            {
                                self.auto_update_attempted = true;
                                self.toast(format!("{} {}…", t("Скачиваю обновление", "Downloading update"), r.version));
                                self.install_update(r, ctx);
                            }
                        }
                        Ok(None) if asked => {
                            self.toast(format!("{} {}", t("Это последняя версия:", "This is the newest version:"), update::VERSION));
                        }
                        Ok(None) => {}
                        Err(e) if asked => self.toast(format!("{}: {e}", t("Не получилось проверить обновления", "Could not check for updates"))),
                        Err(e) => log!("update check: {e}"),
                    }
                }
                UpdMsg::Installed(Ok(exe)) => {
                    // the new version reads the settings as they are now
                    self.save_if_changed(ctx, true);
                    self.update = Upd::Restarting;
                    let tx = self.update_tx.clone();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        update::restart(&exe, true);
                        let _ = tx.send(UpdMsg::Restarted);
                        ctx.request_repaint();
                    });
                }
                UpdMsg::Installed(Err(e)) => {
                    log!("update failed: {e}");
                    self.update = Upd::Idle;
                    self.update_error = Some(e);
                }
                UpdMsg::Restarted => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
        // Deferred auto-update: once any active dialog / AI session / drag ends, install silently
        if self.cfg.auto_update
            && !update::in_build_dir()
            && !self.auto_update_attempted
            && !self.update_open
            && self.update == Upd::Idle
            && self.update_error.is_none()
            && self.can_auto_update_now()
        {
            if let Some(r) = self.release.clone() {
                self.auto_update_attempted = true;
                self.toast(format!("{} {}…", t("Скачиваю обновление", "Downloading update"), r.version));
                self.install_update(r, ctx);
            }
        }
    }

    /// The mouse in window points (also while files are dragged over the window, when the
    /// window gets no mouse events).
    fn cursor_in_window(&self, ctx: &egui::Context) -> Option<Pos2> {
        let mut pt = POINT::default();
        unsafe { GetCursorPos(&mut pt).ok()? };
        let inner = ctx.input(|i| i.viewport().inner_rect)?;
        let ppp = ctx.pixels_per_point();
        Some(pos2(pt.x as f32 / ppp - inner.min.x, pt.y as f32 / ppp - inner.min.y))
    }

    fn take_dropped(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if files.is_empty() {
            return;
        }
        let packages: Vec<&PathBuf> = files.iter().filter(|f| is_skinlab(f)).collect();
        let pictures: Vec<&PathBuf> = files.iter().filter(|f| is_picture(f)).collect();
        if packages.is_empty() && pictures.is_empty() {
            self.toast(t(
                "Подойдут картинки (PNG, JPG, WebP, BMP, GIF) или файл скина .skinlab",
                "Drop pictures (PNG, JPG, WebP, BMP, GIF) or a .skinlab skin file",
            ));
            return;
        }
        for f in packages {
            self.import_skin_path(f);
        }
        if !pictures.is_empty() {
            let at = self.cursor_in_window(ctx).and_then(|p| {
                let (img, k) = self.stage?;
                img.contains(p).then(|| pos2((p.x - img.min.x) / k, (p.y - img.min.y) / k))
            });
            let zone = at.and_then(|q| self.zone_at(q)).unwrap_or_else(|| self.zone.clone());
            for f in pictures {
                self.add_picture(f, &zone);
            }
        }
    }

    // ---- .skinlab packages & Workshop ----

    fn install_skin(&mut self, mut skin: Skin) -> String {
        let name = self.unique_name(&skin.name);
        skin.name = name.clone();
        skin.draft = None;
        self.cfg.skins.push(skin);
        self.cfg.active = self.cfg.skins.len() - 1;
        self.sel = None;
        self.drag = None;
        name
    }

    fn current_preview_image(&mut self) -> Option<image::RgbaImage> {
        if let Some(img) = &self.last_preview {
            return Some(img.clone());
        }
        self.pv.as_mut().ok().and_then(|pv| pv.render(2.0).ok())
    }

    fn export_current_skin(&mut self) {
        let skin = self.skin().clone();
        let Some(path) = pick_skinlab_export(&skin.name) else { return };
        let preview = self.current_preview_image().and_then(|img| package::encode_preview_jpeg(&img).ok());
        match package::export_file(&path, &skin, preview.as_deref()) {
            Ok(()) => self.toast(format!("{} {}", t("Скин сохранён:", "Skin exported:"), path.display())),
            Err(e) => self.toast(format!("{}: {e}", t("Не получилось сохранить скин", "Could not export skin"))),
        }
    }

    fn import_skin_path(&mut self, path: &Path) {
        match package::import_file(path) {
            Ok(skin) => {
                let name = self.install_skin(skin);
                self.toast(format!("{} «{name}»", t("Импортирован скин", "Imported skin")));
            }
            Err(e) => self.toast(format!("{}: {e}", t("Не получилось импортировать скин", "Could not import skin"))),
        }
    }

    fn import_skin_dialog(&mut self) {
        if let Some(path) = pick_skinlab_import() {
            self.import_skin_path(&path);
        }
    }

    fn open_workshop(&mut self, ctx: &egui::Context) {
        self.ws.open = true;
        if !self.ws.loaded_once && !self.ws.loading {
            self.refresh_workshop(ctx);
        }
    }

    fn refresh_workshop(&mut self, ctx: &egui::Context) {
        self.ws.req_id += 1;
        let req_id = self.ws.req_id;
        self.ws.loading = true;
        self.ws.error = None;
        let query = self.ws.query.clone();
        let sort = self.ws.sort;
        let tx = self.ws.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = workshop::fetch_list(&query, sort);
            let _ = tx.send(WsMsg::List(req_id, res));
            ctx.request_repaint();
        });
    }

    fn install_workshop_skin(&mut self, ctx: &egui::Context, item: WorkshopSkin) {
        if self.ws.installing.is_some() {
            return;
        }
        let id = item.id.clone();
        self.ws.installing = Some(id.clone());
        let tx = self.ws.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = workshop::download_skin(&item).and_then(|bytes| package::import_bytes(&bytes));
            let _ = tx.send(WsMsg::Installed(id, res));
            ctx.request_repaint();
        });
    }

    fn open_share(&mut self) {
        self.ws.share = Some(ShareDraft {
            name: self.skin().name.clone(),
            author: self.cfg.author.clone(),
            description: String::new(),
            tags: String::new(),
            submitting: false,
            error: None,
        });
    }

    fn submit_share(&mut self, ctx: &egui::Context) {
        let Some(draft) = self.ws.share.as_mut() else { return };
        let name = draft.name.trim().to_string();
        let author = draft.author.trim().to_string();
        let description = draft.description.trim().to_string();
        let tags = draft.tags.trim().to_string();
        if name.is_empty() {
            draft.error = Some(t("Укажи название скина", "Enter a skin name").into());
            return;
        }
        if author.is_empty() {
            draft.error = Some(t("Укажи ник автора", "Enter an author name").into());
            return;
        }
        draft.submitting = true;
        draft.error = None;
        self.cfg.author = author.clone();

        let mut skin = self.skin().clone();
        skin.name = name.clone();
        let wanted = skin.wanted();
        let colors: Vec<[u8; 3]> = if !wanted.palette.is_empty() {
            wanted.palette.iter().take(7).map(|(rgb, _)| *rgb).collect()
        } else {
            vec![wanted.accent1, wanted.accent2]
        };
        let preview_img = self.current_preview_image();
        let tx = self.ws.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = (|| -> Result<(String, String), String> {
                let img = preview_img.ok_or_else(|| t("Превью ещё не готово, подожди секунду", "Preview is not ready yet, wait a moment").to_string())?;
                let preview_jpeg = package::encode_preview_jpeg(&img)?;
                let pkg = package::export_bytes(&skin, Some(&preview_jpeg))?;
                workshop::upload_skin(&name, &author, &description, &tags, &colors, &pkg, &preview_jpeg)
            })();
            let _ = tx.send(WsMsg::Uploaded(res));
            ctx.request_repaint();
        });
    }

    fn submit_report(&mut self, ctx: &egui::Context) {
        let Some(rep) = self.ws.report.as_mut() else { return };
        let reason = rep.reason.trim().to_string();
        if reason.is_empty() {
            rep.error = Some(t("Опиши причину жалобы", "Please describe the reason").into());
            return;
        }
        rep.submitting = true;
        rep.error = None;
        let skin_id = rep.skin_id.clone();
        let tx = self.ws.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = workshop::report_skin(&skin_id, &reason);
            let _ = tx.send(WsMsg::Reported(res));
            ctx.request_repaint();
        });
    }

    fn is_owned(&self, id: &str) -> bool {
        self.cfg.owned_skins.get(id).is_some_and(|t| !t.is_empty())
    }

    fn submit_edit(&mut self, ctx: &egui::Context) {
        let Some(ed) = self.ws.edit.as_mut() else { return };
        let name = ed.name.trim().to_string();
        if name.is_empty() {
            ed.error = Some(t("Укажи название скина", "Enter a skin name").into());
            return;
        }
        let Some(token) = self.cfg.owned_skins.get(&ed.skin_id).cloned().filter(|t| !t.is_empty()) else {
            ed.error = Some(t("Нет ключа автора для этого скина", "Missing author token for this skin").into());
            return;
        };
        ed.submitting = true;
        ed.error = None;
        let skin_id = ed.skin_id.clone();
        let description = ed.description.trim().to_string();
        let tags = ed.tags.trim().to_string();
        let tx = self.ws.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = workshop::edit_skin(&skin_id, &token, &name, &description, &tags);
            let _ = tx.send(WsMsg::Edited(skin_id, res));
            ctx.request_repaint();
        });
    }

    fn submit_delete(&mut self, ctx: &egui::Context) {
        let Some(del) = self.ws.delete.as_mut() else { return };
        let Some(token) = self.cfg.owned_skins.get(&del.skin_id).cloned().filter(|t| !t.is_empty()) else {
            del.error = Some(t("Нет ключа автора для этого скина", "Missing author token for this skin").into());
            return;
        };
        del.submitting = true;
        del.error = None;
        let skin_id = del.skin_id.clone();
        let tx = self.ws.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = workshop::delete_skin(&skin_id, &token);
            let _ = tx.send(WsMsg::Deleted(skin_id, res));
            ctx.request_repaint();
        });
    }

    fn ensure_workshop_preview(&mut self, ctx: &egui::Context, id: &str, url: &str) {
        if self.ws.previews.contains_key(id) || self.ws.preview_inflight >= 4 {
            return;
        }
        self.ws.previews.insert(id.to_string(), WsPreview::Loading);
        self.ws.preview_inflight += 1;
        let id = id.to_string();
        let url = url.to_string();
        let tx = self.ws.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let decoded = workshop::fetch_preview(&id, &url).ok().and_then(|bytes| {
                let img = image::load_from_memory(&bytes).ok()?;
                let small = img.thumbnail(960, 540).to_rgba8();
                let glow = palette::glow_of(&small);
                let rgb = Arc::new(image::DynamicImage::ImageRgba8(small.clone()).into_rgb8());
                let key = config::fnv(id.as_bytes()) ^ 0x9E37_79B9_7F4A_7C15;
                let ci = ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw());
                Some(DecodedWsPreview { ci, rgb, key, glow })
            });
            let _ = tx.send(WsMsg::Preview(id, decoded));
            ctx.request_repaint();
        });
    }

    fn is_favorite(&self, id: &str) -> bool {
        self.cfg.favorites.iter().any(|x| x == id)
    }

    fn toggle_favorite(&mut self, ctx: &egui::Context, id: &str) {
        let now_liked = if let Some(pos) = self.cfg.favorites.iter().position(|x| x == id) {
            self.cfg.favorites.remove(pos);
            false
        } else {
            self.cfg.favorites.push(id.to_string());
            true
        };
        if let Some(item) = self.ws.items.iter_mut().find(|s| s.id == id) {
            if now_liked {
                item.likes = item.likes.saturating_add(1);
            } else {
                item.likes = item.likes.saturating_sub(1);
            }
        }
        let skin_id = id.to_string();
        let tx = self.ws.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = workshop::set_like(&skin_id, now_liked);
            let _ = tx.send(WsMsg::Liked(skin_id, res));
            ctx.request_repaint();
        });
    }

    fn ws_item_matches_scope(&self, s: &WorkshopSkin) -> bool {
        if self.ws.only_favorites && !self.is_favorite(&s.id) {
            return false;
        }
        if self.ws.only_mine && !self.is_owned(&s.id) {
            return false;
        }
        if self.ws.only_installed && !self.ws.installed_ids.contains(&s.id) {
            return false;
        }
        if self.ws.only_featured && s.downloads < 2 && s.likes == 0 {
            return false;
        }
        let q = self.ws.query.trim().to_lowercase();
        if !q.is_empty() {
            let hay_match = s.name.to_lowercase().contains(&q)
                || s.author.to_lowercase().contains(&q)
                || s.description.to_lowercase().contains(&q)
                || s.tags.to_lowercase().contains(&q);
            if !hay_match {
                return false;
            }
        }
        if !self.ws.color_filters.is_empty() && !self.ws.color_filters.iter().any(|&b| skin_matches_color(s, b)) {
            return false;
        }
        if !self.ws.size_filters.is_empty() && !self.ws.size_filters.iter().any(|&b| skin_matches_size(s, b)) {
            return false;
        }
        if !self.ws.included_tags.is_empty() || !self.ws.excluded_tags.is_empty() {
            let skin_tags: HashSet<String> = s
                .tags
                .split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_lowercase)
                .collect();
            if self.ws.excluded_tags.iter().any(|ex| skin_tags.contains(ex)) {
                return false;
            }
            if !self.ws.included_tags.is_empty() {
                let ok = if self.ws.match_all_tags {
                    self.ws.included_tags.iter().all(|inc| skin_tags.contains(inc))
                } else {
                    self.ws.included_tags.iter().any(|inc| skin_tags.contains(inc))
                };
                if !ok {
                    return false;
                }
            }
        }
        true
    }

    fn selected_ws_skin(&self) -> Option<&WorkshopSkin> {
        let mut iter = self.ws.items.iter().filter(|s| self.ws_item_matches_scope(s));
        if let Some(id) = self.ws.selected.as_deref() {
            if let Some(found) = self.ws.items.iter().find(|s| s.id == id && self.ws_item_matches_scope(s)) {
                return Some(found);
            }
        }
        iter.next()
    }

    fn ws_preview_tex(&self, id: &str) -> Option<&TextureHandle> {
        match self.ws.previews.get(id) {
            Some(WsPreview::Ready { tex, .. }) => Some(tex),
            _ => None,
        }
    }

    fn ws_preview_source(&self, id: &str) -> Option<(&TextureHandle, u64, &Arc<image::RgbImage>)> {
        match self.ws.previews.get(id) {
            Some(WsPreview::Ready { tex, rgb, key, .. }) => Some((tex, *key, rgb)),
            _ => None,
        }
    }

    fn receive_workshop(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.ws.rx.try_recv() {
            match msg {
                WsMsg::ApprovedCount(n) => {
                    self.ws.approved_count = Some(n);
                }
                WsMsg::List(req_id, res) => {
                    if req_id != self.ws.req_id {
                        continue;
                    }
                    self.ws.loading = false;
                    self.ws.loaded_once = true;
                    match res {
                        Ok(items) => {
                            if self.ws.query.trim().is_empty() {
                                self.ws.catalogue = items.clone();
                                self.ws.approved_count = Some(items.len() as u64);
                            } else if self.ws.catalogue.is_empty() {
                                self.ws.catalogue = items.clone();
                            }
                            self.ws.items = items;
                            self.ws.rebuild_catalogue_stats();
                            if self.ws.selected.as_deref().is_none_or(|id| !self.ws.items.iter().any(|s| s.id == id)) {
                                self.ws.selected = self.ws.items.first().map(|s| s.id.clone());
                            }
                            self.ws.error = None;
                        }
                        Err(e) => self.ws.error = Some(e),
                    }
                }
                WsMsg::Preview(id, decoded) => {
                    self.ws.preview_inflight = self.ws.preview_inflight.saturating_sub(1);
                    let entry = match decoded {
                        Some(d) => WsPreview::Ready {
                            tex: ctx.load_texture(format!("ws:{id}"), d.ci, TextureOptions::LINEAR),
                            rgb: d.rgb,
                            key: d.key,
                            glow: d.glow,
                        },
                        None => WsPreview::Failed,
                    };
                    self.ws.previews.insert(id, entry);
                }
                WsMsg::Installed(id, res) => {
                    self.ws.installing = None;
                    match res {
                        Ok(skin) => {
                            let name = self.install_skin(skin);
                            self.ws.installed_ids.insert(id);
                            self.ws.open = false;
                            self.toast(format!("{} «{name}»", t("Установлен скин из Мастерской:", "Installed skin from Workshop:")));
                        }
                        Err(e) => self.toast(format!("{}: {e}", t("Не получилось установить скин", "Could not install skin"))),
                    }
                }
                WsMsg::Liked(id, Ok(likes)) => {
                    if let Some(item) = self.ws.items.iter_mut().find(|s| s.id == id) {
                        item.likes = likes;
                    }
                }
                WsMsg::Liked(_, Err(_)) => {}
                WsMsg::Uploaded(res) => match res {
                    Ok((id, owner_token)) => {
                        if !id.is_empty() && !owner_token.is_empty() {
                            self.cfg.owned_skins.insert(id, owner_token);
                        }
                        self.ws.share = None;
                        self.toast(t(
                            "Скин отправлен на проверку модератору — появится в Мастерской после одобрения!",
                            "Skin submitted for review — it will appear in the Workshop once approved!",
                        ));
                    }
                    Err(e) => {
                        if let Some(draft) = self.ws.share.as_mut() {
                            draft.submitting = false;
                            draft.error = Some(e);
                        }
                    }
                },
                WsMsg::Edited(id, res) => match res {
                    Ok((name, description, tags)) => {
                        if let Some(item) = self.ws.items.iter_mut().find(|s| s.id == id) {
                            item.name = name.clone();
                            item.description = description.clone();
                            item.tags = tags.clone();
                        }
                        if let Some(item) = self.ws.catalogue.iter_mut().find(|s| s.id == id) {
                            item.name = name;
                            item.description = description;
                            item.tags = tags;
                        }
                        if !self.ws.catalogue.is_empty() || self.ws.query.trim().is_empty() {
                            self.ws.rebuild_catalogue_stats();
                        }
                        self.ws.edit = None;
                        self.toast(t("Изменения сохранены", "Changes saved"));
                    }
                    Err(e) => {
                        if let Some(ed) = self.ws.edit.as_mut() {
                            ed.submitting = false;
                            ed.error = Some(e);
                        }
                    }
                },
                WsMsg::Deleted(id, res) => match res {
                    Ok(()) => {
                        self.ws.items.retain(|s| s.id != id);
                        self.ws.catalogue.retain(|s| s.id != id);
                        self.cfg.owned_skins.remove(&id);
                        self.cfg.favorites.retain(|x| x != &id);
                        self.ws.previews.remove(&id);
                        if !self.ws.catalogue.is_empty() || self.ws.query.trim().is_empty() {
                            self.ws.rebuild_catalogue_stats();
                        }
                        if self.ws.query.trim().is_empty() {
                            self.ws.approved_count = Some(self.ws.items.len() as u64);
                        }
                        if self.ws.selected.as_deref() == Some(id.as_str()) {
                            self.ws.selected = self.ws.items.first().map(|s| s.id.clone());
                        }
                        self.ws.delete = None;
                        self.toast(t("Скин удалён из Мастерской", "Skin deleted from Workshop"));
                    }
                    Err(e) => {
                        if let Some(del) = self.ws.delete.as_mut() {
                            del.submitting = false;
                            del.error = Some(e);
                        }
                    }
                },
                WsMsg::Reported(res) => match res {
                    Ok(()) => {
                        self.ws.report = None;
                        self.toast(t("Жалоба отправлена модератору", "Report sent to the moderator"));
                    }
                    Err(e) => {
                        if let Some(rep) = self.ws.report.as_mut() {
                            rep.submitting = false;
                            rep.error = Some(e);
                        }
                    }
                },
            }
        }
        if let Some(due) = self.ws.search_due {
            let now = Instant::now();
            if now >= due {
                self.ws.search_due = None;
                self.refresh_workshop(ctx);
            } else {
                ctx.request_repaint_after(due - now);
            }
        }
    }

    // ---- the window ----

    /// The window's colours follow the active skin (or the selected Workshop skin while browsing).
    fn follow_colors(&mut self, ctx: &egui::Context) {
        let target_pal = if self.ws.open {
            if let Some(s) = self.selected_ws_skin() {
                Pal::of(&workshop_skin_colors(s))
            } else {
                Pal::of(self.skin().wanted())
            }
        } else {
            Pal::of(self.skin().wanted())
        };
        if let Some(p) = self.fade.step(target_pal, self.fade_dt(ctx)) {
            palette::wear(ctx, p, self.shot.is_none());
            ctx.request_repaint();
        }
        let wanted_glow = if self.ws.open {
            self.selected_ws_skin()
                .and_then(|s| match self.ws.previews.get(&s.id) {
                    Some(WsPreview::Ready { glow, .. }) => Some(glow.clone()),
                    _ => None,
                })
                .or_else(|| self.editor_glow.clone())
        } else {
            self.editor_glow.clone()
        };
        if let Some(cells) = wanted_glow {
            match &mut self.glow {
                Some(g) => g.want = cells,
                None => self.glow = Some(Glow::new(ctx, cells)),
            }
        }
    }

    /// A picture of the window shows where a change ends, not its first frames.
    fn fade_dt(&self, ctx: &egui::Context) -> f32 {
        if self.shot.is_some() {
            10.0
        } else {
            ctx.input(|i| i.stable_dt)
        }
    }

    fn screen_backdrop(&self, ctx: &egui::Context) -> Option<glass::Backdrop> {
        let bounds = ctx.screen_rect();
        self.glow.as_ref().map(|g| {
            let (seq, img) = g.refract_source();
            glass::Backdrop { key: seq, img, bounds }
        })
    }

    fn screen_blur_tex(&self, ctx: &egui::Context) -> Option<(egui::TextureId, Rect)> {
        let bounds = ctx.screen_rect();
        self.glow.as_ref().map(|g| (g.blur_id(), bounds))
    }

    fn backdrop(&mut self, ctx: &egui::Context) {
        let painter = ctx.layer_painter(LayerId::background());
        painter.rect_filled(ctx.screen_rect(), 0.0, pal().stage);
        let dt = self.fade_dt(ctx);
        let animate = self.shot.is_none();
        let focused = self.focused;
        if let Some(g) = &mut self.glow {
            g.paint(ctx, &painter, dt, animate, focused);
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        let p = pal();
        let blur_tex = self.screen_blur_tex(ctx);
        let bd = self.screen_backdrop(ctx);
        let top_h_id = Id::new("top_bar_glass_h");
        let prev_h = ctx.data(|d| d.get_temp::<f32>(top_h_id)).unwrap_or(50.0);
        let screen = ctx.screen_rect();
        // Paint frosted Liquid Glass header slab onto the background layer BEFORE TopBottomPanel so widgets render on top
        glass::paint_frosted_panel(
            &ctx.layer_painter(LayerId::background()),
            blur_tex,
            Rect::from_min_size(screen.min, vec2(screen.width(), prev_h)),
            0,
            154,
            0,
        );
        let bar = egui::TopBottomPanel::top("top")
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(18, 9)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (mr, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    ui.painter().image(self.brand_icon.id(), mr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                    ui.label(RichText::new(APP_NAME).size(16.0).strong().color(p.title));
                    if matches!(self.update, Upd::Downloading | Upd::Restarting) {
                        ui.add_space(2.0);
                        ui.spinner();
                        let label = if self.update == Upd::Downloading {
                            t("Обновляюсь…", "Updating…")
                        } else {
                            t("Перезапускаю…", "Restarting…")
                        };
                        ui.label(RichText::new(label).small().color(p.accent2));
                    } else if let Some(r) = &self.release {
                        let text = format!("{} {}", t("Обновление", "Update"), r.version);
                        let tip = t("Вышла новая версия Ableton Skin Lab", "A new version of Ableton Skin Lab is out");
                        let acc = jewel_accent(p.accent);
                        if glass::capsule_button(
                            ui,
                            bd.as_ref(),
                            Some((Icon::Upload, Color32::WHITE)),
                            &text,
                            12.0,
                            Color32::WHITE,
                            27.0,
                            0.0,
                            true,
                            |h| Glass::tinted_button(acc, 0.50, h),
                        )
                        .on_hover_text(tip)
                        .clicked()
                        {
                            self.update_open = true;
                        }
                    }
                    ui.add_space(8.0);
                    // Spring-gliding `<lg-navbar>` capsule switcher: Editor | Workshop
                    let ed_text = t("Редактор", "Editor");
                    let ws_active = self.ws.open;
                    let ws_label = match self.ws.approved_count {
                        Some(n) if n > 0 && !ws_active => format!("{} · {n}", t("Мастерская", "Workshop")),
                        _ => t("Мастерская", "Workshop").to_string(),
                    };
                    let top_tabs = [
                        NavTab { label: ed_text, icon: None, active_tint: None, hover_tip: None },
                        NavTab {
                            label: &ws_label,
                            icon: None,
                            active_tint: None,
                            hover_tip: Some(t("Скачать чужие скины или поделиться своим", "Browse community skins or share yours")),
                        },
                    ];
                    if let Some(clicked_tab) = glass::sliding_navbar(
                        ui,
                        Id::new("top_nav_dock"),
                        bd.as_ref(),
                        &top_tabs,
                        usize::from(ws_active),
                        34.0,
                        13.0,
                        self.shot.is_some(),
                    ) {
                        if clicked_tab == 0 {
                            self.ws.open = false;
                            self.ws.filter_open = false;
                        } else {
                            self.open_workshop(ctx);
                        }
                    }

                    if !self.ws.open {
                        ui.add_space(4.0);
                        // Sleek active-skin pill in top bar (skin switching now lives in the visual bottom shelf)
                        let active_name = self.skin().name.clone();
                        let display_name = if active_name.chars().count() > 26 {
                            let cut: String = active_name.chars().take(25).collect();
                            format!("{cut}…")
                        } else {
                            active_name.clone()
                        };
                        if glass::capsule_button(
                            ui,
                            bd.as_ref(),
                            None,
                            &display_name,
                            12.5,
                            Color32::WHITE,
                            30.0,
                            0.0,
                            true,
                            |h| {
                                let mut g = Glass::navbar();
                                if h {
                                    g.specular = 0.72;
                                    g.tone = glass::Tone::Indicator(0.10);
                                }
                                g
                            },
                        )
                        .on_hover_text(t("Переименовать текущий скин", "Rename active skin"))
                        .clicked()
                        {
                            self.dialog = Some(Dialog::Rename(active_name));
                            self.focus_dialog = true;
                        }
                        if glass::capsule_button(
                            ui,
                            bd.as_ref(),
                            Some((Icon::Plus, Color32::WHITE)),
                            t("Новый", "New"),
                            12.5,
                            Color32::WHITE,
                            30.0,
                            0.0,
                            true,
                            |h| {
                                let mut g = Glass::navbar();
                                if h {
                                    g.specular = 0.72;
                                    g.tone = glass::Tone::Indicator(0.10);
                                }
                                g
                            },
                        )
                        .on_hover_text(t("Пустой скин", "An empty skin"))
                        .clicked()
                        {
                            self.dialog = Some(Dialog::New(String::new()));
                            self.focus_dialog = true;
                        }
                        let mut do_copy = false;
                        let mut do_rename = false;
                        let mut do_delete = false;
                        let mut do_share = false;
                        let mut do_export = false;
                        let mut do_import = false;
                        let can_delete = self.cfg.skins.len() > 1;
                        ui.scope(|ui| {
                            let st = ui.style_mut();
                            st.spacing.interact_size.y = 30.0;
                            for w in [
                                &mut st.visuals.widgets.inactive,
                                &mut st.visuals.widgets.hovered,
                                &mut st.visuals.widgets.active,
                                &mut st.visuals.widgets.open,
                            ] {
                                w.corner_radius = CornerRadius::same(15);
                            }
                            ui.menu_button(" ⋯ ", |ui| {
                                if ui.button(t("Копия скина", "Duplicate skin")).clicked() {
                                    do_copy = true;
                                    ui.close_menu();
                                }
                                if ui.button(t("Переименовать…", "Rename…")).clicked() {
                                    do_rename = true;
                                    ui.close_menu();
                                }
                                if ui.add_enabled(can_delete, egui::Button::new(t("Удалить скин…", "Delete skin…"))).clicked() {
                                    do_delete = true;
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button(t("⬆ Поделиться в Мастерской…", "⬆ Share to Workshop…")).clicked() {
                                    do_share = true;
                                    ui.close_menu();
                                }
                                if ui.button(t("Экспорт .skinlab…", "Export .skinlab…")).clicked() {
                                    do_export = true;
                                    ui.close_menu();
                                }
                                if ui.button(t("Импорт .skinlab…", "Import .skinlab…")).clicked() {
                                    do_import = true;
                                    ui.close_menu();
                                }
                            })
                            .response
                            .on_hover_text(t("Действия со скином, экспорт и публикация", "Skin actions, export and sharing"));
                        });
                        if do_copy {
                            self.copy_skin();
                        }
                        if do_rename {
                            self.dialog = Some(Dialog::Rename(self.skin().name.clone()));
                            self.focus_dialog = true;
                        }
                        if do_delete {
                            self.dialog = Some(Dialog::Delete);
                        }
                        if do_share {
                            self.open_share();
                        }
                        if do_export {
                            self.export_current_skin();
                        }
                        if do_import {
                            self.import_skin_dialog();
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        // Minimalist editorial RU / EN switcher
                        let en = lang::english();
                        let en_btn = ui
                            .add(
                                egui::Label::new(RichText::new("EN").size(12.0).strong().color(if en { Color32::WHITE } else { p.weak }))
                                    .sense(Sense::click()),
                            )
                            .on_hover_text(t("Язык интерфейса", "Interface language"));
                        if en_btn.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if en_btn.clicked() && !en {
                            self.cfg.lang = "en".into();
                            lang::set("en");
                        }
                        ui.label(RichText::new("/").size(12.0).color(p.line));
                        let ru_btn = ui
                            .add(
                                egui::Label::new(RichText::new("RU").size(12.0).strong().color(if !en { Color32::WHITE } else { p.weak }))
                                    .sense(Sense::click()),
                            )
                            .on_hover_text(t("Язык интерфейса", "Interface language"));
                        if ru_btn.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if ru_btn.clicked() && en {
                            self.cfg.lang = "ru".into();
                            lang::set("ru");
                        }

                        ui.add_space(8.0);
                        // Liquid Glass live status capsule
                        let (dot_col, status_txt, fg_col) = if self.live_open {
                            (Color32::from_rgb(104, 224, 146), t("LIVE ОТКРЫТ", "LIVE OPEN"), p.strong)
                        } else {
                            (Color32::from_rgb(112, 112, 128), t("LIVE ЗАКРЫТ", "LIVE OFF"), p.weak)
                        };
                        let sg = ui.painter().layout_no_wrap(status_txt.to_string(), mono_font(11.0), fg_col);
                        let pill_w = 12.0 + 7.0 + 6.0 + sg.size().x + 12.0;
                        let (sr, _) = ui.allocate_exact_size(vec2(pill_w, 26.0), Sense::hover());
                        glass::paint_surface(ui, bd.as_ref(), sr, Glass::clear_button(false));
                        ui.painter().circle_filled(pos2(sr.left() + 14.5, sr.center().y), 3.2, dot_col);
                        ui.painter().galley(pos2(sr.left() + 24.0, sr.center().y - sg.size().y * 0.5), sg, fg_col);
                        if !self.engine_on
                            && ui
                                .add(hairline_btn(t("Запустить фон", "Start engine"), 26.0))
                                .on_hover_text(t("Фоновая часть Ableton Skin Lab рисует картинки поверх Live", "The background part of Ableton Skin Lab draws the pictures over Live"))
                                .clicked()
                        {
                            config::start_engine();
                            self.next_status = Instant::now() + Duration::from_millis(1500);
                        }
                        ui.add_space(10.0);
                        let mut auto = self.autostart;
                        if pill_toggle(ui, &mut auto, t("Автозапуск", "Autostart"))
                            .on_hover_text(t("Запускать вместе с Windows", "Start with Windows"))
                            .changed()
                        {
                            config::set_autostart(auto);
                            self.autostart = config::autostart();
                        }
                        ui.add_space(8.0);
                        pill_toggle(ui, &mut self.cfg.enabled, t("Скин", "Skin on"))
                            .on_hover_text(t("Выключи — и Live вернётся к своей обычной теме", "Turn it off and Live goes back to its usual theme"));
                    });
                });
            });
        // Remember exact measured header height for the background Liquid Glass slab
        let h = bar.response.rect.height();
        if (h - prev_h).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(top_h_id, h));
            ctx.request_repaint();
        }
    }

    fn side_panel(&mut self, ctx: &egui::Context) {
        let blur_tex = self.screen_blur_tex(ctx);
        egui::SidePanel::right("side")
            .resizable(true)
            .default_width(378.0)
            .width_range(336.0..=490.0)
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin { left: 0, right: 16, top: 14, bottom: 14 }),
            )
            .show(ctx, |ui| {
                // Floating frosted Liquid Glass inspector card over the blurred animated backdrop
                let card_rect = ui.available_rect_before_wrap();
                glass::paint_frosted_panel(ui.painter(), blur_tex, card_rect, 14, 152, 118);
                egui::Frame::NONE
                    .inner_margin(Margin { left: 16, right: 16, top: 14, bottom: 14 })
                    .show(ui, |ui| {
                        ui.set_min_height(ui.available_height());
                        egui::TopBottomPanel::bottom("apply")
                            .frame(egui::Frame::new().inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 0 }))
                            .show_inside(ui, |ui| self.apply_bar(ui));
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            self.layers_ui(ui);
                            if let Some(i) = self.sel {
                                swiss_divider(ui);
                                self.layer_ui(ui, i);
                            }
                            swiss_divider(ui);
                            self.colors_ui(ui);
                            ui.add_space(10.0);
                        });
                    });
            });
    }

    /// Live takes new interface colours only from here: a new theme brings Live to the front.
    fn apply_bar(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        let (sep, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().line_segment([pos2(sep.left(), sep.center().y), pos2(sep.right(), sep.center().y)], Stroke::new(1.0, p.line));
        ui.add_space(10.0);
        let pending = self.skin().draft.is_some();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let text = t("Применить в Live", "Apply to Live");
            if pending {
                if ui.add(primary2(text, 32.0)).clicked() {
                    self.apply_colors();
                }
            } else {
                ui.add_enabled(
                    false,
                    egui::Button::new(RichText::new(text).strong().color(p.weak))
                        .fill(p.row)
                        .stroke(Stroke::new(1.0, p.line))
                        .corner_radius(7.0)
                        .min_size(vec2(0.0, 32.0)),
                );
            }
            if pending
                && ui
                    .add(hairline_btn(t("Отменить", "Revert"), 32.0))
                    .on_hover_text(t("Вернуть цвета, которые сейчас в Live", "Back to the colours Live has now"))
                    .clicked()
            {
                self.skin_mut().draft = None;
            }
        });
        ui.add_space(4.0);
        let note = if pending {
            t(
                "Новые цвета пока только в превью — нажми кнопку, чтобы перекрасить Live.",
                "New colours are in the preview draft — apply to repaint Live.",
            )
        } else {
            t("В Live сейчас эти цвета. Картинки обновляются сразу.", "Live has these colours. Pictures update live.")
        };
        match self.problem.as_ref().filter(|_| !pending && self.engine_on && self.live_open) {
            Some(e) => {
                let text = format!(
                    "{}: {e}. {}",
                    t("Не получилось сменить тему в Live", "Could not switch Live's theme"),
                    t("Скоро попробую ещё раз.", "Another try is coming soon.")
                );
                ui.label(RichText::new(text).small().color(Color32::from_rgb(255, 140, 120)));
            }
            None => {
                ui.label(RichText::new(note).size(11.0).color(p.weak));
            }
        }
    }

    fn layers_ui(&mut self, ui: &mut egui::Ui) {
        swiss_section(
            ui,
            "01",
            t("Картинки", "Pictures"),
            Some(t("слои и расположение", "layers & placement")),
        );
        let rows: Vec<(String, String, &'static str, bool, bool)> = self
            .skin()
            .layers
            .iter()
            .map(|l| {
                let failed = self.pv.as_ref().is_ok_and(|p| p.failed(&l.picture));
                (l.picture.clone(), picture_name(&l.picture), config::zone_name(&l.zone), l.hidden, failed)
            })
            .collect();
        if rows.is_empty() {
            ui.label(
                RichText::new(t(
                    "Пока пусто — добавь картинку кнопкой ниже, перетащи файл в окно или дважды щёлкни по панели.",
                    "Nothing here yet — add a picture below, drop a file into the window, or double-click a panel.",
                ))
                .size(12.0)
                .color(pal().weak),
            );
            ui.add_space(4.0);
        }
        let n = rows.len();
        let mut act = None;
        for i in (0..n).rev() {
            let (path, name, zone, hidden, failed) = &rows[i];
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
            let p = pal();
            let selected = self.sel == Some(i);
            let fill = if selected {
                p.select
            } else if resp.hovered() {
                p.row_hover
            } else {
                p.row
            };
            let border = if selected {
                p.accent.gamma_multiply(0.85)
            } else if resp.hovered() {
                Color32::from_white_alpha(46)
            } else {
                p.line
            };
            ui.painter().rect_filled(rect, 8.0, fill);
            ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, border), StrokeKind::Inside);
            if resp.clicked() {
                act = Some(Act::Select(i));
            }
            let thumb = self.thumb(ui.ctx(), path);
            let mut row = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(7.0, 5.0))).layout(Layout::right_to_left(Align::Center)));
            row.spacing_mut().item_spacing.x = 2.0;
            if icon(&mut row, "✕", t("Убрать из скина", "Remove from the skin")).clicked() {
                act = Some(Act::Remove(i));
            }
            if icon(&mut row, "▼", t("Ниже", "Down")).clicked() && i > 0 {
                act = Some(Act::Swap(i, i - 1));
            }
            if icon(&mut row, "▲", t("Выше", "Up")).clicked() && i + 1 < n {
                act = Some(Act::Swap(i, i + 1));
            }
            let eye = RichText::new("👁").color(if *hidden { Color32::from_gray(90) } else { p.text });
            if icon(&mut row, eye, if *hidden { t("Показать", "Show") } else { t("Спрятать", "Hide") }).clicked() {
                act = Some(Act::Hide(i));
            }
            row.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (tr, _) = ui.allocate_exact_size(vec2(58.0, 40.0), Sense::hover());
                match &thumb {
                    Some(t) => {
                        paint_rounded_image(ui, tr, t, cover_uv(t.size(), tr), CornerRadius::same(5));
                        if *hidden {
                            ui.painter().rect_filled(tr, 5.0, Color32::from_black_alpha(150));
                        }
                        ui.painter().rect_stroke(tr, 5.0, Stroke::new(1.0, Color32::from_white_alpha(24)), StrokeKind::Inside);
                    }
                    None => {
                        ui.painter().rect_filled(tr, 5.0, p.deep);
                    }
                }
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let mut title = RichText::new(name.as_str()).size(13.0).strong().color(p.strong);
                    if *hidden {
                        title = title.color(p.weak).strikethrough();
                    }
                    ui.add(egui::Label::new(title).truncate());
                    let sub = if *failed {
                        RichText::new(t("не открылась", "did not open")).size(11.5).color(Color32::from_rgb(255, 120, 120))
                    } else {
                        RichText::new(*zone).size(11.5).color(p.weak)
                    };
                    ui.add(egui::Label::new(sub).truncate());
                });
            });
            ui.add_space(4.0);
        }
        if let Some(a) = act {
            self.apply(a);
        }
        ui.add_space(6.0);
        let avail = ui.available_width();
        let btn_w = ((avail - 8.0) * 0.50).max(128.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let add_btn = egui::Button::new(RichText::new(t("+ Добавить картинку", "+ Add picture")).size(12.5).strong().color(pal().on_fill))
                .fill(pal().fill)
                .stroke(Stroke::NONE)
                .corner_radius(7.0)
                .min_size(vec2(btn_w, 30.0));
            let r = ui.add(add_btn);
            if r.hovered() {
                ui.painter().rect_stroke(r.rect, 7.0, Stroke::new(1.2, Color32::from_white_alpha(170)), StrokeKind::Inside);
            }
            if r.clicked() {
                let zone = self.zone.clone();
                for f in pick_files() {
                    self.add_picture(&f, &zone);
                }
            }
            zone_combo(ui, "add_zone", &mut self.zone);
        });
    }

    fn layer_ui(&mut self, ui: &mut egui::Ui, i: usize) {
        if i >= self.skin().layers.len() {
            self.sel = None;
            return;
        }
        swiss_section(ui, "·", t("Слой", "Layer"), None);
        let has_window_bg = self.skin().layers.iter().any(|l| l.zone == "window" && l.fit != Fit::Free && !l.hidden);
        let mut act = None;
        let mut new_zone = None;
        let skin = self.skin_mut();
        let l = &mut skin.layers[i];
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Зона", "Zone")).size(12.5).color(pal().weak));
            if zone_combo(ui, "layer_zone", &mut l.zone) {
                new_zone = Some(l.zone.clone());
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (fit, name, tip) in [
                (Fit::Cover, t("Заполнить", "Fill"), t("Картинка закрывает всю панель, лишнее обрезается", "The picture covers the whole panel; what sticks out is cut off")),
                (Fit::Contain, t("Целиком", "Whole"), t("Видна вся картинка, по бокам — её размытые края", "The whole picture shows; its blurred edges fill the sides")),
                (Fit::Free, t("Наклейка", "Sticker"), t("Просто картинка: двигай и меняй размер как хочешь", "Just the picture: move and resize it as you like")),
            ] {
                let on = l.fit == fit;
                let btn = egui::Button::new(RichText::new(name).size(12.0).color(if on { Color32::WHITE } else { pal().weak }))
                    .fill(if on { Color32::from_rgb(38, 38, 48) } else { pal().row })
                    .stroke(Stroke::new(1.0, if on { pal().accent.gamma_multiply(0.8) } else { pal().line }))
                    .corner_radius(6.0)
                    .min_size(vec2(0.0, 24.0));
                if ui.add(btn).on_hover_text(tip).clicked() && l.fit != fit {
                    l.fit = fit;
                    if fit == Fit::Free {
                        l.zoom = l.zoom.min(0.8);
                    }
                    clamp_layer(l);
                }
            }
            if ui.add(hairline_btn("↻ 90°", 24.0)).clicked() {
                l.rotate = (l.rotate + 1) % 4;
            }
            let mir_btn = egui::Button::new(RichText::new("⇋").size(12.5).color(if l.mirror { Color32::WHITE } else { pal().weak }))
                .fill(if l.mirror { Color32::from_rgb(38, 38, 48) } else { pal().row })
                .stroke(Stroke::new(1.0, if l.mirror { pal().accent.gamma_multiply(0.8) } else { pal().line }))
                .corner_radius(6.0)
                .min_size(vec2(28.0, 24.0));
            if ui.add(mir_btn).on_hover_text(t("Отразить зеркально", "Mirror horizontally")).clicked() {
                l.mirror = !l.mirror;
            }
        });
        ui.add_space(6.0);

        let lo_zoom = if l.fit == Fit::Cover { 1.0 } else { 0.05 };
        if prism_slider(ui, "zoom", t("Размер", "Size"), format!("{:.0} %", l.zoom * 100.0), &mut l.zoom, lo_zoom..=6.0, false) {
            clamp_layer(l);
        }
        let (lo_a, hi_a) = if l.fit == Fit::Cover { (0.0, 1.0) } else { (-1.0, 2.0) };
        prism_slider(ui, "ax", t("Сдвиг ↔", "Shift ↔"), format!("{:.0} %", l.anchor[0] * 100.0), &mut l.anchor[0], lo_a..=hi_a, false);
        prism_slider(ui, "ay", t("Сдвиг ↕", "Shift ↕"), format!("{:.0} %", l.anchor[1] * 100.0), &mut l.anchor[1], lo_a..=hi_a, false);
        prism_slider(ui, "blur", t("Размытие", "Blur"), format!("{:.0} px", l.blur), &mut l.blur, 0.0..=60.0, false);
        let br_lbl = if l.ink { t("Линии", "Lines") } else { t("Яркость", "Brightness") };
        prism_slider(ui, "br", br_lbl, format!("{:.0} %", l.brightness * 100.0), &mut l.brightness, 0.0..=1.5, false);
        prism_slider(ui, "op", t("Видимость", "Opacity"), format!("{:.0} %", l.opacity * 100.0), &mut l.opacity, 0.0..=1.0, false);
        let edges = !(l.fit == Fit::Cover && l.zoom >= 1.0);
        ui.add_enabled_ui(edges, |ui| {
            prism_slider(ui, "soft", t("Мягкий край", "Soft edge"), format!("{:.0} %", l.soft * 100.0), &mut l.soft, 0.0..=0.5, false);
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.checkbox(&mut l.ink, RichText::new(t("Только линии (мел)", "Lines only (chalk)")).size(12.5)).on_hover_text(t(
                "Для рисунков на светлой бумаге: бумага исчезает, линии становятся этим цветом",
                "For drawings on light paper: the paper disappears, the lines take this colour",
            ));
            if l.ink {
                ui.color_edit_button_srgb(&mut l.ink_color);
            }
        });
        ui.add_enabled(
            !l.ink,
            egui::Checkbox::new(&mut l.screen, RichText::new(t("Чёрный фон → цвет панели", "Black bg → panel colour")).size(12.5)),
        )
        .on_hover_text(t(
            "Для картинок на тёмном фоне: чёрное сливается с панелью Live, видно только светлое",
            "For pictures on a dark background: black melts into Live's panel, only the light parts show",
        ));
        let zone = l.zone.clone();
        if zone != "window" && has_window_bg {
            let p = skin.panels.entry(zone).or_default();
            prism_slider(ui, "bd", t("Фон окна", "Backdrop"), format!("{:.0} %", p.backdrop * 100.0), &mut p.backdrop, 0.0..=1.0, false);
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            if ui.add(hairline_btn(t("Заменить…", "Replace…"), 26.0)).clicked() {
                act = Some(Act::Replace(i));
            }
            if ui
                .add(hairline_btn(t("Цвета из неё", "Colours from it"), 26.0))
                .on_hover_text(t("Подобрать цвета интерфейса по этой картинке", "Pick the interface colours from this picture"))
                .clicked()
            {
                act = Some(Act::ColorsFrom(i));
            }
            if ui.add(hairline_btn(t("Дублировать", "Duplicate"), 26.0)).on_hover_text("Ctrl+D").clicked() {
                act = Some(Act::Duplicate(i));
            }
            if ui.add(hairline_btn(t("Убрать", "Remove"), 26.0)).on_hover_text("Delete").clicked() {
                act = Some(Act::Remove(i));
            }
        });
        if let Some(z) = new_zone {
            self.zone = z;
        }
        if let Some(a) = act {
            self.apply(a);
        }
    }

    fn colors_ui(&mut self, ui: &mut egui::Ui) {
        swiss_section(ui, "02", t("Цвета интерфейса", "Interface colours"), None);
        let source = self
            .sel
            .and_then(|i| self.skin().layers.get(i))
            .or_else(|| self.skin().layers.iter().find(|l| !l.hidden && l.zone == "window"))
            .or_else(|| self.skin().layers.iter().find(|l| !l.hidden && l.zone == "lanes"))
            .or_else(|| self.skin().layers.iter().find(|l| !l.hidden))
            .map(|l| l.picture.clone());
        let mut from_picture = false;
        let mut colors = self.skin().wanted().clone();
        let c = &mut colors;

        // Signature joined 6-block Prism palette bar
        prism_palette_strip(ui, c);
        ui.add_space(6.0);

        // Compact accent pickers + extracted picture swatches
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
            ui.label(RichText::new(t("Акценты", "Accents")).size(12.0).color(pal().weak));
            let tip1 = t("Акцент 1: выделение, кнопки, мигающее", "Accent 1: selection, buttons, blinking");
            if ui.color_edit_button_srgb(&mut c.accent1).on_hover_text(tip1).changed() {
                c.manual = true;
            }
            let tip2 = t("Акцент 2: клипы, выделение времени", "Accent 2: clips, time selection");
            if ui.color_edit_button_srgb(&mut c.accent2).on_hover_text(tip2).changed() {
                c.manual = true;
            }
            if !c.palette.is_empty() {
                ui.add_space(4.0);
                for (rgb, share) in c.palette.iter().take(6).copied() {
                    let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                    ui.painter().rect_filled(r, 4.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                    let stroke = if resp.hovered() {
                        Stroke::new(1.5, Color32::WHITE)
                    } else {
                        Stroke::new(1.0, Color32::from_white_alpha(32))
                    };
                    ui.painter().rect_stroke(r, 4.0, stroke, StrokeKind::Inside);
                    if resp.clicked() {
                        c.accent1 = rgb;
                        c.manual = true;
                    }
                    if resp.secondary_clicked() {
                        c.accent2 = rgb;
                        c.manual = true;
                    }
                    let _ = resp.on_hover_text(format!(
                        "{:.0}% · {}",
                        share * 100.0,
                        t("ЛКМ — акцент 1, ПКМ — акцент 2", "Click = accent 1, right-click = accent 2")
                    ));
                }
            }
        });
        ui.add_space(6.0);

        // Precision Prism hardware sliders
        if prism_slider(ui, "hue", t("Оттенок", "Hue"), format!("{:.0}°", c.hue), &mut c.hue, 0.0..=360.0, true) {
            c.manual = true;
        }
        let mut tint_pct = c.tint / 0.06 * 100.0;
        if prism_slider(ui, "tint", t("Окраска", "Grey tint"), format!("{:.0} %", tint_pct), &mut tint_pct, 0.0..=100.0, false) {
            c.tint = tint_pct / 100.0 * 0.06;
            c.manual = true;
        }
        if prism_slider(ui, "depth", t("Темнее", "Darker"), format!("{:.0} %", c.depth * 100.0), &mut c.depth, 0.0..=1.0, false) {
            c.manual = true;
        }
        if prism_slider(
            ui,
            "sat",
            t("Цветность", "Saturation"),
            format!("{:.0} %", c.saturation * 100.0),
            &mut c.saturation,
            0.0..=1.0,
            false,
        ) {
            c.manual = true;
        }

        ui.add_space(8.0);
        let half_w = ((ui.available_width() - 8.0) * 0.5).max(100.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let match_btn = egui::Button::new(RichText::new(t("По картинке", "Match picture")).size(12.5).color(pal().text))
                .fill(pal().row)
                .stroke(Stroke::new(1.0, pal().line))
                .corner_radius(7.0)
                .min_size(vec2(half_w, 30.0));
            if ui.add_enabled(source.is_some(), match_btn).clicked() {
                from_picture = true;
            }
            let live_btn = egui::Button::new(RichText::new(t("Как у Live", "Like Live")).size(12.5).color(pal().text))
                .fill(pal().row)
                .stroke(Stroke::new(1.0, pal().line))
                .corner_radius(7.0)
                .min_size(vec2(half_w, 30.0));
            if ui.add(live_btn).on_hover_text(t("Обычные цвета Live", "Live's usual colours")).clicked() {
                *c = Colors { manual: true, ..Colors::default() };
            }
        });
        if colors != *self.skin().wanted() {
            self.set_draft(colors);
        }
        if let (true, Some(p)) = (from_picture, source) {
            self.colors_from(&p);
        }

        swiss_divider(ui);
        swiss_section(ui, "03", t("Текст поверх картинок", "Text over pictures"), None);
        let mut rim = self.skin().readable;
        if prism_slider(ui, "rim", t("Кайма", "Rim"), format!("{:.0} %", rim * 100.0), &mut rim, 0.0..=1.0, false) {
            self.skin_mut().readable = rim;
        }
    }

    fn central(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin { left: 20, right: 14, top: 10, bottom: 12 }),
            )
            .show(ctx, |ui| {
                let full = ui.available_rect_before_wrap();
                if let Err(e) = &self.pv {
                    ui.label(RichText::new(format!("{}: {e}", t("Превью не работает", "The preview does not work"))).color(Color32::from_rgb(255, 140, 120)));
                    return;
                }
                let Some(fs) = self.frame.as_ref().map(|f| f.snap.size) else { return };
                let strip_h = 34.0;
                let shelf_gap = 8.0;
                let shelf_t = anim::spring_f32(
                    ctx,
                    Id::new("editor_shelf_spring"),
                    if self.shelf_open { 1.0 } else { 0.0 },
                    Spring::SMOOTH,
                    self.shot.is_some(),
                )
                .clamp(0.0, 1.0);
                let expanded_max_h = (full.height() * 0.54).clamp(190.0, (full.height() - strip_h - shelf_gap - 235.0).max(190.0));
                let collapsed_max_h = (full.height() - strip_h - shelf_gap - 38.0).max(180.0);
                let max_preview_h = collapsed_max_h + (expanded_max_h - collapsed_max_h) * shelf_t;
                let preview_area = Rect::from_min_max(full.min, pos2(full.max.x, (full.min.y + max_preview_h).min(full.max.y)));
                let aspect = fs[0] as f32 / fs[1].max(1) as f32;
                let mut size = preview_area.size();
                if size.x / size.y > aspect {
                    size.x = size.y * aspect;
                } else {
                    size.y = size.x / aspect;
                }
                // Top zone: active skin Live preview anchored cleanly near the top (zero wasted vertical gap!)
                let top_y = preview_area.min.y + ((preview_area.height() - size.y) * 0.30).max(0.0);
                let img = Rect::from_min_size(pos2(preview_area.center().x - size.x * 0.5, top_y), size);
                self.render_preview(ctx, size.x * ctx.pixels_per_point());
                self.stage_ui(ui, img, fs);

                // Slim inline utility bar directly underneath the active preview
                let strip_top = img.max.y + 8.0;
                let strip_rect = Rect::from_min_max(
                    pos2(full.left(), strip_top),
                    pos2(full.right(), (strip_top + strip_h).min(full.max.y)),
                );
                let mut f = ui.new_child(UiBuilder::new().max_rect(strip_rect).layout(Layout::left_to_right(Align::Center)));
                self.footer(&mut f);

                // Bottom zone: visual scrollable & searchable Skin + Workshop Shelf
                let shelf_top = strip_rect.max.y + shelf_gap;
                if full.max.y - shelf_top >= 32.0 {
                    let shelf_rect = Rect::from_min_max(pos2(full.left(), shelf_top), full.max);
                    self.editor_skin_shelf(ctx, ui, shelf_rect);
                }
            });
    }

    fn stage_ui(&mut self, ui: &mut egui::Ui, img: Rect, fs: [u32; 2]) {
        let k = img.width() / fs[0] as f32;
        self.stage = Some((img, k));
        let to_screen = move |r: [f32; 4]| Rect::from_min_size(img.min + vec2(r[0], r[1]) * k, vec2(r[2], r[3]) * k);
        let to_frame = move |p: Pos2| pos2((p.x - img.min.x) / k, (p.y - img.min.y) / k);
        let resp = ui.allocate_rect(img, Sense::click_and_drag());
        let p = pal();
        // Grounded dark elevation shadow + crisp 1px architectural bezel
        ui.painter().add(
            egui::Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(125) }
                .as_shape(img, CornerRadius::same(10)),
        );
        let painter = ui.painter_at(img.expand(12.0));
        if let Some(t) = &self.tex {
            paint_rounded_image(ui, img, t, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), CornerRadius::same(10));
        }
        painter.rect_stroke(img, 10.0, Stroke::new(1.0, p.line), StrokeKind::Outside);
        let ctx = ui.ctx().clone();
        let files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let hover = if files {
            ctx.request_repaint();
            self.cursor_in_window(&ctx).filter(|p| img.contains(*p))
        } else {
            resp.hover_pos()
        };
        let fp = hover.map(to_frame);
        let hot_zone = fp.and_then(|p| self.zone_at(p));
        if let Some(f) = &self.frame {
            for (id, r) in &f.snap.zones {
                let hot = hot_zone.as_deref() == Some(id.as_str());
                let sr = to_screen(r.map(|v| v as f32));
                let stroke = if hot { Stroke::new(1.5, p.accent) } else { Stroke::new(1.0, Color32::from_white_alpha(22)) };
                painter.rect_stroke(sr, 0.0, stroke, StrokeKind::Inside);
                if hot && self.drag.is_none() {
                    let note = if files { t(" — бросай сюда", " — drop here") } else { "" };
                    pill(&painter, sr.min + vec2(8.0, 8.0), &format!("{}{note}", config::zone_name(id)));
                }
            }
        }
        // the selected picture, with handles to resize it
        let mut corners: Vec<(usize, Pos2)> = Vec::new();
        if let Some(i) = self.sel {
            if let Some((pl, zr)) = self.placed(i) {
                let pr = to_screen(pl);
                let zs = to_screen(zr);
                painter.rect_stroke(pr, 0.0, Stroke::new(1.0, p.accent.gamma_multiply(0.45)), StrokeKind::Middle);
                painter.with_clip_rect(zs.intersect(img)).rect_stroke(pr, 0.0, Stroke::new(2.0, p.accent), StrokeKind::Middle);
                if self.skin().layers[i].fit != Fit::Cover {
                    for (n, c) in [pr.left_top(), pr.right_top(), pr.left_bottom(), pr.right_bottom()].into_iter().enumerate() {
                        if img.expand(6.0).contains(c) {
                            let h = Rect::from_center_size(c, vec2(10.0, 10.0));
                            painter.rect_filled(h, 2.0, Color32::WHITE);
                            painter.rect_stroke(h, 2.0, Stroke::new(1.5, p.accent), StrokeKind::Inside);
                            corners.push((n, c));
                        }
                    }
                }
            }
        }
        let corner_at = |p: Pos2| corners.iter().find(|(_, c)| c.distance(p) < 10.0).map(|(n, _)| *n);
        let resize_icon = |left: bool, top: bool| if left == top { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw };
        let cursor = match self.drag {
            Some(Drag::Move { .. }) => Some(CursorIcon::Grabbing),
            Some(Drag::Resize { left, top, .. }) => Some(resize_icon(left, top)),
            None => hover.and_then(|p| match corner_at(p) {
                Some(n) => Some(resize_icon(n % 2 == 0, n < 2)),
                None => fp.and_then(|q| self.layer_at(q)).map(|i| if Some(i) == self.sel { CursorIcon::Grab } else { CursorIcon::PointingHand }),
            }),
        };
        if let Some(c) = cursor {
            ctx.set_cursor_icon(c);
        }

        if resp.drag_started() {
            if let Some(o) = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
                self.start_drag(to_frame(o), corner_at(o));
            }
        }
        if resp.dragged() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.update_drag(to_frame(p));
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
        }
        if resp.clicked() {
            if let Some(q) = resp.interact_pointer_pos().map(to_frame) {
                match self.layer_at(q) {
                    Some(i) => self.select(i),
                    None => {
                        self.sel = None;
                        self.zone = self.zone_at(q).unwrap_or_else(|| "window".into());
                    }
                }
            }
        }
        if resp.double_clicked() {
            if let Some(q) = resp.interact_pointer_pos().map(to_frame) {
                if self.layer_at(q).is_none() {
                    let zone = self.zone_at(q).unwrap_or_else(|| "window".into());
                    for f in pick_files() {
                        self.add_picture(&f, &zone);
                    }
                }
            }
        }
        if resp.hovered() && self.drag.is_none() {
            let notches: f32 = ctx.input(|i| {
                i.raw
                    .events
                    .iter()
                    .map(|e| match e {
                        Event::MouseWheel { unit, delta, .. } => match unit {
                            MouseWheelUnit::Line => delta.y,
                            MouseWheelUnit::Point => delta.y / 50.0,
                            MouseWheelUnit::Page => delta.y * 4.0,
                        },
                        _ => 0.0,
                    })
                    .sum()
            });
            if let (true, Some(i), Some(q)) = (notches != 0.0, self.sel, fp) {
                self.zoom_at(i, q, 1.1f32.powf(notches));
            }
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        let en = lang::english();
        let status = match &self.frame {
            Some(f) if f.stand_in => t("Превью на примере окна Live", "Sample Live window preview").to_string(),
            Some(f) => match f.taken.and_then(|at| at.elapsed().ok()).map(|a| a.as_secs()) {
                Some(s) if s < 90 => t("Свежий снимок Live", "Fresh Live snapshot").into(),
                Some(s) if s < 90 * 60 && en => format!("Live snapshot · {}m ago", s / 60),
                Some(s) if s < 90 * 60 => format!("Снимок Live · {} мин назад", s / 60),
                Some(s) if en => format!("Live snapshot · {}h ago", s / 3600),
                Some(s) => format!("Снимок Live · {} ч назад", s / 3600),
                None => t("Снимок Live", "Live snapshot").into(),
            },
            None => String::new(),
        };
        let p = pal();
        let bd = self.screen_backdrop(ui.ctx());
        let dim = p.weak;
        let mut open_share = false;
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new(status).size(11.5).color(dim))
            .on_hover_text(t(
                "Щелчок — выбрать картинку · тяни — двигать · уголки — размер · колёсико — крупнее/мельче · \
                 двойной щелчок по пустой панели — добавить · файлы можно бросать прямо сюда",
                "Click to select a picture · drag to move · corners to resize · wheel to scale · \
                 double-click an empty panel to add · drop files right here",
            ));
        ui.label(RichText::new("·").size(11.5).color(Color32::from_white_alpha(60)));
        ui.label(RichText::new(format!("v{}", update::VERSION)).size(11.5).color(dim));
        ui.hyperlink_to(RichText::new("blueberry").size(11.5), AUTHOR_URL).on_hover_text(AUTHOR_URL);
        ui.label(RichText::new("·").size(11.5).color(Color32::from_white_alpha(60)));
        if self.update == Upd::Checking(true) {
            ui.spinner();
            ui.label(RichText::new(t("Обновления…", "Checking…")).size(11.5).color(dim));
        } else if matches!(self.update, Upd::Downloading | Upd::Restarting) {
            ui.spinner();
            let label = if self.update == Upd::Downloading {
                t("Скачиваю…", "Downloading…")
            } else {
                t("Перезапуск…", "Restarting…")
            };
            ui.label(RichText::new(label).size(11.5).color(pal().accent2));
        } else if ui.link(RichText::new(t("Обновления", "Updates")).size(11.5)).clicked() {
            self.check_update(true, &ui.ctx().clone());
        }
        let prev_auto = self.cfg.auto_update;
        ui.checkbox(&mut self.cfg.auto_update, RichText::new(t("Авто", "Auto")).size(11.5).color(dim))
            .on_hover_text(t(
                "Автоматически скачивать и устанавливать новые версии Ableton Skin Lab",
                "Automatically download and install new versions of Ableton Skin Lab",
            ));
        if self.cfg.auto_update && !prev_auto {
            self.auto_update_attempted = false;
            self.update_error = None;
            if self.release.is_none() && !update::in_build_dir() {
                self.check_update(false, &ui.ctx().clone());
            }
        }
        if let Some((msg, at)) = &self.toast {
            if at.elapsed() < Duration::from_secs(6) {
                ui.label(RichText::new("·").size(11.5).color(Color32::from_white_alpha(60)));
                ui.label(RichText::new(msg.as_str()).size(11.5).color(pal().accent2));
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            if glass::capsule_button(
                ui,
                bd.as_ref(),
                Some((Icon::Upload, Color32::WHITE)),
                t("Поделиться", "Share"),
                12.0,
                Color32::WHITE,
                28.0,
                0.0,
                true,
                Glass::clear_button,
            )
            .on_hover_text(t("Опубликовать текущий скин в Мастерскую", "Publish your current skin to the Workshop"))
            .clicked()
            {
                open_share = true;
            }
            let ai_on = self.ai.server.is_some() || (self.shot.is_some() && self.cfg.ai_api.enabled);
            let ai_resp = glass::capsule_button(
                ui,
                bd.as_ref(),
                None,
                if ai_on { "   AI API" } else { "AI API" },
                12.0,
                Color32::WHITE,
                28.0,
                0.0,
                true,
                Glass::clear_button,
            )
            .on_hover_text(t(
                "Сгенерировать локальный API-ключ для нейросети (REST API + MCP)",
                "Generate a local API key for AI agents (REST API + MCP)",
            ));
            if ai_on {
                let dot_center = pos2(ai_resp.rect.left() + 13.5, ai_resp.rect.center().y);
                ui.painter().circle_filled(dot_center, 3.2, Color32::from_rgb(52, 199, 89));
            }
            if ai_resp.clicked() {
                self.open_ai_modal();
            }
        });
        if open_share {
            self.open_share();
        }
    }

    /// Bottom frosted Liquid Glass shelf under the live preview: instant visual switching across
    /// all local skins (`My skins`) AND searchable 1-click browsing of the live `Workshop`!
    fn editor_skin_shelf(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, shelf_rect: Rect) {
        let p = pal();
        let bd = self.screen_backdrop(ctx);
        let blur_tex = self.screen_blur_tex(ctx);
        let tag_acc = jewel_accent(p.accent);

        glass::paint_frosted_panel(ui.painter(), blur_tex, shelf_rect, 15, 162, 118);

        let inner = shelf_rect.shrink2(vec2(14.0, if self.shelf_open { 10.0 } else { 4.0 }));
        let mut su = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::LEFT)));
        su.spacing_mut().item_spacing.y = 10.0;

        let local_n = self.cfg.skins.len();
        let ws_pool_len = if !self.ws.catalogue.is_empty() {
            self.ws.catalogue.len()
        } else {
            self.ws.approved_count.unwrap_or(self.ws.items.len() as u64) as usize
        };

        let mut open_full_ws = false;
        let mut do_new_skin = false;
        let mut do_refresh_ws = false;

        // 1. Shelf Header: `[ My skins · N | Workshop · M ]` + `[ 🔍 Search ]` + Sort/Actions + Collapse
        su.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            let mine_lbl = format!("{} · {local_n}", t("Мои скины", "My skins"));
            let ws_lbl = if ws_pool_len > 0 {
                format!("{} · {ws_pool_len}", t("Мастерская", "Workshop"))
            } else {
                t("Мастерская", "Workshop").to_string()
            };
            let shelf_tabs = [
                NavTab { label: &mine_lbl, icon: None, active_tint: None, hover_tip: None },
                NavTab { label: &ws_lbl, icon: None, active_tint: None, hover_tip: None },
            ];
            let active_shelf_idx = usize::from(self.shelf_tab == ShelfTab::Workshop);
            if let Some(clicked_i) = glass::sliding_navbar(
                ui,
                Id::new("editor_shelf_tabs"),
                bd.as_ref(),
                &shelf_tabs,
                active_shelf_idx,
                32.0,
                12.5,
                self.shot.is_some(),
            ) {
                self.shelf_open = true;
                if clicked_i == 0 {
                    self.shelf_tab = ShelfTab::Mine;
                } else {
                    self.shelf_tab = ShelfTab::Workshop;
                    if !self.ws.loaded_once && !self.ws.loading {
                        do_refresh_ws = true;
                    }
                }
            }

            if self.shelf_open {
                // Instant Search box right inside the shelf header
                let search_w = (inner.width() * 0.24).clamp(170.0, 290.0);
                let (sr, _) = ui.allocate_exact_size(vec2(search_w, 30.0), Sense::hover());
                ui.painter().rect_filled(sr, 15.0, Color32::from_rgba_unmultiplied(6, 6, 11, 165));
                ui.painter().rect_stroke(sr, 15.0, Stroke::new(1.0, Color32::from_white_alpha(34)), StrokeKind::Inside);
                let ir = Rect::from_center_size(pos2(sr.left() + 14.0, sr.center().y), vec2(12.5, 12.5));
                glass::paint_icon(ui.ctx(), ui.painter(), ir, Icon::Search, Color32::from_white_alpha(160));
                let inner_s = Rect::from_min_max(pos2(sr.left() + 27.0, sr.top() + 3.0), pos2(sr.right() - 8.0, sr.bottom() - 3.0));
                let mut s_ui = ui.new_child(UiBuilder::new().max_rect(inner_s).layout(Layout::left_to_right(Align::Center)));
                let clear_w = if self.shelf_query.is_empty() { 0.0 } else { 18.0 };
                s_ui.add(
                    egui::TextEdit::singleline(&mut self.shelf_query)
                        .frame(false)
                        .font(FontId::proportional(12.5))
                        .hint_text(t("Поиск скинов…", "Search skins…"))
                        .desired_width((inner_s.width() - clear_w).max(50.0)),
                );
                if !self.shelf_query.is_empty() {
                    let (cr, cresp) = s_ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                    if cresp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    glass::paint_icon(
                        s_ui.ctx(),
                        s_ui.painter(),
                        cr.shrink(2.5),
                        Icon::Close,
                        if cresp.hovered() { Color32::WHITE } else { p.weak },
                    );
                    if cresp.clicked() {
                        self.shelf_query.clear();
                    }
                }

                // Compact spring-gliding sort pills in Workshop tab
                if self.shelf_tab == ShelfTab::Workshop {
                    let sort_tabs = [
                        NavTab { label: t("Новые", "Newest"), icon: None, active_tint: None, hover_tip: None },
                        NavTab { label: t("Популярные", "Popular"), icon: None, active_tint: None, hover_tip: None },
                        NavTab {
                            label: t("Топ", "Top"),
                            icon: Some((Icon::Heart { filled: true }, HEART_COLOR)),
                            active_tint: Some(HEART_COLOR),
                            hover_tip: None,
                        },
                    ];
                    let active_sort_i = match self.shelf_sort {
                        workshop::Sort::New => 0,
                        workshop::Sort::Popular => 1,
                        workshop::Sort::Liked => 2,
                    };
                    if let Some(si) = glass::sliding_navbar(
                        ui,
                        Id::new("editor_shelf_sort"),
                        bd.as_ref(),
                        &sort_tabs,
                        active_sort_i,
                        30.0,
                        11.5,
                        self.shot.is_some(),
                    ) {
                        self.shelf_sort = match si {
                            0 => workshop::Sort::New,
                            1 => workshop::Sort::Popular,
                            _ => workshop::Sort::Liked,
                        };
                    }
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let chev = if self.shelf_open { Icon::ChevronDown } else { Icon::ChevronRight };
                if glass::capsule_button(
                    ui,
                    bd.as_ref(),
                    Some((chev, Color32::from_white_alpha(220))),
                    "",
                    12.0,
                    Color32::WHITE,
                    28.0,
                    28.0,
                    true,
                    Glass::clear_button,
                )
                .on_hover_text(if self.shelf_open {
                    t("Свернуть панель скинов (развернуть превью)", "Collapse skins shelf (expand preview)")
                } else {
                    t("Развернуть панель скинов", "Expand skins shelf")
                })
                .clicked()
                {
                    self.shelf_open = !self.shelf_open;
                }

                if self.shelf_tab == ShelfTab::Workshop {
                    if glass::capsule_button(
                        ui,
                        bd.as_ref(),
                        Some((Icon::Sliders, Color32::WHITE)),
                        t("Все фильтры", "All filters"),
                        12.0,
                        Color32::WHITE,
                        28.0,
                        0.0,
                        true,
                        |h| Glass::tinted_button(tag_acc, 0.44, h),
                    )
                    .on_hover_text(t("Открыть полную Мастерскую с фильтрами", "Open full Workshop with filters"))
                    .clicked()
                    {
                        open_full_ws = true;
                    }
                } else if self.shelf_open {
                    if glass::capsule_button(
                        ui,
                        bd.as_ref(),
                        Some((Icon::Plus, Color32::WHITE)),
                        t("Новый скин", "New skin"),
                        12.0,
                        Color32::WHITE,
                        28.0,
                        0.0,
                        true,
                        |h| Glass::tinted_button(tag_acc, 0.44, h),
                    )
                    .clicked()
                    {
                        do_new_skin = true;
                    }
                }
            });
        });

        if open_full_ws {
            self.open_workshop(ctx);
            return;
        }
        if do_new_skin {
            self.dialog = Some(Dialog::New(String::new()));
            self.focus_dialog = true;
        }
        if do_refresh_ws {
            self.refresh_workshop(ctx);
        }
        if !self.shelf_open {
            return;
        }

        // 2. Scrollable 144 FPS Viewport-Culled Skin Cards Grid
        let needle = self.shelf_query.trim().to_lowercase();
        let mut fetch_previews: Vec<(String, String)> = Vec::new();
        let mut switch_local: Option<usize> = None;
        let mut rename_local: Option<usize> = None;
        let mut delete_local: Option<usize> = None;
        let mut install_ws: Option<WorkshopSkin> = None;
        let mut zoom_ws: Option<WorkshopSkin> = None;
        let mut like_ws: Option<String> = None;

        let ws_pool_len_now = if !self.ws.catalogue.is_empty() {
            self.ws.catalogue.len()
        } else {
            self.ws.items.len()
        };
        let use_catalogue = !self.ws.catalogue.is_empty();

        egui::ScrollArea::vertical()
            .id_salt("editor_skin_shelf_scroll")
            .auto_shrink([false, false])
            .show(&mut su, |ui| {
                let avail_w = (ui.available_width() - 4.0).max(240.0);
                let gap = 10.0;
                let cols = ((avail_w + gap) / 280.0).floor().clamp(2.0, 5.0) as usize;
                let card_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32).floor().max(180.0);
                let card_h = (card_w / 2.38).round().clamp(96.0, 154.0);
                let view_clip = ui.clip_rect();
                let draw_clip = view_clip.expand(36.0);
                let prefetch_clip = view_clip.expand(420.0);

                match self.shelf_tab {
                    ShelfTab::Mine => {
                        let matching: Vec<usize> = self
                            .cfg
                            .skins
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| needle.is_empty() || s.name.to_lowercase().contains(&needle))
                            .map(|(i, _)| i)
                            .collect();

                        if matching.is_empty() {
                            ui.vertical_centered(|ui| {
                                ui.add_space(44.0);
                                ui.label(RichText::new(t("По запросу ничего не найдено", "No local skins match your search")).color(p.weak));
                            });
                            return;
                        }

                        // Map lowercase skin names to matching Workshop (id, preview_url) for hi-res thumbnails
                        let ws_name_map: HashMap<String, (String, String)> = {
                            let pool = if use_catalogue { &self.ws.catalogue } else { &self.ws.items };
                            pool.iter()
                                .map(|w| (w.name.to_lowercase(), (w.id.clone(), w.preview_url.clone())))
                                .collect()
                        };

                        let rows = matching.len().div_ceil(cols);
                        let can_delete = self.cfg.skins.len() > 1;

                        for r_idx in 0..rows {
                            let row_rect = Rect::from_min_size(ui.cursor().min, vec2(avail_w, card_h));
                            if !row_rect.intersects(draw_clip) {
                                if row_rect.intersects(prefetch_clip) {
                                    for c_idx in 0..cols {
                                        if let Some(&skin_i) = matching.get(r_idx * cols + c_idx) {
                                            let key_name = self.cfg.skins[skin_i].name.to_lowercase();
                                            if let Some((wid, wurl)) = ws_name_map.get(&key_name) {
                                                if !self.ws.previews.contains_key(wid) {
                                                    fetch_previews.push((wid.clone(), wurl.clone()));
                                                }
                                            }
                                        }
                                    }
                                }
                                ui.allocate_space(vec2(avail_w, card_h));
                                ui.add_space(gap);
                                continue;
                            }

                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for c_idx in 0..cols {
                                    let Some(&skin_i) = matching.get(r_idx * cols + c_idx) else {
                                        continue;
                                    };
                                    let is_active = skin_i == self.cfg.active;
                                    let skin_name = self.cfg.skins[skin_i].name.clone();
                                    let skin_layers_count = self.cfg.skins[skin_i].layers.len();
                                    let skin_wanted = self.cfg.skins[skin_i].wanted().clone();
                                    let layer_specs: Vec<(String, String, f32, f32)> = self.cfg.skins[skin_i]
                                        .layers
                                        .iter()
                                        .take(6)
                                        .map(|l| (l.zone.clone(), l.picture.clone(), l.opacity, l.brightness))
                                        .collect();

                                    // Active skin shows its live rendered preview 1:1; other local skins reuse matching Workshop
                                    // previews (matching exact name or stripping leading "01 " numbering) or a crisp live mockup.
                                    let lookup_ws = |raw: &str| -> Option<&(String, String)> {
                                        let low = raw.to_lowercase();
                                        ws_name_map.get(&low).or_else(|| {
                                            let trimmed = low.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-' || c == ' ');
                                            if !trimmed.is_empty() && trimmed != low {
                                                ws_name_map.get(trimmed)
                                            } else {
                                                None
                                            }
                                        })
                                    };
                                    let matched_ws_tex = if is_active {
                                        self.tex.clone()
                                    } else {
                                        lookup_ws(&skin_name).and_then(|(wid, wurl)| {
                                            if !self.ws.previews.contains_key(wid) {
                                                fetch_previews.push((wid.clone(), wurl.clone()));
                                            }
                                            self.ws_preview_tex(wid).cloned()
                                        })
                                    };

                                    let mut layer_texes: Vec<(String, TextureHandle, f32, f32)> = Vec::new();
                                    if matched_ws_tex.is_none() {
                                        for (zone, path, opacity, brightness) in &layer_specs {
                                            if let Some(tex) = self.thumb(ctx, path) {
                                                layer_texes.push((zone.clone(), tex, *opacity, *brightness));
                                            }
                                        }
                                    }

                                    let radius = 12u8;
                                    let (card_rect, card_resp) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                                    let hovered = ui.rect_contains_pointer(card_rect);
                                    if hovered {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }

                                    if let Some(tex) = &matched_ws_tex {
                                        paint_skin_card_preview(ui, card_rect, tex, radius);
                                    } else {
                                        paint_mini_ableton_skin(ui, card_rect, radius, &skin_wanted, &layer_texes);
                                    }

                                    glass::paint_title_scrim(ui.painter(), card_rect, radius, card_rect.width() * 0.84, 52.0, 194);

                                    if is_active {
                                        let badge_r = Rect::from_min_size(card_rect.min + vec2(8.0, 8.0), vec2(68.0, 20.0));
                                        ui.painter().rect_filled(badge_r, 10.0, tag_acc.gamma_multiply(0.92));
                                        ui.painter().text(
                                            badge_r.center(),
                                            egui::Align2::CENTER_CENTER,
                                            t("АКТИВНЫЙ", "ACTIVE"),
                                            FontId::proportional(9.5),
                                            Color32::WHITE,
                                        );
                                    }

                                    let mut ctrl_hit = false;
                                    if hovered {
                                        let btn_sz = 22.0;
                                        let mut bx = card_rect.right() - 8.0 - btn_sz;
                                        let by = card_rect.top() + 8.0;
                                        if can_delete {
                                            let dr = Rect::from_min_size(pos2(bx, by), vec2(btn_sz, btn_sz));
                                            let dresp = ui.interact(dr, ui.id().with(("sh_del", skin_i)), Sense::click());
                                            let dh = dresp.hovered();
                                            ui.painter().rect_filled(
                                                dr,
                                                11.0,
                                                if dh {
                                                    Color32::from_rgba_unmultiplied(215, 48, 72, 225)
                                                } else {
                                                    Color32::from_rgba_unmultiplied(12, 12, 18, 195)
                                                },
                                            );
                                            ui.painter().rect_stroke(dr, 11.0, Stroke::new(1.0, Color32::from_white_alpha(52)), StrokeKind::Inside);
                                            glass::paint_icon(ctx, ui.painter(), dr.shrink(5.5), Icon::Trash, Color32::WHITE);
                                            if dresp.on_hover_text(t("Удалить скин", "Delete skin")).clicked() {
                                                delete_local = Some(skin_i);
                                                ctrl_hit = true;
                                            }
                                            bx -= btn_sz + 5.0;
                                        }
                                        let er = Rect::from_min_size(pos2(bx, by), vec2(btn_sz, btn_sz));
                                        let eresp = ui.interact(er, ui.id().with(("sh_ren", skin_i)), Sense::click());
                                        let eh = eresp.hovered();
                                        ui.painter().rect_filled(
                                            er,
                                            11.0,
                                            if eh {
                                                Color32::from_rgba_unmultiplied(64, 66, 86, 225)
                                            } else {
                                                Color32::from_rgba_unmultiplied(12, 12, 18, 195)
                                            },
                                        );
                                        ui.painter().rect_stroke(er, 11.0, Stroke::new(1.0, Color32::from_white_alpha(52)), StrokeKind::Inside);
                                        glass::paint_icon(ctx, ui.painter(), er.shrink(5.5), Icon::Edit, Color32::WHITE);
                                        if eresp.on_hover_text(t("Переименовать", "Rename")).clicked() {
                                            rename_local = Some(skin_i);
                                            ctrl_hit = true;
                                        }
                                    }

                                    let swatches: Vec<[u8; 3]> = if !skin_wanted.palette.is_empty() {
                                        skin_wanted.palette.iter().take(4).map(|(rgb, _)| *rgb).collect()
                                    } else {
                                        vec![skin_wanted.accent1, skin_wanted.accent2]
                                    };
                                    let text_r = Rect::from_min_max(
                                        pos2(card_rect.left() + 10.0, card_rect.bottom() - 38.0),
                                        pos2(card_rect.right() - 10.0, card_rect.bottom() - 7.0),
                                    );
                                    let mut tu = ui.new_child(UiBuilder::new().max_rect(text_r).layout(Layout::top_down(Align::LEFT)));
                                    tu.spacing_mut().item_spacing.y = 2.0;
                                    tu.add(egui::Label::new(RichText::new(&skin_name).size(13.0).strong().color(Color32::WHITE)).truncate());
                                    tu.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (rr, _) = ui.allocate_exact_size(vec2(30.0, 5.0), Sense::hover());
                                        paint_color_ribbon(ui.painter(), rr, &swatches);
                                        let meta = if skin_layers_count == 0 {
                                            t("только цвета", "colours only").to_string()
                                        } else if lang::english() {
                                            format!("{skin_layers_count} art")
                                        } else {
                                            format!("{skin_layers_count} арт.")
                                        };
                                        ui.label(RichText::new(meta).size(10.5).color(Color32::from_white_alpha(178)));
                                    });

                                    let h_t = anim::spring_f32(
                                        ctx,
                                        Id::new(("sh_local_h", skin_i)),
                                        if hovered { 1.0 } else { 0.0 },
                                        Spring::TACTILE,
                                        self.shot.is_some(),
                                    )
                                    .clamp(0.0, 1.0);
                                    if h_t > 0.01 {
                                        ui.painter().rect_filled(
                                            card_rect,
                                            CornerRadius::same(radius),
                                            Color32::from_white_alpha((h_t * 10.0).round() as u8),
                                        );
                                    }
                                    let stroke = if is_active {
                                        Stroke::new(2.0, p.accent)
                                    } else {
                                        let col = Color32::from_white_alpha(40).lerp_to_gamma(p.accent.gamma_multiply(0.92), h_t);
                                        Stroke::new(1.0 + 0.55 * h_t, col)
                                    };
                                    ui.painter().rect_stroke(card_rect, radius as f32, stroke, StrokeKind::Inside);

                                    if !ctrl_hit && card_resp.clicked() && !is_active {
                                        switch_local = Some(skin_i);
                                    }
                                }
                            });
                            ui.add_space(gap);
                        }
                    }
                    ShelfTab::Workshop => {
                        if self.ws.loading && ws_pool_len_now == 0 {
                            ui.vertical_centered(|ui| {
                                ui.add_space(44.0);
                                ui.spinner();
                                ui.add_space(6.0);
                                ui.label(RichText::new(t("Загружаю скины из Мастерской…", "Loading Workshop skins…")).color(p.weak));
                            });
                            return;
                        }

                        let pool: &[WorkshopSkin] = if use_catalogue { &self.ws.catalogue } else { &self.ws.items };
                        let mut indices: Vec<usize> = pool
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| {
                                needle.is_empty()
                                    || s.name.to_lowercase().contains(&needle)
                                    || s.author.to_lowercase().contains(&needle)
                                    || s.tags.to_lowercase().contains(&needle)
                                    || s.description.to_lowercase().contains(&needle)
                            })
                            .map(|(i, _)| i)
                            .collect();

                        match self.shelf_sort {
                            workshop::Sort::New => indices.sort_by(|&a, &b| pool[b].created_at.cmp(&pool[a].created_at)),
                            workshop::Sort::Popular => indices.sort_by(|&a, &b| {
                                pool[b].downloads.cmp(&pool[a].downloads).then_with(|| pool[b].likes.cmp(&pool[a].likes))
                            }),
                            workshop::Sort::Liked => indices.sort_by(|&a, &b| {
                                pool[b].likes.cmp(&pool[a].likes).then_with(|| pool[b].downloads.cmp(&pool[a].downloads))
                            }),
                        }

                        if indices.is_empty() {
                            ui.vertical_centered(|ui| {
                                ui.add_space(44.0);
                                ui.label(RichText::new(t("В Мастерской по запросу ничего не найдено", "No Workshop skins match your search")).color(p.weak));
                            });
                            return;
                        }

                        let local_name_map: HashMap<String, usize> = self
                            .cfg
                            .skins
                            .iter()
                            .enumerate()
                            .map(|(i, s)| (s.name.to_lowercase(), i))
                            .collect();

                        let rows = indices.len().div_ceil(cols);
                        let busy_any = self.ws.installing.is_some();

                        for r_idx in 0..rows {
                            let row_rect = Rect::from_min_size(ui.cursor().min, vec2(avail_w, card_h));
                            if !row_rect.intersects(draw_clip) {
                                if row_rect.intersects(prefetch_clip) {
                                    for c_idx in 0..cols {
                                        if let Some(&w_idx) = indices.get(r_idx * cols + c_idx) {
                                            let item = &pool[w_idx];
                                            if !self.ws.previews.contains_key(&item.id) {
                                                fetch_previews.push((item.id.clone(), item.preview_url.clone()));
                                            }
                                        }
                                    }
                                }
                                ui.allocate_space(vec2(avail_w, card_h));
                                ui.add_space(gap);
                                continue;
                            }

                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for c_idx in 0..cols {
                                    let Some(&w_idx) = indices.get(r_idx * cols + c_idx) else {
                                        continue;
                                    };
                                    let item = &pool[w_idx];
                                    if !self.ws.previews.contains_key(&item.id) {
                                        fetch_previews.push((item.id.clone(), item.preview_url.clone()));
                                    }
                                    let radius = 12u8;
                                    let (card_rect, card_resp) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                                    let hovered = ui.rect_contains_pointer(card_rect);
                                    if hovered {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }

                                    let card_bd: Option<glass::Backdrop> = match self.ws_preview_source(&item.id) {
                                        Some((tex, key, rgb)) => {
                                            let fitted = paint_skin_card_preview(ui, card_rect, tex, radius);
                                            Some(glass::Backdrop { key, img: Arc::clone(rgb), bounds: fitted })
                                        }
                                        None => {
                                            ui.painter().rect_filled(card_rect, CornerRadius::same(radius), Color32::from_rgb(9, 9, 13));
                                            glass::paint_icon(
                                                ctx,
                                                ui.painter(),
                                                Rect::from_center_size(card_rect.center(), vec2(20.0, 20.0)),
                                                Icon::Sparkle,
                                                p.weak,
                                            );
                                            None
                                        }
                                    };

                                    let local_idx = local_name_map.get(&item.name.to_lowercase()).copied();
                                    let is_active_local = local_idx == Some(self.cfg.active);
                                    let is_fav = self.is_favorite(&item.id);
                                    let busy_this = self.ws.installing.as_deref() == Some(item.id.as_str());
                                    let cta_col = cta_accent_for_skin(item, p.accent);

                                    glass::paint_title_scrim(ui.painter(), card_rect, radius, card_rect.width() * 0.72, 54.0, 192);

                                    let mut ctrl_hit = false;

                                    if is_fav || hovered {
                                        let lr_box = Rect::from_min_max(
                                            pos2(card_rect.right() - 62.0, card_rect.top() + 7.0),
                                            pos2(card_rect.right() - 7.0, card_rect.top() + 31.0),
                                        );
                                        let mut lru = ui.new_child(UiBuilder::new().max_rect(lr_box).layout(Layout::right_to_left(Align::Center)));
                                        if glass::capsule_button(
                                            &mut lru,
                                            card_bd.as_ref(),
                                            Some((Icon::Heart { filled: is_fav }, Color32::WHITE)),
                                            &item.likes.to_string(),
                                            11.0,
                                            Color32::WHITE,
                                            24.0,
                                            42.0,
                                            true,
                                            |h| {
                                                if is_fav {
                                                    Glass::tinted_button(HEART_COLOR, 0.50, h)
                                                } else {
                                                    Glass::clear_button(h)
                                                }
                                            },
                                        )
                                        .clicked()
                                        {
                                            like_ws = Some(item.id.clone());
                                            ctrl_hit = true;
                                        }
                                    }

                                    let action_w = 92.0_f32.min(card_rect.width() * 0.42);
                                    let act_box = Rect::from_min_max(
                                        pos2(card_rect.right() - 8.0 - action_w, card_rect.bottom() - 32.0),
                                        pos2(card_rect.right() - 8.0, card_rect.bottom() - 7.0),
                                    );
                                    let mut au = ui.new_child(UiBuilder::new().max_rect(act_box).layout(Layout::right_to_left(Align::Center)));
                                    if busy_this {
                                        au.spinner();
                                    } else if let Some(l_idx) = local_idx {
                                        let lbl = if is_active_local { t("Активен", "Active") } else { t("Выбрать", "Use") };
                                        let col = Color32::from_rgb(54, 185, 112);
                                        if glass::capsule_button(
                                            &mut au,
                                            card_bd.as_ref(),
                                            Some((Icon::Check, Color32::WHITE)),
                                            lbl,
                                            11.0,
                                            Color32::WHITE,
                                            25.0,
                                            0.0,
                                            !is_active_local,
                                            |h| Glass::tinted_button(col, 0.48, h),
                                        )
                                        .clicked()
                                        {
                                            switch_local = Some(l_idx);
                                            ctrl_hit = true;
                                        }
                                    } else if glass::capsule_button(
                                        &mut au,
                                        card_bd.as_ref(),
                                        Some((Icon::Download, Color32::WHITE)),
                                        t("Взять", "Install"),
                                        11.0,
                                        Color32::WHITE,
                                        25.0,
                                        0.0,
                                        !busy_any,
                                        |h| Glass::tinted_button(cta_col, 0.46, h),
                                    )
                                    .on_hover_text(t("Скачать и сразу применить скин", "Download and apply this skin right away"))
                                    .clicked()
                                    {
                                        install_ws = Some(item.clone());
                                        ctrl_hit = true;
                                    }

                                    let title_r = Rect::from_min_max(
                                        pos2(card_rect.left() + 10.0, card_rect.bottom() - 38.0),
                                        pos2((card_rect.right() - action_w - 14.0).max(card_rect.left() + 80.0), card_rect.bottom() - 7.0),
                                    );
                                    let mut lu = ui.new_child(UiBuilder::new().max_rect(title_r).layout(Layout::top_down(Align::LEFT)));
                                    lu.spacing_mut().item_spacing.y = 1.5;
                                    lu.add(egui::Label::new(RichText::new(&item.name).size(13.0).strong().color(Color32::WHITE)).truncate());
                                    lu.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("{} {}", t("от", "by"), item.author))
                                                    .font(italic_font(10.5))
                                                    .color(Color32::from_white_alpha(185)),
                                            )
                                            .truncate(),
                                        );
                                        if !item.colors.is_empty() {
                                            let (rr, _) = ui.allocate_exact_size(vec2(24.0, 4.5), Sense::hover());
                                            paint_color_ribbon(ui.painter(), rr, &item.colors);
                                        }
                                    });

                                    let h_t = anim::spring_f32(
                                        ctx,
                                        Id::new(("sh_ws_h", &item.id)),
                                        if hovered { 1.0 } else { 0.0 },
                                        Spring::TACTILE,
                                        self.shot.is_some(),
                                    )
                                    .clamp(0.0, 1.0);
                                    if h_t > 0.01 {
                                        ui.painter().rect_filled(
                                            card_rect,
                                            CornerRadius::same(radius),
                                            Color32::from_white_alpha((h_t * 10.0).round() as u8),
                                        );
                                    }
                                    let stroke = if is_active_local {
                                        Stroke::new(1.8, p.accent)
                                    } else {
                                        let col = Color32::from_white_alpha(40).lerp_to_gamma(p.accent.gamma_multiply(0.92), h_t);
                                        Stroke::new(1.0 + 0.55 * h_t, col)
                                    };
                                    ui.painter().rect_stroke(card_rect, radius as f32, stroke, StrokeKind::Inside);

                                    if !ctrl_hit {
                                        if card_resp.double_clicked() {
                                            if let Some(l_idx) = local_idx {
                                                switch_local = Some(l_idx);
                                            } else if !busy_any {
                                                install_ws = Some(item.clone());
                                            }
                                        } else if card_resp.clicked() {
                                            zoom_ws = Some(item.clone());
                                        }
                                    }
                                }
                            });
                            ui.add_space(gap);
                        }
                    }
                }
            });

        for (id, url) in fetch_previews {
            self.ensure_workshop_preview(ctx, &id, &url);
        }
        if let Some(idx) = switch_local {
            if idx < self.cfg.skins.len() {
                self.cfg.active = idx;
                self.sel = None;
                self.drag = None;
            }
        }
        if let Some(idx) = rename_local {
            if idx < self.cfg.skins.len() {
                self.cfg.active = idx;
                self.sel = None;
                self.dialog = Some(Dialog::Rename(self.cfg.skins[idx].name.clone()));
                self.focus_dialog = true;
            }
        }
        if let Some(idx) = delete_local {
            if idx < self.cfg.skins.len() && self.cfg.skins.len() > 1 {
                self.cfg.active = idx;
                self.sel = None;
                self.dialog = Some(Dialog::Delete);
            }
        }
        if let Some(item) = install_ws {
            self.install_workshop_skin(ctx, item);
        }
        if let Some(item) = zoom_ws {
            self.ws.zoom = Some(item);
        }
        if let Some(id) = like_ws {
            self.toggle_favorite(ctx, &id);
        }
    }

    fn update_dialog(&mut self, ctx: &egui::Context) {
        if !self.update_open {
            return;
        }
        let Some(r) = self.release.clone() else {
            self.update_open = false;
            return;
        };
        let busy = !matches!(self.update, Upd::Idle | Upd::Checking(_));
        let (mut install, mut close) = (false, false);
        let modal = egui::Modal::new(Id::new("update")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(format!("{} {}", t("Новая версия", "New version"), r.version));
            ui.label(RichText::new(format!("{} {}", t("Сейчас у тебя", "You have"), update::VERSION)).color(pal().weak));
            ui.add_space(6.0);
            let notes = notes_text(&r.notes);
            if !notes.is_empty() {
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| ui.label(notes));
                ui.add_space(8.0);
            }
            if let Some(e) = &self.update_error {
                ui.label(RichText::new(format!("{}: {e}", t("Не получилось обновить", "The update did not work"))).color(Color32::from_rgb(255, 140, 120)));
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                if busy {
                    ui.spinner();
                    ui.label(if self.update == Upd::Downloading { t("Скачиваю…", "Downloading…") } else { t("Перезапускаю…", "Restarting…") });
                } else {
                    install = ui.add(primary(t("Обновить и перезапустить", "Update and restart"), 0.0)).clicked();
                    close = ui.button(t("Позже", "Later")).clicked();
                }
            });
        });
        if modal.should_close() && !busy {
            close = true;
        }
        if install {
            self.auto_update_attempted = true;
            self.install_update(r, ctx);
        } else if close {
            self.auto_update_attempted = true;
            self.update_open = false;
            self.update_error = None;
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let current = self.skin().name.clone();
        let Some(dialog) = &mut self.dialog else { return };
        let focus = std::mem::take(&mut self.focus_dialog);
        let (mut ok, mut cancel) = (false, false);
        let modal = egui::Modal::new(Id::new("dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            let (title, button) = match dialog {
                Dialog::New(_) => (t("Новый скин", "New skin"), t("Создать", "Create")),
                Dialog::Rename(_) => (t("Переименовать скин", "Rename skin"), t("Готово", "Done")),
                Dialog::Delete => (t("Удалить скин?", "Delete the skin?"), t("Удалить", "Delete")),
            };
            ui.heading(title);
            ui.add_space(6.0);
            match dialog {
                Dialog::New(name) | Dialog::Rename(name) => {
                    let r = ui.add(egui::TextEdit::singleline(name).hint_text(t("Название скина", "Skin name")).desired_width(f32::INFINITY));
                    if focus {
                        r.request_focus();
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        ok = true;
                    }
                }
                Dialog::Delete => {
                    ui.label(if lang::english() {
                        format!("“{current}” goes away with its picture layout. The pictures themselves stay on disk.")
                    } else {
                        format!("«{current}» пропадёт вместе с раскладкой картинок. Сами картинки останутся на диске.")
                    });
                }
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.add(primary(button, 0.0)).clicked() {
                    ok = true;
                }
                if ui.button(t("Отмена", "Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        if modal.should_close() {
            cancel = true;
        }
        if ok {
            match self.dialog.take() {
                Some(Dialog::New(name)) => {
                    let name = self.unique_name(&name);
                    let mut skin = Skin::new(&name);
                    // the colours Live has now, so that switching to the new skin leaves Live be
                    skin.colors = Colors { palette: Vec::new(), from: None, manual: false, ..self.skin().colors.clone() };
                    self.cfg.skins.push(skin);
                    self.cfg.active = self.cfg.skins.len() - 1;
                    self.sel = None;
                }
                Some(Dialog::Rename(name)) => {
                    let name = name.trim().to_string();
                    if !name.is_empty() && name != current {
                        let name = self.unique_name(&name);
                        self.skin_mut().name = name;
                    }
                }
                Some(Dialog::Delete) => {
                    if self.cfg.skins.len() > 1 {
                        self.cfg.skins.remove(self.cfg.active);
                        self.cfg.active = self.cfg.active.min(self.cfg.skins.len() - 1);
                        self.sel = None;
                    }
                }
                None => {}
            }
        } else if cancel {
            self.dialog = None;
        }
    }

    fn workshop_view(&mut self, ctx: &egui::Context) {
        const HEART: Color32 = HEART_COLOR;
        let p = pal();
        let bd = self.screen_backdrop(ctx);
        let blur_tex = self.screen_blur_tex(ctx);
        let mut act = BentoActions::default();
        let mut do_refresh = false;
        let mut do_share = false;
        let mut do_import = false;

        let base_pool: &[WorkshopSkin] = if !self.ws.catalogue.is_empty() {
            &self.ws.catalogue
        } else {
            &self.ws.items
        };
        let total_count = base_pool.len();
        let fav_count = base_pool.iter().filter(|s| self.is_favorite(&s.id)).count();
        let mine_count = base_pool.iter().filter(|s| self.is_owned(&s.id)).count();
        let installed_count = base_pool.iter().filter(|s| self.ws.installed_ids.contains(&s.id)).count();
        let featured_count = base_pool.iter().filter(|s| s.downloads >= 2 || s.likes >= 1).count();
        let color_counts = self.ws.color_counts;
        let size_counts = self.ws.size_counts;

        let visible_indices: Vec<usize> = self
            .ws
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, s)| self.ws_item_matches_scope(s).then_some(i))
            .collect();

        let hero_idx = self
            .ws
            .selected
            .as_deref()
            .and_then(|id| visible_indices.iter().copied().find(|&i| self.ws.items[i].id == id))
            .or_else(|| visible_indices.first().copied());

        // Discover top-downloaded & top-liked badges dynamically across visible items
        let top_dl_id = visible_indices
            .iter()
            .map(|&i| &self.ws.items[i])
            .filter(|s| s.downloads > 0)
            .max_by_key(|s| s.downloads)
            .map(|s| s.id.clone());
        let top_like_id = visible_indices
            .iter()
            .map(|&i| &self.ws.items[i])
            .filter(|s| s.likes > 0 && top_dl_id.as_deref() != Some(s.id.as_str()))
            .max_by_key(|s| s.likes)
            .map(|s| s.id.clone());

        let tag_acc = jewel_accent(p.accent);
        const SIDEBAR_W: f32 = 244.0;
        const COL_GAP: f32 = 14.0;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(9, 9, 13, 86))
                    .inner_margin(Margin { left: 22, right: 22, top: 14, bottom: 12 }),
            )
            .show(ctx, |ui| {
                let full_w = ui.available_width();
                let show_sidebar = self.ws.filter_open && full_w >= 940.0;

                // Top Row aligned directly to the Wallpaper-Engine-style 2-column grid:
                // [ 🔍 Search (244px) ] + 14px + [ 🎚 Filters ] + [ Newest | Popular | Top ] + (collapsed chips) + [ + Share | Import | ↻ ]
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let search_w = if full_w >= 940.0 { SIDEBAR_W } else { 220.0 };
                    let (search_rect, _) = ui.allocate_exact_size(vec2(search_w, 36.0), Sense::hover());
                    glass::paint_surface(ui, bd.as_ref(), search_rect, Glass::navbar());
                    let search_icon_r = Rect::from_center_size(pos2(search_rect.left() + 16.0, search_rect.center().y), vec2(14.0, 14.0));
                    glass::paint_icon(ui.ctx(), ui.painter(), search_icon_r, Icon::Search, Color32::from_white_alpha(180));

                    let inner_search = Rect::from_min_max(
                        pos2(search_rect.left() + 30.0, search_rect.top() + 5.0),
                        pos2(search_rect.right() - 10.0, search_rect.bottom() - 5.0),
                    );
                    let mut su = ui.new_child(UiBuilder::new().max_rect(inner_search).layout(Layout::left_to_right(Align::Center)));
                    let clear_space = if self.ws.query.is_empty() { 0.0 } else { 20.0 };
                    let edit = su.add(
                        egui::TextEdit::singleline(&mut self.ws.query)
                            .frame(false)
                            .hint_text(t("Поиск…", "Search…"))
                            .desired_width((inner_search.width() - clear_space).max(60.0)),
                    );
                    if edit.changed() {
                        self.ws.search_due = Some(Instant::now() + Duration::from_millis(260));
                    }
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.ws.search_due = None;
                        do_refresh = true;
                    }
                    if !self.ws.query.is_empty() {
                        let (cr, cresp) = su.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                        if cresp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        glass::paint_icon(
                            su.ctx(),
                            su.painter(),
                            cr.shrink(3.0),
                            Icon::Close,
                            if cresp.hovered() { Color32::WHITE } else { p.weak },
                        );
                        if cresp.on_hover_text(t("Очистить поиск", "Clear search")).clicked() {
                            self.ws.query.clear();
                            self.ws.search_due = None;
                            do_refresh = true;
                        }
                    }

                    ui.add_space(COL_GAP);
                    ui.spacing_mut().item_spacing.x = 8.0;

                    // Dedicated Wallpaper-Engine-style `[ 🎚 Фильтры / Filters ]` sidebar toggle button
                    let active_filters = self.ws.active_filter_count();
                    let filter_lbl = if active_filters > 0 {
                        format!("{} · {active_filters}", t("Фильтры", "Filters"))
                    } else {
                        t("Фильтры", "Filters").to_string()
                    };
                    let f_open = self.ws.filter_open;
                    if glass::capsule_button(
                        ui,
                        bd.as_ref(),
                        Some((Icon::Sliders, Color32::WHITE)),
                        &filter_lbl,
                        13.0,
                        Color32::WHITE,
                        36.0,
                        0.0,
                        true,
                        |h| {
                            if active_filters > 0 {
                                Glass::tinted_button(tag_acc, 0.48, h)
                            } else if f_open {
                                Glass::navbar_indicator(h)
                            } else {
                                Glass::clear_button(h)
                            }
                        },
                    )
                    .on_hover_text(t("Показать или скрыть боковую панель фильтров", "Toggle the left filter sidebar"))
                    .clicked()
                    {
                        self.ws.filter_open = !self.ws.filter_open;
                    }

                    // Authentic dark-crystal spring-gliding `<lg-navbar>` Sort Dock (`Newest | Popular | Top | ♥ Saved`)
                    let fav_text = if fav_count > 0 {
                        format!("{} · {fav_count}", t("Избранное", "Saved"))
                    } else {
                        t("Избранное", "Saved").to_string()
                    };
                    let sort_tabs = [
                        NavTab { label: t("Новые", "Newest"), icon: None, active_tint: None, hover_tip: None },
                        NavTab { label: t("Популярные", "Popular"), icon: None, active_tint: None, hover_tip: None },
                        NavTab { label: t("Топ", "Top"), icon: None, active_tint: None, hover_tip: None },
                        NavTab {
                            label: fav_text.as_str(),
                            icon: Some((Icon::Heart { filled: true }, HEART_COLOR)),
                            active_tint: Some(HEART_COLOR),
                            hover_tip: None,
                        },
                    ];
                    let active_sort_tab = if self.ws.only_favorites {
                        3
                    } else {
                        match self.ws.sort {
                            workshop::Sort::New => 0,
                            workshop::Sort::Popular => 1,
                            workshop::Sort::Liked => 2,
                        }
                    };
                    if let Some(idx) = glass::sliding_navbar(
                        ui,
                        Id::new("ws_sort_dock"),
                        bd.as_ref(),
                        &sort_tabs,
                        active_sort_tab,
                        36.0,
                        13.0,
                        self.shot.is_some(),
                    ) {
                        match idx {
                            0..=2 => {
                                let target = match idx {
                                    0 => workshop::Sort::New,
                                    1 => workshop::Sort::Popular,
                                    _ => workshop::Sort::Liked,
                                };
                                let need_fetch = self.ws.sort != target;
                                self.ws.only_favorites = false;
                                self.ws.sort = target;
                                if need_fetch {
                                    do_refresh = true;
                                }
                            }
                            _ => {
                                self.ws.only_favorites = !self.ws.only_favorites;
                            }
                        }
                    }

                    // When the left sidebar is collapsed, surface active filters as compact removable chips
                    if !show_sidebar && active_filters > 0 {
                        let mut remove_inc: Option<String> = None;
                        for tag_key in self.ws.included_tags.iter().take(2) {
                            let chip = format!("#{tag_key}  ×");
                            if glass::capsule_button(
                                ui,
                                bd.as_ref(),
                                None,
                                &chip,
                                12.0,
                                Color32::WHITE,
                                30.0,
                                0.0,
                                true,
                                |h| Glass::tinted_button(tag_acc, 0.44, h),
                            )
                            .clicked()
                            {
                                remove_inc = Some(tag_key.clone());
                            }
                        }
                        if let Some(k) = remove_inc {
                            self.ws.included_tags.remove(&k);
                        }
                        if glass::capsule_button(
                            ui,
                            bd.as_ref(),
                            Some((Icon::Refresh, Color32::WHITE)),
                            t("Сбросить", "Reset"),
                            12.0,
                            Color32::WHITE,
                            30.0,
                            0.0,
                            true,
                            Glass::clear_button,
                        )
                        .clicked()
                        {
                            self.ws.reset_filters();
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if glass::capsule_button(
                            ui,
                            bd.as_ref(),
                            Some((Icon::Refresh, if self.ws.loading { p.weak } else { Color32::WHITE })),
                            "",
                            13.0,
                            Color32::WHITE,
                            36.0,
                            36.0,
                            !self.ws.loading,
                            Glass::clear_button,
                        )
                        .on_hover_text(t("Обновить каталог", "Refresh catalogue"))
                        .clicked()
                        {
                            do_refresh = true;
                        }
                        if glass::capsule_button(
                            ui,
                            bd.as_ref(),
                            Some((Icon::Upload, Color32::WHITE)),
                            t("Импорт .skinlab", "Import .skinlab"),
                            12.5,
                            Color32::WHITE,
                            36.0,
                            0.0,
                            true,
                            Glass::clear_button,
                        )
                        .clicked()
                        {
                            do_import = true;
                        }
                        if glass::capsule_button(
                            ui,
                            bd.as_ref(),
                            Some((Icon::Plus, Color32::WHITE)),
                            t("Поделиться скином", "Share skin"),
                            12.5,
                            Color32::WHITE,
                            36.0,
                            0.0,
                            true,
                            |h| Glass::tinted_button(tag_acc, 0.48, h),
                        )
                        .clicked()
                        {
                            do_share = true;
                        }
                        if self.ws.loading {
                            ui.spinner();
                        }
                    });
                });

                if let Some(err) = &self.ws.error {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{}: {err}", t("Не получилось загрузить Мастерскую", "Could not load Workshop")))
                                .color(Color32::from_rgb(255, 140, 120)),
                        );
                        if ui.button(t("Повторить", "Retry")).clicked() {
                            do_refresh = true;
                        }
                    });
                }

                ui.add_space(12.0);
                let avail_h = ui.available_height();

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = COL_GAP;

                    // LEFT COLUMN: Wallpaper-Engine-style Docked Frosted Liquid Glass Filter Sidebar
                    if show_sidebar {
                        let (sb_rect, _) = ui.allocate_exact_size(vec2(SIDEBAR_W, avail_h), Sense::hover());
                        glass::paint_frosted_panel(ui.painter(), blur_tex, sb_rect, 15, 162, 118);
                        let mut sbu = ui.new_child(
                            UiBuilder::new()
                                .max_rect(sb_rect.shrink2(vec2(12.0, 12.0)))
                                .layout(Layout::top_down(Align::LEFT)),
                        );
                        self.paint_ws_filter_sidebar(
                            &mut sbu,
                            bd.as_ref(),
                            visible_indices.len(),
                            total_count,
                            [featured_count, fav_count, installed_count, mine_count],
                            &color_counts,
                            &size_counts,
                            tag_acc,
                        );
                    }

                    // RIGHT COLUMN: Full-Bleed Bento Gallery
                    let gallery_w = ui.available_width().max(480.0);
                    ui.allocate_ui_with_layout(vec2(gallery_w, avail_h), Layout::top_down(Align::LEFT), |ui| {
                        let mut scroll = egui::ScrollArea::vertical().id_salt("ws_bento_scroll").auto_shrink([false, false]);
                        if std::mem::take(&mut self.ws.scroll_top) {
                            scroll = scroll.vertical_scroll_offset(0.0);
                        }
                        scroll.show(ui, |ui| {
                            if self.ws.loading && self.ws.items.is_empty() {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(160.0);
                                    ui.spinner();
                                    ui.add_space(10.0);
                                    ui.label(RichText::new(t("Загружаю Мастерскую…", "Loading Workshop…")).color(p.weak));
                                });
                                return;
                            }
                            let Some(hero) = hero_idx.and_then(|i| self.ws.items.get(i)) else {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(140.0);
                                    ui.label(
                                        RichText::new(if self.ws.only_favorites { "♥" } else { "✦" })
                                            .size(38.0)
                                            .color(if self.ws.only_favorites { HEART } else { p.accent }),
                                    );
                                    ui.add_space(10.0);
                                    let has_filters = self.ws.active_filter_count() > 0 || !self.ws.query.trim().is_empty();
                                    let msg = if self.ws.only_favorites && self.ws.active_filter_count() == 1 {
                                        t("В избранном пока пусто — нажми ♥ на скинах, которые нравятся", "No saved skins yet — click ♥ on skins you like")
                                    } else if has_filters {
                                        t("По выбранным фильтрам ничего не нашлось.", "No skins match the active filters.")
                                    } else {
                                        t("В Мастерской пока пусто — поделись своим скином первым!", "The Workshop is empty so far — share the first skin!")
                                    };
                                    ui.label(RichText::new(msg).size(15.5).color(p.weak));
                                    ui.add_space(14.0);
                                    if has_filters {
                                        if glass::capsule_button(
                                            ui,
                                            bd.as_ref(),
                                            Some((Icon::Refresh, Color32::WHITE)),
                                            t("Сбросить фильтры", "Reset filters"),
                                            13.0,
                                            Color32::WHITE,
                                            36.0,
                                            168.0,
                                            true,
                                            |h| Glass::tinted_button(tag_acc, 0.48, h),
                                        )
                                        .clicked()
                                        {
                                            self.ws.reset_filters();
                                            if !self.ws.query.trim().is_empty() {
                                                self.ws.query.clear();
                                                self.ws.search_due = None;
                                                do_refresh = true;
                                            }
                                        }
                                    } else if ui.add(primary(t("✦ Поделиться скином", "✦ Share my skin"), 34.0)).clicked() {
                                        do_share = true;
                                    }
                                });
                                return;
                            };

                            let others: Vec<&WorkshopSkin> = visible_indices
                                .iter()
                                .filter_map(|&i| self.ws.items.get(i))
                                .filter(|s| s.id != hero.id)
                                .collect();
                            let gap = COL_GAP;
                            let aspect = 2.40_f32;
                            let avail_w = (ui.available_width() - 4.0).max(480.0);
                            let right_cols: usize = if avail_w >= 2100.0 && others.len() >= 5 {
                                2
                            } else if avail_w >= 880.0 && !others.is_empty() {
                                1
                            } else {
                                0
                            };
                            let stack_n = others.len().min(right_cols * 2);
                            let right_stack = &others[..stack_n];
                            let bottom_grid = &others[stack_n..];
                            let (hero_w, col_w) = if right_cols == 0 {
                                (avail_w, 0.0)
                            } else {
                                let cw = ((avail_w - (aspect + right_cols as f32) * gap) / (2 + right_cols) as f32)
                                    .floor()
                                    .max(220.0);
                                let hw = (avail_w - cw * right_cols as f32 - gap * right_cols as f32)
                                    .floor()
                                    .max(320.0);
                                (hw, cw)
                            };
                            let ideal_hero_h = if right_cols > 0 {
                                2.0 * (col_w / aspect).round() + gap
                            } else {
                                (hero_w / aspect).round()
                            };
                            let max_hero_h = if bottom_grid.is_empty() {
                                (avail_h - 12.0).clamp(360.0, 720.0)
                            } else {
                                (avail_h * 0.66).clamp(340.0, 650.0)
                            };
                            let hero_h = ideal_hero_h.clamp(310.0, max_hero_h).round();

                            // TOP BENTO ROW: Proportional Hero + 1–2 right columns of stacked widescreen cards
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                self.paint_bento_hero(ui, hero, vec2(hero_w, hero_h), &mut act);

                                if right_cols > 0 {
                                    let card_h = ((hero_h - gap) / 2.0).floor();
                                    let second_h = hero_h - gap - card_h;
                                    for col in 0..right_cols {
                                        let top_idx = col * 2;
                                        let bot_idx = col * 2 + 1;
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = gap;
                                            if let Some(item) = right_stack.get(top_idx) {
                                                let badge = if top_dl_id.as_deref() == Some(item.id.as_str()) {
                                                    Some((Icon::Star, t("ТОП СКАЧИВАНИЙ", "TOP DOWNLOADS")))
                                                } else if top_like_id.as_deref() == Some(item.id.as_str()) {
                                                    Some((Icon::Heart { filled: true }, t("ПОПУЛЯРНО СЕЙЧАС", "TRENDING NOW")))
                                                } else {
                                                    None
                                                };
                                                self.paint_bento_card(ui, item, vec2(col_w, card_h), badge, false, &mut act);
                                            }
                                            if let Some(item) = right_stack.get(bot_idx) {
                                                let badge = if top_dl_id.as_deref() == Some(item.id.as_str()) {
                                                    Some((Icon::Star, t("ТОП СКАЧИВАНИЙ", "TOP DOWNLOADS")))
                                                } else if top_like_id.as_deref() == Some(item.id.as_str()) {
                                                    Some((Icon::Heart { filled: true }, t("ПОПУЛЯРНО СЕЙЧАС", "TRENDING NOW")))
                                                } else {
                                                    None
                                                };
                                                self.paint_bento_card(ui, item, vec2(col_w, second_h), badge, false, &mut act);
                                            } else if col + 1 == right_cols {
                                                self.paint_community_share_tile(ui, blur_tex, vec2(col_w, second_h), &mut do_share);
                                            }
                                        });
                                    }
                                }
                            });

                            // BOTTOM FULL-WIDTH BENTO POSTER GRID (2–4 responsive columns, edge-to-edge balanced!)
                            if !bottom_grid.is_empty() {
                                ui.add_space(gap);
                                let max_cols = ((avail_w + gap) / 540.0).floor().clamp(2.0, 4.0) as usize;
                                let total_slots = bottom_grid.len();
                                let cols = if total_slots < max_cols {
                                    (total_slots + 1).clamp(2, max_cols)
                                } else {
                                    max_cols
                                };
                                let show_share_tile = !total_slots.is_multiple_of(cols);
                                let card_w = ((avail_w - gap * (cols - 1) as f32) / cols as f32).floor().max(240.0);
                                let card_h = (card_w / aspect).round().clamp(168.0, 360.0);

                                let total_with_tile = total_slots + usize::from(show_share_tile);
                                let rows = total_with_tile.div_ceil(cols);
                                let view_clip = ui.clip_rect();
                                let draw_clip = view_clip.expand(40.0);
                                let prefetch_clip = view_clip.expand(520.0);
                                for r_idx in 0..rows {
                                    let row_rect = Rect::from_min_size(ui.cursor().min, vec2(avail_w, card_h));
                                    if !row_rect.intersects(draw_clip) {
                                        if row_rect.intersects(prefetch_clip) {
                                            for c_idx in 0..cols {
                                                let idx = r_idx * cols + c_idx;
                                                if let Some(item) = bottom_grid.get(idx) {
                                                    if !self.ws.previews.contains_key(&item.id) {
                                                        act.fetch_previews.push((item.id.clone(), item.preview_url.clone()));
                                                    }
                                                }
                                            }
                                        }
                                        ui.allocate_space(vec2(avail_w, card_h));
                                        ui.add_space(gap);
                                        continue;
                                    }
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = gap;
                                        for c_idx in 0..cols {
                                            let idx = r_idx * cols + c_idx;
                                            if let Some(item) = bottom_grid.get(idx) {
                                                let badge = if top_dl_id.as_deref() == Some(item.id.as_str()) {
                                                    Some((Icon::Star, t("ТОП СКАЧИВАНИЙ", "TOP DOWNLOADS")))
                                                } else if top_like_id.as_deref() == Some(item.id.as_str()) {
                                                    Some((Icon::Heart { filled: true }, t("ПОПУЛЯРНО СЕЙЧАС", "TRENDING NOW")))
                                                } else {
                                                    None
                                                };
                                                self.paint_bento_card(ui, item, vec2(card_w, card_h), badge, true, &mut act);
                                            } else if show_share_tile && idx == total_slots {
                                                self.paint_community_share_tile(ui, blur_tex, vec2(card_w, card_h), &mut do_share);
                                            }
                                        }
                                    });
                                    ui.add_space(gap);
                                }
                            }

                            if let Some((msg, at)) = &self.toast {
                                if at.elapsed() < Duration::from_secs(6) {
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(msg.as_str()).color(p.accent2));
                                }
                            }
                        });
                    });
                });
            });

        for (id, url) in act.fetch_previews {
            self.ensure_workshop_preview(ctx, &id, &url);
        }
        if let Some((id, scroll_top)) = act.select {
            self.ws.selected = Some(id);
            if scroll_top {
                self.ws.scroll_top = true;
            }
        }
        if let Some(id) = act.toggle_like {
            self.toggle_favorite(ctx, &id);
        }
        if let Some(tag) = act.tag_click {
            if tag.is_empty() {
                self.ws.included_tags.clear();
            } else {
                let key = tag.to_lowercase();
                self.ws.excluded_tags.remove(&key);
                if !self.ws.included_tags.remove(&key) {
                    self.ws.included_tags.insert(key);
                }
            }
        }
        if do_refresh {
            self.refresh_workshop(ctx);
        }
        if do_share {
            self.open_share();
        }
        if do_import {
            self.import_skin_dialog();
        }
        if let Some(item) = act.install {
            self.install_workshop_skin(ctx, item);
        }
        if let Some(item) = act.zoom {
            self.ws.zoom = Some(item);
        }
        if let Some(item) = act.edit {
            self.ws.edit = Some(EditDraft {
                skin_id: item.id,
                name: item.name,
                description: item.description,
                tags: item.tags,
                submitting: false,
                error: None,
            });
        }
        if let Some((skin_id, skin_name)) = act.delete {
            self.ws.delete = Some(DeleteDraft { skin_id, skin_name, submitting: false, error: None });
        }
        if let Some((skin_id, skin_name)) = act.report {
            self.ws.report = Some(ReportDraft { skin_id, skin_name, reason: String::new(), submitting: false, error: None });
        }
    }

    fn workshop_zoom_modal(&mut self, ctx: &egui::Context) {
        let Some(item) = self.ws.zoom.clone() else { return };
        let p = pal();
        let bd = self.screen_backdrop(ctx);
        let screen = ctx.screen_rect();
        let mut close_zoom = false;
        let mut install_zoom = false;
        let z_w = (screen.width() - 140.0).clamp(580.0, 1020.0);
        let zmodal = egui::Modal::new(Id::new("workshop_zoom"))
            .frame(
                egui::Frame::new()
                    .fill(p.window)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(16.0)
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.set_width(z_w);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&item.name).size(19.0).strong().color(p.title));
                    ui.label(RichText::new(format!("{} {}", t("от", "by"), item.author)).color(p.accent));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon(ui, "✕", t("Закрыть", "Close")).clicked() {
                            close_zoom = true;
                        }
                    });
                });
                ui.add_space(10.0);
                if let Some(tex) = self.ws_preview_tex(&item.id) {
                    let sz = tex.size();
                    let h = (z_w * sz[1] as f32 / sz[0].max(1) as f32).min(screen.height() - 250.0);
                    let w = h * sz[0] as f32 / sz[1].max(1) as f32;
                    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                    paint_rounded_image(ui, r, tex, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), CornerRadius::same(10));
                    ui.painter().rect_stroke(r, 10.0, Stroke::new(1.0, p.line), StrokeKind::Outside);
                }
                if !item.description.is_empty() {
                    ui.add_space(10.0);
                    ui.label(RichText::new(&item.description).color(p.text));
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let z_acc = cta_accent_for_skin(&item, p.accent);
                    if glass::capsule_button(
                        ui,
                        bd.as_ref(),
                        Some((Icon::Download, Color32::WHITE)),
                        t("Установить скин", "Install skin"),
                        13.0,
                        Color32::WHITE,
                        34.0,
                        164.0,
                        self.ws.installing.is_none(),
                        |h| Glass::tinted_button(z_acc, 0.52, h),
                    )
                    .clicked()
                    {
                        install_zoom = true;
                    }
                    if glass::capsule_button(
                        ui,
                        bd.as_ref(),
                        None,
                        t("Закрыть", "Close"),
                        13.0,
                        Color32::WHITE,
                        34.0,
                        0.0,
                        true,
                        Glass::clear_button,
                    )
                    .clicked()
                    {
                        close_zoom = true;
                    }
                });
            });
        if install_zoom {
            self.ws.zoom = None;
            self.install_workshop_skin(ctx, item);
        } else if close_zoom || zmodal.should_close() {
            self.ws.zoom = None;
        }
    }

    fn paint_community_share_tile(
        &self,
        ui: &mut egui::Ui,
        blur_tex: Option<(egui::TextureId, Rect)>,
        size: egui::Vec2,
        do_share: &mut bool,
    ) {
        let p = pal();
        let (cta_rect, cta_resp) = ui.allocate_exact_size(size, Sense::click());
        let hovered = cta_resp.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        glass::paint_frosted_panel(ui.painter(), blur_tex, cta_rect, 15, 152, 115);
        if hovered {
            ui.painter().rect_stroke(cta_rect, 15.0, Stroke::new(1.2, p.accent), StrokeKind::Inside);
        }
        let pad = 20.0;
        ui.painter().text(
            pos2(cta_rect.left() + pad, cta_rect.top() + pad),
            egui::Align2::LEFT_TOP,
            t("01 — СООБЩЕСТВО", "01 — COMMUNITY"),
            mono_font(11.0),
            p.weak,
        );
        let rule_y = cta_rect.top() + pad + 24.0;
        ui.painter().line_segment(
            [pos2(cta_rect.left() + pad, rule_y), pos2(cta_rect.right() - pad, rule_y)],
            Stroke::new(1.0, p.line),
        );
        ui.painter().text(
            pos2(cta_rect.left() + pad, cta_rect.bottom() - pad - 26.0),
            egui::Align2::LEFT_BOTTOM,
            t("Поделиться своим скином", "Share your skin"),
            FontId::proportional(20.0),
            p.title,
        );
        ui.painter().text(
            pos2(cta_rect.left() + pad, cta_rect.bottom() - pad),
            egui::Align2::LEFT_BOTTOM,
            t("Выложи пресет в Мастерскую для всех", "Publish your preset to the Workshop"),
            italic_font(12.5),
            p.weak,
        );
        ui.painter().text(
            pos2(cta_rect.right() - pad, cta_rect.bottom() - pad - 2.0),
            egui::Align2::RIGHT_BOTTOM,
            "→",
            FontId::proportional(20.0),
            if hovered { p.accent } else { p.text },
        );
        if cta_resp.clicked() {
            *do_share = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_ws_filter_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        bd: Option<&glass::Backdrop>,
        shown_count: usize,
        total_count: usize,
        scope_counts: [usize; 4],
        color_counts: &[usize; 7],
        size_counts: &[usize; 3],
        accent: Color32,
    ) {
        let p = pal();
        let full_w = ui.available_width();
        let active_n = self.ws.active_filter_count();
        let has_any = active_n > 0 || !self.ws.query.trim().is_empty();

        // 1. Wallpaper-Engine-style full-width `[ ↻ Сбросить фильтры / Reset filters ]` top button
        if glass::capsule_button(
            ui,
            bd,
            Some((Icon::Refresh, if has_any { Color32::WHITE } else { Color32::from_white_alpha(150) })),
            t("Сбросить фильтры", "Reset filters"),
            12.5,
            if has_any { Color32::WHITE } else { Color32::from_white_alpha(165) },
            32.0,
            full_w,
            has_any,
            |h| {
                if has_any {
                    Glass::tinted_button(accent, 0.46, h)
                } else {
                    Glass::navbar()
                }
            },
        )
        .clicked()
        {
            self.ws.reset_filters();
            self.ws.query.clear();
            self.ws.search_due = None;
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let summary = if lang::english() {
                format!("Showing {shown_count} of {total_count}")
            } else {
                format!("Показано {shown_count} из {total_count}")
            };
            ui.label(RichText::new(summary).font(mono_font(10.8)).color(p.weak));
        });
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("ws_filter_sidebar_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;

                // 2. Framed `"Показать только:"` (`"Show only:"`) recessed dark-glass group box
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(6, 6, 11, 145))
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)))
                    .corner_radius(10.0)
                    .inner_margin(Margin::symmetric(8, 8))
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width()).max(80.0));
                        ui.label(
                            RichText::new(t("Показать только:", "Show only:"))
                                .size(11.5)
                                .color(Color32::from_white_alpha(155)),
                        );
                        ui.add_space(4.0);
                        let [featured_c, fav_c, inst_c, mine_c] = scope_counts;
                        if ws_checkbox_row(
                            ui,
                            i8::from(self.ws.only_featured),
                            accent,
                            Some((Icon::Star, Color32::from_rgb(250, 204, 84))),
                            None,
                            t("Рекомендованные", "Featured & Top"),
                            Some(featured_c),
                            None,
                        )
                        .0
                        {
                            self.ws.only_featured = !self.ws.only_featured;
                        }
                        if ws_checkbox_row(
                            ui,
                            i8::from(self.ws.only_favorites),
                            HEART_COLOR,
                            Some((Icon::Heart { filled: true }, HEART_COLOR)),
                            None,
                            t("В избранном", "Saved"),
                            Some(fav_c),
                            None,
                        )
                        .0
                        {
                            self.ws.only_favorites = !self.ws.only_favorites;
                        }
                        if ws_checkbox_row(
                            ui,
                            i8::from(self.ws.only_installed),
                            accent,
                            Some((Icon::Check, Color32::from_rgb(78, 224, 130))),
                            None,
                            t("Установленные", "Installed"),
                            Some(inst_c),
                            None,
                        )
                        .0
                        {
                            self.ws.only_installed = !self.ws.only_installed;
                        }
                        if ws_checkbox_row(
                            ui,
                            i8::from(self.ws.only_mine),
                            accent,
                            Some((Icon::Sparkle, Color32::from_white_alpha(220))),
                            None,
                            t("Мои скины", "My skins"),
                            Some(mine_c),
                            None,
                        )
                        .0
                        {
                            self.ws.only_mine = !self.ws.only_mine;
                        }
                    });

                ui.add_space(8.0);
                let div = |ui: &mut egui::Ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                    ui.painter().line_segment(
                        [pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)],
                        Stroke::new(1.0, Color32::from_white_alpha(20)),
                    );
                };
                div(ui);
                ui.add_space(4.0);

                // 3. Collapsible `"▾ Цветовая гамма"` (`"Colour palette"`)
                ws_accordion_header(
                    ui,
                    &mut self.ws.sec_colors_open,
                    t("Цветовая гамма", "Colour palette"),
                    self.ws.color_filters.len(),
                    accent,
                );
                if self.ws.sec_colors_open {
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let all_l = ui.add(
                            egui::Label::new(RichText::new(t("Все", "All")).size(11.5).color(Color32::from_white_alpha(170)))
                                .sense(Sense::click()),
                        );
                        if all_l.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if all_l.clicked() {
                            self.ws.color_filters = ALL_COLOR_BUCKETS.into_iter().collect();
                        }
                        let none_l = ui.add(
                            egui::Label::new(RichText::new(t("Ничего", "Clear")).size(11.5).color(Color32::from_white_alpha(170)))
                                .sense(Sense::click()),
                        );
                        if none_l.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if none_l.clicked() {
                            self.ws.color_filters.clear();
                        }
                    });
                    ui.add_space(2.0);
                    for (idx, &bucket) in ALL_COLOR_BUCKETS.iter().enumerate() {
                        let on = self.ws.color_filters.contains(&bucket);
                        if ws_checkbox_row(
                            ui,
                            i8::from(on),
                            accent,
                            None,
                            Some(bucket.swatch()),
                            bucket.label(),
                            Some(color_counts[idx]),
                            None,
                        )
                        .0
                        {
                            if on {
                                self.ws.color_filters.remove(&bucket);
                            } else {
                                self.ws.color_filters.insert(bucket);
                            }
                        }
                    }
                    ui.add_space(4.0);
                }

                div(ui);
                ui.add_space(4.0);

                // 4. Collapsible `"▾ Жанр и теги"` (`"Tags & Genre"`) — Wallpaper Engine style!
                let active_tags_n = self.ws.included_tags.len() + self.ws.excluded_tags.len();
                ws_accordion_header(
                    ui,
                    &mut self.ws.sec_tags_open,
                    t("Жанр и теги", "Tags & Genre"),
                    active_tags_n,
                    accent,
                );
                if self.ws.sec_tags_open {
                    let tags = self.ws.quick_tags.clone();
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let all_l = ui.add(
                            egui::Label::new(RichText::new(t("Все", "All")).size(11.5).color(Color32::from_white_alpha(175)))
                                .sense(Sense::click()),
                        );
                        if all_l.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if all_l.clicked() {
                            self.ws.excluded_tags.clear();
                            self.ws.included_tags = tags.iter().map(|(t_name, _)| t_name.to_lowercase()).collect();
                        }
                        let none_l = ui.add(
                            egui::Label::new(RichText::new(t("Ничего", "Clear")).size(11.5).color(Color32::from_white_alpha(175)))
                                .sense(Sense::click()),
                        );
                        if none_l.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if none_l.clicked() {
                            self.ws.included_tags.clear();
                            self.ws.excluded_tags.clear();
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mode_lbl = if self.ws.match_all_tags {
                                t("И (все)", "ALL")
                            } else {
                                t("ИЛИ", "ANY")
                            };
                            let mr = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(mode_lbl)
                                            .font(mono_font(10.5))
                                            .color(if self.ws.match_all_tags { Color32::WHITE } else { p.weak }),
                                    )
                                    .sense(Sense::click()),
                                )
                                .on_hover_text(t(
                                    "Переключить режим совпадения тегов: любой выбранный (ИЛИ) / все выбранные (И)",
                                    "Toggle tag matching: match ANY checked tag vs match ALL checked tags",
                                ));
                            if mr.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if mr.clicked() {
                                self.ws.match_all_tags = !self.ws.match_all_tags;
                            }
                        });
                    });

                    if tags.len() > 7 {
                        ui.add_space(4.0);
                        let (tf_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                        ui.painter().rect_filled(tf_rect, 7.0, Color32::from_rgba_unmultiplied(6, 6, 11, 165));
                        ui.painter().rect_stroke(
                            tf_rect,
                            7.0,
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 32)),
                            StrokeKind::Inside,
                        );
                        let ic_r = Rect::from_center_size(pos2(tf_rect.left() + 12.0, tf_rect.center().y), vec2(11.0, 11.0));
                        glass::paint_icon(ui.ctx(), ui.painter(), ic_r, Icon::Search, Color32::from_white_alpha(135));
                        let inner_tf = Rect::from_min_max(pos2(tf_rect.left() + 23.0, tf_rect.top() + 3.0), pos2(tf_rect.right() - 6.0, tf_rect.bottom() - 3.0));
                        let mut tfu = ui.new_child(UiBuilder::new().max_rect(inner_tf).layout(Layout::left_to_right(Align::Center)));
                        tfu.add(
                            egui::TextEdit::singleline(&mut self.ws.tag_search)
                                .frame(false)
                                .font(FontId::proportional(11.5))
                                .hint_text(t("Найти тег…", "Filter tags…"))
                                .desired_width(inner_tf.width()),
                        );
                    }

                    ui.add_space(3.0);
                    let needle = self.ws.tag_search.trim().to_lowercase();
                    let tip = t("ЛКМ — включить · ПКМ — исключить", "Left-click to include · Right-click to exclude");
                    for (tag_name, cnt) in tags {
                        let key = tag_name.to_lowercase();
                        if !needle.is_empty() && !key.contains(&needle) {
                            continue;
                        }
                        let state = if self.ws.included_tags.contains(&key) {
                            1
                        } else if self.ws.excluded_tags.contains(&key) {
                            -1
                        } else {
                            0
                        };
                        let (l_click, r_click) = ws_checkbox_row(ui, state, accent, None, None, &tag_name, Some(cnt), Some(tip));
                        if l_click {
                            self.ws.excluded_tags.remove(&key);
                            if state == 1 {
                                self.ws.included_tags.remove(&key);
                            } else {
                                self.ws.included_tags.insert(key);
                            }
                        } else if r_click {
                            self.ws.included_tags.remove(&key);
                            if state == -1 {
                                self.ws.excluded_tags.remove(&key);
                            } else {
                                self.ws.excluded_tags.insert(key);
                            }
                        }
                    }
                    ui.add_space(4.0);
                }

                div(ui);
                ui.add_space(4.0);

                // 5. Collapsible `"▸ Размер пакета"` (`"Package size"`)
                ws_accordion_header(
                    ui,
                    &mut self.ws.sec_size_open,
                    t("Размер скина", "Package size"),
                    self.ws.size_filters.len(),
                    accent,
                );
                if self.ws.sec_size_open {
                    for (idx, (b, lbl)) in [
                        (SizeBucket::Small, t("Лёгкие (< 1 МБ)", "Light (< 1 MB)")),
                        (SizeBucket::Medium, t("Средние (1–3 МБ)", "Medium (1–3 MB)")),
                        (SizeBucket::Large, t("Крупные (> 3 МБ)", "Large (> 3 MB)")),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let on = self.ws.size_filters.contains(&b);
                        if ws_checkbox_row(ui, i8::from(on), accent, None, None, lbl, Some(size_counts[idx]), None).0 {
                            if on {
                                self.ws.size_filters.remove(&b);
                            } else {
                                self.ws.size_filters.insert(b);
                            }
                        }
                    }
                }
            });
    }

    fn paint_bento_hero(&self, ui: &mut egui::Ui, item: &WorkshopSkin, size: egui::Vec2, act: &mut BentoActions) {
        let p = pal();
        let radius = 18u8;
        let liked = self.is_favorite(&item.id);
        let (rect, art_resp) = ui.allocate_exact_size(size, Sense::click());
        let view_clip = ui.clip_rect();
        if rect.intersects(view_clip.expand(520.0)) && !self.ws.previews.contains_key(&item.id) {
            act.fetch_previews.push((item.id.clone(), item.preview_url.clone()));
        }
        if !rect.intersects(view_clip.expand(40.0)) {
            return;
        }
        let card_hovered = ui.rect_contains_pointer(rect);

        // Ambient floating elevation shadow beneath the full-bleed Hero skin poster
        ui.painter().add(
            egui::Shadow { offset: [0, 14], blur: 34, spread: 0, color: Color32::from_black_alpha(140) }
                .as_shape(rect, CornerRadius::same(radius)),
        );

        // 1. Full-bleed edge-to-edge uncropped skin preview (ZERO top bar, ZERO bottom bar!)
        let card_bd: Option<glass::Backdrop> = match self.ws_preview_source(&item.id) {
            Some((tex, key, rgb)) => {
                let fitted = paint_skin_card_preview(ui, rect, tex, radius);
                Some(glass::Backdrop { key, img: Arc::clone(rgb), bounds: fitted })
            }
            None => {
                ui.painter().rect_filled(rect, CornerRadius::same(radius), Color32::from_rgb(9, 9, 13));
                glass::paint_icon(
                    ui.ctx(),
                    ui.painter(),
                    Rect::from_center_size(rect.center(), vec2(28.0, 28.0)),
                    Icon::Sparkle,
                    p.weak,
                );
                None
            }
        };

        let actions_w = 336.0_f32.min(rect.width() * 0.44);
        let left_w = (rect.width() - 36.0 - actions_w - 22.0).max(200.0);
        // Localized bottom-left scrim ONLY behind the title/description — bottom-right buttons sit over 100% bright skin pixels!
        glass::paint_title_scrim(ui.painter(), rect, radius, left_w + 76.0, 138.0, 188);

        let mut ctrl_hit = false;
        let cta_col = cta_accent_for_skin(item, p.accent);

        // 2. Top-left floating `<lg-button>` badges directly over the refracted artwork
        let owned = self.is_owned(&item.id);
        let (badge_icon, badge_text, badge_style) = if owned {
            (Icon::Sparkle, t("МОЙ СКИН", "MY SKIN"), Glass::clear_button(false))
        } else if liked {
            (Icon::Heart { filled: true }, t("В ИЗБРАННОМ", "FAVOURITED"), Glass::tinted_button(HEART_COLOR, 0.48, false))
        } else {
            (Icon::Star, t("ВЫБРАННЫЙ СКИН", "FEATURED SKIN"), Glass::clear_button(false))
        };
        let badge_r = glass::paint_badge(
            ui,
            card_bd.as_ref(),
            rect.min + vec2(14.0, 14.0),
            Some((badge_icon, Color32::WHITE)),
            badge_text,
            11.5,
            Color32::WHITE,
            28.0,
            badge_style,
        );
        glass::paint_badge(
            ui,
            card_bd.as_ref(),
            pos2(badge_r.right() + 8.0, badge_r.top()),
            None,
            &format_bytes(item.size),
            11.5,
            Color32::from_white_alpha(236),
            28.0,
            Glass::clear_button(false),
        );

        // 3. Top-right floating `<lg-button>` capsules directly over the refracted artwork
        let tr_w = (rect.width() - 280.0).clamp(240.0, 480.0);
        let tr_rect = Rect::from_min_max(pos2(rect.right() - tr_w - 14.0, rect.top() + 13.0), pos2(rect.right() - 14.0, rect.top() + 43.0));
        let mut tru = ui.new_child(UiBuilder::new().max_rect(tr_rect).layout(Layout::right_to_left(Align::Center)));
        tru.spacing_mut().item_spacing.x = 8.0;
        let zr = glass::capsule_button(
            &mut tru,
            card_bd.as_ref(),
            Some((Icon::Expand, Color32::WHITE)),
            t("Во весь экран", "Fullscreen"),
            12.0,
            Color32::WHITE,
            30.0,
            0.0,
            true,
            Glass::clear_button,
        );
        if zr.clicked() {
            act.zoom = Some(item.clone());
            ctrl_hit = true;
        }
        if owned {
            if glass::capsule_button(
                &mut tru,
                card_bd.as_ref(),
                Some((Icon::Trash, Color32::WHITE)),
                t("Удалить", "Delete"),
                12.0,
                Color32::WHITE,
                30.0,
                0.0,
                true,
                |h| Glass::tinted_button(Color32::from_rgb(220, 48, 76), 0.46, h),
            )
            .on_hover_text(t("Удалить свой скин из Мастерской", "Delete your skin from the Workshop"))
            .clicked()
            {
                act.delete = Some((item.id.clone(), item.name.clone()));
                ctrl_hit = true;
            }
            if glass::capsule_button(
                &mut tru,
                card_bd.as_ref(),
                Some((Icon::Edit, Color32::WHITE)),
                t("Изменить", "Edit"),
                12.0,
                Color32::WHITE,
                30.0,
                0.0,
                true,
                Glass::clear_button,
            )
            .on_hover_text(t("Редактировать название, описание и теги", "Edit title, description and tags"))
            .clicked()
            {
                act.edit = Some(item.clone());
                ctrl_hit = true;
            }
        } else if glass::capsule_button(
            &mut tru,
            card_bd.as_ref(),
            None,
            t("Пожаловаться", "Report"),
            12.0,
            Color32::from_white_alpha(224),
            30.0,
            0.0,
            true,
            Glass::clear_button,
        )
        .clicked()
        {
            act.report = Some((item.id.clone(), item.name.clone()));
            ctrl_hit = true;
        }

        // 4. Bottom-right authentic `liquidglass.dev` `<lg-button>` trio:
        //    [♡ Likes] (clear/rose)  +  [↓ Downloads] (clear)  +  [↓ Install skin] (tone="tinted" jewel glass)
        let busy_this = self.ws.installing.as_deref() == Some(item.id.as_str());
        let busy_any = self.ws.installing.is_some();
        let installed = self.ws.installed_ids.contains(&item.id);

        let actions_rect = Rect::from_min_max(
            pos2(rect.right() - 16.0 - actions_w, rect.bottom() - 56.0),
            pos2(rect.right() - 16.0, rect.bottom() - 16.0),
        );
        let mut au = ui.new_child(UiBuilder::new().max_rect(actions_rect).layout(Layout::right_to_left(Align::Center)));
        au.spacing_mut().item_spacing.x = 8.0;

        if busy_this {
            let (br, _) = au.allocate_exact_size(vec2(162.0, 38.0), Sense::hover());
            glass::paint_surface(&au, card_bd.as_ref(), br, Glass::tinted_button(cta_col, 0.50, false));
            let mut bu = au.new_child(UiBuilder::new().max_rect(br).layout(Layout::left_to_right(Align::Center)));
            bu.add_space(16.0);
            bu.spinner();
            bu.label(RichText::new(t("Устанавливаю…", "Installing…")).strong().color(Color32::WHITE));
        } else {
            let cta_icon = if installed { Icon::Check } else { Icon::Download };
            let cta_label = if installed {
                t("Установлен", "Installed")
            } else {
                t("Установить скин", "Install skin")
            };
            if glass::capsule_button(
                &mut au,
                card_bd.as_ref(),
                Some((cta_icon, Color32::WHITE)),
                cta_label,
                13.5,
                Color32::WHITE,
                38.0,
                160.0,
                !busy_any,
                |h| Glass::tinted_button(cta_col, 0.46, h),
            )
            .clicked()
            {
                act.install = Some(item.clone());
                ctrl_hit = true;
            }
        }

        glass::capsule_button(
            &mut au,
            card_bd.as_ref(),
            Some((Icon::Download, Color32::WHITE)),
            &item.downloads.to_string(),
            13.5,
            Color32::WHITE,
            38.0,
            66.0,
            false,
            |_| Glass::clear_button(false),
        )
        .on_hover_text(t("Количество установок", "Total downloads"));

        let tip = if liked {
            t("Убрать из избранного", "Remove from favourites")
        } else {
            t("Лайкнуть и добавить в избранное", "Like and add to favourites")
        };
        if glass::capsule_button(
            &mut au,
            card_bd.as_ref(),
            Some((Icon::Heart { filled: liked }, Color32::WHITE)),
            &item.likes.to_string(),
            13.5,
            Color32::WHITE,
            38.0,
            66.0,
            true,
            |h| {
                if liked {
                    Glass::tinted_button(HEART_COLOR, 0.50, h)
                } else {
                    Glass::clear_button(h)
                }
            },
        )
        .on_hover_text(tip)
        .clicked()
        {
            act.toggle_like = Some(item.id.clone());
            ctrl_hit = true;
        }

        // 5. Bottom-left pure editorial typography over the localized feather scrim + refractive `#tag` capsules
        let has_desc = !item.description.trim().is_empty();
        let tags: Vec<&str> = item.tags.split(',').map(str::trim).filter(|s| !s.is_empty()).take(4).collect();
        let meta_h = if has_desc { 108.0 } else { 72.0 };
        let meta_rect = Rect::from_min_max(
            pos2(rect.left() + 20.0, (rect.bottom() - 16.0 - meta_h).max(rect.top() + 56.0)),
            pos2(rect.left() + 20.0 + left_w, rect.bottom() - 16.0),
        );
        let mut mu = ui.new_child(UiBuilder::new().max_rect(meta_rect).layout(Layout::bottom_up(Align::LEFT)));
        mu.spacing_mut().item_spacing.y = 6.0;

        if !item.colors.is_empty() || !tags.is_empty() {
            mu.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let max_right = meta_rect.right();
                if !item.colors.is_empty() {
                    let (rr, _) = ui.allocate_exact_size(vec2(96.0, 7.0), Sense::hover());
                    paint_color_ribbon(ui.painter(), rr, &item.colors);
                    if !tags.is_empty() {
                        ui.add_space(3.0);
                    }
                }
                for (ti, tag) in tags.iter().enumerate() {
                    let label = format!("#{tag}");
                    let est_w = ui.painter().layout_no_wrap(label.clone(), FontId::proportional(12.0), Color32::WHITE).size().x + 14.0;
                    if ui.cursor().left() + est_w > max_right {
                        break;
                    }
                    if ti > 0 {
                        ui.label(RichText::new("·").size(12.0).color(Color32::from_white_alpha(95)));
                    }
                    let active = self.ws.included_tags.contains(&tag.to_lowercase());
                    let tr = ui.add(
                        egui::Label::new(
                            RichText::new(label).size(12.0).color(if active {
                                Color32::WHITE
                            } else {
                                Color32::from_white_alpha(168)
                            }),
                        )
                        .sense(Sense::click()),
                    );
                    if tr.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        ui.painter().line_segment(
                            [pos2(tr.rect.left(), tr.rect.bottom()), pos2(tr.rect.right(), tr.rect.bottom())],
                            Stroke::new(1.0, Color32::from_white_alpha(180)),
                        );
                    }
                    if tr.clicked() {
                        act.tag_click = Some((*tag).to_string());
                        ctrl_hit = true;
                    }
                }
            });
        }

        if has_desc {
            let desc = if item.description.chars().count() > 118 {
                let cut: String = item.description.chars().take(117).collect();
                format!("{cut}…")
            } else {
                item.description.clone()
            };
            mu.add(egui::Label::new(RichText::new(desc).size(13.0).color(Color32::from_white_alpha(228))).wrap());
        }

        mu.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add(egui::Label::new(RichText::new(&item.name).size(24.0).strong().color(Color32::WHITE)).truncate());
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{} {}", t("от", "by"), item.author))
                        .font(italic_font(14.0))
                        .color(Color32::from_white_alpha(195)),
                )
                .truncate(),
            );
        });

        // Outer Fresnel glass hairline rim around the full-bleed Hero card
        let rim = if card_hovered {
            p.accent.gamma_multiply(0.92)
        } else {
            Color32::from_white_alpha(48)
        };
        ui.painter().rect_stroke(rect, radius as f32, Stroke::new(1.0, rim), StrokeKind::Inside);

        if !ctrl_hit {
            if art_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if art_resp.clicked() {
                act.zoom = Some(item.clone());
            }
            if art_resp.double_clicked() {
                act.install = Some(item.clone());
            }
        }
    }

    fn paint_bento_card(
        &self,
        ui: &mut egui::Ui,
        item: &WorkshopSkin,
        size: egui::Vec2,
        badge: Option<(Icon, &str)>,
        scroll_top: bool,
        act: &mut BentoActions,
    ) {
        let p = pal();
        let radius = 15u8;
        let is_fav = self.is_favorite(&item.id);
        let (card_rect, card_resp) = ui.allocate_exact_size(size, Sense::click());
        let view_clip = ui.clip_rect();
        if card_rect.intersects(view_clip.expand(520.0)) && !self.ws.previews.contains_key(&item.id) {
            act.fetch_previews.push((item.id.clone(), item.preview_url.clone()));
        }
        if !card_rect.intersects(view_clip.expand(40.0)) {
            return;
        }
        let hovered = ui.rect_contains_pointer(card_rect);
        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        // Floating ambient shadow beneath the full-bleed skin poster
        ui.painter().add(
            egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(120) }
                .as_shape(card_rect, CornerRadius::same(radius)),
        );

        // 1. 100% Full-bleed edge-to-edge uncropped skin preview (ZERO bottom menu bar!)
        let card_bd: Option<glass::Backdrop> = match self.ws_preview_source(&item.id) {
            Some((tex, key, rgb)) => {
                let fitted = paint_skin_card_preview(ui, card_rect, tex, radius);
                Some(glass::Backdrop { key, img: Arc::clone(rgb), bounds: fitted })
            }
            None => {
                ui.painter().rect_filled(card_rect, CornerRadius::same(radius), Color32::from_rgb(9, 9, 13));
                glass::paint_icon(
                    ui.ctx(),
                    ui.painter(),
                    Rect::from_center_size(card_rect.center(), vec2(22.0, 22.0)),
                    Icon::Sparkle,
                    p.weak,
                );
                None
            }
        };

        let stats_w = 128.0_f32.min(card_rect.width() * 0.42);
        let max_title_w = (card_rect.width() - stats_w - 30.0).max(96.0);
        // Localized bottom-left scrim ONLY behind the card title — bottom-right buttons sit over 100% bright skin pixels!
        glass::paint_title_scrim(ui.painter(), card_rect, radius, max_title_w + 54.0, 68.0, 186);

        // 2. Optional top-left floating `<lg-button>` badge (TOP DOWNLOADS / TRENDING NOW)
        if let Some((b_icon, label)) = badge {
            let b_style = if matches!(b_icon, Icon::Heart { .. }) {
                Glass::tinted_button(HEART_COLOR, 0.48, false)
            } else {
                Glass::clear_button(false)
            };
            glass::paint_badge(
                ui,
                card_bd.as_ref(),
                card_rect.min + vec2(10.0, 10.0),
                Some((b_icon, Color32::WHITE)),
                label,
                11.0,
                Color32::WHITE,
                25.0,
                b_style,
            );
        }

        // 3. Bottom-right floating `<lg-button>` stat capsules (`[♡ Likes]` + `[↓ Downloads]`)
        let mut heart_clicked = false;
        let right_pill_rect = Rect::from_min_max(
            pos2(card_rect.right() - 10.0 - stats_w, card_rect.bottom() - 40.0),
            pos2(card_rect.right() - 10.0, card_rect.bottom() - 10.0),
        );
        let mut ru = ui.new_child(UiBuilder::new().max_rect(right_pill_rect).layout(Layout::right_to_left(Align::Center)));
        ru.spacing_mut().item_spacing.x = 6.0;

        glass::capsule_button(
            &mut ru,
            card_bd.as_ref(),
            Some((Icon::Download, Color32::WHITE)),
            &item.downloads.to_string(),
            12.5,
            Color32::WHITE,
            30.0,
            54.0,
            false,
            |_| Glass::clear_button(false),
        )
        .on_hover_text(t("Количество установок", "Total downloads"));

        let lr = glass::capsule_button(
            &mut ru,
            card_bd.as_ref(),
            Some((Icon::Heart { filled: is_fav }, Color32::WHITE)),
            &item.likes.to_string(),
            12.5,
            Color32::WHITE,
            30.0,
            54.0,
            true,
            |h| {
                if is_fav {
                    Glass::tinted_button(HEART_COLOR, 0.50, h)
                } else {
                    Glass::clear_button(h)
                }
            },
        )
        .on_hover_text(if is_fav {
            t("Убрать из избранного", "Remove from favourites")
        } else {
            t("Лайкнуть и добавить в избранное", "Like and add to favourites")
        });
        if lr.clicked() {
            act.toggle_like = Some(item.id.clone());
            heart_clicked = true;
        }

        // 4. Bottom-left clean editorial typography over localized feather scrim (ZERO milky gray pill/box!)
        let title_rect = Rect::from_min_max(
            pos2(card_rect.left() + 14.0, card_rect.bottom() - 48.0),
            pos2(card_rect.left() + 14.0 + max_title_w, card_rect.bottom() - 9.0),
        );
        let mut lu = ui.new_child(UiBuilder::new().max_rect(title_rect).layout(Layout::top_down(Align::LEFT)));
        lu.spacing_mut().item_spacing.y = 2.0;
        lu.add(egui::Label::new(RichText::new(&item.name).size(15.0).strong().color(Color32::WHITE)).truncate());
        lu.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{} {}", t("от", "by"), item.author))
                        .font(italic_font(12.0))
                        .color(Color32::from_white_alpha(190)),
                )
                .truncate(),
            );
            if !item.colors.is_empty() {
                ui.add_space(3.0);
                let (rr, _) = ui.allocate_exact_size(vec2(28.0, 5.5), Sense::hover());
                paint_color_ribbon(ui.painter(), rr, &item.colors);
            }
        });

        // Crisp Fresnel glass rim that smoothly illuminates with tactile spring physics on hover
        let h_t = anim::spring_f32(
            ui.ctx(),
            Id::new(("ws_card_h", &item.id)),
            if hovered { 1.0 } else { 0.0 },
            Spring::TACTILE,
            self.shot.is_some(),
        )
        .clamp(0.0, 1.0);
        if h_t > 0.01 {
            ui.painter().rect_filled(
                card_rect,
                CornerRadius::same(radius),
                Color32::from_white_alpha((h_t * 10.0).round() as u8),
            );
        }
        let rim_col = Color32::from_white_alpha(44).lerp_to_gamma(p.accent.gamma_multiply(0.95), h_t);
        ui.painter().rect_stroke(card_rect, radius as f32, Stroke::new(1.0 + 0.6 * h_t, rim_col), StrokeKind::Inside);

        if !heart_clicked {
            if card_resp.clicked() {
                act.select = Some((item.id.clone(), scroll_top));
            }
            if card_resp.double_clicked() {
                act.install = Some(item.clone());
            }
        }
    }

    fn share_modal(&mut self, ctx: &egui::Context) {
        if self.ws.share.is_none() {
            return;
        }
        let p = pal();
        let (mut submit, mut close) = (false, false);
        let busy = self.ws.share.as_ref().is_some_and(|d| d.submitting);
        let layers_count = self.skin().layers.len();
        let swatches: Vec<[u8; 3]> = {
            let w = self.skin().wanted();
            if !w.palette.is_empty() {
                w.palette.iter().take(6).map(|(rgb, _)| *rgb).collect()
            } else {
                vec![w.accent1, w.accent2]
            }
        };

        let modal = egui::Modal::new(Id::new("workshop_share"))
            .frame(
                egui::Frame::new()
                    .fill(p.window)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(16.0)
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                let total_w = 720.0;
                ui.set_min_width(total_w);
                ui.set_max_width(total_w);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("✦").size(20.0).strong().color(p.accent2));
                    ui.label(RichText::new(t("Поделиться скином в Мастерской", "Share skin to Workshop")).size(20.0).strong().color(p.title));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !busy && icon(ui, "✕", t("Закрыть", "Close")).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(10.0);
                let (sep_r, _) = ui.allocate_exact_size(vec2(total_w, 2.0), Sense::hover());
                strip(ui.painter(), sep_r, &[p.accent, p.accent2, Color32::TRANSPARENT]);
                ui.add_space(16.0);

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 22.0;

                    // Left column: live preview + palette
                    let left_w = 360.0;
                    ui.allocate_ui_with_layout(vec2(left_w, 0.0), Layout::top_down(Align::LEFT), |ui| {
                        ui.set_min_width(left_w);
                        ui.set_max_width(left_w);
                        let h = match &self.tex {
                            Some(tex) => {
                                let sz = tex.size();
                                (left_w * sz[1] as f32 / sz[0].max(1) as f32).clamp(135.0, 210.0).round()
                            }
                            None => (left_w * 9.0 / 16.0).round(),
                        };
                        let (pr, _) = ui.allocate_exact_size(vec2(left_w, h), Sense::hover());
                        ui.painter().add(
                            egui::Shadow { offset: [0, 6], blur: 24, spread: 0, color: p.accent.gamma_multiply(0.22) }
                                .as_shape(pr, CornerRadius::same(12)),
                        );
                        if let Some(tex) = &self.tex {
                            paint_rounded_image(ui, pr, tex, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), CornerRadius::same(12));
                        } else {
                            ui.painter().rect_filled(pr, 12.0, p.deep);
                        }
                        ui.painter().rect_stroke(pr, 12.0, Stroke::new(1.0, Color32::from_white_alpha(28)), StrokeKind::Inside);

                        if !swatches.is_empty() {
                            ui.add_space(12.0);
                            let n = swatches.len();
                            let gap = 6.0;
                            let sw = ((left_w - gap * (n.saturating_sub(1)) as f32) / n as f32).floor();
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for rgb in &swatches {
                                    let (sr, _) = ui.allocate_exact_size(vec2(sw, 16.0), Sense::hover());
                                    ui.painter().rect_filled(sr, 6.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                                    ui.painter().rect_stroke(sr, 6.0, Stroke::new(1.0, Color32::from_white_alpha(26)), StrokeKind::Inside);
                                }
                            });
                        }

                        ui.add_space(12.0);
                        egui::Frame::new()
                            .fill(p.row.gamma_multiply(0.75))
                            .corner_radius(10.0)
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(left_w - 24.0);
                                ui.label(
                                    RichText::new(format!(
                                        "{}: {}  ·  {}",
                                        t("Картинок в скине", "Pictures in skin"),
                                        layers_count,
                                        t("превью добавится само", "preview included automatically")
                                    ))
                                    .small()
                                    .color(p.text),
                                );
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(t(
                                        "После короткой проверки модератором скин появится в Мастерской для всех.",
                                        "After a quick moderator review, your skin appears in the Workshop for everyone.",
                                    ))
                                    .small()
                                    .color(p.weak),
                                );
                            });
                    });

                    // Right column: clean stacked form fields
                    let right_w = total_w - left_w - 22.0;
                    ui.allocate_ui_with_layout(vec2(right_w, 0.0), Layout::top_down(Align::LEFT), |ui| {
                        ui.set_min_width(right_w);
                        ui.set_max_width(right_w);
                        if let Some(d) = self.ws.share.as_mut() {
                            ui.add_enabled_ui(!d.submitting, |ui| {
                                ui.label(RichText::new(t("Название скина", "Skin name")).small().color(p.weak));
                                ui.add(egui::TextEdit::singleline(&mut d.name).char_limit(60).desired_width(right_w));
                                ui.add_space(8.0);

                                ui.label(RichText::new(t("Автор", "Author")).small().color(p.weak));
                                ui.add(
                                    egui::TextEdit::singleline(&mut d.author)
                                        .hint_text(t("Твой ник", "Your handle"))
                                        .char_limit(40)
                                        .desired_width(right_w),
                                );
                                ui.add_space(8.0);

                                ui.label(RichText::new(t("Теги (через запятую)", "Tags (comma-separated)")).small().color(p.weak));
                                ui.add(
                                    egui::TextEdit::singleline(&mut d.tags)
                                        .hint_text(t("манга, фиолетовый, тёмный", "manga, purple, dark"))
                                        .char_limit(120)
                                        .desired_width(right_w),
                                );
                                ui.add_space(8.0);

                                ui.label(RichText::new(t("Описание (необязательно)", "Description (optional)")).small().color(p.weak));
                                ui.add(
                                    egui::TextEdit::multiline(&mut d.description)
                                        .hint_text(t("Пара слов о стиле скина…", "A few words about the vibe…"))
                                        .desired_rows(3)
                                        .char_limit(300)
                                        .desired_width(right_w),
                                );
                            });
                            if let Some(err) = &d.error {
                                ui.add_space(6.0);
                                ui.label(RichText::new(err).small().color(Color32::from_rgb(255, 140, 120)));
                            }
                            ui.add_space(14.0);
                            if d.submitting {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(t("Упаковываю и отправляю…", "Packing and uploading…"));
                                });
                            } else {
                                ui.horizontal(|ui| {
                                    let btn = egui::Button::new(
                                        RichText::new(t("⬆ Отправить в Мастерскую", "⬆ Submit to Workshop")).strong().color(p.on_fill),
                                    )
                                    .fill(p.fill)
                                    .corner_radius(8.0)
                                    .min_size(vec2(right_w - 86.0, 36.0));
                                    let r = ui.add(btn);
                                    if r.hovered() {
                                        ui.painter().rect_stroke(r.rect, 8.0, Stroke::new(1.5, p.title), StrokeKind::Outside);
                                    }
                                    if r.clicked() {
                                        submit = true;
                                    }
                                    if ui.add(egui::Button::new(t("Отмена", "Cancel")).min_size(vec2(78.0, 36.0))).clicked() {
                                        close = true;
                                    }
                                });
                            }
                        }
                    });
                });
            });
        if modal.should_close() && !busy {
            close = true;
        }
        if submit {
            self.submit_share(ctx);
        } else if close {
            self.ws.share = None;
        }
    }

    fn report_modal(&mut self, ctx: &egui::Context) {
        if self.ws.report.is_none() {
            return;
        }
        let (mut submit, mut close) = (false, false);
        let busy = self.ws.report.as_ref().is_some_and(|r| r.submitting);
        let modal = egui::Modal::new(Id::new("workshop_report")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(t("Пожаловаться на скин", "Report skin"));
            ui.add_space(4.0);
            if let Some(rep) = self.ws.report.as_mut() {
                ui.label(RichText::new(&rep.skin_name).strong());
                ui.add_space(6.0);
                ui.add_enabled_ui(!rep.submitting, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut rep.reason)
                            .hint_text(t("Причина (нарушение прав, неприемлемый контент…)", "Reason (copyright, inappropriate content…)"))
                            .desired_rows(3)
                            .char_limit(300)
                            .desired_width(f32::INFINITY),
                    );
                });
                if let Some(err) = &rep.error {
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).small().color(Color32::from_rgb(255, 140, 120)));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if rep.submitting {
                        ui.spinner();
                        ui.label(t("Отправляю…", "Sending…"));
                    } else {
                        if ui.add(primary(t("Отправить", "Send"), 26.0)).clicked() {
                            submit = true;
                        }
                        if ui.button(t("Отмена", "Cancel")).clicked() {
                            close = true;
                        }
                    }
                });
            }
        });
        if modal.should_close() && !busy {
            close = true;
        }
        if submit {
            self.submit_report(ctx);
        } else if close {
            self.ws.report = None;
        }
    }

    fn edit_modal(&mut self, ctx: &egui::Context) {
        if self.ws.edit.is_none() {
            return;
        }
        let p = pal();
        let (mut submit, mut close) = (false, false);
        let busy = self.ws.edit.as_ref().is_some_and(|e| e.submitting);
        let modal = egui::Modal::new(Id::new("workshop_edit"))
            .frame(
                egui::Frame::new()
                    .fill(p.window)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(16.0)
                    .inner_margin(Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("✎").size(18.0).color(p.accent));
                    ui.label(RichText::new(t("Редактировать скин", "Edit skin")).size(18.0).strong().color(p.title));
                });
                ui.add_space(10.0);
                if let Some(ed) = self.ws.edit.as_mut() {
                    ui.add_enabled_ui(!ed.submitting, |ui| {
                        ui.label(RichText::new(t("Название скина", "Skin name")).small().color(p.weak));
                        ui.add_space(3.0);
                        ui.add(egui::TextEdit::singleline(&mut ed.name).char_limit(60).desired_width(f32::INFINITY));
                        ui.add_space(10.0);

                        ui.label(RichText::new(t("Описание", "Description")).small().color(p.weak));
                        ui.add_space(3.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut ed.description)
                                .hint_text(t("Короткое описание скина…", "Short description of the skin…"))
                                .desired_rows(3)
                                .char_limit(300)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(10.0);

                        ui.label(RichText::new(t("Теги (через запятую)", "Tags (comma-separated)")).small().color(p.weak));
                        ui.add_space(3.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut ed.tags)
                                .hint_text(t("манга, фиолетовый, тёмный", "manga, purple, dark"))
                                .char_limit(120)
                                .desired_width(f32::INFINITY),
                        );
                    });
                    if let Some(err) = &ed.error {
                        ui.add_space(8.0);
                        ui.label(RichText::new(err).small().color(Color32::from_rgb(255, 140, 120)));
                    }
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ed.submitting {
                            ui.spinner();
                            ui.label(t("Сохраняю…", "Saving…"));
                        } else {
                            if ui.add(primary(t("Сохранить", "Save"), 32.0)).clicked() {
                                submit = true;
                            }
                            if ui.add(egui::Button::new(t("Отмена", "Cancel")).min_size(vec2(0.0, 32.0))).clicked() {
                                close = true;
                            }
                        }
                    });
                }
            });
        if modal.should_close() && !busy {
            close = true;
        }
        if submit {
            self.submit_edit(ctx);
        } else if close {
            self.ws.edit = None;
        }
    }

    fn delete_modal(&mut self, ctx: &egui::Context) {
        if self.ws.delete.is_none() {
            return;
        }
        let p = pal();
        let (mut confirm, mut close) = (false, false);
        let busy = self.ws.delete.as_ref().is_some_and(|d| d.submitting);
        let modal = egui::Modal::new(Id::new("workshop_delete"))
            .frame(
                egui::Frame::new()
                    .fill(p.window)
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 110, 125, 90)))
                    .corner_radius(16.0)
                    .inner_margin(Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(RichText::new(t("Удалить скин из Мастерской?", "Delete skin from Workshop?")).size(18.0).strong().color(p.title));
                ui.add_space(8.0);
                if let Some(del) = self.ws.delete.as_ref() {
                    ui.label(RichText::new(format!("«{}»", del.skin_name)).size(15.0).strong().color(p.accent));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(t(
                            "Скин исчезнет из общего каталога и с сервера. Локальная копия в твоём редакторе останется.",
                            "The skin will be removed from the public catalogue and server. Your local copy in the editor stays untouched.",
                        ))
                        .color(p.weak),
                    );
                    if let Some(err) = &del.error {
                        ui.add_space(8.0);
                        ui.label(RichText::new(err).small().color(Color32::from_rgb(255, 140, 120)));
                    }
                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if del.submitting {
                            ui.spinner();
                            ui.label(t("Удаляю…", "Deleting…"));
                        } else {
                            let danger = egui::Button::new(RichText::new(t("Удалить навсегда", "Delete permanently")).strong().color(Color32::WHITE))
                                .fill(Color32::from_rgb(208, 62, 82))
                                .corner_radius(8.0)
                                .min_size(vec2(0.0, 32.0));
                            if ui.add(danger).clicked() {
                                confirm = true;
                            }
                            if ui.add(egui::Button::new(t("Отмена", "Cancel")).min_size(vec2(0.0, 32.0))).clicked() {
                                close = true;
                            }
                        }
                    });
                }
            });
        if modal.should_close() && !busy {
            close = true;
        }
        if confirm {
            self.submit_delete(ctx);
        } else if close {
            self.ws.delete = None;
        }
    }

    // ---- Local AI API + MCP server ----

    fn open_ai_modal(&mut self) {
        if self.cfg.ai_api.api_key.is_empty() {
            self.cfg.ai_api.api_key = config::generate_api_key();
        }
        if self.cfg.ai_api.port == 0 {
            self.cfg.ai_api.port = config::DEFAULT_AI_API_PORT;
        }
        self.ai.open = true;
    }

    fn sync_ai_server(&mut self, ctx: &egui::Context) {
        if self.shot.is_some() {
            return;
        }
        if !self.cfg.ai_api.enabled {
            self.ai.server = None;
            self.ai.error = None;
            return;
        }
        if self.cfg.ai_api.api_key.is_empty() {
            self.cfg.ai_api.api_key = config::generate_api_key();
        }
        let port = if self.cfg.ai_api.port == 0 {
            config::DEFAULT_AI_API_PORT
        } else {
            self.cfg.ai_api.port
        };
        if let Some(srv) = &self.ai.server {
            if srv.port() == port {
                srv.update_key(self.cfg.ai_api.api_key.clone());
                self.ai.error = None;
                return;
            }
        }
        self.ai.server = None;
        let ctx_c = ctx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx_c.request_repaint());
        match AiServer::start(port, self.cfg.ai_api.api_key.clone(), self.ai.tx.clone(), wake) {
            Ok(srv) => {
                self.ai.server = Some(srv);
                self.ai.error = None;
            }
            Err(e) => {
                self.ai.error = Some(e);
            }
        }
    }

    fn receive_ai_commands(&mut self, ctx: &egui::Context) {
        while let Ok(req) = self.ai.rx.try_recv() {
            let result = self.handle_ai_cmd(ctx, req.cmd);
            let ok = result.is_ok();
            self.ai.activity_log.insert(0, (req.summary.clone(), ok, Instant::now()));
            self.ai.activity_log.truncate(6);
            let _ = req.reply.send(result);
            ctx.request_repaint();
        }
    }

    fn ensure_fresh_preview(&mut self, ctx: &egui::Context) -> Option<image::RgbaImage> {
        self.sync_preview();
        let deadline = Instant::now() + Duration::from_millis(1500);
        while self.frame.as_ref().is_some_and(|f| f.asked.is_some() && f.uploaded != f.asked) {
            self.receive_done();
            if self.frame.as_ref().is_none_or(|f| f.uploaded == f.asked) || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        self.render_preview(ctx, 1280.0);
        self.current_preview_image()
    }

    fn handle_ai_cmd(&mut self, ctx: &egui::Context, cmd: ApiCommand) -> ai_api::ApiResult {
        use serde_json::json;
        match cmd {
            ApiCommand::GetInfo => {
                let snap_size = self.frame.as_ref().map(|f| f.snap.size).unwrap_or([1920, 1080]);
                let zones: Vec<serde_json::Value> = ZONES
                    .iter()
                    .map(|z| {
                        let rect = if *z == "window" {
                            Some([0, 0, snap_size[0] as i32, snap_size[1] as i32])
                        } else {
                            self.frame.as_ref().and_then(|f| f.snap.zones.get(*z).copied())
                        };
                        json!({
                            "id": z,
                            "name": config::zone_name(z),
                            "rect": rect,
                        })
                    })
                    .collect();
                let owned_ids: Vec<&str> = self
                    .cfg
                    .owned_skins
                    .iter()
                    .filter(|(_, tok)| !tok.is_empty())
                    .map(|(id, _)| id.as_str())
                    .collect();
                Ok(ApiPayload::Json(json!({
                    "app": APP_NAME,
                    "version": update::VERSION,
                    "live_open": self.live_open,
                    "skin_enabled": self.cfg.enabled,
                    "author": self.cfg.author,
                    "owned_workshop_ids": owned_ids,
                    "active_skin_index": self.cfg.active,
                    "active_skin_name": self.skin().name,
                    "snapshot_size": snap_size,
                    "zones": zones,
                    "fit_modes": ["cover", "contain", "free"],
                    "note": "Use /v1/workshop/* endpoints to browse, share, install, edit, or delete Workshop skins directly without UI automation. Colour changes update the live editor preview draft; user confirms Apply to Live."
                })))
            }
            ApiCommand::ListSkins => {
                let skins: Vec<serde_json::Value> = self
                    .cfg
                    .skins
                    .iter()
                    .enumerate()
                    .map(|(index, s)| {
                        json!({
                            "index": index,
                            "name": s.name,
                            "layers_count": s.layers.len(),
                            "has_draft_colors": s.draft.is_some(),
                        })
                    })
                    .collect();
                Ok(ApiPayload::Json(json!({
                    "active": self.cfg.active,
                    "skins": skins,
                    "active_skin": ai_api::skin_to_json(self.skin()),
                })))
            }
            ApiCommand::CreateSkin { name, switch } => {
                let title = self.unique_name(if name.is_empty() { "AI Skin" } else { &name });
                let mut skin = Skin::new(&title);
                skin.colors = Colors { palette: Vec::new(), from: None, manual: false, ..self.skin().colors.clone() };
                self.cfg.skins.push(skin);
                let index = self.cfg.skins.len() - 1;
                if switch {
                    self.cfg.active = index;
                    self.sel = None;
                    self.drag = None;
                }
                Ok(ApiPayload::Json(json!({
                    "index": index,
                    "switched": switch,
                    "skin": ai_api::skin_to_json(&self.cfg.skins[index]),
                })))
            }
            ApiCommand::SelectSkin { index, name } => {
                let target = if let Some(i) = index {
                    if i < self.cfg.skins.len() { Some(i) } else { return Err((404, format!("skin index {i} out of range"))); }
                } else if let Some(n) = name {
                    self.cfg
                        .skins
                        .iter()
                        .position(|s| s.name.eq_ignore_ascii_case(n.trim()))
                        .ok_or_else(|| (404, format!("skin \"{n}\" not found")))
                        .map(Some)?
                } else {
                    return Err((400, "provide \"index\" or \"name\"".into()));
                };
                if let Some(i) = target {
                    self.cfg.active = i;
                    self.sel = None;
                    self.drag = None;
                }
                Ok(ApiPayload::Json(json!({
                    "active": self.cfg.active,
                    "skin": ai_api::skin_to_json(self.skin()),
                })))
            }
            ApiCommand::PatchSkin { name, readable, enabled } => {
                if let Some(n) = name {
                    let n = n.trim();
                    if !n.is_empty() && n != self.skin().name {
                        let uniq = self.unique_name(n);
                        self.skin_mut().name = uniq;
                    }
                }
                if let Some(r) = readable {
                    self.skin_mut().readable = r.clamp(0.0, 1.0);
                }
                if let Some(en) = enabled {
                    self.cfg.enabled = en;
                }
                Ok(ApiPayload::Json(json!({
                    "skin_enabled": self.cfg.enabled,
                    "skin": ai_api::skin_to_json(self.skin()),
                })))
            }
            ApiCommand::AddLayer { picture_path, patch, auto_colors } => {
                let zone = patch.zone.clone().unwrap_or_else(|| "window".into());
                let img = theme::open_image(Path::new(&picture_path)).map_err(|e| (400, e))?;
                let aspect = self.zone_rect(&zone).map(|r| r[2] / r[3].max(1.0)).unwrap_or(2.2);
                let mut layer = theme::suggest_layer(&img, aspect);
                layer.picture = picture_path.clone();
                layer.zone = zone;
                ai_api::apply_layer_patch(&mut layer, &patch);
                self.skin_mut().layers.push(layer);
                let index = self.skin().layers.len() - 1;
                if auto_colors {
                    let fname = picture_name(&picture_path);
                    let mut c = theme::colors_from_image(&img, Some(fname));
                    c.manual = true;
                    self.set_draft(c);
                }
                self.select(index);
                Ok(ApiPayload::Json(json!({
                    "index": index,
                    "layer": ai_api::layer_to_json(index, &self.skin().layers[index]),
                    "skin": ai_api::skin_to_json(self.skin()),
                })))
            }
            ApiCommand::UpdateLayer { index, picture_path, patch, move_to, backdrop } => {
                let len = self.skin().layers.len();
                if index >= len {
                    return Err((404, format!("layer index {index} out of range (count: {len})")));
                }
                if let Some(pic) = picture_path {
                    self.skin_mut().layers[index].picture = pic;
                }
                ai_api::apply_layer_patch(&mut self.skin_mut().layers[index], &patch);
                let mut final_idx = index;
                if let Some(dst) = move_to {
                    let dst = dst.min(len - 1);
                    if dst != index {
                        let item = self.skin_mut().layers.remove(index);
                        self.skin_mut().layers.insert(dst, item);
                        final_idx = dst;
                    }
                }
                if let Some(bd) = backdrop {
                    let z = self.skin().layers[final_idx].zone.clone();
                    if z != "window" {
                        self.skin_mut().panels.entry(z).or_default().backdrop = bd.clamp(0.0, 1.0);
                    }
                }
                self.select(final_idx);
                Ok(ApiPayload::Json(json!({
                    "index": final_idx,
                    "layer": ai_api::layer_to_json(final_idx, &self.skin().layers[final_idx]),
                    "skin": ai_api::skin_to_json(self.skin()),
                })))
            }
            ApiCommand::RemoveLayer { index } => {
                if index >= self.skin().layers.len() {
                    return Err((404, format!("layer index {index} out of range")));
                }
                self.remove_layer(index);
                Ok(ApiPayload::Json(json!({ "skin": ai_api::skin_to_json(self.skin()) })))
            }
            ApiCommand::ClearLayers => {
                self.skin_mut().layers.clear();
                self.sel = None;
                Ok(ApiPayload::Json(json!({ "skin": ai_api::skin_to_json(self.skin()) })))
            }
            ApiCommand::SetColors { patch } => {
                if let Some(r) = patch.readable {
                    self.skin_mut().readable = r.clamp(0.0, 1.0);
                }
                let mut c = if patch.reset_to_live {
                    Colors { manual: true, ..Colors::default() }
                } else {
                    self.skin().wanted().clone()
                };
                if let Some(h) = patch.hue {
                    c.hue = h;
                    c.manual = true;
                }
                if let Some(t) = patch.tint {
                    c.tint = t;
                    c.manual = true;
                }
                if let Some(d) = patch.depth {
                    c.depth = d;
                    c.manual = true;
                }
                if let Some(s) = patch.saturation {
                    c.saturation = s;
                    c.manual = true;
                }
                if let Some(a1) = patch.accent1 {
                    c.accent1 = a1;
                    c.manual = true;
                }
                if let Some(a2) = patch.accent2 {
                    c.accent2 = a2;
                    c.manual = true;
                }
                self.set_draft(c);
                Ok(ApiPayload::Json(json!({
                    "skin": ai_api::skin_to_json(self.skin()),
                    "note": "Preview colours updated (draft). User clicks Apply to Live to repaint Live."
                })))
            }
            ApiCommand::MatchColors { layer_index } => {
                let pic = match layer_index {
                    Some(i) => self
                        .skin()
                        .layers
                        .get(i)
                        .map(|l| l.picture.clone())
                        .ok_or_else(|| (404, format!("layer index {i} out of range")))?,
                    None => self
                        .skin()
                        .layers
                        .iter()
                        .find(|l| !l.hidden)
                        .or_else(|| self.skin().layers.first())
                        .map(|l| l.picture.clone())
                        .ok_or_else(|| (400, "active skin has no layers to match colours from".into()))?,
                };
                let img = theme::open_image(Path::new(&pic)).map_err(|e| (400, e))?;
                let mut c = theme::colors_from_image(&img, Some(picture_name(&pic)));
                c.manual = true;
                self.set_draft(c);
                Ok(ApiPayload::Json(json!({
                    "skin": ai_api::skin_to_json(self.skin()),
                })))
            }
            ApiCommand::GetPreviewPng => {
                let img = self.ensure_fresh_preview(ctx).ok_or((503, "preview renderer is not ready".into()))?;
                let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
                let mut buf = Vec::new();
                rgb.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
                    .map_err(|e| (500, format!("PNG encode failed: {e}")))?;
                Ok(ApiPayload::Png(buf))
            }
            ApiCommand::GetWorkshopMeta => {
                let owned_ids = self
                    .cfg
                    .owned_skins
                    .iter()
                    .filter(|(_, tok)| !tok.is_empty())
                    .map(|(id, _)| id.clone())
                    .collect();
                Ok(ApiPayload::WorkshopMeta {
                    author: self.cfg.author.clone(),
                    owned_ids,
                    favorites: self.cfg.favorites.clone(),
                })
            }
            ApiCommand::PrepareWorkshopShare { name, author, skin_index } => {
                if let Some(idx) = skin_index {
                    if idx >= self.cfg.skins.len() {
                        return Err((404, format!("skin index {idx} out of range")));
                    }
                    if idx != self.cfg.active {
                        self.cfg.active = idx;
                        self.sel = None;
                        self.drag = None;
                    }
                }
                let final_name = name
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| self.skin().name.trim().to_string());
                if final_name.is_empty() {
                    return Err((400, "provide a non-empty skin \"name\"".into()));
                }
                let final_author = author
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| self.cfg.author.trim().to_string());
                if final_author.is_empty() {
                    return Err((400, "provide \"author\" nickname (no saved author in settings yet)".into()));
                }
                let preview_img = self
                    .ensure_fresh_preview(ctx)
                    .ok_or((503, "preview renderer is not ready yet".into()))?;
                let mut skin = self.skin().clone();
                skin.name = final_name.clone();
                let wanted = skin.wanted();
                let colors: Vec<[u8; 3]> = if !wanted.palette.is_empty() {
                    wanted.palette.iter().take(7).map(|(rgb, _)| *rgb).collect()
                } else {
                    vec![wanted.accent1, wanted.accent2]
                };
                Ok(ApiPayload::PreparedShare(Box::new(ai_api::PreparedShare {
                    name: final_name,
                    author: final_author,
                    skin,
                    colors,
                    preview_img,
                })))
            }
            ApiCommand::FinishWorkshopShare { skin_id, owner_token, author, skin_name } => {
                if !author.is_empty() {
                    self.cfg.author = author;
                }
                if !skin_id.is_empty() && !owner_token.is_empty() {
                    self.cfg.owned_skins.insert(skin_id, owner_token);
                }
                if self.ws.share.as_ref().is_some_and(|d| !d.submitting) {
                    self.ws.share = None;
                }
                self.save_if_changed(ctx, true);
                self.toast(format!(
                    "{} «{skin_name}»",
                    t("Скин отправлен в Мастерскую на модерацию:", "Submitted to Workshop for moderation:")
                ));
                Ok(ApiPayload::Json(json!({ "ok": true })))
            }
            ApiCommand::InstallWorkshopSkin { workshop_id, skin } => {
                let installed_name = self.install_skin(skin);
                if let Some(id) = &workshop_id {
                    self.ws.installed_ids.insert(id.clone());
                }
                self.save_if_changed(ctx, true);
                self.toast(format!("{} «{installed_name}»", t("Установлен скин", "Installed skin")));
                Ok(ApiPayload::Json(json!({
                    "ok": true,
                    "workshop_id": workshop_id,
                    "index": self.cfg.active,
                    "skin": ai_api::skin_to_json(self.skin()),
                })))
            }
            ApiCommand::GetOwnedWorkshopToken { skin_id } => {
                let token = self
                    .cfg
                    .owned_skins
                    .get(&skin_id)
                    .cloned()
                    .filter(|t| !t.is_empty())
                    .ok_or_else(|| (403, format!("skin \"{skin_id}\" is not owned by this installation")))?;
                Ok(ApiPayload::OwnedToken(token))
            }
            ApiCommand::FinishWorkshopEdit { skin_id, name, description, tags } => {
                if let Some(item) = self.ws.items.iter_mut().find(|s| s.id == skin_id) {
                    item.name = name.clone();
                    item.description = description.clone();
                    item.tags = tags.clone();
                }
                if let Some(item) = self.ws.catalogue.iter_mut().find(|s| s.id == skin_id) {
                    item.name = name;
                    item.description = description;
                    item.tags = tags;
                }
                if !self.ws.catalogue.is_empty() || self.ws.query.trim().is_empty() {
                    self.ws.rebuild_catalogue_stats();
                }
                self.toast(t("Изменения в Мастерской сохранены", "Workshop changes saved"));
                Ok(ApiPayload::Json(json!({ "ok": true })))
            }
            ApiCommand::FinishWorkshopDelete { skin_id } => {
                self.ws.items.retain(|s| s.id != skin_id);
                self.ws.catalogue.retain(|s| s.id != skin_id);
                self.cfg.owned_skins.remove(&skin_id);
                self.cfg.favorites.retain(|x| x != &skin_id);
                self.ws.previews.remove(&skin_id);
                if !self.ws.catalogue.is_empty() || self.ws.query.trim().is_empty() {
                    self.ws.rebuild_catalogue_stats();
                }
                if self.ws.query.trim().is_empty() {
                    self.ws.approved_count = Some(self.ws.items.len() as u64);
                }
                if self.ws.selected.as_deref() == Some(skin_id.as_str()) {
                    self.ws.selected = self.ws.items.first().map(|s| s.id.clone());
                }
                self.save_if_changed(ctx, true);
                self.toast(t("Скин удалён из Мастерской", "Skin deleted from Workshop"));
                Ok(ApiPayload::Json(json!({ "ok": true })))
            }
            ApiCommand::ExportSkin { path } => {
                let dest = Path::new(&path);
                let preview = self.ensure_fresh_preview(ctx).and_then(|img| package::encode_preview_jpeg(&img).ok());
                package::export_file(dest, self.skin(), preview.as_deref()).map_err(|e| (400, e))?;
                let bytes = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
                self.toast(format!("{} {}", t("Скин сохранён:", "Skin exported:"), dest.display()));
                Ok(ApiPayload::Json(json!({
                    "ok": true,
                    "path": dest.display().to_string(),
                    "bytes": bytes,
                    "skin_name": self.skin().name,
                })))
            }
        }
    }

    fn ai_api_modal(&mut self, ctx: &egui::Context) {
        if !self.ai.open {
            return;
        }
        let p = pal();
        let mut close = false;
        let mut toggle_changed = false;
        let mut rotate_key = false;
        let mut copy_action: Option<(&'static str, String)> = None;

        let port = if self.cfg.ai_api.port == 0 {
            config::DEFAULT_AI_API_PORT
        } else {
            self.cfg.ai_api.port
        };
        let running = self.ai.server.is_some() || (self.shot.is_some() && self.cfg.ai_api.enabled);
        let ok_green = Color32::from_rgb(108, 224, 146);

        let modal = egui::Modal::new(Id::new("ai_api_modal"))
            .frame(
                egui::Frame::new()
                    .fill(p.window)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(16.0)
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                let w = 520.0;
                ui.set_min_width(w);
                ui.set_max_width(w);

                ui.horizontal(|ui| {
                    ui.label(RichText::new("✦").size(20.0).strong().color(p.accent2));
                    ui.label(RichText::new(t("AI API для нейросетей", "AI API for Agents & MCP")).size(19.0).strong().color(p.title));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon(ui, "✕", t("Закрыть", "Close")).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(t(
                        "Локальный REST API и MCP-сервер (слушает только 127.0.0.1)",
                        "Local REST API & MCP server (strictly 127.0.0.1)",
                    ))
                    .small()
                    .color(p.weak),
                );
                ui.add_space(10.0);
                let (sep_r, _) = ui.allocate_exact_size(vec2(w, 2.0), Sense::hover());
                strip(ui.painter(), sep_r, &[p.accent, p.accent2, Color32::TRANSPARENT]);
                ui.add_space(14.0);

                ui.horizontal(|ui| {
                    if pill_toggle(
                        ui,
                        &mut self.cfg.ai_api.enabled,
                        t("Локальный AI API сервер", "Local AI API server"),
                    )
                    .changed()
                    {
                        toggle_changed = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let st = if running {
                            format!("● http://127.0.0.1:{port}")
                        } else {
                            t("Выключен", "Off").to_string()
                        };
                        ui.label(RichText::new(st).small().strong().color(if running { ok_green } else { p.weak }));
                    });
                });

                if let Some(err) = &self.ai.error {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("{}: {err}", t("Не удалось запустить сервер", "Failed to start server")))
                            .small()
                            .color(Color32::from_rgb(255, 140, 120)),
                    );
                }

                ui.add_space(12.0);
                egui::Frame::new()
                    .fill(p.row.gamma_multiply(0.8))
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(10.0)
                    .inner_margin(Margin::symmetric(14, 11))
                    .show(ui, |ui| {
                        ui.set_width(w - 28.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(t("API-ключ (Bearer)", "API Key (Bearer)")).small().color(p.weak));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let eye_lbl = if self.ai.show_key { t("Скрыть", "Hide") } else { t("Показать", "Reveal") };
                                if ui.add(egui::Button::new(RichText::new(eye_lbl).small().color(p.accent)).frame(false)).clicked() {
                                    self.ai.show_key = !self.ai.show_key;
                                }
                            });
                        });
                        ui.add_space(4.0);
                        let key = &self.cfg.ai_api.api_key;
                        let display_key = if self.ai.show_key || key.len() < 16 {
                            key.clone()
                        } else {
                            format!("{}••••••••••••••••••••{}", &key[..10], &key[key.len() - 6..])
                        };
                        egui::Frame::new()
                            .fill(p.deep)
                            .stroke(Stroke::new(1.0, p.line))
                            .corner_radius(7.0)
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(w - 48.0);
                                ui.add(egui::Label::new(RichText::new(display_key).monospace().color(p.title)).truncate());
                            });
                        ui.add_space(9.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if ui.add(egui::Button::new(t("Скопировать ключ", "Copy key")).min_size(vec2(0.0, 28.0))).clicked() {
                                copy_action = Some((t("Ключ скопирован", "API key copied"), self.cfg.ai_api.api_key.clone()));
                            }
                            if ui
                                .add(egui::Button::new(t("Сгенерировать новый", "Regenerate key")).min_size(vec2(0.0, 28.0)))
                                .on_hover_text(t("Старый ключ сразу перестанет работать", "Old key stops working immediately"))
                                .clicked()
                            {
                                rotate_key = true;
                            }
                        });
                    });

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let prompt_w = (w - 178.0).max(200.0);
                    let btn = egui::Button::new(
                        RichText::new(t("✦ Скопировать промпт для нейронки", "✦ Copy prompt for AI")).strong().color(p.on_fill),
                    )
                    .fill(p.fill)
                    .corner_radius(8.0)
                    .min_size(vec2(prompt_w, 34.0));
                    let pr = ui.add(btn);
                    if pr.hovered() {
                        ui.painter().rect_stroke(pr.rect, 8.0, Stroke::new(1.5, p.title), StrokeKind::Outside);
                    }
                    if pr.clicked() {
                        let prompt = ai_api::build_ai_prompt(port, &self.cfg.ai_api.api_key, lang::english());
                        copy_action = Some((
                            t("Промпт с ключом скопирован — просто вставь в чат нейронки!", "Prompt + key copied — paste straight into your AI!"),
                            prompt,
                        ));
                    }
                    if ui
                        .add(egui::Button::new(t("Копировать MCP JSON", "Copy MCP JSON")).min_size(vec2(170.0, 34.0)))
                        .on_hover_text(t("Конфиг MCP-сервера для Cursor, Claude, Antigravity", "MCP config for Cursor, Claude, Antigravity"))
                        .clicked()
                    {
                        let mcp = ai_api::build_mcp_json(port, &self.cfg.ai_api.api_key);
                        copy_action = Some((t("MCP JSON скопирован", "MCP JSON copied"), mcp));
                    }
                });

                if let Some((msg, at)) = &self.ai.copied {
                    if at.elapsed() < Duration::from_secs(4) {
                        ui.add_space(7.0);
                        ui.label(RichText::new(format!("✓ {msg}")).small().color(ok_green));
                    }
                }

                ui.add_space(10.0);
                egui::Frame::new()
                    .fill(p.row.gamma_multiply(0.68))
                    .corner_radius(10.0)
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(w - 24.0);
                        ui.label(
                            RichText::new(t(
                                "Нейронка сможет сама добавлять картинки (по URL, файлу или base64), двигать и стилизовать слои, смотреть живой рендер и настраивать цвета превью. Применение темы в Ableton Live остаётся за тобой.",
                                "Your AI agent can add pictures (by URL, file path, or base64), arrange layers, view live PNG previews, and tune interface colours. Applying themes to Ableton Live always stays under your control.",
                            ))
                            .small()
                            .color(p.weak),
                        );
                        if !self.ai.activity_log.is_empty() {
                            ui.add_space(9.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(t("ЖИВОЙ ЛОГ АГЕНТА (TRACE)", "LIVE AGENT TRACE"))
                                        .font(mono_font(10.0))
                                        .color(p.accent),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let n = self.ai.activity_log.len();
                                    ui.label(RichText::new(format!("{n} calls")).font(mono_font(10.0)).color(p.weak));
                                });
                            });
                            ui.add_space(4.0);
                            for (summary, ok, at) in &self.ai.activity_log {
                                let secs = at.elapsed().as_secs();
                                let ago = if secs < 60 { format!("{secs}s") } else { format!("{}m", secs / 60) };
                                let (verb, rest) = summary.split_once(' ').unwrap_or(("MCP", summary.as_str()));
                                let badge_col = if !*ok {
                                    Color32::from_rgb(235, 80, 96)
                                } else if verb.starts_with("POST") || verb.starts_with("PUT") {
                                    p.accent
                                } else if verb.starts_with("DELETE") {
                                    Color32::from_rgb(235, 110, 88)
                                } else {
                                    ok_green
                                };
                                egui::Frame::new()
                                    .fill(p.deep.gamma_multiply(0.85))
                                    .stroke(Stroke::new(1.0, Color32::from_white_alpha(18)))
                                    .corner_radius(6.0)
                                    .inner_margin(Margin::symmetric(8, 4))
                                    .show(ui, |ui| {
                                        ui.set_width(w - 42.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            ui.label(
                                                RichText::new(if *ok { "✓" } else { "✕" })
                                                    .font(mono_font(10.5))
                                                    .color(if *ok { ok_green } else { Color32::from_rgb(255, 110, 110) }),
                                            );
                                            ui.label(RichText::new(verb).font(mono_font(10.5)).strong().color(badge_col));
                                            ui.add(egui::Label::new(RichText::new(rest).font(mono_font(10.5)).color(p.text)).truncate());
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                ui.label(RichText::new(ago).font(mono_font(10.0)).color(p.weak));
                                            });
                                        });
                                    });
                                ui.add_space(3.0);
                            }
                        }
                    });
            });

        if modal.should_close() {
            close = true;
        }
        if rotate_key {
            self.cfg.ai_api.api_key = config::generate_api_key();
            self.sync_ai_server(ctx);
            self.ai.copied = Some((t("Сгенерирован новый API-ключ", "Generated a fresh API key"), Instant::now()));
        }
        if toggle_changed {
            self.sync_ai_server(ctx);
        }
        if let Some((msg, text)) = copy_action {
            ctx.copy_text(text);
            self.ai.copied = Some((msg, Instant::now()));
        }
        if close {
            self.ai.open = false;
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some()
            || self.update_open
            || self.ai.open
            || self.ws.open
            || self.ws.share.is_some()
            || self.ws.edit.is_some()
            || self.ws.delete.is_some()
            || self.ws.report.is_some()
            || ctx.wants_keyboard_input()
            || ctx.memory(|m| m.focused().is_some())
        {
            return;
        }
        let Some(i) = self.sel else { return };
        let (del, dup, esc, left, right, up, down, shift) = ctx.input_mut(|inp| {
            (
                inp.consume_key(Modifiers::NONE, Key::Delete),
                inp.consume_key(Modifiers::COMMAND, Key::D),
                inp.consume_key(Modifiers::NONE, Key::Escape),
                inp.key_pressed(Key::ArrowLeft),
                inp.key_pressed(Key::ArrowRight),
                inp.key_pressed(Key::ArrowUp),
                inp.key_pressed(Key::ArrowDown),
                inp.modifiers.shift,
            )
        });
        if del {
            self.remove_layer(i);
        } else if dup {
            self.duplicate_layer(i);
        } else if esc {
            self.sel = None;
        } else {
            let step = if shift { 10.0 } else { 1.0 };
            let d = [(right as i32 - left as i32) as f32 * step, (down as i32 - up as i32) as f32 * step];
            if d != [0.0, 0.0] {
                self.nudge(i, d);
            }
        }
    }

    fn shot_step(&mut self, ctx: &egui::Context) {
        let frames = self.frames;
        let ws_ready = !self.ws.open
            || (self.ws.loaded_once
                && !self.ws.loading
                && self.ws.preview_inflight == 0
                && self
                    .ws
                    .items
                    .iter()
                    .filter(|it| self.ws_item_matches_scope(it))
                    .take(12)
                    .all(|it| !matches!(self.ws.previews.get(&it.id), None | Some(WsPreview::Loading))));
        let ready = (self.ws.open || self.tex.is_some()) && ws_ready;
        let Some(shot) = &mut self.shot else { return };
        ctx.request_repaint();
        let got = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = got {
            let px: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(out) = image::RgbaImage::from_raw(img.size[0] as u32, img.size[1] as u32, px) {
                if let Err(e) = out.save(&shot.path) {
                    log!("shot: {e}");
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if !shot.asked && frames > 45 && ready {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            shot.asked = true;
        } else if shot.started.elapsed() > Duration::from_secs(25) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        self.thumb_budget = 2;
        self.poll(ctx);
        self.take_dropped(ctx);
        self.receive_done();
        self.receive_update(ctx);
        self.receive_workshop(ctx);
        self.receive_ai_commands(ctx);
        self.follow_colors(ctx);
        palette::light_selection(ctx);
        self.backdrop(ctx);
        self.top_bar(ctx);
        if self.ws.open {
            self.workshop_view(ctx);
        } else {
            self.side_panel(ctx);
            // the side panel's changes reach this frame's preview
            self.sync_preview();
            self.central(ctx);
        }
        self.dialogs(ctx);
        self.update_dialog(ctx);
        self.workshop_zoom_modal(ctx);
        self.share_modal(ctx);
        self.edit_modal(ctx);
        self.delete_modal(ctx);
        self.report_modal(ctx);
        self.ai_api_modal(ctx);
        self.shortcuts(ctx);
        // changes made on the preview itself show in the next frame
        let skin = &self.cfg.skins[self.cfg.active];
        if config::fnv(&serde_json::to_vec(skin).unwrap_or_default()) != self.skin_hash {
            ctx.request_repaint();
        }
        let closing = ctx.input(|i| i.viewport().close_requested());
        self.save_if_changed(ctx, closing);
        self.shot_step(ctx);
        ctx.request_repaint_after(Duration::from_millis(700));
    }
}
