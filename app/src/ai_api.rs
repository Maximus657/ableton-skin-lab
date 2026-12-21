//! Local AI control API + built-in MCP (Streamable HTTP) server, strictly bound to `127.0.0.1`.
//!
//! Lets local AI agents (Antigravity, Claude Code, Cursor, Codex, Claude Desktop, scripts)
//! inspect Ableton Live's panel geometry, create/edit skins, add pictures by path/URL/base64,
//! tune Live interface colours in the live preview, and inspect rendered PNG previews.
//! Applying colour themes to the running Ableton Live window remains an explicit user action.

use crate::config::{self, Colors, Fit, Layer, Skin, ZONES};
use crate::package;
use crate::update;
use crate::workshop::{self, Sort, WorkshopSkin};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 15 * 1024 * 1024;
const REPLY_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, Default)]
pub struct LayerPatch {
    pub zone: Option<String>,
    pub fit: Option<Fit>,
    pub anchor: Option<[f32; 2]>,
    pub zoom: Option<f32>,
    pub mirror: Option<bool>,
    pub rotate: Option<u8>,
    pub blur: Option<f32>,
    pub brightness: Option<f32>,
    pub opacity: Option<f32>,
    pub soft: Option<f32>,
    pub ink: Option<bool>,
    pub ink_color: Option<[u8; 3]>,
    pub screen: Option<bool>,
    pub hidden: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct ColorsPatch {
    pub hue: Option<f32>,
    pub tint: Option<f32>,
    pub depth: Option<f32>,
    pub saturation: Option<f32>,
    pub accent1: Option<[u8; 3]>,
    pub accent2: Option<[u8; 3]>,
    pub readable: Option<f32>,
    pub reset_to_live: bool,
}

#[derive(Debug)]
pub struct PreparedShare {
    pub name: String,
    /// what the skin is called in the editor
    pub local_name: String,
    pub author: String,
    pub skin: Skin,
    pub colors: Vec<[u8; 3]>,
    pub preview_img: image::RgbaImage,
}

#[derive(Debug)]
pub enum ApiCommand {
    GetInfo,
    ListSkins,
    CreateSkin { name: String, switch: bool },
    SelectSkin { index: Option<usize>, name: Option<String> },
    PatchSkin { name: Option<String>, readable: Option<f32>, enabled: Option<bool> },
    AddLayer { picture_path: String, patch: LayerPatch, auto_colors: bool },
    UpdateLayer { index: usize, picture_path: Option<String>, patch: LayerPatch, move_to: Option<usize>, backdrop: Option<f32> },
    RemoveLayer { index: usize },
    ClearLayers,
    SetColors { patch: ColorsPatch },
    MatchColors { layer_index: Option<usize> },
    GetPreviewPng,
    GetWorkshopMeta,
    PrepareWorkshopShare { name: Option<String>, author: Option<String>, skin_index: Option<usize> },
    FinishWorkshopShare { skin_id: String, owner_token: String, author: String, skin_name: String, local_name: String },
    InstallWorkshopSkin { workshop_id: Option<String>, skin: Skin },
    GetOwnedWorkshopToken { skin_id: String },
    FinishWorkshopEdit { skin_id: String, name: String, description: String, tags: String },
    FinishWorkshopDelete { skin_id: String },
    ExportSkin { path: String },
}

pub enum ApiPayload {
    Json(Value),
    Png(Vec<u8>),
    PreparedShare(Box<PreparedShare>),
    WorkshopMeta { author: String, owned_ids: Vec<String>, favorites: Vec<String> },
    OwnedToken(String),
}

pub type ApiResult = Result<ApiPayload, (u16, String)>;

pub struct ApiRequest {
    pub summary: String,
    pub cmd: ApiCommand,
    pub reply: SyncSender<ApiResult>,
}

pub struct AiServer {
    port: u16,
    stop: Arc<AtomicBool>,
    api_key: Arc<RwLock<String>>,
}

impl AiServer {
    pub fn start(
        port: u16,
        api_key: String,
        cmd_tx: Sender<ApiRequest>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<AiServer, String> {
        let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("127.0.0.1:{port}: {e}"))?;
        let bound_port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let key_lock = Arc::new(RwLock::new(api_key));

        let stop_bg = stop.clone();
        let key_bg = key_lock.clone();
        thread::spawn(move || {
            for incoming in listener.incoming() {
                if stop_bg.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(stream) = incoming else { continue };
                if stop_bg.load(Ordering::Relaxed) {
                    break;
                }
                let key_c = key_bg.clone();
                let tx_c = cmd_tx.clone();
                let wake_c = wake.clone();
                thread::spawn(move || {
                    handle_connection(stream, bound_port, &key_c, &tx_c, &*wake_c);
                });
            }
        });

        Ok(AiServer { port: bound_port, stop, api_key: key_lock })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn update_key(&self, key: String) {
        if let Ok(mut guard) = self.api_key.write() {
            *guard = key;
        }
    }
}

impl Drop for AiServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Unblock listener.incoming() on 127.0.0.1 so the thread exits promptly.
        let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], self.port).into(), Duration::from_millis(150));
    }
}

pub fn build_ai_prompt(port: u16, api_key: &str, english: bool) -> String {
    let base = format!("http://127.0.0.1:{port}");
    if english {
        format!(
            "You can design, manage, and publish my Ableton Live skins directly in Ableton Skin Lab via its local HTTP API (or MCP at {base}/mcp).\n\
             Base URL: {base}\n\
             Header: Authorization: Bearer {api_key}\n\n\
             Skin Endpoints:\n\
             - GET    /v1/info                  -> Live status, saved author, snapshot dimensions, and panel zones (window, browser, lanes, tracks, device, side)\n\
             - GET    /v1/skins                 -> list skins + inspect active skin layers and colours\n\
             - POST   /v1/skins                 -> create a new skin {{\"name\":\"...\",\"switch\":true}}\n\
             - POST   /v1/skins/select          -> switch active skin by \"index\" or \"name\"\n\
             - PATCH  /v1/skin                  -> rename active skin, set \"readable\" (0..1) or \"enabled\"\n\
             - POST   /v1/skin/layers           -> add picture by \"path\", \"url\", or \"base64\" + zone, fit (cover|contain|free), anchor [x,y], zoom, opacity, brightness, blur, soft, rotate (0..3), mirror, ink, ink_color, screen, auto_colors\n\
             - PATCH  /v1/skin/layers/{{i}}       -> edit any layer setting, replace image, set panel \"backdrop\", or \"move_to\"\n\
             - DELETE /v1/skin/layers/{{i}}       -> remove layer (or DELETE /v1/skin/layers to clear all)\n\
             - PUT    /v1/skin/colors           -> set Live preview colours (hue 0..360, tint_pct 0..100, depth 0..1, saturation 0..1, accent1/accent2 \"#rrggbb\", readable 0..1)\n\
             - POST   /v1/skin/match-colors     -> auto-match Live colours from a layer {{\"layer_index\":0}}\n\
             - GET    /v1/preview.png           -> rendered PNG of the current Ableton Live skin so you can visually verify and refine it\n\
             - POST   /v1/skin/export           -> export current skin to a local .skinlab file {{\"path\":\"...\"}}\n\
             - POST   /v1/skins/import          -> import a local .skinlab file {{\"path\":\"...\"}}\n\n\
             Workshop Endpoints:\n\
             - GET    /v1/workshop?q=&sort=new  -> browse Workshop skins (sort: new|popular|liked)\n\
             - POST   /v1/workshop/share        -> publish active skin directly to Workshop {{\"name\":\"...\",\"author\":\"...\",\"tags\":[\"...\"],\"description\":\"...\"}} (author defaults to saved author from /v1/info)\n\
             - POST   /v1/workshop/{{id}}/install -> download & install a Workshop skin\n\
             - PATCH  /v1/workshop/{{id}}         -> edit title, description, or tags of a skin you own\n\
             - DELETE /v1/workshop/{{id}}         -> delete a Workshop skin you own\n\n\
             Workflow: ALWAYS use the HTTP API / MCP for editing skins and sharing to Workshop — never click or type in the app UI. Inspect /v1/info first, create a new skin (unless I ask to edit the current one), place artwork thoughtfully across panels so Live's text stays legible (brightness ~0.35-0.65, readable >= 0.8), tune colours, and inspect /v1/preview.png to verify the result. I will click \"Apply to Live\" myself when happy."
        )
    } else {
        format!(
            "Ты можешь создавать, редактировать и публиковать мои скины для Ableton Live напрямую в Ableton Skin Lab через локальный HTTP API (или MCP по адресу {base}/mcp).\n\
             Адрес: {base}\n\
             Заголовок: Authorization: Bearer {api_key}\n\n\
             Эндпоинты редактора:\n\
             - GET    /v1/info                  -> статус Live, сохранённый автор, размеры окна и панели (window, browser, lanes, tracks, device, side)\n\
             - GET    /v1/skins                 -> список скинов, слои и цвета активного скина\n\
             - POST   /v1/skins                 -> создать новый скин {{\"name\":\"...\",\"switch\":true}}\n\
             - POST   /v1/skins/select          -> переключить активный скин по \"index\" или \"name\"\n\
             - PATCH  /v1/skin                  -> переименовать скин, задать \"readable\" (0..1) или \"enabled\"\n\
             - POST   /v1/skin/layers           -> добавить картинку через \"path\", \"url\" или \"base64\" + zone, fit (cover|contain|free), anchor [x,y], zoom, opacity, brightness, blur, soft, rotate (0..3), mirror, ink, ink_color, screen, auto_colors\n\
             - PATCH  /v1/skin/layers/{{i}}       -> изменить слой, заменить картинку, задать \"backdrop\" или \"move_to\"\n\
             - DELETE /v1/skin/layers/{{i}}       -> удалить слой (или DELETE /v1/skin/layers чтобы очистить все)\n\
             - PUT    /v1/skin/colors           -> настроить цвета превью Live (hue 0..360, tint_pct 0..100, depth 0..1, saturation 0..1, accent1/accent2 \"#rrggbb\", readable 0..1)\n\
             - POST   /v1/skin/match-colors     -> подобрать цвета интерфейса по слою {{\"layer_index\":0}}\n\
             - GET    /v1/preview.png           -> живой рендер PNG текущего скина Ableton, чтобы визуально проверить результат\n\
             - POST   /v1/skin/export           -> экспортировать текущий скин в локальный .skinlab файл {{\"path\":\"...\"}}\n\
             - POST   /v1/skins/import          -> импортировать локальный .skinlab файл {{\"path\":\"...\"}}\n\n\
             Эндпоинты Мастерской (Workshop):\n\
             - GET    /v1/workshop?q=&sort=new  -> список скинов в Мастерской (sort: new|popular|liked)\n\
             - POST   /v1/workshop/share        -> опубликовать текущий скин в Мастерскую напрямую {{\"name\":\"...\",\"author\":\"...\",\"tags\":[\"...\"],\"description\":\"...\"}} (author подставляется из настроек, если не указан)\n\
             - POST   /v1/workshop/{{id}}/install -> скачать и установить скин из Мастерской\n\
             - PATCH  /v1/workshop/{{id}}         -> изменить название, описание или теги своего скина в Мастерской\n\
             - DELETE /v1/workshop/{{id}}         -> удалить свой скин из Мастерской\n\n\
             Как работать: ВСЕГДА используй HTTP API / MCP для работы со скинами и публикации в Мастерскую — не кликай и не печатай в окне приложения. Сначала посмотри /v1/info, создай новый скин (если я не просил править текущий), расставь картинки так, чтобы текст Live хорошо читался (brightness ~0.35-0.65, readable >= 0.8), настрой палитру и проверь результат через /v1/preview.png. Кнопку «Применить в Live» я нажму сам."
        )
    }
}

pub fn build_mcp_json(port: u16, api_key: &str) -> String {
    serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "ableton-skin-lab": {
                "url": format!("http://127.0.0.1:{port}/mcp"),
                "headers": {
                    "Authorization": format!("Bearer {api_key}")
                }
            }
        }
    }))
    .unwrap_or_default()
}

pub fn layer_to_json(index: usize, l: &Layer) -> Value {
    json!({
        "index": index,
        "picture": l.picture,
        "picture_name": Path::new(&l.picture).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        "zone": l.zone,
        "fit": fit_to_str(l.fit),
        "anchor": l.anchor,
        "zoom": l.zoom,
        "mirror": l.mirror,
        "rotate": l.rotate,
        "blur": l.blur,
        "brightness": l.brightness,
        "opacity": l.opacity,
        "soft": l.soft,
        "ink": l.ink,
        "ink_color": rgb_to_hex(l.ink_color),
        "screen": l.screen,
        "hidden": l.hidden,
    })
}

pub fn colors_to_json(c: &Colors) -> Value {
    json!({
        "hue": c.hue,
        "tint": c.tint,
        "tint_pct": (c.tint / 0.06 * 100.0).round(),
        "depth": c.depth,
        "saturation": c.saturation,
        "accent1": rgb_to_hex(c.accent1),
        "accent2": rgb_to_hex(c.accent2),
        "manual": c.manual,
        "palette": c.palette.iter().map(|(rgb, share)| json!({"hex": rgb_to_hex(*rgb), "share": share})).collect::<Vec<_>>(),
    })
}

pub fn skin_to_json(s: &Skin) -> Value {
    json!({
        "name": s.name,
        "readable": s.readable,
        "has_draft_colors": s.draft.is_some(),
        "colors": colors_to_json(s.wanted()),
        "live_colors": colors_to_json(&s.colors),
        "layers": s.layers.iter().enumerate().map(|(i, l)| layer_to_json(i, l)).collect::<Vec<_>>(),
        "panels": s.panels.iter().map(|(k, v)| (k.clone(), json!({"backdrop": v.backdrop}))).collect::<serde_json::Map<String, Value>>(),
    })
}

pub fn apply_layer_patch(l: &mut Layer, p: &LayerPatch) {
    if let Some(z) = &p.zone {
        l.zone = z.clone();
    }
    if let Some(fit) = p.fit {
        l.fit = fit;
    }
    if let Some(a) = p.anchor {
        l.anchor = a;
    }
    if let Some(z) = p.zoom {
        l.zoom = z.clamp(0.05, 6.0);
    }
    if let Some(m) = p.mirror {
        l.mirror = m;
    }
    if let Some(r) = p.rotate {
        l.rotate = r % 4;
    }
    if let Some(b) = p.blur {
        l.blur = b.clamp(0.0, 60.0);
    }
    if let Some(br) = p.brightness {
        l.brightness = br.clamp(0.0, 1.5);
    }
    if let Some(op) = p.opacity {
        l.opacity = op.clamp(0.0, 1.0);
    }
    if let Some(sf) = p.soft {
        l.soft = sf.clamp(0.0, 0.5);
    }
    if let Some(ink) = p.ink {
        l.ink = ink;
    }
    if let Some(col) = p.ink_color {
        l.ink_color = col;
    }
    if let Some(sc) = p.screen {
        l.screen = sc;
    }
    if let Some(hid) = p.hidden {
        l.hidden = hid;
    }
    if l.fit == Fit::Cover {
        l.zoom = l.zoom.max(1.0);
        l.anchor = l.anchor.map(|v| v.clamp(0.0, 1.0));
    } else {
        l.anchor = l.anchor.map(|v| v.clamp(-1.0, 2.0));
    }
}

// ---- HTTP server internals ----

struct HttpReq {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn handle_connection(
    mut stream: TcpStream,
    bound_port: u16,
    api_key: &Arc<RwLock<String>>,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

    let req = match read_http_request(&mut stream) {
        Ok(r) => r,
        Err((code, msg)) => {
            write_json(&mut stream, code, &json!({"error": msg}));
            return;
        }
    };

    // Defend against DNS rebinding & cross-site browser requests
    if let Some(host) = req.headers.get("host") {
        if !is_allowed_host(host, bound_port) {
            write_json(&mut stream, 403, &json!({"error": "forbidden Host header"}));
            return;
        }
    }
    if let Some(origin) = req.headers.get("origin") {
        if !is_allowed_origin(origin) {
            write_json(&mut stream, 403, &json!({"error": "cross-origin browser requests are blocked"}));
            return;
        }
    }

    let path = req.path.split('?').next().unwrap_or(&req.path);
    if req.method == "GET" && path == "/v1/health" {
        write_json(&mut stream, 200, &json!({"ok": true, "app": config::APP_NAME, "version": update::VERSION}));
        return;
    }

    // Constant-time API key authentication
    let expected = api_key.read().map(|g| g.clone()).unwrap_or_default();
    let provided = extract_bearer_or_header(&req.headers);
    if expected.is_empty() || !provided.is_some_and(|tok| constant_time_eq(tok.as_bytes(), expected.as_bytes())) {
        write_json(
            &mut stream,
            401,
            &json!({"error": "unauthorized: provide Authorization: Bearer <api_key>"}),
        );
        return;
    }

    if path == "/mcp" {
        handle_mcp(&mut stream, &req, cmd_tx, wake);
        return;
    }

    handle_rest(&mut stream, &req, path, cmd_tx, wake);
}

fn read_http_request(stream: &mut TcpStream) -> Result<HttpReq, (u16, String)> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).map_err(|_| (400, "failed to read request".into()))?;
        if n == 0 {
            return Err((400, "empty request".into()));
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err((431, "headers too large".into()));
        }
    }

    let head_str = std::str::from_utf8(&buf[..header_end - 4]).map_err(|_| (400, "invalid UTF-8 headers".into()))?;
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().ok_or((400, "missing request line".into()))?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next().ok_or((400, "missing method".into()))?.to_ascii_uppercase();
    let path = parts.next().ok_or((400, "missing path".into()))?.to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        return Err((413, "request body exceeds 16 MB limit".into()));
    }

    let mut body = Vec::with_capacity(content_len);
    body.extend_from_slice(&buf[header_end..]);
    while body.len() < content_len {
        let want = (content_len - body.len()).min(chunk.len());
        let n = stream.read(&mut chunk[..want]).map_err(|_| (400, "incomplete request body".into()))?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_len);

    Ok(HttpReq { method, path, headers, body })
}

fn handle_rest(
    stream: &mut TcpStream,
    req: &HttpReq,
    path: &str,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) {
    let parse_body = || -> Result<Value, (u16, String)> {
        if req.body.is_empty() {
            Ok(json!({}))
        } else {
            serde_json::from_slice(&req.body).map_err(|e| (400, format!("invalid JSON: {e}")))
        }
    };

    let result: ApiResult = match (req.method.as_str(), path) {
        ("GET", "/v1/info") => dispatch(cmd_tx, wake, "GET /v1/info", ApiCommand::GetInfo),
        ("GET", "/v1/skins") => dispatch(cmd_tx, wake, "GET /v1/skins", ApiCommand::ListSkins),
        ("GET", "/v1/preview.png") => dispatch(cmd_tx, wake, "GET /v1/preview.png", ApiCommand::GetPreviewPng),
        ("POST", "/v1/skins") => parse_body().and_then(|v| {
            let name = v["name"].as_str().unwrap_or("").trim().to_string();
            let switch = v["switch"].as_bool().unwrap_or(true);
            dispatch(cmd_tx, wake, "POST /v1/skins", ApiCommand::CreateSkin { name, switch })
        }),
        ("POST", "/v1/skins/select") => parse_body().and_then(|v| {
            let index = v["index"].as_u64().map(|n| n as usize);
            let name = v["name"].as_str().map(str::to_string);
            dispatch(cmd_tx, wake, "POST /v1/skins/select", ApiCommand::SelectSkin { index, name })
        }),
        ("PATCH", "/v1/skin") => parse_body().and_then(|v| {
            let name = v["name"].as_str().map(str::to_string);
            let readable = v["readable"].as_f64().map(|x| x as f32);
            let enabled = v["enabled"].as_bool();
            dispatch(cmd_tx, wake, "PATCH /v1/skin", ApiCommand::PatchSkin { name, readable, enabled })
        }),
        ("PUT", "/v1/skin/colors") | ("PATCH", "/v1/skin/colors") => parse_body().and_then(|v| {
            let patch = parse_colors_patch(&v)?;
            dispatch(cmd_tx, wake, "PUT /v1/skin/colors", ApiCommand::SetColors { patch })
        }),
        ("POST", "/v1/skin/match-colors") => parse_body().and_then(|v| {
            let layer_index = v["layer_index"].as_u64().map(|n| n as usize);
            dispatch(cmd_tx, wake, "POST /v1/skin/match-colors", ApiCommand::MatchColors { layer_index })
        }),
        ("POST", "/v1/skin/layers") => parse_body().and_then(|v| {
            let picture_path = resolve_image_source(&v)?.ok_or((400, "provide image via \"path\", \"url\", or \"base64\"".into()))?;
            let patch = parse_layer_patch(&v)?;
            let auto_colors = v["auto_colors"].as_bool().unwrap_or(false);
            dispatch(cmd_tx, wake, "POST /v1/skin/layers", ApiCommand::AddLayer { picture_path, patch, auto_colors })
        }),
        ("DELETE", "/v1/skin/layers") => dispatch(cmd_tx, wake, "DELETE /v1/skin/layers", ApiCommand::ClearLayers),
        ("PATCH", p) | ("PUT", p) if p.starts_with("/v1/skin/layers/") => {
            let idx_str = &p["/v1/skin/layers/".len()..];
            match idx_str.parse::<usize>() {
                Ok(index) => parse_body().and_then(|v| {
                    let picture_path = resolve_image_source(&v)?;
                    let patch = parse_layer_patch(&v)?;
                    let move_to = v["move_to"].as_u64().map(|n| n as usize);
                    let backdrop = v["backdrop"].as_f64().map(|x| x as f32);
                    dispatch(
                        cmd_tx,
                        wake,
                        &format!("PATCH /v1/skin/layers/{index}"),
                        ApiCommand::UpdateLayer { index, picture_path, patch, move_to, backdrop },
                    )
                }),
                Err(_) => Err((400, "invalid layer index".into())),
            }
        }
        ("DELETE", p) if p.starts_with("/v1/skin/layers/") => {
            let idx_str = &p["/v1/skin/layers/".len()..];
            match idx_str.parse::<usize>() {
                Ok(index) => dispatch(cmd_tx, wake, &format!("DELETE /v1/skin/layers/{index}"), ApiCommand::RemoveLayer { index }),
                Err(_) => Err((400, "invalid layer index".into())),
            }
        }
        ("POST", "/v1/skin/export") => parse_body().and_then(|v| {
            let out_path = v["path"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or((400, "missing \"path\"".into()))?;
            dispatch(cmd_tx, wake, "POST /v1/skin/export", ApiCommand::ExportSkin { path: out_path.to_string() })
        }),
        ("POST", "/v1/skins/import") => parse_body().and_then(|v| {
            let in_path = v["path"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or((400, "missing \"path\"".into()))?;
            import_skin_file_flow(in_path, cmd_tx, wake)
        }),
        ("GET", "/v1/workshop") => {
            let params = parse_query_params(&req.path);
            let q = params.get("q").map(String::as_str).unwrap_or("");
            let sort = parse_sort(params.get("sort").map(String::as_str));
            workshop_list_flow(q, sort, cmd_tx, wake)
        }
        ("POST", "/v1/workshop/share") => parse_body().and_then(|v| workshop_share_flow(&v, cmd_tx, wake)),
        ("POST", p) if p.starts_with("/v1/workshop/") && p.ends_with("/install") => {
            let inner = &p["/v1/workshop/".len()..p.len() - "/install".len()];
            if inner.is_empty() || inner.contains('/') {
                Err((400, "invalid workshop skin id".into()))
            } else {
                workshop_install_flow(inner, cmd_tx, wake)
            }
        }
        ("PATCH", p) | ("PUT", p) if p.starts_with("/v1/workshop/") => {
            let id = &p["/v1/workshop/".len()..];
            if id.is_empty() || id.contains('/') {
                Err((400, "invalid workshop skin id".into()))
            } else {
                parse_body().and_then(|v| workshop_edit_flow(id, &v, cmd_tx, wake))
            }
        }
        ("DELETE", p) if p.starts_with("/v1/workshop/") => {
            let id = &p["/v1/workshop/".len()..];
            if id.is_empty() || id.contains('/') {
                Err((400, "invalid workshop skin id".into()))
            } else {
                workshop_delete_flow(id, cmd_tx, wake)
            }
        }
        _ => Err((404, format!("unknown endpoint: {} {path}", req.method))),
    };

    match result {
        Ok(ApiPayload::Json(v)) => write_json(stream, 200, &v),
        Ok(ApiPayload::Png(bytes)) => write_raw(stream, 200, "image/png", &bytes),
        Ok(_) => write_json(stream, 500, &json!({"error": "unexpected internal payload"})),
        Err((code, msg)) => write_json(stream, code, &json!({"error": msg})),
    }
}

// ---- Built-in MCP Streamable HTTP (JSON-RPC 2.0) ----

fn handle_mcp(
    stream: &mut TcpStream,
    req: &HttpReq,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) {
    if req.method != "POST" {
        write_json(stream, 405, &json!({"error": "use POST /mcp with JSON-RPC 2.0"}));
        return;
    }
    let rpc: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(e) => {
            write_json(stream, 400, &json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("parse error: {e}")}}));
            return;
        }
    };
    let id = rpc.get("id").cloned();
    let method = rpc["method"].as_str().unwrap_or("");
    let params = rpc.get("params").cloned().unwrap_or_else(|| json!({}));

    // Notifications (no id) get 202 Accepted cleanly
    if id.is_none() || method.starts_with("notifications/") {
        write_raw(stream, 202, "application/json", b"");
        return;
    }
    let id = id.unwrap();

    let ok_rpc = |result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
    let err_rpc = |code: i32, msg: String| json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}});

    let resp = match method {
        "initialize" => ok_rpc(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "ableton-skin-lab",
                "version": update::VERSION
            }
        })),
        "ping" => ok_rpc(json!({})),
        "tools/list" => ok_rpc(json!({ "tools": mcp_tools_schema() })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_mcp_tool(name, &args, cmd_tx, wake) {
                Ok(ApiPayload::Json(v)) => ok_rpc(json!({
                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }]
                })),
                Ok(ApiPayload::Png(bytes)) => ok_rpc(json!({
                    "content": [
                        { "type": "image", "data": base64_encode(&bytes), "mimeType": "image/png" },
                        { "type": "text", "text": format!("Rendered live Ableton Skin Lab preview ({} bytes PNG).", bytes.len()) }
                    ]
                })),
                Ok(_) => ok_rpc(json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": "unexpected internal payload" }]
                })),
                Err((_, msg)) => ok_rpc(json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": msg }]
                })),
            }
        }
        _ => err_rpc(-32601, format!("method not found: {method}")),
    };
    write_json(stream, 200, &resp);
}

fn call_mcp_tool(
    name: &str,
    args: &Value,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) -> ApiResult {
    match name {
        "get_studio_info" => dispatch(cmd_tx, wake, "MCP get_studio_info", ApiCommand::GetInfo),
        "list_skins" => dispatch(cmd_tx, wake, "MCP list_skins", ApiCommand::ListSkins),
        "create_skin" => {
            let skin_name = args["name"].as_str().unwrap_or("").trim().to_string();
            let switch = args["switch"].as_bool().unwrap_or(true);
            dispatch(cmd_tx, wake, "MCP create_skin", ApiCommand::CreateSkin { name: skin_name, switch })
        }
        "select_skin" => {
            let index = args["index"].as_u64().map(|n| n as usize);
            let skin_name = args["name"].as_str().map(str::to_string);
            dispatch(cmd_tx, wake, "MCP select_skin", ApiCommand::SelectSkin { index, name: skin_name })
        }
        "add_layer" => {
            let picture_path = resolve_image_source(args)?.ok_or((400, "provide image via \"path\", \"url\", or \"base64\"".into()))?;
            let patch = parse_layer_patch(args)?;
            let auto_colors = args["auto_colors"].as_bool().unwrap_or(false);
            dispatch(cmd_tx, wake, "MCP add_layer", ApiCommand::AddLayer { picture_path, patch, auto_colors })
        }
        "update_layer" => {
            let index = args["index"].as_u64().ok_or((400, "missing integer \"index\"".into()))? as usize;
            let picture_path = resolve_image_source(args)?;
            let patch = parse_layer_patch(args)?;
            let move_to = args["move_to"].as_u64().map(|n| n as usize);
            let backdrop = args["backdrop"].as_f64().map(|x| x as f32);
            dispatch(
                cmd_tx,
                wake,
                "MCP update_layer",
                ApiCommand::UpdateLayer { index, picture_path, patch, move_to, backdrop },
            )
        }
        "remove_layer" => {
            if args["clear_all"].as_bool().unwrap_or(false) {
                dispatch(cmd_tx, wake, "MCP clear_layers", ApiCommand::ClearLayers)
            } else {
                let index = args["index"].as_u64().ok_or((400, "provide \"index\" or \"clear_all\": true".into()))? as usize;
                dispatch(cmd_tx, wake, "MCP remove_layer", ApiCommand::RemoveLayer { index })
            }
        }
        "set_colors" => {
            if let Some(layer_idx) = args["match_layer_index"].as_u64() {
                return dispatch(cmd_tx, wake, "MCP match_colors", ApiCommand::MatchColors { layer_index: Some(layer_idx as usize) });
            }
            let patch = parse_colors_patch(args)?;
            dispatch(cmd_tx, wake, "MCP set_colors", ApiCommand::SetColors { patch })
        }
        "get_preview" => dispatch(cmd_tx, wake, "MCP get_preview", ApiCommand::GetPreviewPng),
        "export_skin" => {
            let out_path = args["path"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or((400, "missing \"path\"".into()))?;
            dispatch(cmd_tx, wake, "MCP export_skin", ApiCommand::ExportSkin { path: out_path.to_string() })
        }
        "import_skin" => {
            let in_path = args["path"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or((400, "missing \"path\"".into()))?;
            import_skin_file_flow(in_path, cmd_tx, wake)
        }
        "list_workshop" => {
            let q = args["query"].as_str().or_else(|| args["q"].as_str()).unwrap_or("");
            let sort = parse_sort(args["sort"].as_str());
            workshop_list_flow(q, sort, cmd_tx, wake)
        }
        "share_to_workshop" => workshop_share_flow(args, cmd_tx, wake),
        "install_workshop_skin" => {
            let id = args["id"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or((400, "missing workshop skin \"id\"".into()))?;
            workshop_install_flow(id, cmd_tx, wake)
        }
        "edit_workshop_skin" => {
            let id = args["id"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or((400, "missing workshop skin \"id\"".into()))?;
            workshop_edit_flow(id, args, cmd_tx, wake)
        }
        "delete_workshop_skin" => {
            let id = args["id"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or((400, "missing workshop skin \"id\"".into()))?;
            workshop_delete_flow(id, cmd_tx, wake)
        }
        _ => Err((400, format!("unknown tool: {name}"))),
    }
}

fn mcp_tools_schema() -> Value {
    json!([
        {
            "name": "get_studio_info",
            "description": "Get Ableton Live status, snapshot dimensions, and all available panel zones (window, browser, lanes, tracks, device, side) with exact pixel rects.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_skins",
            "description": "List all saved skins and inspect the active skin's picture layers, panel backdrops, and Live interface colours.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "create_skin",
            "description": "Create a new empty skin (and optionally switch to it so existing user skins stay untouched).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Skin title" },
                    "switch": { "type": "boolean", "description": "Switch to the new skin immediately (default true)" }
                },
                "required": ["name"]
            }
        },
        {
            "name": "select_skin",
            "description": "Switch the active skin by index or exact name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "index": { "type": "integer" },
                    "name": { "type": "string" }
                }
            }
        },
        {
            "name": "add_layer",
            "description": "Add a picture layer to the active skin from a local file path, public https image URL, or base64 PNG/JPG/WebP.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Local image path on disk" },
                    "url": { "type": "string", "description": "Public https:// image URL" },
                    "base64": { "type": "string", "description": "Base64-encoded PNG/JPG/WebP image" },
                    "filename": { "type": "string", "description": "Optional filename hint for base64/url imports" },
                    "zone": { "type": "string", "enum": ZONES, "description": "Ableton panel zone (default: window)" },
                    "fit": { "type": "string", "enum": ["cover", "contain", "free"] },
                    "anchor": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "zoom": { "type": "number", "description": "Scale factor (cover: 1.0..6.0, contain/free: 0.05..6.0)" },
                    "opacity": { "type": "number", "description": "0.0..1.0" },
                    "brightness": { "type": "number", "description": "0.0..1.5 (0.35..0.65 keeps Live text crisp)" },
                    "blur": { "type": "number", "description": "Blur radius in pixels 0..60" },
                    "soft": { "type": "number", "description": "Soft edge feather 0.0..0.5" },
                    "rotate": { "type": "integer", "description": "Quarter turns clockwise 0..3" },
                    "mirror": { "type": "boolean" },
                    "ink": { "type": "boolean", "description": "Chalk / line-art mode (removes light paper)" },
                    "ink_color": { "type": "string", "description": "Hex colour like #e0e0e0 when ink=true" },
                    "screen": { "type": "boolean", "description": "Melt black backgrounds into Live's panel colour" },
                    "auto_colors": { "type": "boolean", "description": "Also auto-match Live preview colours from this image" }
                }
            }
        },
        {
            "name": "update_layer",
            "description": "Update any property of an existing picture layer (or replace its image / reorder it / set panel backdrop).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "index": { "type": "integer", "description": "0-based layer index (bottom to top)" },
                    "path": { "type": "string" },
                    "url": { "type": "string" },
                    "base64": { "type": "string" },
                    "zone": { "type": "string", "enum": ZONES },
                    "fit": { "type": "string", "enum": ["cover", "contain", "free"] },
                    "anchor": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "zoom": { "type": "number" },
                    "opacity": { "type": "number" },
                    "brightness": { "type": "number" },
                    "blur": { "type": "number" },
                    "soft": { "type": "number" },
                    "rotate": { "type": "integer" },
                    "mirror": { "type": "boolean" },
                    "ink": { "type": "boolean" },
                    "ink_color": { "type": "string" },
                    "screen": { "type": "boolean" },
                    "hidden": { "type": "boolean" },
                    "backdrop": { "type": "number", "description": "0..1 whole-window backdrop visibility in this layer's zone" },
                    "move_to": { "type": "integer", "description": "Move layer to a new 0-based z-index" }
                },
                "required": ["index"]
            }
        },
        {
            "name": "remove_layer",
            "description": "Remove one layer by index, or clear all layers with clear_all: true.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "index": { "type": "integer" },
                    "clear_all": { "type": "boolean" }
                }
            }
        },
        {
            "name": "set_colors",
            "description": "Tune Live's preview interface colours (writes to editor preview draft; user clicks Apply to Live to repaint Live).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "hue": { "type": "number", "description": "0..360 degrees" },
                    "tint_pct": { "type": "number", "description": "Grey tint strength 0..100%" },
                    "depth": { "type": "number", "description": "Darker backgrounds 0..1" },
                    "saturation": { "type": "number", "description": "UI colourfulness 0..1" },
                    "accent1": { "type": "string", "description": "Primary accent hex like #a87cff" },
                    "accent2": { "type": "string", "description": "Secondary accent hex like #40e0d0" },
                    "readable": { "type": "number", "description": "Dark rim behind Live's text 0..1" },
                    "match_layer_index": { "type": "integer", "description": "Auto-extract palette & hue from this layer index" },
                    "reset_to_live": { "type": "boolean", "description": "Reset to stock Live dark colours" }
                }
            }
        },
        {
            "name": "get_preview",
            "description": "Render and return the current Ableton Live skin preview as a PNG image so you can inspect legibility and layout.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "export_skin",
            "description": "Export the active skin (including images and preview JPEG) to a local .skinlab package file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Destination .skinlab file path" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "import_skin",
            "description": "Import a local .skinlab package file into Ableton Skin Lab and switch to it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to a .skinlab file on disk" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "list_workshop",
            "description": "Browse or search skins published in the Ableton Skin Lab community Workshop.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional search text or tag" },
                    "sort": { "type": "string", "enum": ["new", "popular", "liked"] }
                }
            }
        },
        {
            "name": "share_to_workshop",
            "description": "Package the active skin (with its live preview thumbnail) and upload it directly to the Ableton Skin Lab Workshop for moderation. Saves the owner token automatically. Never click the UI modal instead of calling this tool.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Workshop listing title (defaults to active skin name)" },
                    "author": { "type": "string", "description": "Author nickname (defaults to saved author from get_studio_info)" },
                    "tags": {
                        "description": "Comma-separated tags string or array of tag strings",
                        "oneOf": [
                            { "type": "string" },
                            { "type": "array", "items": { "type": "string" } }
                        ]
                    },
                    "description": { "type": "string", "description": "Optional short description of the skin" },
                    "skin_index": { "type": "integer", "description": "Optional 0-based skin index to share instead of the active skin" }
                }
            }
        },
        {
            "name": "install_workshop_skin",
            "description": "Download, verify (SHA-256), and install a skin from the Workshop by its id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Workshop skin id from list_workshop" }
                },
                "required": ["id"]
            }
        },
        {
            "name": "edit_workshop_skin",
            "description": "Update the title, description, or tags of a Workshop skin owned by this Ableton Skin Lab installation.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Workshop skin id" },
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "tags": {
                        "oneOf": [
                            { "type": "string" },
                            { "type": "array", "items": { "type": "string" } }
                        ]
                    }
                },
                "required": ["id"]
            }
        },
        {
            "name": "delete_workshop_skin",
            "description": "Delete a Workshop skin owned by this Ableton Skin Lab installation.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Workshop skin id" }
                },
                "required": ["id"]
            }
        }
    ])
}

// ---- Workshop & package workflows (network I/O runs on the HTTP worker thread, never blocking the GUI) ----

fn workshop_skin_to_json(s: &WorkshopSkin, owned: bool, favorited: bool) -> Value {
    json!({
        "id": s.id,
        "name": s.name,
        "author": s.author,
        "description": s.description,
        "tags": s.tags,
        "colors": s.colors.iter().map(|c| rgb_to_hex(*c)).collect::<Vec<_>>(),
        "preview_url": s.preview_url,
        "size": s.size,
        "downloads": s.downloads,
        "likes": s.likes,
        "owned": owned,
        "favorited": favorited,
    })
}

fn workshop_list_flow(
    query: &str,
    sort: Sort,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) -> ApiResult {
    let items = workshop::fetch_list(query, sort).map_err(|e| (502, e))?;
    let (saved_author, owned_ids, favorites) = match dispatch(cmd_tx, wake, "GET /v1/workshop", ApiCommand::GetWorkshopMeta)? {
        ApiPayload::WorkshopMeta { author, owned_ids, favorites } => (author, owned_ids, favorites),
        _ => (String::new(), Vec::new(), Vec::new()),
    };
    let skins: Vec<Value> = items
        .iter()
        .map(|s| workshop_skin_to_json(s, owned_ids.contains(&s.id), favorites.contains(&s.id)))
        .collect();
    Ok(ApiPayload::Json(json!({
        "count": skins.len(),
        "saved_author": saved_author,
        "owned_ids": owned_ids,
        "skins": skins,
    })))
}

fn workshop_share_flow(
    args: &Value,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) -> ApiResult {
    let name = args["name"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let author = args["author"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let skin_index = args["skin_index"].as_u64().map(|n| n as usize);
    let description = args["description"].as_str().map(|s| s.trim().to_string()).unwrap_or_default();
    let tags = parse_tags_value(&args["tags"]).unwrap_or_default();

    let prep = match dispatch(
        cmd_tx,
        wake,
        "POST /v1/workshop/share",
        ApiCommand::PrepareWorkshopShare { name, author, skin_index },
    )? {
        ApiPayload::PreparedShare(p) => p,
        _ => return Err((500, "failed to prepare skin for Workshop upload".into())),
    };

    let preview_jpeg = package::encode_preview_jpeg(&prep.preview_img).map_err(|e| (500, e))?;
    let pkg = package::export_bytes(&prep.skin, Some(&preview_jpeg)).map_err(|e| (500, e))?;
    let (skin_id, owner_token) =
        workshop::upload_skin(&prep.name, &prep.author, &description, &tags, &prep.colors, &pkg, &preview_jpeg)
            .map_err(|e| (502, e))?;
    let saved_token = !skin_id.is_empty() && !owner_token.is_empty();

    let _ = dispatch(
        cmd_tx,
        wake,
        "POST /v1/workshop/share (save)",
        ApiCommand::FinishWorkshopShare {
            skin_id: skin_id.clone(),
            owner_token,
            author: prep.author.clone(),
            skin_name: prep.name.clone(),
            local_name: prep.local_name.clone(),
        },
    )?;

    Ok(ApiPayload::Json(json!({
        "ok": true,
        "id": skin_id,
        "name": prep.name,
        "author": prep.author,
        "tags": tags,
        "description": description,
        "package_bytes": pkg.len(),
        "status": "pending_moderation",
        "owned_token_saved": saved_token,
        "note": "Submitted to Workshop moderation; it will appear in the public Workshop once approved."
    })))
}

fn workshop_install_flow(
    skin_id: &str,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) -> ApiResult {
    let items = workshop::fetch_list("", Sort::New).map_err(|e| (502, e))?;
    let item = items
        .into_iter()
        .find(|s| s.id == skin_id)
        .ok_or_else(|| (404, format!("workshop skin \"{skin_id}\" not found")))?;
    let bytes = workshop::download_skin(&item).map_err(|e| (502, e))?;
    let skin = package::import_bytes(&bytes).map_err(|e| (500, e))?;
    dispatch(
        cmd_tx,
        wake,
        &format!("POST /v1/workshop/{skin_id}/install"),
        ApiCommand::InstallWorkshopSkin { workshop_id: Some(skin_id.to_string()), skin },
    )
}

fn workshop_edit_flow(
    skin_id: &str,
    args: &Value,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) -> ApiResult {
    let token = match dispatch(
        cmd_tx,
        wake,
        &format!("PATCH /v1/workshop/{skin_id}"),
        ApiCommand::GetOwnedWorkshopToken { skin_id: skin_id.to_string() },
    )? {
        ApiPayload::OwnedToken(t) => t,
        _ => return Err((500, "failed to load owner token".into())),
    };

    let want_name = args.get("name").and_then(|v| v.as_str()).map(|s| s.trim().to_string());
    let want_desc = args.get("description").and_then(|v| v.as_str()).map(|s| s.trim().to_string());
    let want_tags = args.get("tags").and_then(parse_tags_value);

    let (cur_name, cur_desc, cur_tags) = if want_name.is_none() || want_desc.is_none() || want_tags.is_none() {
        let cur = workshop::fetch_list("", Sort::New)
            .ok()
            .and_then(|list| list.into_iter().find(|s| s.id == skin_id));
        match cur {
            Some(c) => (c.name, c.description, c.tags),
            None => (String::new(), String::new(), String::new()),
        }
    } else {
        (String::new(), String::new(), String::new())
    };

    let final_name = want_name.unwrap_or(cur_name);
    if final_name.is_empty() {
        return Err((400, "provide non-empty \"name\"".into()));
    }
    let final_desc = want_desc.unwrap_or(cur_desc);
    let final_tags = want_tags.unwrap_or(cur_tags);

    let (saved_name, saved_desc, saved_tags) =
        workshop::edit_skin(skin_id, &token, &final_name, &final_desc, &final_tags).map_err(|e| (502, e))?;

    dispatch(
        cmd_tx,
        wake,
        &format!("PATCH /v1/workshop/{skin_id} (apply)"),
        ApiCommand::FinishWorkshopEdit {
            skin_id: skin_id.to_string(),
            name: saved_name.clone(),
            description: saved_desc.clone(),
            tags: saved_tags.clone(),
        },
    )?;

    Ok(ApiPayload::Json(json!({
        "ok": true,
        "id": skin_id,
        "name": saved_name,
        "description": saved_desc,
        "tags": saved_tags,
    })))
}

fn workshop_delete_flow(
    skin_id: &str,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) -> ApiResult {
    let token = match dispatch(
        cmd_tx,
        wake,
        &format!("DELETE /v1/workshop/{skin_id}"),
        ApiCommand::GetOwnedWorkshopToken { skin_id: skin_id.to_string() },
    )? {
        ApiPayload::OwnedToken(t) => t,
        _ => return Err((500, "failed to load owner token".into())),
    };
    workshop::delete_skin(skin_id, &token).map_err(|e| (502, e))?;
    dispatch(
        cmd_tx,
        wake,
        &format!("DELETE /v1/workshop/{skin_id} (apply)"),
        ApiCommand::FinishWorkshopDelete { skin_id: skin_id.to_string() },
    )?;
    Ok(ApiPayload::Json(json!({
        "ok": true,
        "deleted_id": skin_id,
    })))
}

fn import_skin_file_flow(
    path: &str,
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
) -> ApiResult {
    let skin = package::import_file(Path::new(path)).map_err(|e| (400, e))?;
    dispatch(
        cmd_tx,
        wake,
        "POST /v1/skins/import",
        ApiCommand::InstallWorkshopSkin { workshop_id: None, skin },
    )
}

fn parse_tags_value(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(s.trim().to_string());
    }
    if let Some(arr) = v.as_array() {
        let joined: Vec<&str> = arr.iter().filter_map(|x| x.as_str().map(str::trim)).filter(|s| !s.is_empty()).collect();
        return Some(joined.join(", "));
    }
    None
}

fn parse_sort(s: Option<&str>) -> Sort {
    match s.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "popular" | "downloads" => Sort::Popular,
        "liked" | "top" | "likes" => Sort::Liked,
        _ => Sort::New,
    }
}

fn parse_query_params(raw_path: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some((_, qs)) = raw_path.split_once('?') else { return out };
    for pair in qs.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        out.insert(percent_decode(k), percent_decode(v));
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            };
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---- Dispatch, parsing & encoding helpers ----

fn dispatch(
    cmd_tx: &Sender<ApiRequest>,
    wake: &(dyn Fn() + Send + Sync),
    summary: &str,
    cmd: ApiCommand,
) -> ApiResult {
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    cmd_tx
        .send(ApiRequest { summary: summary.to_string(), cmd, reply: reply_tx })
        .map_err(|_| (503, "editor is closing".into()))?;
    wake();
    reply_rx
        .recv_timeout(REPLY_TIMEOUT)
        .map_err(|_| (504, "timed out waiting for editor frame".into()))?
}

fn resolve_image_source(v: &Value) -> Result<Option<String>, (u16, String)> {
    if let Some(p) = v["path"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        let path = Path::new(p);
        let bytes = std::fs::read(path).map_err(|e| (400, format!("could not read image path: {e}")))?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err((413, "image file exceeds 15 MB limit".into()));
        }
        image::guess_format(&bytes).map_err(|_| (400, "file is not a supported image (PNG/JPG/WebP/GIF/BMP)".into()))?;
        let imported = config::import_picture(path).map_err(|e| (400, e))?;
        return Ok(Some(imported));
    }
    if let Some(url) = v["url"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        let (bytes, ext) = workshop::download_public_image(url, MAX_IMAGE_BYTES).map_err(|e| (400, e))?;
        let stem = v["filename"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| url.rsplit('/').next().and_then(|s| s.split('?').next()))
            .unwrap_or("ai_image");
        let stem = Path::new(stem).file_stem().and_then(|s| s.to_str()).unwrap_or("ai_image");
        let imported = config::import_picture_bytes(stem, &ext, &bytes).map_err(|e| (500, e))?;
        return Ok(Some(imported));
    }
    if let Some(b64) = v["base64"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        let raw_b64 = b64.split_once("base64,").map(|(_, rest)| rest).unwrap_or(b64);
        let bytes = base64_decode(raw_b64).map_err(|e| (400, format!("invalid base64: {e}")))?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err((413, "decoded image exceeds 15 MB limit".into()));
        }
        let fmt = image::guess_format(&bytes).map_err(|_| (400, "base64 data is not a supported image".into()))?;
        let ext = fmt.extensions_str().first().copied().unwrap_or("png");
        let stem = v["filename"].as_str().unwrap_or("ai_art");
        let stem = Path::new(stem).file_stem().and_then(|s| s.to_str()).unwrap_or("ai_art");
        let imported = config::import_picture_bytes(stem, ext, &bytes).map_err(|e| (500, e))?;
        return Ok(Some(imported));
    }
    Ok(None)
}

fn parse_layer_patch(v: &Value) -> Result<LayerPatch, (u16, String)> {
    let mut p = LayerPatch::default();
    if let Some(z) = v["zone"].as_str() {
        if !ZONES.contains(&z) {
            return Err((400, format!("unknown zone \"{z}\"; valid zones: {}", ZONES.join(", "))));
        }
        p.zone = Some(z.to_string());
    }
    if let Some(f) = v["fit"].as_str() {
        p.fit = Some(match f.to_ascii_lowercase().as_str() {
            "cover" | "fill" => Fit::Cover,
            "contain" | "whole" => Fit::Contain,
            "free" | "sticker" => Fit::Free,
            _ => return Err((400, format!("unknown fit \"{f}\"; valid: cover, contain, free"))),
        });
    }
    if let Some(arr) = v["anchor"].as_array() {
        if arr.len() == 2 {
            let x = arr[0].as_f64().ok_or((400, "anchor[0] must be number".into()))? as f32;
            let y = arr[1].as_f64().ok_or((400, "anchor[1] must be number".into()))? as f32;
            p.anchor = Some([x, y]);
        } else {
            return Err((400, "anchor must be [x, y]".into()));
        }
    }
    if let Some(z) = v["zoom"].as_f64() {
        p.zoom = Some(z as f32);
    }
    if let Some(m) = v["mirror"].as_bool() {
        p.mirror = Some(m);
    }
    if let Some(r) = v["rotate"].as_u64() {
        p.rotate = Some((r % 4) as u8);
    }
    if let Some(b) = v["blur"].as_f64() {
        p.blur = Some(b as f32);
    }
    if let Some(br) = v["brightness"].as_f64() {
        p.brightness = Some(br as f32);
    }
    if let Some(op) = v["opacity"].as_f64() {
        p.opacity = Some(op as f32);
    }
    if let Some(sf) = v["soft"].as_f64() {
        p.soft = Some(sf as f32);
    }
    if let Some(ink) = v["ink"].as_bool() {
        p.ink = Some(ink);
    }
    if let Some(col) = v.get("ink_color").filter(|x| !x.is_null()) {
        p.ink_color = Some(parse_rgb(col)?);
    }
    if let Some(sc) = v["screen"].as_bool() {
        p.screen = Some(sc);
    }
    if let Some(h) = v["hidden"].as_bool() {
        p.hidden = Some(h);
    }
    Ok(p)
}

fn parse_colors_patch(v: &Value) -> Result<ColorsPatch, (u16, String)> {
    let mut p = ColorsPatch::default();
    if let Some(h) = v["hue"].as_f64() {
        p.hue = Some((h as f32).rem_euclid(360.0));
    }
    if let Some(tp) = v["tint_pct"].as_f64() {
        p.tint = Some((tp.clamp(0.0, 100.0) / 100.0 * 0.06) as f32);
    } else if let Some(t) = v["tint"].as_f64() {
        p.tint = Some((t as f32).clamp(0.0, 0.06));
    }
    if let Some(d) = v["depth"].as_f64() {
        p.depth = Some((d as f32).clamp(0.0, 1.0));
    }
    if let Some(s) = v["saturation"].as_f64() {
        p.saturation = Some((s as f32).clamp(0.0, 1.0));
    }
    if let Some(a1) = v.get("accent1").filter(|x| !x.is_null()) {
        p.accent1 = Some(parse_rgb(a1)?);
    }
    if let Some(a2) = v.get("accent2").filter(|x| !x.is_null()) {
        p.accent2 = Some(parse_rgb(a2)?);
    }
    if let Some(r) = v["readable"].as_f64() {
        p.readable = Some((r as f32).clamp(0.0, 1.0));
    }
    p.reset_to_live = v["reset_to_live"].as_bool().unwrap_or(false);
    Ok(p)
}

fn parse_rgb(v: &Value) -> Result<[u8; 3], (u16, String)> {
    if let Some(s) = v.as_str() {
        let hex = s.trim().trim_start_matches('#');
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| (400, format!("invalid hex colour: {s}")))?;
            let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| (400, format!("invalid hex colour: {s}")))?;
            let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| (400, format!("invalid hex colour: {s}")))?;
            return Ok([r, g, b]);
        }
        return Err((400, format!("invalid hex colour \"{s}\"; expected #rrggbb")));
    }
    if let Some(arr) = v.as_array() {
        if arr.len() == 3 {
            let mut rgb = [0u8; 3];
            for (i, item) in arr.iter().enumerate() {
                let n = item.as_u64().ok_or((400, "RGB array elements must be 0..255".into()))?;
                rgb[i] = n.min(255) as u8;
            }
            return Ok(rgb);
        }
    }
    Err((400, "colour must be \"#rrggbb\" or [r, g, b]".into()))
}

fn rgb_to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn fit_to_str(f: Fit) -> &'static str {
    match f {
        Fit::Cover => "cover",
        Fit::Contain => "contain",
        Fit::Free => "free",
    }
}

fn extract_bearer_or_header(headers: &HashMap<String, String>) -> Option<&str> {
    if let Some(auth) = headers.get("authorization") {
        let trimmed = auth.trim();
        if trimmed.len() > 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
            return Some(trimmed[7..].trim());
        }
    }
    headers.get("x-api-key").map(|s| s.trim())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_allowed_host(host: &str, bound_port: u16) -> bool {
    let h = host.trim().to_ascii_lowercase();
    h == "127.0.0.1"
        || h == "localhost"
        || h == format!("127.0.0.1:{bound_port}")
        || h == format!("localhost:{bound_port}")
}

fn is_allowed_origin(origin: &str) -> bool {
    let o = origin.trim().to_ascii_lowercase();
    o.is_empty()
        || o == "null"
        || o.starts_with("http://127.0.0.1")
        || o.starts_with("http://localhost")
        || o.starts_with("https://127.0.0.1")
        || o.starts_with("https://localhost")
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Error",
    }
}

fn write_json(stream: &mut TcpStream, code: u16, value: &Value) {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    write_raw(stream, code, "application/json; charset=utf-8", &body);
}

fn write_raw(stream: &mut TcpStream, code: u16, content_type: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {code} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status_text(code),
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    if !body.is_empty() {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

const B64_ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHA[((n >> 18) & 63) as usize] as char);
        out.push(B64_ALPHA[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { B64_ALPHA[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64_ALPHA[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut vals = Vec::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => 64,
            _ => return Err("unexpected base64 character".into()),
        };
        vals.push(v);
    }
    if vals.len() % 4 != 0 {
        return Err("base64 length must be multiple of 4".into());
    }
    let mut out = Vec::with_capacity(vals.len() / 4 * 3);
    for chunk in vals.chunks(4) {
        let (a, b, c, d) = (chunk[0], chunk[1], chunk[2], chunk[3]);
        if a == 64 || b == 64 {
            return Err("invalid base64 padding".into());
        }
        out.push((a << 2) | (b >> 4));
        if c != 64 {
            out.push((b << 4) | (c >> 2));
            if d != 64 {
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http_roundtrip(port: u16, raw: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(raw.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        resp
    }

    #[test]
    fn api_key_and_base64_and_hex_helpers() {
        let k1 = config::generate_api_key();
        let k2 = config::generate_api_key();
        assert!(k1.starts_with("asl_") && k1.len() == 52);
        assert!(k1[4..].chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(k1, k2);
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secrex"));
        assert!(!constant_time_eq(b"secret", b"short"));

        let sample = b"Ableton Skin Lab PNG bytes \x00\xff\x7f!";
        let enc = base64_encode(sample);
        assert_eq!(base64_decode(&enc).unwrap(), sample);

        assert_eq!(parse_rgb(&json!("#1673e4")).unwrap(), [0x16, 0x73, 0xe4]);
        assert_eq!(parse_rgb(&json!([10, 132, 255])).unwrap(), [10, 132, 255]);
        assert!(parse_rgb(&json!("nope")).is_err());

        let qp = parse_query_params("/v1/workshop?q=manga+reze%20neon&sort=popular");
        assert_eq!(qp.get("q").map(String::as_str), Some("manga reze neon"));
        assert_eq!(qp.get("sort").map(String::as_str), Some("popular"));
        assert_eq!(parse_tags_value(&json!(["manga", "reze", "neon"])).as_deref(), Some("manga, reze, neon"));
        assert_eq!(parse_tags_value(&json!("  anime, purple  ")).as_deref(), Some("anime, purple"));
    }

    #[test]
    fn local_server_enforces_auth_host_and_handles_rest_and_mcp() {
        let (tx, rx) = mpsc::channel::<ApiRequest>();
        let key = "asl_test_0123456789abcdef".to_string();
        let srv = AiServer::start(0, key.clone(), tx, Arc::new(|| {})).unwrap();
        let port = srv.port();

        // Mock editor thread answering commands
        let worker = thread::spawn(move || {
            for req in rx {
                let res = match req.cmd {
                    ApiCommand::GetInfo => Ok(ApiPayload::Json(json!({"ok": true, "zones": ZONES}))),
                    ApiCommand::GetPreviewPng => Ok(ApiPayload::Png(vec![137, 80, 78, 71])),
                    _ => Ok(ApiPayload::Json(json!({"handled": req.summary}))),
                };
                let _ = req.reply.send(res);
            }
        });

        // 1. Health check works without auth
        let health = http_roundtrip(port, &format!("GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
        assert!(health.starts_with("HTTP/1.1 200 OK"), "health={health}");

        // 2. DNS rebinding Host rejected
        let rebind = http_roundtrip(port, "GET /v1/info HTTP/1.1\r\nHost: evil.example.com\r\n\r\n");
        assert!(rebind.starts_with("HTTP/1.1 403 Forbidden"), "rebind={rebind}");

        // 3. Missing Bearer token -> 401
        let unauth = http_roundtrip(port, &format!("GET /v1/info HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
        assert!(unauth.starts_with("HTTP/1.1 401 Unauthorized"), "unauth={unauth}");

        // 4. Valid Bearer token -> 200 JSON
        let ok = http_roundtrip(
            port,
            &format!("GET /v1/info HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\n\r\n"),
        );
        assert!(ok.starts_with("HTTP/1.1 200 OK") && ok.contains("\"browser\""), "ok={ok}");

        // 5. MCP initialize + tools/list + get_preview image block
        let mcp_init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        let r1 = http_roundtrip(
            port,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\nContent-Length: {}\r\n\r\n{mcp_init}",
                mcp_init.len()
            ),
        );
        assert!(r1.starts_with("HTTP/1.1 200 OK") && r1.contains("ableton-skin-lab"), "mcp_init={r1}");

        let mcp_call = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_preview","arguments":{}}}"#;
        let r2 = http_roundtrip(
            port,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\nContent-Length: {}\r\n\r\n{mcp_call}",
                mcp_call.len()
            ),
        );
        assert!(r2.starts_with("HTTP/1.1 200 OK") && r2.contains("\"mimeType\":\"image/png\""), "mcp_preview={r2}");

        let mcp_list = r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#;
        let r3 = http_roundtrip(
            port,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {key}\r\nContent-Length: {}\r\n\r\n{mcp_list}",
                mcp_list.len()
            ),
        );
        assert!(
            r3.starts_with("HTTP/1.1 200 OK")
                && r3.contains("share_to_workshop")
                && r3.contains("list_workshop")
                && r3.contains("install_workshop_skin")
                && r3.contains("edit_workshop_skin")
                && r3.contains("delete_workshop_skin"),
            "mcp_list={r3}"
        );

        drop(srv);
        let _ = worker.join();
    }
}
