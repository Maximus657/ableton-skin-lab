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
    Stroke, StrokeKind, TextStyle, TextureHandle, TextureOptions, UiBuilder, Vec2,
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
    // are written, the engine is not touched); SKINLAB_LANG=en|ru picks the language for it;
    // SKINLAB_SHOT_CLICK="x,y ~x,y" clicks there (~: only points) before the picture is taken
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
    /// which of the user's skins, and its new name
    Rename(usize, String),
    Delete(usize),
}

enum Act {
    Select(usize),
    Remove(usize),
    Swap(usize, usize),
    Hide(usize),
    Replace(usize),
    Duplicate(usize),
}

struct Shot {
    path: PathBuf,
    asked: bool,
    started: Instant,
    /// pointer moves and clicks still to be made, one step every few frames
    steps: std::collections::VecDeque<Event>,
    next_step: u64,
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
    /// the name of the published skin in the editor, and the Workshop's id and owner token for it
    Uploaded(String, Result<(String, String), String>),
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

/// Whose skins the Workshop lists.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Collection {
    All,
    Saved,
    Installed,
    Mine,
}

struct WorkshopUi {
    open: bool,
    approved_count: Option<u64>,
    query: String,
    search_due: Option<Instant>,
    sort: workshop::Sort,
    filter_open: bool,
    collection: Collection,
    /// a skin fits when it has any of the colours…
    color_filters: HashSet<ColorBucket>,
    /// …and all of the tags (lower case)
    tags: HashSet<String>,
    /// the sidebar shows every tag, not just the common ones
    all_tags: bool,
    /// height of what is in the sidebar, as of the last frame
    sidebar_h: f32,
    items: Vec<WorkshopSkin>,
    /// Full unfiltered snapshot used for stable tag & colour counts in the sidebar
    catalogue: Vec<WorkshopSkin>,
    /// All tags discovered from the catalogue: `(display_name, count)`
    quick_tags: Vec<(String, usize)>,
    /// Precomputed sidebar colour counts (rebuilt only when catalogue changes)
    color_counts: [usize; 7],
    scroll_top: bool,
    loading: bool,
    error: Option<String>,
    req_id: u64,
    loaded_once: bool,
    previews: HashMap<String, WsPreview>,
    preview_inflight: usize,
    installing: Option<String>,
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
            collection: Collection::All,
            color_filters: HashSet::new(),
            tags: HashSet::new(),
            all_tags: false,
            sidebar_h: 0.0,
            items: Vec::new(),
            catalogue: Vec::new(),
            quick_tags: Vec::new(),
            color_counts: [0; 7],
            scroll_top: false,
            loading: false,
            error: None,
            req_id: 0,
            loaded_once: false,
            previews: HashMap::new(),
            preview_inflight: 0,
            installing: None,
            zoom: None,
            share: None,
            edit: None,
            delete: None,
            report: None,
            tx,
            rx,
        }
    }

    /// Narrowed down by colours, tags or the search.
    fn narrowed(&self) -> bool {
        !self.color_filters.is_empty() || !self.tags.is_empty() || !self.query.trim().is_empty()
    }

    /// `true`: there was a search too, so the full list has to be fetched again.
    fn reset_filters(&mut self) -> bool {
        self.color_filters.clear();
        self.tags.clear();
        self.scroll_top = true;
        self.search_due = None;
        !std::mem::take(&mut self.query).trim().is_empty()
    }

    /// Reorders what is already here at once, without waiting for the server.
    fn set_sort(&mut self, sort: workshop::Sort) {
        self.sort = sort;
        self.items.sort_by(|a, b| sort.order(a, b));
        self.scroll_top = true;
    }

    /// Recomputes cached sidebar tags and colour bucket counts once per catalogue update.
    fn rebuild_catalogue_stats(&mut self) {
        let pool: &[WorkshopSkin] = if !self.catalogue.is_empty() {
            &self.catalogue
        } else {
            &self.items
        };
        self.quick_tags = collect_top_tags(pool);
        self.color_counts = ALL_COLOR_BUCKETS.map(|b| pool.iter().filter(|s| skin_matches_color(s, b)).count());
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
    /// heights of what is in the side panel and of the bar under it, as of the last frame
    side_h: [f32; 2],
    /// the rarely needed settings of a picture are shown
    layer_more: bool,
    /// pictures of whole skins, by what they show; `None` until drawn
    cards: HashMap<u64, Option<TextureHandle>>,
    cards_due: usize,
    card_jobs: Sender<CardJob>,
    card_done: Receiver<(u64, Option<image::RgbaImage>)>,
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

/// A skin to draw for its card on the shelf.
struct CardJob {
    key: u64,
    skin: Skin,
    snap: Snapshot,
    px: Arc<Vec<u8>>,
    from: Option<Colors>,
}

/// Draws whole skins small, with a renderer of its own so that the window never waits for it.
/// The renderer goes once there is nothing to draw: it holds hundreds of megabytes.
fn card_worker(rx: Receiver<CardJob>, tx: Sender<(u64, Option<image::RgbaImage>)>, ctx: egui::Context) {
    while let Ok(first) = rx.recv() {
        let mut pv = Preview::new();
        let mut next = Some(first);
        while let Some(job) = next {
            let img = match &mut pv {
                Ok(pv) => pv.card(&job.skin, &job.snap, &job.px, job.from.as_ref()),
                Err(e) => Err(e.clone()),
            };
            if let Err(e) = &img {
                log!("card of «{}»: {e}", job.skin.name);
            }
            if tx.send((job.key, img.ok())).is_err() {
                return;
            }
            ctx.request_repaint();
            next = rx.recv_timeout(Duration::from_millis(300)).ok();
        }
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

/// Label and switch in one row, `width` wide.
fn toggle(ui: &mut egui::Ui, value: &mut bool, label: &str, width: f32) -> egui::Response {
    let p = pal();
    let col = if *value { p.text } else { p.weak };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(12.5), col);
    let pill = vec2(32.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width.max(galley.size().x + 7.0 + pill.x), 26.0), Sense::click());
    let mut resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y * 0.5), galley, col);
    let pr = Rect::from_min_size(pos2(rect.right() - pill.x, rect.center().y - pill.y * 0.5), pill);
    let r = pill.y * 0.5;
    let line = match (resp.hovered(), *value) {
        (true, _) => Color32::from_white_alpha(120),
        (_, true) => Color32::from_white_alpha(78),
        _ => p.line,
    };
    let fill = if *value { jewel_accent(p.accent) } else { p.deep };
    ui.painter().rect(pr, r, fill, Stroke::new(1.0, line), StrokeKind::Inside);
    let (x, knob) = if *value { (pr.right() - r, Color32::from_rgb(246, 246, 250)) } else { (pr.left() + r, Color32::from_rgb(104, 104, 118)) };
    ui.painter().circle_filled(pos2(x, pr.center().y), r - 3.5, knob);
    resp
}

fn pill_toggle(ui: &mut egui::Ui, value: &mut bool, label: &str) -> egui::Response {
    toggle(ui, value, label, 0.0)
}

/// The same with the label at the left edge and the switch at the right one.
fn toggle_row(ui: &mut egui::Ui, value: &mut bool, label: &str) -> egui::Response {
    let w = ui.available_width();
    toggle(ui, value, label, w)
}

/// The heading of a part of the side panel, with what belongs to it at the right.
fn section(ui: &mut egui::Ui, title: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(16.0).strong().color(pal().title));
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
    ui.add_space(4.0);
}

fn divider(ui: &mut egui::Ui) {
    ui.add_space(12.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, pal().line));
    ui.add_space(12.0);
}

/// One of a few, side by side: (name, tip).
fn segmented(ui: &mut egui::Ui, id: &str, items: &[(&str, &str)], active: usize, width: f32) -> Option<usize> {
    let p = pal();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
    ui.painter().rect(rect, 9.0, p.deep, Stroke::new(1.0, p.line), StrokeKind::Inside);
    let step = rect.width() / items.len() as f32;
    let mut picked = None;
    for (i, (name, tip)) in items.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + vec2(step * i as f32, 0.0), vec2(step, rect.height()));
        let mut resp = ui.interact(r, Id::new((id, i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let on = i == active;
        if on || resp.hovered() {
            ui.painter().rect_filled(r.shrink(3.0), 7.0, veil(if on { 46 } else { 18 }));
        }
        let col = if on { Color32::WHITE } else { p.weak };
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, *name, FontId::proportional(12.5), col);
        if !tip.is_empty() {
            resp = resp.on_hover_text(*tip);
        }
        if resp.clicked() && !on {
            picked = Some(i);
        }
    }
    picked
}

/// A menu that `button` opens under itself, its `corner` at the same corner of the button.
/// `stay`: clicks inside do not close it.
fn drop_menu(ui: &egui::Ui, id: Id, button: &egui::Response, corner: egui::Align2, width: f32, stay: bool, add: impl FnOnce(&mut egui::Ui)) {
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    if !ui.memory(|m| m.is_popup_open(id)) {
        return;
    }
    let x = if corner.x() == Align::Max { button.rect.right() } else { button.rect.left() };
    let area = egui::Area::new(id)
        .kind(egui::UiKind::Popup)
        .order(egui::Order::Foreground)
        .pivot(corner)
        .fixed_pos(pos2(x, button.rect.bottom() + 6.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).corner_radius(12.0).inner_margin(Margin::same(8)).show(ui, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 2.0;
                add(ui);
            });
        });
    let away = if stay { area.response.clicked_elsewhere() } else { ui.input(|i| i.pointer.any_click()) };
    if !button.clicked() && (away || ui.input(|i| i.key_pressed(Key::Escape))) {
        ui.memory_mut(|m| m.close_popup());
    }
}

fn menu_row(ui: &mut egui::Ui, icon: Option<Icon>, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 8.0, veil(24));
    }
    let fg = Color32::from_white_alpha(if resp.hovered() { 255 } else { 215 });
    let mut x = rect.left() + 10.0;
    if let Some(icon) = icon {
        glass::paint_icon(ui.ctx(), ui.painter(), Rect::from_center_size(pos2(x + 7.0, rect.center().y), vec2(14.0, 14.0)), icon, fg);
        x += 25.0;
    }
    ui.painter().text(pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(13.5), fg);
    resp
}

/// A search field on glass. The second value: its cross was pressed.
fn search_box(ui: &mut egui::Ui, bd: Option<&glass::Backdrop>, size: Vec2, query: &mut String, hint: &str) -> (egui::Response, bool) {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    glass::paint_surface(ui, bd, r, Glass::navbar());
    let ir = Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(14.0, 14.0));
    glass::paint_icon(ui.ctx(), ui.painter(), ir, Icon::Search, Color32::from_white_alpha(180));
    let inner = Rect::from_min_max(pos2(r.left() + 30.0, r.top() + 3.0), pos2(r.right() - 10.0, r.bottom() - 3.0));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    ui.spacing_mut().item_spacing.x = 2.0;
    let cross = if query.is_empty() { 0.0 } else { 20.0 };
    let edit = ui.add(egui::TextEdit::singleline(query).frame(false).hint_text(hint).desired_width((inner.width() - cross).max(60.0)));
    let mut cleared = false;
    if !query.is_empty() {
        let (cr, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(t("Очистить поиск", "Clear search"));
        let col = if resp.hovered() { Color32::WHITE } else { pal().weak };
        glass::paint_icon(ui.ctx(), ui.painter(), cr.shrink(3.0), Icon::Close, col);
        if resp.clicked() {
            query.clear();
            cleared = true;
        }
    }
    (edit, cleared)
}

/// A slider in three columns: label, track, value.
fn prism_slider(ui: &mut egui::Ui, label: &str, value_text: String, val: &mut f32, range: RangeInclusive<f32>, rainbow: bool) -> bool {
    const LABEL_W: f32 = 104.0;
    const VALUE_W: f32 = 46.0;
    let p = pal();
    let (lo, hi) = (*range.start(), *range.end());
    let span = (hi - lo).max(1e-6);
    let mut changed = false;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let cy = row.center().y;
    let font = FontId::proportional(12.5);
    let on = ui.is_enabled();
    ui.painter().text(pos2(row.left(), cy), egui::Align2::LEFT_CENTER, label, font.clone(), if on { p.text } else { p.weak });
    ui.painter().text(pos2(row.right(), cy), egui::Align2::RIGHT_CENTER, value_text, font, p.weak);
    let track = Rect::from_min_max(pos2(row.left() + LABEL_W, row.top()), pos2((row.right() - VALUE_W).max(row.left() + LABEL_W + 40.0), row.bottom()));
    let resp = ui.interact(track, ui.make_persistent_id(("slider", label)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    let (x0, x1) = (track.left() + 7.0, track.right() - 7.0);
    if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.dragged()) {
        let next = lo + ((at.x - x0) / (x1 - x0)).clamp(0.0, 1.0) * span;
        if (next - *val).abs() > 1e-4 {
            *val = next;
            changed = true;
        }
    }
    let knob_x = x0 + ((*val - lo) / span).clamp(0.0, 1.0) * (x1 - x0);
    let line = |a: f32, b: f32, h: f32| Rect::from_min_max(pos2(a, cy - h * 0.5), pos2(b, cy + h * 0.5));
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
        strip(ui.painter(), line(x0, x1, 3.0), &STOPS);
    } else {
        ui.painter().rect_filled(line(x0, x1, 2.0), 1.0, Color32::from_rgb(46, 46, 58));
        ui.painter().rect_filled(line(x0, knob_x, 2.0), 1.0, Color32::from_rgb(218, 218, 230));
    }
    let hot = resp.hovered() || resp.dragged();
    let radius = if hot { 6.6 } else { 5.8 };
    ui.painter().circle_filled(pos2(knob_x, cy), radius, Color32::from_rgb(14, 14, 19));
    let ring = if hot {
        Color32::WHITE
    } else if rainbow {
        let [r, g, b] = theme::lch(0.76, 0.16, (*val as f64).to_radians());
        Color32::from_rgb(r, g, b)
    } else {
        Color32::from_rgb(228, 228, 238)
    };
    ui.painter().circle_stroke(pos2(knob_x, cy), radius, Stroke::new(1.8, ring));
    changed
}

/// A colour to pick: opens a picker, with the colours of the skin's picture on top.
fn colour_well(ui: &mut egui::Ui, label: &str, tip: &str, rgb: &mut [u8; 3], palette: &[([u8; 3], f32)], width: f32) -> bool {
    let before = *rgb;
    let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let rim = Color32::from_white_alpha(if resp.hovered() { 170 } else { 40 });
    ui.painter().rect(rect, 9.0, fill, Stroke::new(1.0, rim), StrokeKind::Inside);
    let luma = 0.2126 * rgb[0] as f32 + 0.7152 * rgb[1] as f32 + 0.0722 * rgb[2] as f32;
    let ink = if luma > 130.0 { Color32::from_black_alpha(215) } else { Color32::from_white_alpha(235) };
    ui.painter().text(pos2(rect.left() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(13.0), ink);
    let chevron = Rect::from_center_size(pos2(rect.right() - 17.0, rect.center().y), vec2(12.0, 12.0));
    glass::paint_icon(ui.ctx(), ui.painter(), chevron, Icon::ChevronDown, ink);
    let id = ui.make_persistent_id(("well", label));
    drop_menu(ui, id, &resp, egui::Align2::LEFT_TOP, 276.0, true, |ui| {
        ui.spacing_mut().slider_width = ui.available_width();
        if !palette.is_empty() {
            ui.label(RichText::new(t("Цвета картинки", "The picture's colours")).size(12.0).color(pal().weak));
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (c, _) in palette.iter().take(6) {
                    let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let rim = Color32::from_white_alpha(if resp.hovered() { 255 } else { 44 });
                    ui.painter().rect(r, 8.0, Color32::from_rgb(c[0], c[1], c[2]), Stroke::new(1.0, rim), StrokeKind::Inside);
                    if resp.clicked() {
                        *rgb = *c;
                    }
                }
            });
            ui.add_space(8.0);
        }
        let mut c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) {
            *rgb = [c.r(), c.g(), c.b()];
        }
    });
    if !tip.is_empty() {
        resp.on_hover_text(tip);
    }
    *rgb != before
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

#[derive(Default)]
struct WsActions {
    install: Option<WorkshopSkin>,
    /// index of the skin in the editor's own list
    open_local: Option<usize>,
    toggle_like: Option<String>,
    zoom: Option<WorkshopSkin>,
    fetch_previews: Vec<(String, String)>,
}

const HEART_COLOR: Color32 = Color32::from_rgb(244, 63, 114);
/// Smoked glass, for what has to stay readable over any picture.
const GRAPHITE: Color32 = Color32::from_rgb(12, 12, 18);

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
            Self::Green => t("Зелёные", "Green"),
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
        ColorBucket::Green => tl.contains("green") || tl.contains("lime"),
        ColorBucket::Blue => tl.contains("blue") || tl.contains("cyan") || tl.contains("ice"),
        ColorBucket::Violet => tl.contains("purple") || tl.contains("violet"),
        ColorBucket::Pink => tl.contains("pink") || tl.contains("rose") || tl.contains("magenta"),
    }
}

/// The order of the Workshop's skins, the same three wherever they are listed. Returns the one just picked.
fn sort_dock(
    ui: &mut egui::Ui,
    id: &str,
    bd: Option<&glass::Backdrop>,
    now: workshop::Sort,
    height: f32,
    font: f32,
    instant: bool,
) -> Option<workshop::Sort> {
    use workshop::Sort;
    const ORDER: [Sort; 3] = [Sort::New, Sort::Popular, Sort::Liked];
    let tabs = ORDER.map(|s| NavTab {
        label: match s {
            Sort::New => t("Новые", "Newest"),
            Sort::Popular => t("По установкам", "Most installed"),
            Sort::Liked => t("По лайкам", "Most liked"),
        },
        icon: None,
        active_tint: None,
        hover_tip: None,
    });
    let active = ORDER.iter().position(|&s| s == now).unwrap_or(0);
    glass::sliding_navbar(ui, Id::new(id), bd, &tabs, active, height, font, instant).map(|i| ORDER[i]).filter(|&s| s != now)
}

/// "by blueberry · 5 installs"
fn ws_byline(s: &WorkshopSkin) -> String {
    let by = format!("{} {}", t("от", "by"), s.author);
    let n = s.downloads;
    if n == 0 {
        return by;
    }
    let word = match (lang::english(), n % 10, n % 100) {
        (true, ..) if n == 1 => "install",
        (true, ..) => "installs",
        (_, 1, x) if x != 11 => "установка",
        (_, 2..=4, x) if !(12..=14).contains(&x) => "установки",
        _ => "установок",
    };
    format!("{by} · {n} {word}")
}

fn skin_tags(s: &WorkshopSkin) -> impl Iterator<Item = String> + '_ {
    s.tags.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_lowercase)
}

fn round_button(
    ui: &mut egui::Ui,
    bd: Option<&glass::Backdrop>,
    icon: Icon,
    tip: &str,
    active: bool,
    style: impl FnOnce(bool) -> Glass,
) -> egui::Response {
    let col = Color32::from_white_alpha(if active { 255 } else { 110 });
    glass::capsule_button(ui, bd, Some((icon, col)), "", 13.0, col, 36.0, 36.0, active, style).on_hover_text(tip)
}

/// A faint even lift of a dark surface (`from_white_alpha` is far brighter on black).
fn veil(alpha: u8) -> Color32 {
    Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha)
}

fn ws_collection_row(ui: &mut egui::Ui, c: Collection, count: usize, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if on || resp.hovered() {
        ui.painter().rect_filled(rect, 9.0, veil(if on { 38 } else { 16 }));
    }
    let (icon, label) = match c {
        Collection::All => (Icon::Sparkle, t("Все скины", "All skins")),
        Collection::Saved => (Icon::Heart { filled: on }, t("Избранное", "Saved")),
        Collection::Installed => (Icon::Check, t("Установленные", "Installed")),
        Collection::Mine => (Icon::Upload, t("Мои", "Mine")),
    };
    let fg = Color32::from_white_alpha(if on || resp.hovered() { 255 } else { 205 });
    let mid = rect.center().y;
    let ir = Rect::from_center_size(pos2(rect.left() + 18.0, mid), vec2(14.0, 14.0));
    glass::paint_icon(ui.ctx(), ui.painter(), ir, icon, fg);
    let small = FontId::proportional(12.5);
    ui.painter().text(pos2(rect.left() + 35.0, mid), egui::Align2::LEFT_CENTER, label, FontId::proportional(13.5), fg);
    ui.painter().text(pos2(rect.right() - 10.0, mid), egui::Align2::RIGHT_CENTER, count, small, Color32::from_white_alpha(140));
    resp
}

fn ws_chip(ui: &mut egui::Ui, label: &str, on: bool, active: bool, accent: Color32) -> egui::Response {
    let sense = if active { Sense::click() } else { Sense::hover() };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(12.5), Color32::PLACEHOLDER);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, 26.0), sense);
    let hot = active && resp.hovered();
    let (fill, line, fg) = match (on, active, hot) {
        (true, ..) => (accent, 120, 255),
        (_, true, true) => (veil(40), 90, 255),
        (_, true, _) => (veil(14), 34, 215),
        _ => (Color32::TRANSPARENT, 16, 70),
    };
    ui.painter().rect(rect, 13.0, fill, Stroke::new(1.0, Color32::from_white_alpha(line)), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, Color32::from_white_alpha(fg));
    if hot {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// A quiet text button with an icon in front.
fn icon_link(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(12.5), Color32::PLACEHOLDER);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 30.0, 26.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 8.0, veil(24));
    }
    let fg = if resp.hovered() { Color32::WHITE } else { pal().weak };
    let ir = Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), vec2(12.0, 12.0));
    glass::paint_icon(ui.ctx(), ui.painter(), ir, icon, fg);
    ui.painter().galley(pos2(rect.left() + 23.0, rect.center().y - galley.size().y * 0.5), galley, fg);
    resp
}

fn icon(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, tip: &str) -> egui::Response {
    ui.add(egui::Button::new(text).frame(false).min_size(vec2(24.0, 24.0))).on_hover_text(tip)
}

fn zone_combo(ui: &mut egui::Ui, id: &str, zone: &mut String) {
    let w = ui.available_width() - 2.0;
    egui::ComboBox::from_id_salt(id).selected_text(config::zone_name(zone)).width(w).show_ui(ui, |ui| {
        for z in ZONES {
            ui.selectable_value(zone, z.to_string(), config::zone_name(z));
        }
    });
}

const SHELF_HEAD: f32 = 54.0;
const SHELF_GAP: f32 = 12.0;

/// How many cards go side by side on a shelf this wide, and their size.
fn shelf_grid(width: f32) -> (usize, Vec2) {
    // the scroll bar takes the margin at the right
    let w = width - 24.0;
    let cols = ((w + SHELF_GAP) / 290.0).floor().clamp(2.0, 6.0);
    let cell = ((w - SHELF_GAP * (cols - 1.0)) / cols).floor();
    (cols as usize, vec2(cell, (cell / 2.4).round()))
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
        let (card_jobs, card_rx) = channel();
        let (card_tx, card_done) = channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || card_worker(card_rx, card_tx, ctx));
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
            shot: shot.map(|path| Shot { path, asked: false, started: now, steps: shot_steps(), next_step: 45 }),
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
            side_h: [0.0; 2],
            layer_more: false,
            cards: HashMap::new(),
            cards_due: 0,
            card_jobs,
            card_done,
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
                        e.ws.tags.insert("anime".into());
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

    fn receive_cards(&mut self, ctx: &egui::Context) {
        while let Ok((key, img)) = self.card_done.try_recv() {
            self.cards_due -= 1;
            if let Some(img) = img {
                let ci = ColorImage::from_rgba_premultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                self.cards.insert(key, Some(ctx.load_texture("card", ci, TextureOptions::LINEAR)));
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
        s.workshop = None;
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
        let local_name = std::mem::replace(&mut skin.name, name.clone());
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
            let _ = tx.send(WsMsg::Uploaded(local_name, res));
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
        for item in self.ws.items.iter_mut().chain(&mut self.ws.catalogue).filter(|s| s.id == id) {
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

    /// The editor's own copy of a Workshop skin.
    fn local_skin(&self, s: &WorkshopSkin) -> Option<usize> {
        self.cfg.workshop_copy(&s.id)
    }

    /// `name` was published as the Workshop skin `id`.
    fn published(&mut self, name: &str, id: String, owner_token: String) {
        if id.is_empty() || owner_token.is_empty() {
            return;
        }
        if let Some(own) = self.cfg.skins.iter_mut().find(|s| s.name == name) {
            own.workshop = Some(id.clone());
        }
        self.cfg.owned_skins.insert(id, owner_token);
    }

    fn ws_item_matches_scope(&self, s: &WorkshopSkin) -> bool {
        let in_collection = match self.ws.collection {
            Collection::All => true,
            Collection::Saved => self.is_favorite(&s.id),
            Collection::Installed => self.local_skin(s).is_some(),
            Collection::Mine => self.is_owned(&s.id),
        };
        let q = self.ws.query.trim().to_lowercase();
        in_collection
            && (q.is_empty() || [&s.name, &s.author, &s.description, &s.tags].iter().any(|text| text.to_lowercase().contains(&q)))
            && (self.ws.color_filters.is_empty() || self.ws.color_filters.iter().any(|&b| skin_matches_color(s, b)))
            && self.ws.tags.iter().all(|tag| skin_tags(s).any(|have| have == *tag))
    }

    /// The Workshop skin the window takes its colours from: the opened one, else the first in the list.
    fn leading_ws_skin(&self) -> Option<&WorkshopSkin> {
        self.ws.zoom.as_ref().or_else(|| self.ws.items.iter().find(|s| self.ws_item_matches_scope(s)))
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
                                self.cfg.link_workshop(&items);
                                self.ws.catalogue = items.clone();
                                self.ws.approved_count = Some(items.len() as u64);
                            } else if self.ws.catalogue.is_empty() {
                                self.ws.catalogue = items.clone();
                            }
                            self.ws.items = items;
                            self.ws.rebuild_catalogue_stats();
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
                        Ok(mut skin) => {
                            // the author may have renamed it since the file was made
                            if let Some(item) = self.ws.items.iter().chain(&self.ws.catalogue).find(|s| s.id == id) {
                                skin.name = item.name.clone();
                            }
                            skin.workshop = Some(id);
                            let name = self.install_skin(skin);
                            self.ws.open = false;
                            self.toast(format!("{} «{name}»", t("Установлен скин из Мастерской:", "Installed skin from Workshop:")));
                        }
                        Err(e) => self.toast(format!("{}: {e}", t("Не получилось установить скин", "Could not install skin"))),
                    }
                }
                WsMsg::Liked(id, Ok(likes)) => {
                    for item in self.ws.items.iter_mut().chain(&mut self.ws.catalogue).filter(|s| s.id == id) {
                        item.likes = likes;
                    }
                }
                WsMsg::Liked(_, Err(_)) => {}
                WsMsg::Uploaded(name, res) => match res {
                    Ok((id, owner_token)) => {
                        self.published(&name, id, owner_token);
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

    /// The window's colours follow the active skin (or the leading Workshop skin while browsing).
    fn follow_colors(&mut self, ctx: &egui::Context) {
        let target_pal = if self.ws.open {
            if let Some(s) = self.leading_ws_skin() {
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
            self.leading_ws_skin()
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

    /// What belongs to the program and not to a skin: tabs, the skin switch, settings.
    fn top_bar(&mut self, ctx: &egui::Context) {
        let p = pal();
        let blur_tex = self.screen_blur_tex(ctx);
        let bd = self.screen_backdrop(ctx);
        let top_h_id = Id::new("top_bar_glass_h");
        let prev_h = ctx.data(|d| d.get_temp::<f32>(top_h_id)).unwrap_or(50.0);
        let screen = ctx.screen_rect();
        // the glass goes to the background layer before the panel, so that the widgets are on top
        glass::paint_frosted_panel(
            &ctx.layer_painter(LayerId::background()),
            blur_tex,
            Rect::from_min_size(screen.min, vec2(screen.width(), prev_h)),
            0,
            154,
            0,
        );
        let bar = egui::TopBottomPanel::top("top")
            .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(22, 9)))
            .show(ctx, |ui| {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 36.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (mr, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                    ui.painter().image(self.brand_icon.id(), mr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                    ui.label(RichText::new(APP_NAME).size(16.0).strong().color(p.title));
                    ui.add_space(8.0);
                    let tabs = [t("Редактор", "Editor"), t("Мастерская", "Workshop")]
                        .map(|label| NavTab { label, icon: None, active_tint: None, hover_tip: None });
                    let instant = self.shot.is_some();
                    match glass::sliding_navbar(ui, Id::new("top_nav_dock"), bd.as_ref(), &tabs, usize::from(self.ws.open), 34.0, 13.0, instant) {
                        Some(0) => self.ws.open = false,
                        Some(_) => self.open_workshop(ctx),
                        None => {}
                    }
                    if matches!(self.update, Upd::Downloading | Upd::Restarting) {
                        ui.spinner();
                        let label = if self.update == Upd::Downloading { t("Обновляюсь…", "Updating…") } else { t("Перезапускаю…", "Restarting…") };
                        ui.label(RichText::new(label).small().color(p.accent2));
                    } else if let Some(r) = &self.release {
                        let text = format!("{} {}", t("Обновление", "Update"), r.version);
                        let tint = jewel_accent(p.accent);
                        let icon = Some((Icon::Download, Color32::WHITE));
                        if glass::capsule_button(ui, bd.as_ref(), icon, &text, 12.0, Color32::WHITE, 28.0, 0.0, true, |h| Glass::tinted_button(tint, 0.50, h))
                            .on_hover_text(t("Вышла новая версия Ableton Skin Lab", "A new version of Ableton Skin Lab is out"))
                            .clicked()
                        {
                            self.update_open = true;
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        self.settings_menu(ui, bd.as_ref());
                        pill_toggle(ui, &mut self.cfg.enabled, t("Скин в Live", "Skin in Live"))
                            .on_hover_text(t("Выключи — и Live вернётся к своей обычной теме", "Turn it off and Live goes back to its usual theme"));
                        let (dot, text) = if self.live_open {
                            (Color32::from_rgb(104, 224, 146), t("Live открыт", "Live is open"))
                        } else {
                            (Color32::from_rgb(112, 112, 128), t("Live закрыт", "Live is closed"))
                        };
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            ui.label(RichText::new(text).size(12.5).color(p.weak));
                            let (r, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 3.5, dot);
                        });
                        if !self.engine_on
                            && ui
                                .add(hairline_btn(t("Запустить фон", "Start engine"), 26.0))
                                .on_hover_text(t("Фоновая часть Ableton Skin Lab рисует картинки поверх Live", "The background part of Ableton Skin Lab draws the pictures over Live"))
                                .clicked()
                        {
                            config::start_engine();
                            self.next_status = Instant::now() + Duration::from_millis(1500);
                        }
                    });
                });
            });
        let h = bar.response.rect.height();
        if (h - prev_h).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(top_h_id, h));
            ctx.request_repaint();
        }
    }

    fn settings_menu(&mut self, ui: &mut egui::Ui, bd: Option<&glass::Backdrop>) {
        let button = round_button(ui, bd, Icon::Gear, t("Настройки", "Settings"), true, Glass::clear_button);
        let (mut check, mut ai) = (false, false);
        drop_menu(ui, Id::new("settings"), &button, egui::Align2::RIGHT_TOP, 250.0, true, |ui| {
            let now = usize::from(lang::english());
            if let Some(i) = segmented(ui, "lang", &[("Русский", ""), ("English", "")], now, ui.available_width()) {
                let lang = ["ru", "en"][i];
                self.cfg.lang = lang.into();
                lang::set(lang);
            }
            ui.add_space(8.0);
            egui::Frame::NONE.inner_margin(Margin::symmetric(10, 0)).show(ui, |ui| {
                let mut auto = self.autostart;
                if toggle_row(ui, &mut auto, t("Запускать вместе с Windows", "Start with Windows")).changed() {
                    config::set_autostart(auto);
                    self.autostart = config::autostart();
                }
                let auto_update = toggle_row(ui, &mut self.cfg.auto_update, t("Обновлять автоматически", "Update automatically"));
                if auto_update.changed() && self.cfg.auto_update {
                    self.auto_update_attempted = false;
                    self.update_error = None;
                    check = self.release.is_none() && !update::in_build_dir();
                    if check {
                        self.check_update(false, ui.ctx());
                    }
                }
            });
            ui.add_space(6.0);
            let label = if self.update == Upd::Checking(true) { t("Проверяю…", "Checking…") } else { t("Проверить обновления", "Check for updates") };
            if menu_row(ui, Some(Icon::Refresh), label).clicked() {
                self.check_update(true, ui.ctx());
            }
            let on = self.ai.server.is_some() || (self.shot.is_some() && self.cfg.ai_api.enabled);
            let row = menu_row(ui, Some(Icon::Sparkle), t("Доступ для нейросети (AI API)", "Access for AI agents (AI API)"));
            if on {
                ui.painter().circle_filled(pos2(row.rect.right() - 12.0, row.rect.center().y), 3.5, Color32::from_rgb(52, 199, 89));
            }
            ai = row.clicked();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(RichText::new(format!("{} {}", t("Версия", "Version"), update::VERSION)).size(12.0).color(pal().weak));
                ui.label(RichText::new("·").size(12.0).color(pal().weak));
                ui.hyperlink_to(RichText::new("blueberry").size(12.0), AUTHOR_URL).on_hover_text(AUTHOR_URL);
            });
        });
        if ai {
            ui.memory_mut(|m| m.close_popup());
            self.open_ai_modal();
        }
    }

    fn side_panel(&mut self, ctx: &egui::Context) {
        let blur_tex = self.screen_blur_tex(ctx);
        egui::SidePanel::right("side")
            .resizable(true)
            .show_separator_line(false)
            .default_width(372.0)
            .width_range(340.0..=490.0)
            .frame(egui::Frame::new().inner_margin(Margin { left: 0, right: 22, top: 14, bottom: 14 }))
            .show(ctx, |ui| {
                // as tall as what is in it (measured in the last frame), never past the window
                let (area, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
                let [content_h, bar_h] = self.side_h;
                let card = Rect::from_min_size(area.min, vec2(area.width(), (content_h + bar_h + 28.0).min(area.height())));
                glass::paint_frosted_panel(ui.painter(), blur_tex, card, 15, 162, 118);
                let inner = card.shrink2(vec2(16.0, 14.0));
                let (top, bottom) = inner.split_top_bottom_at_y(inner.bottom() - bar_h);
                // the scroll bar goes in the margin, not over the values
                let top = Rect::from_min_max(top.min, top.max + vec2(12.0, 0.0));
                let mut tu = ui.new_child(UiBuilder::new().max_rect(top).layout(Layout::top_down(Align::LEFT)));
                let out = egui::ScrollArea::vertical().auto_shrink([false, true]).show(&mut tu, |ui| {
                    ui.set_max_width(inner.width());
                    ui.spacing_mut().item_spacing.y = 4.0;
                    self.layers_ui(ui);
                    if let Some(i) = self.sel {
                        divider(ui);
                        self.layer_ui(ui, i);
                    }
                    divider(ui);
                    self.colors_ui(ui);
                });
                let mut bu = ui.new_child(UiBuilder::new().max_rect(bottom).layout(Layout::top_down(Align::LEFT)));
                let bar_h = self.apply_bar(&mut bu);
                let now = [out.content_size.y, bar_h];
                if (now[0] - self.side_h[0]).abs() + (now[1] - self.side_h[1]).abs() > 0.5 {
                    self.side_h = now;
                    ctx.request_repaint();
                }
            });
    }

    /// Live takes new interface colours only from here: a new theme brings Live to the front.
    /// Nothing to apply, nothing to see. Returns its height.
    fn apply_bar(&mut self, ui: &mut egui::Ui) -> f32 {
        let pending = self.skin().draft.is_some();
        let problem = self.problem.clone().filter(|_| !pending && self.engine_on && self.live_open);
        if !pending && problem.is_none() {
            return 0.0;
        }
        divider(ui);
        if let Some(e) = problem {
            let text = format!(
                "{}: {e}. {}",
                t("Не получилось сменить тему в Live", "Could not switch Live's theme"),
                t("Скоро попробую ещё раз.", "Another try is coming soon.")
            );
            ui.label(RichText::new(text).small().color(Color32::from_rgb(255, 140, 120)));
            return ui.min_rect().height();
        }
        ui.label(RichText::new(t("Новые цвета пока только в превью", "The new colours are only in the preview so far")).size(12.0).color(pal().weak));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let w = ui.available_width();
            if ui.add_sized(vec2(w - 108.0, 34.0), primary(t("Применить в Live", "Apply to Live"), 34.0)).clicked() {
                self.apply_colors();
            }
            if ui
                .add_sized(vec2(100.0, 34.0), hairline_btn(t("Отменить", "Revert"), 34.0))
                .on_hover_text(t("Вернуть цвета, которые сейчас в Live", "Back to the colours Live has now"))
                .clicked()
            {
                self.skin_mut().draft = None;
            }
        });
        ui.min_rect().height()
    }

    fn layers_ui(&mut self, ui: &mut egui::Ui) {
        section(ui, t("Картинки", "Pictures"), |_| {});
        let p = pal();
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
            let hint = t("Брось картинку на любую панель в превью или добавь её кнопкой.", "Drop a picture on any panel in the preview, or add one with the button.");
            ui.label(RichText::new(hint).size(12.5).color(p.weak));
            ui.add_space(4.0);
        }
        let n = rows.len();
        let mut act = None;
        for (i, (path, name, zone, hidden, failed)) in rows.iter().enumerate().rev() {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let hovered = ui.rect_contains_pointer(rect);
            let selected = self.sel == Some(i);
            let (fill, line) = match (selected, hovered) {
                (true, _) => (p.select, p.accent.gamma_multiply(0.85)),
                (_, true) => (p.row_hover, Color32::from_white_alpha(46)),
                _ => (p.row, p.line),
            };
            ui.painter().rect(rect, 9.0, fill, Stroke::new(1.0, line), StrokeKind::Inside);
            if resp.clicked() {
                act = Some(Act::Select(i));
            }

            let tr = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(58.0, 40.0));
            match self.thumb(ui.ctx(), path) {
                Some(tex) => paint_rounded_image(ui, tr, &tex, cover_uv(tex.size(), tr), CornerRadius::same(6)),
                None => drop(ui.painter().rect_filled(tr, 6.0, p.deep)),
            }
            if *hidden {
                ui.painter().rect_filled(tr, 6.0, Color32::from_black_alpha(150));
            }

            let mut x = rect.right() - 6.0;
            let mut button = |ui: &mut egui::Ui, icon: Icon, tip: &str| {
                x -= 26.0;
                let r = Rect::from_min_size(pos2(x, rect.center().y - 13.0), vec2(26.0, 26.0));
                let resp = ui.interact(r, ui.id().with(("layer", i, tip)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let col = Color32::from_white_alpha(if resp.hovered() { 255 } else { 150 });
                glass::paint_icon(ui.ctx(), ui.painter(), r.shrink(6.0), icon, col);
                resp.on_hover_text(tip).clicked()
            };
            if hovered || selected {
                if button(ui, Icon::Close, t("Убрать из скина", "Remove from the skin")) {
                    act = Some(Act::Remove(i));
                }
            }
            if hovered || selected || *hidden {
                let tip = if *hidden { t("Показать", "Show") } else { t("Спрятать", "Hide") };
                if button(ui, Icon::Eye { off: *hidden }, tip) {
                    act = Some(Act::Hide(i));
                }
            }
            if (hovered || selected) && n > 1 {
                if i > 0 && button(ui, Icon::ChevronDown, t("Под нижнюю картинку", "Below the next picture")) {
                    act = Some(Act::Swap(i, i - 1));
                }
                if i + 1 < n && button(ui, Icon::ChevronUp, t("Поверх верхней картинки", "Above the previous picture")) {
                    act = Some(Act::Swap(i, i + 1));
                }
            }

            let text = Rect::from_min_max(pos2(tr.right() + 10.0, rect.top() + 7.0), pos2(x - 4.0, rect.bottom()));
            let mut tu = ui.new_child(UiBuilder::new().max_rect(text).layout(Layout::top_down(Align::LEFT)));
            tu.spacing_mut().item_spacing.y = 1.0;
            let title = RichText::new(*zone).size(13.5).strong().color(if *hidden { p.weak } else { p.strong });
            tu.add(egui::Label::new(title).truncate().selectable(false));
            let sub = if *failed {
                RichText::new(t("не открылась", "did not open")).color(Color32::from_rgb(255, 120, 120))
            } else {
                RichText::new(name.as_str()).color(p.weak)
            };
            tu.add(egui::Label::new(sub.size(11.5)).truncate().selectable(false));
        }
        if let Some(a) = act {
            self.apply(a);
        }
        ui.add_space(4.0);
        let w = ui.available_width();
        let label = t("+ Добавить картинку", "+ Add a picture");
        let size = vec2(w, 34.0);
        let add = if n == 0 { ui.add_sized(size, primary(label, 34.0)) } else { ui.add_sized(size, hairline_btn(label, 34.0)) };
        let mut into = None;
        drop_menu(ui, Id::new("add_picture"), &add, egui::Align2::LEFT_TOP, w - 18.0, false, |ui| {
            for zone in ZONES {
                if menu_row(ui, None, config::zone_name(zone)).clicked() {
                    into = Some(zone);
                }
            }
        });
        if let Some(zone) = into {
            for f in pick_files() {
                self.add_picture(&f, zone);
            }
        }
    }

    /// The selected picture's own settings.
    fn layer_ui(&mut self, ui: &mut egui::Ui, i: usize) {
        if i >= self.skin().layers.len() {
            self.sel = None;
            return;
        }
        let mut act = None;
        let mut done = false;
        section(ui, t("Выбранная картинка", "Selected picture"), |ui| done = icon_link(ui, Icon::Check, t("Готово", "Done")).clicked());
        let has_window_bg = self.skin().layers.iter().any(|l| l.zone == "window" && l.fit != Fit::Free && !l.hidden);
        let mut more = self.layer_more;
        let full = ui.available_width();
        let half = vec2((full - 8.0) * 0.5, 30.0);
        let skin = self.skin_mut();
        let l = &mut skin.layers[i];
        zone_combo(ui, "layer_zone", &mut l.zone);
        const FITS: [Fit; 3] = [Fit::Cover, Fit::Contain, Fit::Free];
        let names = [
            (t("Заполнить", "Fill"), t("Картинка закрывает всю панель, лишнее обрезается", "The picture covers the whole panel; what sticks out is cut off")),
            (t("Целиком", "Whole"), t("Видна вся картинка, по бокам — её размытые края", "The whole picture shows; its blurred edges fill the sides")),
            (t("Наклейка", "Sticker"), t("Просто картинка: двигай и меняй размер как хочешь", "Just the picture: move and resize it as you like")),
        ];
        let now = FITS.iter().position(|f| *f == l.fit).unwrap_or(0);
        if let Some(n) = segmented(ui, "fit", &names, now, full) {
            l.fit = FITS[n];
            if l.fit == Fit::Free {
                l.zoom = l.zoom.min(0.8);
            }
            clamp_layer(l);
        }
        ui.add_space(4.0);

        let pct = |v: f32| format!("{:.0} %", v * 100.0);
        let lo_zoom = if l.fit == Fit::Cover { 1.0 } else { 0.05 };
        if prism_slider(ui, t("Размер", "Size"), pct(l.zoom), &mut l.zoom, lo_zoom..=6.0, false) {
            clamp_layer(l);
        }
        let bright = if l.ink { t("Яркость линий", "Line brightness") } else { t("Яркость", "Brightness") };
        prism_slider(ui, bright, pct(l.brightness), &mut l.brightness, 0.0..=1.5, false);
        prism_slider(ui, t("Непрозрачность", "Opacity"), pct(l.opacity), &mut l.opacity, 0.0..=1.0, false);
        prism_slider(ui, t("Размытие", "Blur"), format!("{:.0} px", l.blur), &mut l.blur, 0.0..=60.0, false);
        ui.add_space(4.0);
        toggle_row(ui, &mut l.ink, t("Только линии, без бумаги", "Lines only, no paper")).on_hover_text(t(
            "Для рисунков на светлой бумаге: бумага исчезает, линии остаются",
            "For drawings on light paper: the paper disappears, the lines stay",
        ));
        if l.ink {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Цвет линий", "Line colour")).size(12.5).color(pal().text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.color_edit_button_srgb(&mut l.ink_color));
            });
        } else {
            toggle_row(ui, &mut l.screen, t("Растворить чёрный фон", "Melt the black background")).on_hover_text(t(
                "Для картинок на тёмном фоне: чёрное сливается с панелью Live, видно только светлое",
                "For pictures on a dark background: black melts into Live's panel, only the light parts show",
            ));
        }

        let chevron = if more { Icon::ChevronUp } else { Icon::ChevronDown };
        if icon_link(ui, chevron, t("Точная настройка", "Fine tuning")).clicked() {
            more = !more;
        }
        if more {
            let (lo, hi) = if l.fit == Fit::Cover { (0.0, 1.0) } else { (-1.0, 2.0) };
            prism_slider(ui, t("Сдвиг вбок", "Shift across"), pct(l.anchor[0]), &mut l.anchor[0], lo..=hi, false);
            prism_slider(ui, t("Сдвиг вниз", "Shift down"), pct(l.anchor[1]), &mut l.anchor[1], lo..=hi, false);
            if l.fit != Fit::Cover || l.zoom < 1.0 {
                prism_slider(ui, t("Мягкий край", "Soft edge"), pct(l.soft), &mut l.soft, 0.0..=0.5, false);
            }
            if l.zone != "window" && has_window_bg {
                let panel = skin.panels.entry(l.zone.clone()).or_default();
                prism_slider(ui, t("Фон окна", "Window picture"), pct(panel.backdrop), &mut panel.backdrop, 0.0..=1.0, false);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add_sized(half, hairline_btn(t("Повернуть", "Rotate"), 30.0)).clicked() {
                    l.rotate = (l.rotate + 1) % 4;
                }
                if ui.add_sized(half, hairline_btn(t("Отразить", "Mirror"), 30.0)).clicked() {
                    l.mirror = !l.mirror;
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add_sized(half, hairline_btn(t("Заменить…", "Replace…"), 30.0)).clicked() {
                    act = Some(Act::Replace(i));
                }
                if ui.add_sized(half, hairline_btn(t("Дублировать", "Duplicate"), 30.0)).on_hover_text("Ctrl+D").clicked() {
                    act = Some(Act::Duplicate(i));
                }
            });
        }
        let hint = t("В превью: тяни, чтобы двигать, колёсико меняет размер.", "In the preview: drag to move, scroll to resize.");
        ui.label(RichText::new(hint).size(11.5).color(pal().weak));
        self.layer_more = more;
        if let Some(a) = act {
            self.apply(a);
        } else if done {
            self.sel = None;
        }
    }

    fn colors_ui(&mut self, ui: &mut egui::Ui) {
        let mut colors = self.skin().wanted().clone();
        let c = &mut colors;
        section(ui, t("Цвета Live", "Live's colours"), |ui| {
            let r = icon_link(ui, Icon::Refresh, t("Сбросить", "Reset")).on_hover_text(t("Обычные цвета Live", "Live's usual colours"));
            if r.clicked() {
                *c = Colors { manual: true, ..Colors::default() };
            }
        });
        let layers = &self.skin().layers;
        let source = self
            .sel
            .and_then(|i| layers.get(i))
            .or_else(|| ["window", "lanes"].iter().find_map(|z| layers.iter().find(|l| !l.hidden && l.zone == *z)))
            .or_else(|| layers.iter().find(|l| !l.hidden))
            .map(|l| l.picture.clone());
        let w = ui.available_width();
        let mut from_picture = None;
        if let Some(path) = source {
            let tip = t("Возьмёт цвета выбранной картинки, а если не выбрана — главной", "Takes the colours of the selected picture, or else of the main one");
            if ui.add_sized(vec2(w, 34.0), hairline_btn(t("Подобрать по картинке", "Match the picture"), 34.0)).on_hover_text(tip).clicked() {
                from_picture = Some(path);
            }
            ui.add_space(2.0);
        }

        let mut manual = false;
        let palette = c.palette.clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let half = (w - 8.0) * 0.5;
            manual |= colour_well(ui, t("Кнопки", "Buttons"), t("Кнопки, выделение и всё, что мигает", "Buttons, selection and whatever blinks"), &mut c.accent1, &palette, half);
            manual |= colour_well(ui, t("Клипы", "Clips"), t("Клипы и выделение времени", "Clips and the time selection"), &mut c.accent2, &palette, half);
        });
        ui.add_space(4.0);
        manual |= prism_slider(ui, t("Оттенок", "Hue"), format!("{:.0}°", c.hue), &mut c.hue, 0.0..=360.0, true);
        let pct = |v: f32| format!("{:.0} %", v * 100.0);
        let mut tint = c.tint / 0.06;
        if prism_slider(ui, t("Окраска", "Tint"), pct(tint), &mut tint, 0.0..=1.0, false) {
            c.tint = tint * 0.06;
            manual = true;
        }
        manual |= prism_slider(ui, t("Затемнение", "Darkness"), pct(c.depth), &mut c.depth, 0.0..=1.0, false);
        manual |= prism_slider(ui, t("Насыщенность", "Saturation"), pct(c.saturation), &mut c.saturation, 0.0..=1.0, false);
        c.manual |= manual;
        if colors != *self.skin().wanted() {
            self.set_draft(colors);
        }
        if let Some(path) = from_picture {
            self.colors_from(&path);
        }
        let mut rim = self.skin().readable;
        if prism_slider(ui, t("Обводка текста", "Text outline"), pct(rim), &mut rim, 0.0..=1.0, false) {
            self.skin_mut().readable = rim;
        }
    }

    fn central(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(Margin { left: 22, right: 14, top: 14, bottom: 14 }))
            .show(ctx, |ui| {
                const GAP: f32 = 12.0;
                let full = ui.available_rect_before_wrap();
                if let Err(e) = &self.pv {
                    ui.label(RichText::new(format!("{}: {e}", t("Превью не работает", "The preview does not work"))).color(Color32::from_rgb(255, 140, 120)));
                    return;
                }
                let Some(fs) = self.frame.as_ref().map(|f| f.snap.size) else { return };
                let (bar, rest) = full.split_top_bottom_at_y(full.top() + 34.0);
                let mut bu = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
                self.skin_bar(&mut bu);

                // the preview is as wide as the window lets it, as long as the shelf keeps one row
                let open = anim::spring_f32(ctx, Id::new("editor_shelf_spring"), if self.shelf_open { 1.0 } else { 0.0 }, Spring::SMOOTH, self.shot.is_some()).clamp(0.0, 1.0);
                let one_row = SHELF_HEAD + shelf_grid(full.width()).1.y + 22.0;
                let area = Rect::from_min_max(pos2(full.left(), rest.top() + GAP), pos2(full.right(), full.bottom() - GAP - egui::lerp(SHELF_HEAD..=one_row, open)));
                let aspect = fs[0] as f32 / fs[1].max(1) as f32;
                let w = area.width().min(area.height() * aspect);
                let size = vec2(w, w / aspect);
                let slack = (area.height() - size.y) * 0.5 * (1.0 - open);
                let img = Rect::from_min_size(pos2(area.center().x - size.x * 0.5, area.top() + slack), size);
                self.render_preview(ctx, size.x * ctx.pixels_per_point());
                self.stage_ui(ui, img, fs);

                let top = egui::lerp((full.bottom() - SHELF_HEAD)..=(img.bottom() + GAP), open);
                self.editor_skin_shelf(ctx, ui, Rect::from_min_max(pos2(full.left(), top), full.max));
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
        let painter = ui.painter_at(img.expand(6.0));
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

    /// What is done to the skin as a whole: its name, sharing it, copies.
    fn skin_bar(&mut self, ui: &mut egui::Ui) {
        let p = pal();
        let bd = self.screen_backdrop(ui.ctx());
        let name = self.skin().name.clone();
        let mut rename = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let tip = t("Копия, файл, удаление", "Copy, file, delete");
            let dots = round_button(ui, bd.as_ref(), Icon::Dots, tip, true, Glass::clear_button);
            drop_menu(ui, Id::new("skin_menu"), &dots, egui::Align2::RIGHT_TOP, 210.0, false, |ui| {
                rename = menu_row(ui, Some(Icon::Edit), t("Переименовать", "Rename")).clicked();
                if menu_row(ui, Some(Icon::Plus), t("Сделать копию", "Make a copy")).clicked() {
                    self.copy_skin();
                }
                if menu_row(ui, Some(Icon::Download), t("Сохранить в файл", "Save to a file")).clicked() {
                    self.export_current_skin();
                }
                if self.cfg.skins.len() > 1 && menu_row(ui, Some(Icon::Trash), t("Удалить", "Delete")).clicked() {
                    self.dialog = Some(Dialog::Delete(self.cfg.active));
                }
            });
            let icon = Some((Icon::Upload, Color32::WHITE));
            if glass::capsule_button(ui, bd.as_ref(), icon, t("Поделиться", "Share"), 13.0, Color32::WHITE, 36.0, 0.0, true, Glass::clear_button)
                .on_hover_text(t("Опубликовать этот скин в Мастерской", "Publish this skin in the Workshop"))
                .clicked()
            {
                self.open_share();
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let sample = self.frame.as_ref().is_some_and(|f| f.stand_in);
                let title = egui::Label::new(RichText::new(&name).size(21.0).strong().color(p.title)).truncate().selectable(false).sense(Sense::click());
                rename |= ui.add(title).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(t("Переименовать", "Rename")).clicked();
                if sample {
                    ui.add_space(6.0);
                    let hint = t("на примере чужого окна: открой Live, и здесь будет твоё", "on a sample window: open Live and yours shows up here");
                    ui.add(egui::Label::new(RichText::new(hint).size(12.5).color(p.weak)).truncate());
                }
            });
        });
        if rename {
            self.dialog = Some(Dialog::Rename(self.cfg.active, name));
            self.focus_dialog = true;
        }
    }

    /// Under the preview: the user's skins, and the Workshop's to pick from without leaving.
    fn editor_skin_shelf(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, shelf: Rect) {
        let p = pal();
        let bd = self.screen_backdrop(ctx);
        glass::paint_frosted_panel(ui.painter(), self.screen_blur_tex(ctx), shelf, 15, 162, 118);
        let (head, body) = shelf.split_top_bottom_at_y(shelf.top() + SHELF_HEAD);
        let mut hu = ui.new_child(UiBuilder::new().max_rect(head.shrink2(vec2(12.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
        self.shelf_header(ctx, &mut hu, bd.as_ref());
        if !self.shelf_open {
            return;
        }

        let body = Rect::from_min_max(pos2(body.left() + 12.0, body.top()), pos2(body.right(), body.bottom() - 2.0));
        let mut su = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::LEFT)));
        let (cols, cell) = shelf_grid(shelf.width());
        let needle = self.shelf_query.trim().to_lowercase();
        let mut act = WsActions::default();
        egui::ScrollArea::vertical().id_salt(("shelf", self.shelf_tab as u8)).auto_shrink([false, false]).show(&mut su, |ui| {
            let cells = |ui: &mut egui::Ui, n: usize| {
                let size = vec2(ui.available_width(), n.div_ceil(cols) as f32 * (cell.y + SHELF_GAP));
                let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                move |i: usize| Rect::from_min_size(area.min + vec2((i % cols) as f32 * (cell.x + SHELF_GAP), (i / cols) as f32 * (cell.y + SHELF_GAP)), cell)
            };
            let message = |ui: &mut egui::Ui, text: &str| {
                ui.vertical_centered(|ui| {
                    ui.add_space(cell.y * 0.4);
                    ui.label(RichText::new(text).size(14.0).color(p.weak));
                });
            };
            if self.shelf_tab == ShelfTab::Mine {
                let found: Vec<usize> = (0..self.cfg.skins.len()).filter(|&i| self.cfg.skins[i].name.to_lowercase().contains(&needle)).collect();
                if found.is_empty() {
                    message(ui, t("Такого скина нет", "There is no such skin"));
                    return;
                }
                let at = cells(ui, found.len());
                for (n, i) in found.into_iter().enumerate() {
                    self.paint_my_card(ui, i, at(n));
                }
            } else {
                let pool = if self.ws.catalogue.is_empty() { &self.ws.items } else { &self.ws.catalogue };
                let mut found: Vec<&WorkshopSkin> =
                    pool.iter().filter(|s| [&s.name, &s.author, &s.tags, &s.description].iter().any(|text| text.to_lowercase().contains(&needle))).collect();
                if found.is_empty() {
                    message(ui, if self.ws.loading { t("Загружаю…", "Loading…") } else { t("В Мастерской такого нет", "The Workshop has no such skin") });
                    return;
                }
                found.sort_by(|a, b| self.shelf_sort.order(a, b));
                let at = cells(ui, found.len());
                for (n, item) in found.into_iter().enumerate() {
                    self.paint_ws_card(ui, item, at(n), None, &mut act);
                }
            }
        });
        self.ws_act(ctx, act);
    }

    fn shelf_header(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, bd: Option<&glass::Backdrop>) {
        ui.spacing_mut().item_spacing.x = 10.0;
        let instant = self.shot.is_some();
        let count = |name: &str, n: usize| if n > 0 { format!("{name} · {n}") } else { name.to_string() };
        let mine = count(t("Мои скины", "My skins"), self.cfg.skins.len());
        let theirs = count(t("Мастерская", "Workshop"), self.ws.catalogue.len().max(self.ws.approved_count.unwrap_or(0) as usize));
        let tabs = [&mine, &theirs].map(|label| NavTab { label, icon: None, active_tint: None, hover_tip: None });
        if let Some(i) = glass::sliding_navbar(ui, Id::new("editor_shelf_tabs"), bd, &tabs, usize::from(self.shelf_tab == ShelfTab::Workshop), 34.0, 12.5, instant) {
            self.shelf_open = true;
            self.shelf_tab = if i == 0 { ShelfTab::Mine } else { ShelfTab::Workshop };
            if i == 1 && !self.ws.loaded_once && !self.ws.loading {
                self.refresh_workshop(ctx);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (icon, tip) = if self.shelf_open {
                (Icon::ChevronDown, t("Свернуть, чтобы превью стало больше", "Fold to make the preview larger"))
            } else {
                (Icon::ChevronUp, t("Развернуть", "Unfold"))
            };
            if round_button(ui, bd, icon, tip, true, Glass::clear_button).clicked() {
                self.shelf_open = !self.shelf_open;
            }
            if self.shelf_tab == ShelfTab::Mine {
                if round_button(ui, bd, Icon::Folder, t("Открыть скин из файла .skinlab", "Open a skin from a .skinlab file"), true, Glass::clear_button).clicked() {
                    self.import_skin_dialog();
                }
                let tint = jewel_accent(pal().accent);
                let icon = Some((Icon::Plus, Color32::WHITE));
                if glass::capsule_button(ui, bd, icon, t("Новый скин", "New skin"), 13.0, Color32::WHITE, 36.0, 0.0, true, |h| Glass::tinted_button(tint, 0.48, h)).clicked() {
                    self.dialog = Some(Dialog::New(String::new()));
                    self.focus_dialog = true;
                }
            }
            if self.shelf_open {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    // the search takes what the sorting leaves
                    let sorting = if self.shelf_tab == ShelfTab::Workshop { 330.0 } else { 0.0 };
                    let w = (ui.available_width() - sorting).clamp(0.0, 260.0);
                    if w > 90.0 {
                        search_box(ui, bd, vec2(w, 34.0), &mut self.shelf_query, t("Найти скин…", "Find a skin…"));
                    }
                    if self.shelf_tab == ShelfTab::Workshop {
                        if let Some(sort) = sort_dock(ui, "editor_shelf_sort", bd, self.shelf_sort, 34.0, 12.5, instant) {
                            self.shelf_sort = sort;
                        }
                    }
                });
            }
        });
    }

    /// The skin as Live would show it, small. `None` while it is being drawn.
    fn skin_card(&mut self, i: usize) -> Option<TextureHandle> {
        if i == self.cfg.active {
            return self.tex.clone();
        }
        let f = self.frame.as_ref()?;
        let skin = &self.cfg.skins[i];
        // drawn anew when the skin or Live's panels change, not with every snapshot
        let key = config::fnv(&serde_json::to_vec(&(skin, f.snap.size, &f.snap.zones)).unwrap_or_default());
        if let Some(card) = self.cards.get(&key) {
            return card.clone();
        }
        if self.cards.len() > self.cfg.skins.len() * 2 + 20 {
            self.cards.clear();
        }
        self.cards.insert(key, None);
        self.cards_due += 1;
        let _ = self.card_jobs.send(CardJob { key, skin: skin.clone(), snap: f.snap.clone(), px: f.px.clone(), from: f.from.clone() });
        None
    }

    /// One of the user's own skins: a click puts it on.
    fn paint_my_card(&mut self, ui: &mut egui::Ui, i: usize, rect: Rect) {
        if !rect.intersects(ui.clip_rect().expand(rect.height())) {
            return;
        }
        const RADIUS: u8 = 14;
        let p = pal();
        let active = i == self.cfg.active;
        let resp = ui.interact(rect, Id::new(("my_card", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let hovered = ui.rect_contains_pointer(rect);
        match self.skin_card(i) {
            Some(tex) => paint_rounded_image(ui, rect, &tex, cover_uv(tex.size(), rect), CornerRadius::same(RADIUS)),
            None => drop(ui.painter().rect_filled(rect, CornerRadius::same(RADIUS), Pal::of(self.cfg.skins[i].wanted()).deep)),
        }
        glass::paint_title_scrim(ui.painter(), rect, RADIUS, 74.0, 226);

        let foot = Rect::from_min_max(pos2(rect.left() + 13.0, rect.bottom() - 41.0), rect.max - vec2(11.0, 11.0));
        let mut fu = ui.new_child(UiBuilder::new().max_rect(foot).layout(Layout::right_to_left(Align::Center)));
        fu.spacing_mut().item_spacing.x = 6.0;
        let mut dialog = None;
        if hovered {
            let mut button = |icon: Icon, tip: &str| {
                let icon = Some((icon, Color32::WHITE));
                glass::capsule_button(&mut fu, None, icon, "", 12.0, Color32::WHITE, 30.0, 30.0, true, |h| Glass::tinted_button(GRAPHITE, 0.62, h)).on_hover_text(tip).clicked()
            };
            if self.cfg.skins.len() > 1 && button(Icon::Trash, t("Удалить", "Delete")) {
                dialog = Some(Dialog::Delete(i));
            }
            if button(Icon::Edit, t("Переименовать", "Rename")) {
                dialog = Some(Dialog::Rename(i, self.cfg.skins[i].name.clone()));
            }
        } else if active {
            let (r, _) = fu.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            fu.painter().circle_filled(r.center(), 12.0, jewel_accent(p.accent));
            glass::paint_icon(fu.ctx(), fu.painter(), r.shrink(6.0), Icon::Check, Color32::WHITE);
        }
        fu.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let name = RichText::new(&self.cfg.skins[i].name).size(15.0).strong().color(Color32::WHITE);
            ui.add(egui::Label::new(name).truncate().selectable(false));
        });

        let (w, rim) = match (active, hovered) {
            (true, _) => (2.0, p.accent),
            (_, true) => (1.6, p.accent.gamma_multiply(0.95)),
            _ => (1.0, Color32::from_white_alpha(44)),
        };
        ui.painter().rect_stroke(rect, RADIUS as f32, Stroke::new(w, rim), StrokeKind::Inside);
        if dialog.is_some() {
            self.dialog = dialog;
            self.focus_dialog = true;
        } else if resp.clicked() && !active {
            self.cfg.active = i;
            self.sel = None;
            self.drag = None;
        }
    }

    fn toast_area(&self, ctx: &egui::Context) {
        let Some((msg, _)) = self.toast.as_ref().filter(|(_, at)| at.elapsed() < Duration::from_secs(6)) else { return };
        let p = pal();
        egui::Area::new(Id::new("toast"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -22.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(p.window)
                    .stroke(Stroke::new(1.0, Color32::from_white_alpha(60)))
                    .corner_radius(12.0)
                    .inner_margin(Margin::symmetric(16, 10))
                    .show(ui, |ui| ui.label(RichText::new(msg.as_str()).size(13.5).color(p.title)));
            });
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
        let Some(dialog) = &mut self.dialog else { return };
        let current = match dialog {
            Dialog::Rename(i, _) | Dialog::Delete(i) => self.cfg.skins[*i].name.clone(),
            Dialog::New(_) => String::new(),
        };
        let focus = std::mem::take(&mut self.focus_dialog);
        let (mut ok, mut cancel) = (false, false);
        let frame = egui::Frame::popup(&ctx.style()).corner_radius(14.0).inner_margin(Margin::same(20));
        let modal = egui::Modal::new(Id::new("dialog")).frame(frame).show(ctx, |ui| {
            ui.set_width(380.0);
            let (title, button) = match dialog {
                Dialog::New(_) => (t("Новый скин", "New skin"), t("Создать", "Create")),
                Dialog::Rename(..) => (t("Переименовать скин", "Rename skin"), t("Готово", "Done")),
                Dialog::Delete(_) => (t("Удалить скин?", "Delete the skin?"), t("Удалить", "Delete")),
            };
            ui.heading(title);
            ui.add_space(6.0);
            match dialog {
                Dialog::New(name) | Dialog::Rename(_, name) => {
                    let r = ui.add(egui::TextEdit::singleline(name).hint_text(t("Название скина", "Skin name")).desired_width(f32::INFINITY));
                    if focus {
                        r.request_focus();
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        ok = true;
                    }
                }
                Dialog::Delete(_) => {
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
                Some(Dialog::Rename(i, name)) => {
                    let name = name.trim().to_string();
                    if !name.is_empty() && name != current {
                        let name = self.unique_name(&name);
                        self.cfg.skins[i].name = name;
                    }
                }
                Some(Dialog::Delete(i)) => {
                    if i == self.cfg.active {
                        self.sel = None;
                    }
                    self.cfg.remove_skin(i);
                }
                None => {}
            }
        } else if cancel {
            self.dialog = None;
        }
    }

    fn workshop_view(&mut self, ctx: &egui::Context) {
        const SIDEBAR_W: f32 = 244.0;
        const GAP: f32 = 14.0;
        let p = pal();
        let bd = self.screen_backdrop(ctx);
        let blur_tex = self.screen_blur_tex(ctx);
        let accent = jewel_accent(p.accent);
        let mut act = WsActions::default();
        let (mut do_refresh, mut do_share, mut do_import, mut show_all) = (false, false, false, false);
        let filtered = self.ws.collection != Collection::All || self.ws.narrowed();

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(9, 9, 13, 86))
                    .inner_margin(Margin { left: 22, right: 22, top: 14, bottom: 0 }),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let hint = t("Название, автор, тег…", "Name, author, tag…");
                    let (edit, cleared) = search_box(ui, bd.as_ref(), vec2(SIDEBAR_W, 36.0), &mut self.ws.query, hint);
                    if edit.changed() {
                        self.ws.search_due = Some(Instant::now() + Duration::from_millis(260));
                    }
                    if cleared || (edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                        self.ws.search_due = None;
                        do_refresh = true;
                    }

                    ui.add_space(GAP);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let open = self.ws.filter_open;
                    let tip = if open { t("Скрыть фильтры", "Hide filters") } else { t("Показать фильтры", "Show filters") };
                    if round_button(ui, bd.as_ref(), Icon::Sliders, tip, true, |h| {
                        if open {
                            Glass::navbar_indicator(h)
                        } else if filtered {
                            Glass::tinted_button(accent, 0.48, h)
                        } else {
                            Glass::clear_button(h)
                        }
                    })
                    .clicked()
                    {
                        self.ws.filter_open = !open;
                    }
                    if let Some(sort) = sort_dock(ui, "ws_sort_dock", bd.as_ref(), self.ws.sort, 36.0, 13.0, self.shot.is_some()) {
                        self.ws.set_sort(sort);
                        do_refresh = true;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        do_share = glass::capsule_button(
                            ui,
                            bd.as_ref(),
                            Some((Icon::Plus, Color32::WHITE)),
                            t("Поделиться скином", "Share skin"),
                            13.0,
                            Color32::WHITE,
                            36.0,
                            0.0,
                            true,
                            |h| Glass::tinted_button(accent, 0.48, h),
                        )
                        .clicked();
                        let tip = t("Открыть скин из файла .skinlab", "Open a skin from a .skinlab file");
                        do_import = round_button(ui, bd.as_ref(), Icon::Folder, tip, true, Glass::clear_button).clicked();
                        let tip = t("Обновить список", "Refresh the list");
                        do_refresh |= round_button(ui, bd.as_ref(), Icon::Refresh, tip, !self.ws.loading, Glass::clear_button).clicked();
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
                    ui.spacing_mut().item_spacing.x = GAP;
                    if self.ws.filter_open {
                        // as tall as what is in it (measured in the last frame), never past the window
                        let (col, _) = ui.allocate_exact_size(vec2(SIDEBAR_W, avail_h), Sense::hover());
                        let h = (self.ws.sidebar_h + 28.0).min(avail_h - 14.0);
                        let panel = Rect::from_min_size(col.min, vec2(SIDEBAR_W, h));
                        glass::paint_frosted_panel(ui.painter(), blur_tex, panel, 15, 162, 118);
                        let mut sbu = ui.new_child(UiBuilder::new().max_rect(panel.shrink(14.0)).layout(Layout::top_down(Align::LEFT)));
                        do_refresh |= self.ws_filters(&mut sbu, accent);
                    }

                    // the scroll bar runs in the window's margin, so the cards end level with the buttons above
                    const BAR: f32 = 12.0;
                    let gallery_w = ui.available_width() + BAR;
                    ui.allocate_ui_with_layout(vec2(gallery_w, avail_h), Layout::top_down(Align::LEFT), |ui| {
                        let mut scroll = egui::ScrollArea::vertical().id_salt("ws_scroll").auto_shrink([false, false]);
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
                            let shown: Vec<&WorkshopSkin> = self.ws.items.iter().filter(|s| self.ws_item_matches_scope(s)).collect();
                            let Some((&first, rest)) = shown.split_first() else {
                                let msg = if self.ws.narrowed() {
                                    t("Под эти фильтры ничего не подошло", "Nothing matches these filters")
                                } else {
                                    match self.ws.collection {
                                        Collection::All => t("В Мастерской пока пусто — поделись своим скином первым!", "The Workshop is empty so far — share the first skin!"),
                                        Collection::Saved => t("Здесь будут скины, которым ты поставишь ♥", "Skins you ♥ show up here"),
                                        Collection::Installed => t("Из Мастерской пока ничего не установлено", "Nothing from the Workshop is installed yet"),
                                        Collection::Mine => t("Здесь будут скины, которыми ты поделишься", "Skins you share show up here"),
                                    }
                                };
                                ui.vertical_centered(|ui| {
                                    ui.add_space(160.0);
                                    ui.label(RichText::new(msg).size(16.0).color(p.text));
                                    ui.add_space(14.0);
                                    if filtered && ui.add(primary(t("Показать все скины", "Show all skins"), 34.0)).clicked() {
                                        show_all = true;
                                    }
                                });
                                return;
                            };

                            // One grid for everything: the first skin of the chosen order takes 2×2 cells
                            // (the whole row when there are only two columns).
                            let avail_w = ui.available_width() - BAR;
                            let cols: usize = match avail_w {
                                w if w >= 2150.0 => 4,
                                w if w >= 1150.0 => 3,
                                _ => 2,
                            };
                            let side_cols = cols - 2;
                            let cell_w = ((avail_w - GAP * (cols - 1) as f32) / cols as f32).floor();
                            let cell = vec2(cell_w, (cell_w / 2.4).round());
                            let big_w = cell.x * 2.0 + GAP;
                            let big_h = if side_cols > 0 { cell.y * 2.0 + GAP } else { (big_w / 2.4).round().min(avail_h * 0.7) };
                            let beside = rest.len().min(side_cols * 2);
                            let rows = (rest.len() - beside).div_ceil(cols);
                            let size = vec2(avail_w, big_h + GAP + rows as f32 * (cell.y + GAP));
                            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
                            self.paint_ws_card(ui, first, Rect::from_min_size(area.min, vec2(big_w, big_h)), Some(self.ws.sort), &mut act);
                            for (i, item) in rest.iter().enumerate() {
                                let (col, row, top) = if i < beside {
                                    (2 + i % side_cols, i / side_cols, area.top())
                                } else {
                                    ((i - beside) % cols, (i - beside) / cols, area.top() + big_h + GAP)
                                };
                                let at = pos2(area.left() + col as f32 * (cell.x + GAP), top + row as f32 * (cell.y + GAP));
                                self.paint_ws_card(ui, item, Rect::from_min_size(at, cell), None, &mut act);
                            }
                        });
                    });
                });
            });

        if show_all {
            self.ws.collection = Collection::All;
            do_refresh |= self.ws.reset_filters();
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
        self.ws_act(ctx, act);
    }

    fn ws_act(&mut self, ctx: &egui::Context, act: WsActions) {
        for (id, url) in &act.fetch_previews {
            self.ensure_workshop_preview(ctx, id, url);
        }
        if let Some(id) = act.toggle_like {
            self.toggle_favorite(ctx, &id);
        }
        if let Some(item) = act.zoom {
            self.ws.zoom = Some(item);
        }
        if let Some(item) = act.install {
            self.install_workshop_skin(ctx, item);
        }
        if let Some(i) = act.open_local {
            self.cfg.active = i;
            self.sel = None;
            self.drag = None;
            self.ws.open = false;
            self.ws.zoom = None;
        }
    }

    /// Everything about one skin: the whole picture, the description, and what can be done with it.
    fn workshop_zoom_modal(&mut self, ctx: &egui::Context) {
        let Some(opened) = self.ws.zoom.clone() else { return };
        // the likes in the list are fresher than the ones it was opened with
        let item = self.ws.items.iter().find(|s| s.id == opened.id).cloned().unwrap_or(opened);
        self.ensure_workshop_preview(ctx, &item.id, &item.preview_url);
        let p = pal();
        let screen = ctx.screen_rect();
        let owned = self.is_owned(&item.id);
        let mut act = WsActions::default();
        let (mut close, mut edit, mut delete, mut report) = (false, false, false, false);
        let mut tag_click: Option<String> = None;
        let w = (screen.width() - 140.0).clamp(580.0, 1080.0);
        let modal = egui::Modal::new(Id::new("workshop_zoom"))
            .frame(
                egui::Frame::new()
                    .fill(p.window)
                    .stroke(Stroke::new(1.0, p.line))
                    .corner_radius(18.0)
                    .inner_margin(Margin::same(14)),
            )
            .show(ctx, |ui| {
                ui.set_width(w);
                let tex = self.ws_preview_tex(&item.id);
                let ratio = tex.map_or(1.0 / 2.4, |t| t.size()[1] as f32 / t.size()[0].max(1) as f32);
                let (pic, _) = ui.allocate_exact_size(vec2(w, (w * ratio).min(screen.height() - 290.0)), Sense::hover());
                match tex {
                    Some(tex) => {
                        paint_skin_card_preview(ui, pic, tex, 10);
                    }
                    None => {
                        ui.painter().rect_filled(pic, 10.0, Color32::from_rgb(9, 9, 13));
                    }
                }
                ui.painter().rect_stroke(pic, 10.0, Stroke::new(1.0, Color32::from_white_alpha(34)), StrokeKind::Inside);
                ui.add_space(14.0);

                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.set_width(w - 290.0);
                        ui.add(egui::Label::new(RichText::new(&item.name).size(23.0).strong().color(p.title)).truncate());
                        ui.label(RichText::new(format!("{} · {}", ws_byline(&item), format_bytes(item.size))).size(13.0).color(p.weak));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        self.ws_like_button(ui, None, &item, 38.0, &mut act);
                        self.ws_install_button(ui, None, &item, 38.0, &mut act);
                    });
                });
                if !item.description.trim().is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal_top(|ui| {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(item.description.trim()).size(14.0).color(p.text)).wrap());
                    });
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for tag in item.tags.split(',').map(str::trim).filter(|t| !t.is_empty()).take(7) {
                        if ws_chip(ui, tag, false, true, p.accent).clicked() {
                            tag_click = Some(tag.to_lowercase());
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if owned {
                            delete = icon_link(ui, Icon::Trash, t("Удалить", "Delete")).clicked();
                            edit = icon_link(ui, Icon::Edit, t("Изменить", "Edit")).clicked();
                        } else {
                            report = ui
                                .add(egui::Label::new(RichText::new(t("Пожаловаться", "Report")).size(12.5).color(p.weak)).sense(Sense::click()))
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .clicked();
                        }
                    });
                });
                ui.add_space(4.0);

                let close_r = Rect::from_min_size(pos2(pic.right() - 46.0, pic.top() + 10.0), vec2(36.0, 36.0));
                let mut cu = ui.new_child(UiBuilder::new().max_rect(close_r).layout(Layout::left_to_right(Align::Center)));
                close = round_button(&mut cu, None, Icon::Close, t("Закрыть (Esc)", "Close (Esc)"), true, |hot| Glass::tinted_button(GRAPHITE, 0.62, hot)).clicked();
            });

        if close || modal.should_close() || act.install.is_some() || edit || delete || report || tag_click.is_some() {
            self.ws.zoom = None;
        }
        if let Some(tag) = tag_click {
            // everything with that tag, not that tag among the filters set before
            self.ws.collection = Collection::All;
            if self.ws.reset_filters() {
                self.refresh_workshop(ctx);
            }
            self.ws.tags.insert(tag);
            self.ws.filter_open = true;
            self.open_workshop(ctx);
        }
        if edit {
            self.ws.edit = Some(EditDraft {
                skin_id: item.id,
                name: item.name,
                description: item.description,
                tags: item.tags,
                submitting: false,
                error: None,
            });
        } else if delete {
            self.ws.delete = Some(DeleteDraft { skin_id: item.id, skin_name: item.name, submitting: false, error: None });
        } else if report {
            self.ws.report = Some(ReportDraft { skin_id: item.id, skin_name: item.name, reason: String::new(), submitting: false, error: None });
        }
        self.ws_act(ctx, act);
    }

    /// The left column of the Workshop: whose skins, which colours, which tags.
    /// `true`: the search was cleared too, so the list has to be fetched again.
    fn ws_filters(&mut self, ui: &mut egui::Ui, accent: Color32) -> bool {
        let p = pal();
        let mut refetch = false;
        let pool = if self.ws.catalogue.is_empty() { &self.ws.items } else { &self.ws.catalogue };
        let collections = [
            (Collection::All, pool.len()),
            (Collection::Saved, pool.iter().filter(|s| self.is_favorite(&s.id)).count()),
            (Collection::Installed, pool.iter().filter(|s| self.local_skin(s).is_some()).count()),
            (Collection::Mine, pool.iter().filter(|s| self.is_owned(&s.id)).count()),
        ];
        // the tags of what is on the screen: adding any other one would leave nothing
        let mut shown = 0;
        let mut live_tags: HashSet<String> = HashSet::new();
        for s in self.ws.items.iter().filter(|s| self.ws_item_matches_scope(s)) {
            shown += 1;
            live_tags.extend(skin_tags(s));
        }

        let out = egui::ScrollArea::vertical().id_salt("ws_filters_scroll").auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (c, n) in collections {
                if ws_collection_row(ui, c, n, self.ws.collection == c).clicked() {
                    self.ws.collection = c;
                    self.ws.scroll_top = true;
                }
            }

            let caption = |ui: &mut egui::Ui, text: &str| {
                ui.add_space(14.0);
                ui.label(RichText::new(text).size(12.5).color(p.weak));
                ui.add_space(6.0);
            };
            caption(ui, t("Цвет", "Colour"));
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
            let step = row.width() / ALL_COLOR_BUCKETS.len() as f32;
            for (i, bucket) in ALL_COLOR_BUCKETS.into_iter().enumerate() {
                let c = pos2(row.left() + step * (i as f32 + 0.5), row.center().y);
                let on = self.ws.color_filters.contains(&bucket);
                let r = ui
                    .interact(Rect::from_center_size(c, vec2(step, 26.0)), Id::new(("ws_colour", i)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(format!("{} · {}", bucket.label(), self.ws.color_counts[i]));
                ui.painter().circle_filled(c, if on || r.hovered() { 9.0 } else { 8.0 }, bucket.swatch());
                if on {
                    ui.painter().circle_stroke(c, 12.0, Stroke::new(1.8, Color32::WHITE));
                }
                if r.clicked() {
                    if !self.ws.color_filters.remove(&bucket) {
                        self.ws.color_filters.insert(bucket);
                    }
                    self.ws.scroll_top = true;
                }
            }

            caption(ui, t("Теги", "Tags"));
            const FEW: usize = 14;
            let all = self.ws.all_tags;
            let mut clicked = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                // a picked tag is always there to be unpicked, however rare
                for tag in self.ws.tags.iter().filter(|tag| !self.ws.quick_tags.iter().any(|(name, _)| name.to_lowercase() == **tag)) {
                    if ws_chip(ui, tag, true, true, accent).clicked() {
                        clicked = Some(tag.clone());
                    }
                }
                for (i, (name, _)) in self.ws.quick_tags.iter().enumerate() {
                    let key = name.to_lowercase();
                    let on = self.ws.tags.contains(&key);
                    if (all || i < FEW || on) && ws_chip(ui, name, on, on || live_tags.contains(&key), accent).clicked() {
                        clicked = Some(key);
                    }
                }
                let more = self.ws.quick_tags.len().saturating_sub(FEW);
                if more > 0 {
                    let label = if all { t("Свернуть", "Fewer").to_string() } else { format!("{} {more}", t("Ещё", "More:")) };
                    let r = ui
                        .add(egui::Label::new(RichText::new(label).size(12.5).color(p.weak)).sense(Sense::click()))
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if r.clicked() {
                        self.ws.all_tags = !all;
                    }
                }
            });
            if let Some(key) = clicked {
                if !self.ws.tags.remove(&key) {
                    self.ws.tags.insert(key);
                }
                self.ws.scroll_top = true;
            }

            if self.ws.narrowed() {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}: {shown}", t("Нашлось", "Found"))).size(12.5).color(p.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_link(ui, Icon::Close, t("Сбросить", "Reset")).clicked() {
                            refetch = self.ws.reset_filters();
                        }
                    });
                });
            }
        });
        if (out.content_size.y - self.ws.sidebar_h).abs() > 0.5 {
            self.ws.sidebar_h = out.content_size.y;
            ui.ctx().request_repaint();
        }
        refetch
    }

    fn ws_like_button(&self, ui: &mut egui::Ui, bd: Option<&glass::Backdrop>, item: &WorkshopSkin, h: f32, act: &mut WsActions) -> Rect {
        let liked = self.is_favorite(&item.id);
        let label = if item.likes > 0 { item.likes.to_string() } else { String::new() };
        let heart = Some((Icon::Heart { filled: liked }, Color32::WHITE));
        let r = glass::capsule_button(ui, bd, heart, &label, h * 0.2 + 6.0, Color32::WHITE, h, h, true, |hot| {
            if liked {
                Glass::tinted_button(HEART_COLOR, 0.50, hot)
            } else if bd.is_none() {
                Glass::tinted_button(GRAPHITE, 0.62, hot)
            } else {
                Glass::clear_button(hot)
            }
        })
        .on_hover_text(if liked { t("Убрать из избранного", "Remove from saved") } else { t("В избранное", "Save") });
        if r.clicked() {
            act.toggle_like = Some(item.id.clone());
        }
        r.rect
    }

    /// Install, or open the skin when the editor already has it.
    fn ws_install_button(&self, ui: &mut egui::Ui, bd: Option<&glass::Backdrop>, item: &WorkshopSkin, h: f32, act: &mut WsActions) -> Rect {
        let local = self.local_skin(item);
        let (icon, label) = if self.ws.installing.as_deref() == Some(item.id.as_str()) {
            (Icon::Refresh, t("Устанавливаю…", "Installing…"))
        } else if local.is_some() {
            (Icon::Check, t("Открыть", "Open"))
        } else {
            (Icon::Download, t("Установить", "Install"))
        };
        let col = cta_accent_for_skin(item, pal().accent);
        let active = local.is_some() || self.ws.installing.is_none();
        let r = glass::capsule_button(ui, bd, Some((icon, Color32::WHITE)), label, h * 0.2 + 6.0, Color32::WHITE, h, 0.0, active, |hot| {
            if local.is_some() {
                Glass::clear_button(hot)
            } else {
                Glass::tinted_button(col, 0.50, hot)
            }
        });
        if r.clicked() {
            match local {
                Some(i) => act.open_local = Some(i),
                None => act.install = Some(item.clone()),
            }
        }
        r.rect
    }

    /// One skin in the list: a click opens it, the buttons on it save and install it.
    /// `lead`: the big card at the top, which says what put it first.
    fn paint_ws_card(&self, ui: &mut egui::Ui, item: &WorkshopSkin, rect: Rect, lead: Option<workshop::Sort>, act: &mut WsActions) {
        let view = ui.clip_rect();
        if rect.intersects(view.expand(520.0)) && !self.ws.previews.contains_key(&item.id) {
            act.fetch_previews.push((item.id.clone(), item.preview_url.clone()));
        }
        if !rect.intersects(view.expand(40.0)) {
            return;
        }
        let p = pal();
        let big = lead.is_some();
        let radius: u8 = if big { 18 } else { 14 };
        let resp = ui.interact(rect, Id::new(("ws_card", &item.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let hovered = ui.rect_contains_pointer(rect);

        ui.painter().add(
            egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(120) }
                .as_shape(rect, CornerRadius::same(radius)),
        );
        let bd = match self.ws_preview_source(&item.id) {
            Some((tex, key, rgb)) => {
                let bounds = paint_skin_card_preview(ui, rect, tex, radius);
                Some(glass::Backdrop { key, img: Arc::clone(rgb), bounds })
            }
            None => {
                ui.painter().rect_filled(rect, CornerRadius::same(radius), Color32::from_rgb(9, 9, 13));
                None
            }
        };
        glass::paint_title_scrim(ui.painter(), rect, radius, if big { 190.0 } else { 96.0 }, 226);

        if let Some(sort) = lead {
            let (icon, text) = match sort {
                workshop::Sort::New => (Icon::Sparkle, t("Самый новый", "The newest")),
                workshop::Sort::Popular => (Icon::Download, t("Ставят чаще всего", "Installed the most")),
                workshop::Sort::Liked => (Icon::Heart { filled: true }, t("Больше всего лайков", "Liked the most")),
            };
            glass::paint_badge(
                ui,
                bd.as_ref(),
                rect.min + vec2(14.0, 14.0),
                Some((icon, Color32::WHITE)),
                text,
                12.5,
                Color32::WHITE,
                30.0,
                Glass::tinted_button(GRAPHITE, 0.62, false),
            );
        }

        let (pad, btn_h) = if big { (20.0, 38.0) } else { (13.0, 30.0) };
        let buttons = Rect::from_min_max(pos2(rect.left() + pad, rect.bottom() - pad - btn_h), rect.max - vec2(pad, pad));
        let mut bu = ui.new_child(UiBuilder::new().max_rect(buttons).layout(Layout::right_to_left(Align::Center)));
        bu.spacing_mut().item_spacing.x = 7.0;
        let mut text_right = self.ws_like_button(&mut bu, bd.as_ref(), item, btn_h, act).left();
        if big || hovered || self.ws.installing.as_deref() == Some(item.id.as_str()) {
            text_right = self.ws_install_button(&mut bu, bd.as_ref(), item, btn_h, act).left();
        }

        let text = Rect::from_min_max(pos2(rect.left() + pad, rect.top()), pos2(text_right - 12.0, rect.bottom() - pad + 2.0));
        let mut tu = ui.new_child(UiBuilder::new().max_rect(text).layout(Layout::bottom_up(Align::LEFT)));
        tu.spacing_mut().item_spacing.y = if big { 5.0 } else { 1.0 };
        let mut line = |text: &str, size: f32, alpha: u8, bold: bool| {
            let mut rich = RichText::new(text).size(size).color(Color32::from_white_alpha(alpha));
            if bold {
                rich = rich.strong();
            }
            tu.add(egui::Label::new(rich).truncate().selectable(false));
        };
        line(&ws_byline(item), if big { 13.5 } else { 12.0 }, 190, false);
        if big && !item.description.trim().is_empty() {
            line(item.description.trim(), 14.0, 228, false);
        }
        line(&item.name, if big { 25.0 } else { 15.0 }, 255, true);

        let h_t = anim::spring_f32(
            ui.ctx(),
            Id::new(("ws_card_h", &item.id)),
            if hovered { 1.0 } else { 0.0 },
            Spring::TACTILE,
            self.shot.is_some(),
        )
        .clamp(0.0, 1.0);
        let rim = Color32::from_white_alpha(44).lerp_to_gamma(p.accent.gamma_multiply(0.95), h_t);
        ui.painter().rect_stroke(rect, radius as f32, Stroke::new(1.0 + 0.6 * h_t, rim), StrokeKind::Inside);

        if resp.clicked() {
            act.zoom = Some(item.clone());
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
                let local_name = std::mem::replace(&mut skin.name, final_name.clone());
                let wanted = skin.wanted();
                let colors: Vec<[u8; 3]> = if !wanted.palette.is_empty() {
                    wanted.palette.iter().take(7).map(|(rgb, _)| *rgb).collect()
                } else {
                    vec![wanted.accent1, wanted.accent2]
                };
                Ok(ApiPayload::PreparedShare(Box::new(ai_api::PreparedShare {
                    name: final_name,
                    local_name,
                    author: final_author,
                    skin,
                    colors,
                    preview_img,
                })))
            }
            ApiCommand::FinishWorkshopShare { skin_id, owner_token, author, skin_name, local_name } => {
                if !author.is_empty() {
                    self.cfg.author = author;
                }
                self.published(&local_name, skin_id, owner_token);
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
            ApiCommand::InstallWorkshopSkin { workshop_id, mut skin } => {
                skin.workshop = workshop_id.clone();
                let installed_name = self.install_skin(skin);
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
        let ws_ready = !self.ws.open || (self.ws.loaded_once && !self.ws.loading && self.ws.preview_inflight == 0);
        let ready = (self.ws.open || (self.tex.is_some() && self.cards_due == 0)) && ws_ready;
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
        } else if !shot.asked && frames > shot.next_step && ready && shot.steps.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            shot.asked = true;
        } else if shot.started.elapsed() > Duration::from_secs(25) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// What SKINLAB_SHOT_CLICK asks for, as pointer events.
fn shot_steps() -> std::collections::VecDeque<Event> {
    let spec = std::env::var("SKINLAB_SHOT_CLICK").unwrap_or_default();
    let mut steps = std::collections::VecDeque::new();
    for word in spec.split_whitespace() {
        let Some((x, y)) = word.trim_start_matches('~').split_once(',') else { continue };
        let (Ok(x), Ok(y)) = (x.parse(), y.parse()) else { continue };
        let pos = pos2(x, y);
        steps.push_back(Event::PointerMoved(pos));
        if !word.starts_with('~') {
            for pressed in [true, false] {
                steps.push_back(Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            }
        }
    }
    steps
}

impl eframe::App for Editor {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        let frames = self.frames;
        if let Some(shot) = self.shot.as_mut().filter(|s| frames > s.next_step) {
            if let Some(step) = shot.steps.pop_front() {
                raw.events.push(step);
                shot.next_step = frames + if shot.steps.is_empty() { 45 } else { 6 };
            }
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        self.thumb_budget = 2;
        self.poll(ctx);
        self.take_dropped(ctx);
        self.receive_done();
        self.receive_cards(ctx);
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
        self.toast_area(ctx);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_sort_puts_another_skin_first() {
        let skin = |id: &str, created_at: i64, downloads: u64, likes: u64| -> WorkshopSkin {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "author": "a", "preview_url": "", "download_url": "",
                "created_at": created_at, "downloads": downloads, "likes": likes,
            }))
            .unwrap()
        };
        let mut ws = WorkshopUi::new();
        ws.items = vec![skin("fresh", 30, 0, 0), skin("loved", 20, 3, 9), skin("installed", 10, 8, 1)];
        for (sort, first) in [(workshop::Sort::Popular, "installed"), (workshop::Sort::Liked, "loved"), (workshop::Sort::New, "fresh")] {
            ws.set_sort(sort);
            assert_eq!(ws.items[0].id, first);
        }
    }
}
