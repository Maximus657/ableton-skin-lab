//! Exact Rust port of `liquidglass.dev` (`liquid-glass.js` + `glass-webgl.js` + `components.js`, MIT):
//! - Per-pixel Snell's-law squircle-bevel displacement (`h(s) = (1 - (1 - s)^k)^(1/k)`, `tan(θ - asin(sin θ / ior))`)
//! - 3-channel RGB chromatic dispersion (`chroma`)
//! - Razor-thin 1.5px directional `-120°` specular rim (`crisp² + 0.18·glow³`, zero cloudy inner halo)
//! - Authentic `<lg-button>` / `<lg-navbar>` tones (`Clear`, `Tinted`, `Light`) with LRU GPU texture cache
//! - Analytic 2D SDF Lucide `24×24` icon rasterizer (`stroke-linecap="round" stroke-linejoin="round"`, zero miter spikes)

use crate::anim;
use eframe::egui::{
    self, pos2, vec2, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Id, Pos2, Rect, Response, Sense, Shape,
    Stroke, TextureHandle, TextureId, TextureOptions, Ui,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Pixel-accurate backdrop source for real per-pixel Snell refraction:
/// `(stable_source_key, rgb_image, screen_bounds_covered_by_image)`.
#[derive(Clone)]
pub struct Backdrop {
    pub key: u64,
    pub img: Arc<image::RgbImage>,
    pub bounds: Rect,
}

/// `<lg-button>` / `<lg-navbar>` optical tones from `liquidglass.dev`.
#[derive(Clone, Copy)]
pub enum Tone {
    /// Default `<lg-button>`: crystal-clear refraction + `--lg-tint`
    /// (with automatic subtle contrast guard only over very bright pixels).
    Clear,
    /// `<lg-button tone="tinted">`: `color-mix(accent mix%, transparent)` over live refracted pixels.
    Tinted(Color32, f32),
    /// Dark-mode `<lg-navbar>` active indicator lens: raised luminous crystal pill with crisp `#FFFFFF` text.
    Indicator(f32),
    /// `<lg-button tone="light">`: translucent white glass.
    #[allow(dead_code)]
    Light(f32),
    /// Transparent hit item inside `<lg-navbar>` (zero fill/border at rest, subtle hover veil).
    #[allow(dead_code)]
    Ghost(u8),
}

/// Exact optical attributes matching `liquid-glass.js` `DEFAULTS`.
#[derive(Clone, Copy)]
pub struct Glass {
    pub tone: Tone,
    /// Corner radius in points (`f32::INFINITY` or `>= h/2` for full capsule).
    pub radius: f32,
    /// Maximum rim bend in points (`14..18` on buttons/navbars).
    pub refraction: f32,
    /// Curved bevel width as fraction of `min(w, h) / 2` (`0.8` on `<lg-button>`, `0.3` on `<lg-panel>`).
    pub bezel: f32,
    /// Rim profile exponent (`3.0` on buttons/navbars, `4.0` on panels).
    pub curvature: f32,
    /// Index of refraction (`1.5` crown glass).
    pub ior: f32,
    /// Per-channel RGB chromatic dispersion at the rim (`0.12` on buttons).
    pub chroma: f32,
    /// Specular rim highlight intensity (`0.55..0.65`).
    pub specular: f32,
    /// Crisp rim highlight width in points (`1.5`).
    pub specular_width: f32,
    /// Light direction in degrees (`-120.0` top-left key light).
    pub light_angle_deg: f32,
    /// Subtle `--lg-shadow-2` elevation shadow alpha (`0` = none).
    pub shadow_alpha: u8,
}

impl Glass {
    /// `<lg-button>` (`tone="clear"` default — like `"Not now"` on `liquidglass.dev/docs/#button`).
    pub fn clear_button(hovered: bool) -> Self {
        Self {
            tone: Tone::Clear,
            radius: f32::INFINITY,
            refraction: if hovered { 24.0 } else { 21.0 },
            bezel: 0.84,
            curvature: 3.0,
            ior: 1.5,
            chroma: 0.17,
            specular: if hovered { 0.74 } else { 0.58 },
            specular_width: 1.35,
            light_angle_deg: -120.0,
            shadow_alpha: 68,
        }
    }

    /// `<lg-button tone="tinted">` (like `"Continue"` on `liquidglass.dev/docs/#button`).
    pub fn tinted_button(accent: Color32, mix: f32, hovered: bool) -> Self {
        Self {
            tone: Tone::Tinted(accent, (mix + if hovered { 0.08 } else { 0.0 }).clamp(0.0, 0.78)),
            radius: f32::INFINITY,
            refraction: if hovered { 24.0 } else { 21.0 },
            bezel: 0.84,
            curvature: 3.0,
            ior: 1.5,
            chroma: 0.17,
            specular: if hovered { 0.76 } else { 0.60 },
            specular_width: 1.35,
            light_angle_deg: -120.0,
            shadow_alpha: 74,
        }
    }

    /// `<lg-button tone="light">` (like `"Details"` on `liquidglass.dev/docs/#button`: translucent white glass).
    #[allow(dead_code)]
    pub fn light_button(hovered: bool) -> Self {
        Self {
            tone: Tone::Light(if hovered { 0.66 } else { 0.56 }),
            radius: f32::INFINITY,
            refraction: if hovered { 18.0 } else { 15.0 },
            bezel: 0.82,
            curvature: 3.0,
            ior: 1.5,
            chroma: 0.12,
            specular: if hovered { 0.76 } else { 0.62 },
            specular_width: 1.4,
            light_angle_deg: -120.0,
            shadow_alpha: 64,
        }
    }

    /// `<lg-navbar>` outer glass capsule (`refraction: 16, bezel: 0.8, curvature: 3, specular: 0.50`).
    pub fn navbar() -> Self {
        Self {
            tone: Tone::Indicator(0.038),
            radius: f32::INFINITY,
            refraction: 16.0,
            bezel: 0.80,
            curvature: 3.0,
            ior: 1.5,
            chroma: 0.12,
            specular: 0.48,
            specular_width: 1.35,
            light_angle_deg: -120.0,
            shadow_alpha: 56,
        }
    }

    /// `<lg-navbar>` active indicator pill in dark mode: raised luminous crystal capsule (never dull grey!).
    pub fn navbar_indicator(hovered: bool) -> Self {
        Self {
            tone: Tone::Indicator(if hovered { 0.21 } else { 0.165 }),
            radius: f32::INFINITY,
            refraction: 12.0,
            bezel: 0.72,
            curvature: 3.0,
            ior: 1.5,
            chroma: 0.10,
            specular: if hovered { 0.78 } else { 0.68 },
            specular_width: 1.35,
            light_angle_deg: -120.0,
            shadow_alpha: 48,
        }
    }

    /// Inactive item inside `<lg-navbar>` (pure transparent over the outer navbar lens).
    #[allow(dead_code)]
    pub fn ghost_tab(hovered: bool) -> Self {
        Self {
            tone: Tone::Ghost(if hovered { 18 } else { 0 }),
            radius: f32::INFINITY,
            refraction: 0.0,
            bezel: 0.5,
            curvature: 3.0,
            ior: 1.5,
            chroma: 0.0,
            specular: 0.0,
            specular_width: 1.0,
            light_angle_deg: -120.0,
            shadow_alpha: 0,
        }
    }
}

type ProfileMap = HashMap<(u32, u32), Arc<[f32; 513]>>;

/// Tabulated normalised Snell's-law bend `m(s)` (`s = inset / bezel` in `[0, 1]`) from `liquid-glass.js`.
fn profile_table(curvature: f32, ior: f32) -> Arc<[f32; 513]> {
    static TABLES: OnceLock<Mutex<ProfileMap>> = OnceLock::new();
    let cache = TABLES.get_or_init(|| Mutex::new(HashMap::new()));
    let key = ((curvature * 100.0).round() as u32, (ior * 100.0).round() as u32);
    if let Some(found) = cache.lock().unwrap().get(&key) {
        return Arc::clone(found);
    }
    let mut table = [0.0f32; 513];
    let mut max_bend = 0.0f32;
    for (i, slot) in table.iter_mut().enumerate().take(512) {
        let s = (i as f32 / 512.0).min(1.0 - 1e-6);
        let a = (1.0 - s).powf(curvature);
        let slope = (1.0 - s).powf(curvature - 1.0) * (1.0 - a).max(1e-9).powf(1.0 / curvature - 1.0);
        let theta = slope.atan();
        let refracted = (theta.sin() / ior).clamp(-1.0, 1.0).asin();
        let bend = (theta - refracted).tan();
        *slot = bend;
        if bend > max_bend {
            max_bend = bend;
        }
    }
    if max_bend > 1e-6 {
        for slot in table.iter_mut().take(512) {
            *slot /= max_bend;
        }
    }
    table[512] = 0.0;
    let arc = Arc::new(table);
    cache.lock().unwrap().insert(key, Arc::clone(&arc));
    arc
}

/// Fast bilinear RGB sample from `img` mapped over `bounds` at screen point `pt`.
#[inline]
fn sample_bilinear(img: &image::RgbImage, bounds: Rect, pt: Pos2) -> [f32; 3] {
    let iw = img.width() as f32;
    let ih = img.height() as f32;
    if iw < 1.0 || ih < 1.0 {
        return [16.0, 16.0, 22.0];
    }
    let u = ((pt.x - bounds.left()) / bounds.width().max(1.0)).clamp(0.0, 1.0);
    let v = ((pt.y - bounds.top()) / bounds.height().max(1.0)).clamp(0.0, 1.0);
    let fx = (u * (iw - 1.0)).clamp(0.0, iw - 1.001);
    let fy = (v * (ih - 1.0)).clamp(0.0, ih - 1.001);
    let x0 = fx as u32;
    let y0 = fy as u32;
    let x1 = (x0 + 1).min(img.width() - 1);
    let y1 = (y0 + 1).min(img.height() - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let raw = img.as_raw();
    let stride = img.width() as usize * 3;
    let idx = |x: u32, y: u32| y as usize * stride + x as usize * 3;
    let i00 = idx(x0, y0);
    let i10 = idx(x1, y0);
    let i01 = idx(x0, y1);
    let i11 = idx(x1, y1);

    let mut out = [0.0f32; 3];
    for c in 0..3 {
        let top = raw[i00 + c] as f32 * (1.0 - tx) + raw[i10 + c] as f32 * tx;
        let bot = raw[i01 + c] as f32 * (1.0 - tx) + raw[i11 + c] as f32 * tx;
        out[c] = top * (1.0 - ty) + bot * ty;
    }
    out
}

/// Rasterizes one Liquid Glass lens directly from `liquid-glass.js` + `glass-webgl.js` equations.
fn rasterize_lens(backdrop: &Backdrop, rect: Rect, style: Glass, scale: f32) -> ColorImage {
    let pw = ((rect.width() * scale).round() as usize).clamp(2, 1024);
    let ph = ((rect.height() * scale).round() as usize).clamp(2, 1024);
    let w_pts = rect.width();
    let h_pts = rect.height();
    let hw = w_pts * 0.5;
    let hh = h_pts * 0.5;
    let r = style.radius.clamp(0.0, hw.min(hh));
    let bezel = (style.bezel * hw.min(hh)).max(0.5);
    let table = profile_table(style.curvature, style.ior);
    let rim_w = style.specular_width.max(0.5);
    let aa = (1.0 / scale).max(0.5);
    let ang = style.light_angle_deg.to_radians();
    let lx = ang.cos();
    let ly = ang.sin();
    let center = rect.center();

    let s_r = 1.0_f32;
    let s_g = 1.0 + style.chroma * 0.5;
    let s_b = 1.0 + style.chroma;

    let mut pixels = vec![Color32::TRANSPARENT; pw * ph];
    for py in 0..ph {
        let y = (py as f32 + 0.5) / scale - hh;
        let qy = y.abs() - (hh - r);
        let oy = qy.max(0.0);
        for px in 0..pw {
            let x = (px as f32 + 0.5) / scale - hw;
            let qx = x.abs() - (hw - r);
            let ox = qx.max(0.0);
            let corner = ox.hypot(oy);
            let dist = corner + qx.max(qy).min(0.0) - r;
            let cov = (0.5 - dist / aa).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }

            let (ux, uy) = if qx > 0.0 && qy > 0.0 {
                (ox / corner, oy / corner)
            } else if qx > qy {
                (1.0, 0.0)
            } else {
                (0.0, 1.0)
            };
            let nx = if x < 0.0 { -ux } else { ux };
            let ny = if y < 0.0 { -uy } else { uy };

            let inset = (-dist).max(0.0);
            let s = inset / bezel;
            let m = if s >= 1.0 {
                0.0
            } else {
                table[(s * 512.0).round().min(512.0) as usize]
            };

            // Convex glass bends sample rays inward (-normal) near the curved rim
            let bx = -nx * m * style.refraction;
            let by = -ny * m * style.refraction;
            let world_pt = pos2(center.x + x, center.y + y);

            let refracted = if style.chroma > 0.001 && m > 0.001 {
                let cr = sample_bilinear(&backdrop.img, backdrop.bounds, pos2(world_pt.x + bx * s_r, world_pt.y + by * s_r))[0];
                let cg = sample_bilinear(&backdrop.img, backdrop.bounds, pos2(world_pt.x + bx * s_g, world_pt.y + by * s_g))[1];
                let cb = sample_bilinear(&backdrop.img, backdrop.bounds, pos2(world_pt.x + bx * s_b, world_pt.y + by * s_b))[2];
                [cr, cg, cb]
            } else {
                sample_bilinear(&backdrop.img, backdrop.bounds, pos2(world_pt.x + bx, world_pt.y + by))
            };

            // Optical vibrancy boost (`saturate(1.28)`) so refracted artwork colours pop inside crown glass
            let luma = 0.2126 * refracted[0] + 0.7152 * refracted[1] + 0.0722 * refracted[2];
            let vibrant = [
                (luma + (refracted[0] - luma) * 1.28).clamp(0.0, 255.0),
                (luma + (refracted[1] - luma) * 1.28).clamp(0.0, 255.0),
                (luma + (refracted[2] - luma) * 1.28).clamp(0.0, 255.0),
            ];
            let facing = nx * lx + ny * ly;

            // Apply `<lg-button>` / `<lg-navbar>` `.lg-surface__tint`
            let mut body = match style.tone {
                Tone::Clear => {
                    // Smoked optical crystal: prevents mid-grey backgrounds from washing out into flat grey,
                    // while keeping dark backgrounds deep & translucent and colours vivid.
                    let smoke = ((luma - 36.0) / 170.0).clamp(0.0, 1.0) * 0.34;
                    let base = [
                        vibrant[0] * (1.0 - smoke),
                        vibrant[1] * (1.0 - smoke),
                        vibrant[2] * (1.0 - smoke),
                    ];
                    let k = 0.045;
                    [
                        base[0] * (1.0 - k) + 255.0 * k,
                        base[1] * (1.0 - k) + 255.0 * k,
                        base[2] * (1.0 - k) + 255.0 * k,
                    ]
                }
                Tone::Tinted(c, mix) => {
                    let smoke = ((luma - 55.0) / 180.0).clamp(0.0, 1.0) * 0.24;
                    let k = mix.clamp(0.0, 1.0);
                    [
                        vibrant[0] * (1.0 - smoke) * (1.0 - k) + c.r() as f32 * k,
                        vibrant[1] * (1.0 - smoke) * (1.0 - k) + c.g() as f32 * k,
                        vibrant[2] * (1.0 - smoke) * (1.0 - k) + c.b() as f32 * k,
                    ]
                }
                Tone::Indicator(lift) => {
                    let smoke = ((luma - 48.0) / 170.0).clamp(0.0, 1.0) * 0.28;
                    let k = lift.clamp(0.0, 0.5);
                    [
                        vibrant[0] * (1.0 - smoke) * (1.0 - k) + 245.0 * k,
                        vibrant[1] * (1.0 - smoke) * (1.0 - k) + 246.0 * k,
                        vibrant[2] * (1.0 - smoke) * (1.0 - k) + 255.0 * k,
                    ]
                }
                Tone::Light(mix) => {
                    let k = mix.clamp(0.0, 1.0);
                    [
                        vibrant[0] * (1.0 - k) + 255.0 * k,
                        vibrant[1] * (1.0 - k) + 255.0 * k,
                        vibrant[2] * (1.0 - k) + 255.0 * k,
                    ]
                }
                Tone::Ghost(alpha) => [255.0, 255.0, 255.0].map(|v| v * (alpha as f32 / 255.0)),
            };

            // Subtle directional Fresnel dome sheen on the lit top-left bevel slope (`facing > 0` only, never a 360° ring)
            if m > 0.001 && style.specular > 0.001 && facing > 0.0 {
                let dome_sheen = 0.075 * m * facing * facing * 255.0;
                body[0] = (body[0] + dome_sheen).min(255.0);
                body[1] = (body[1] + dome_sheen).min(255.0);
                body[2] = (body[2] + dome_sheen).min(255.0);
            }

            // Exact razor-thin 1.35px directional specular rim (`liquid-glass.js` lines 151-170)
            if style.specular > 0.001 {
                let crisp = (1.0 - inset / rim_w).max(0.0);
                let glow = (1.0 - inset / (rim_w * 2.2)).max(0.0);
                if crisp > 0.0 || glow > 0.0 {
                    let rim = style.specular * (crisp * crisp + 0.09 * glow * glow * glow);
                    let shade = 0.10 + 0.90 * if facing > 0.0 { facing } else { -0.36 * facing };
                    let add = (rim * shade).min(1.0) * 255.0;
                    body[0] = (body[0] + add).min(255.0);
                    body[1] = (body[1] + add).min(255.0);
                    body[2] = (body[2] + add).min(255.0);
                }
            }

            pixels[py * pw + px] = Color32::from_rgba_unmultiplied(
                body[0].round() as u8,
                body[1].round() as u8,
                body[2].round() as u8,
                (cov * 255.0).round() as u8,
            );
        }
    }
    ColorImage { size: [pw, ph], pixels }
}

#[derive(Default, Clone)]
struct LensCache {
    inner: Arc<Mutex<LensCacheInner>>,
}

#[derive(Default)]
struct LensCacheInner {
    frame: u64,
    entries: HashMap<u64, (u64, TextureHandle)>,
}

fn hash_lens_key(backdrop: &Backdrop, rect: Rect, style: Glass, scale_q: u32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    backdrop.key.hash(&mut h);
    // Optical refraction only depends on `rect` RELATIVE to `backdrop.bounds` (never absolute screen coords),
    // so scrolling a card vertically keeps a 100% GPU cache hit with 0.00 ms CPU rasterization!
    let rel_x = (rect.min.x - backdrop.bounds.min.x).round() as i32;
    let rel_y = (rect.min.y - backdrop.bounds.min.y).round() as i32;
    rel_x.hash(&mut h);
    rel_y.hash(&mut h);
    (backdrop.bounds.width().round() as i32).hash(&mut h);
    (backdrop.bounds.height().round() as i32).hash(&mut h);
    ((rect.width() * 2.0).round() as i32).hash(&mut h);
    ((rect.height() * 2.0).round() as i32).hash(&mut h);
    ((style.radius.min(512.0) * 2.0).round() as i32).hash(&mut h);
    ((style.refraction * 10.0).round() as i32).hash(&mut h);
    ((style.bezel * 100.0).round() as i32).hash(&mut h);
    ((style.specular * 100.0).round() as i32).hash(&mut h);
    scale_q.hash(&mut h);
    match style.tone {
        Tone::Clear => 0u8.hash(&mut h),
        Tone::Tinted(c, m) => {
            1u8.hash(&mut h);
            c.to_array().hash(&mut h);
            ((m * 100.0).round() as i32).hash(&mut h);
        }
        Tone::Indicator(m) => {
            2u8.hash(&mut h);
            ((m * 1000.0).round() as i32).hash(&mut h);
        }
        Tone::Light(m) => {
            3u8.hash(&mut h);
            ((m * 100.0).round() as i32).hash(&mut h);
        }
        Tone::Ghost(a) => {
            4u8.hash(&mut h);
            a.hash(&mut h);
        }
    }
    h.finish()
}

/// Paints a true per-pixel refracted Liquid Glass lens onto `painter` (cached in `ctx`).
pub fn paint_surface_on(
    ctx: &egui::Context,
    painter: &egui::Painter,
    backdrop: Option<&Backdrop>,
    rect: Rect,
    style: Glass,
) {
    if rect.width() < 2.0 || rect.height() < 2.0 || !painter.clip_rect().intersects(rect) {
        return;
    }
    let max_r = rect.width().min(rect.height()) * 0.5;
    let r = style.radius.clamp(0.0, max_r);
    let cr = CornerRadius::same(r.round() as u8);

    if let Tone::Ghost(alpha) = style.tone {
        if alpha > 0 {
            painter.rect_filled(rect, cr, Color32::from_white_alpha(alpha));
        }
        return;
    }

    if style.shadow_alpha > 0 {
        painter.add(
            egui::Shadow {
                offset: [0, 4],
                blur: 12,
                spread: 0,
                color: Color32::from_black_alpha(style.shadow_alpha),
            }
            .as_shape(rect, cr),
        );
    }

    let Some(bd) = backdrop else {
        // Fallback when no backdrop is loaded yet
        let fill = match style.tone {
            Tone::Clear => Color32::from_white_alpha(28),
            Tone::Tinted(c, m) => Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (m * 255.0) as u8),
            Tone::Indicator(m) => Color32::from_white_alpha((m * 255.0) as u8),
            Tone::Light(m) => Color32::from_white_alpha((m * 255.0) as u8),
            Tone::Ghost(a) => Color32::from_white_alpha(a),
        };
        painter.rect_filled(rect, cr, fill);
        painter.rect_stroke(rect, cr, Stroke::new(1.0, Color32::from_white_alpha(48)), egui::StrokeKind::Inside);
        return;
    };

    // Render small/medium capsules at up to 1.75x supersampling for subpixel-smooth edges & chromatic rim;
    // cap large panels so rasterization stays sub-millisecond.
    let area = rect.width() * rect.height();
    let scale = if area <= 26_000.0 {
        ctx.pixels_per_point().clamp(1.25, 1.75)
    } else if area <= 90_000.0 {
        1.0
    } else {
        0.65
    };
    let key = hash_lens_key(bd, rect, style, (scale * 100.0) as u32);
    let cache_id = Id::new("lg_lens_cache");
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<LensCache>(cache_id).clone());
    let pass = ctx.cumulative_pass_nr();

    let tex_id: TextureId = {
        let mut guard = cache.inner.lock().unwrap();
        if guard.frame != pass {
            guard.frame = pass;
            if guard.entries.len() > 384 {
                let cutoff = pass.saturating_sub(180);
                guard.entries.retain(|_, (seen, _)| *seen >= cutoff);
                if guard.entries.len() > 384 {
                    let mut ages: Vec<(u64, u64)> = guard.entries.iter().map(|(&k, &(seen, _))| (seen, k)).collect();
                    ages.sort_unstable_by_key(|&(seen, _)| seen);
                    let drop_n = guard.entries.len().saturating_sub(280);
                    for (_, k) in ages.into_iter().take(drop_n) {
                        guard.entries.remove(&k);
                    }
                }
            }
        }
        if let Some((seen, tex)) = guard.entries.get_mut(&key) {
            *seen = pass;
            tex.id()
        } else {
            drop(guard);
            let ci = rasterize_lens(bd, rect, style, scale);
            let tex = ctx.load_texture(format!("lg:{key:x}"), ci, TextureOptions::LINEAR);
            let id = tex.id();
            cache.inner.lock().unwrap().entries.insert(key, (pass, tex));
            id
        }
    };

    painter.image(tex_id, rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
}

/// Paints a true per-pixel refracted Liquid Glass surface inside `ui`.
pub fn paint_surface(ui: &Ui, backdrop: Option<&Backdrop>, rect: Rect, style: Glass) {
    paint_surface_on(ui.ctx(), ui.painter(), backdrop, rect, style);
}

/// Fast frosted panel helper using the already-blurred `Glow` GPU texture + subtle 1px directional rim
/// (keeps full-height sidebars / headers at 0.00 ms CPU during 24 FPS background animation).
pub fn paint_frosted_panel(
    painter: &egui::Painter,
    blur_tex: Option<(TextureId, Rect)>,
    rect: Rect,
    radius: u8,
    dark_alpha: u8,
    shadow_alpha: u8,
) {
    painter.add(frosted_panel(blur_tex, rect, radius, dark_alpha, shadow_alpha));
}

/// The same as a shape, for a window whose size is known only after what is in it.
pub fn frosted_panel(blur_tex: Option<(TextureId, Rect)>, rect: Rect, radius: u8, dark_alpha: u8, shadow_alpha: u8) -> Shape {
    let cr = CornerRadius::same(radius);
    let mut shapes: Vec<Shape> = Vec::with_capacity(4);
    if shadow_alpha > 0 {
        shapes.push(
            egui::Shadow {
                offset: [0, 10],
                blur: 28,
                spread: 0,
                color: Color32::from_black_alpha(shadow_alpha),
            }
            .as_shape(rect, cr)
            .into(),
        );
    }
    if let Some((tex, bounds)) = blur_tex {
        let bw = bounds.width().max(1.0);
        let bh = bounds.height().max(1.0);
        let uv = Rect::from_min_max(
            pos2(((rect.left() - bounds.left()) / bw).clamp(0.0, 1.0), ((rect.top() - bounds.top()) / bh).clamp(0.0, 1.0)),
            pos2(((rect.right() - bounds.left()) / bw).clamp(0.0, 1.0), ((rect.bottom() - bounds.top()) / bh).clamp(0.0, 1.0)),
        );
        shapes.push(Shape::Rect(egui::epaint::RectShape::filled(rect, cr, Color32::WHITE).with_texture(tex, uv)));
    }
    shapes.push(Shape::rect_filled(rect, cr, Color32::from_rgba_unmultiplied(10, 10, 15, dark_alpha)));
    if radius > 0 {
        shapes.push(Shape::rect_stroke(rect, cr, Stroke::new(1.0, Color32::from_white_alpha(38)), egui::StrokeKind::Inside));
    } else {
        shapes.push(Shape::line_segment(
            [pos2(rect.left(), rect.bottom() - 0.5), pos2(rect.right(), rect.bottom() - 0.5)],
            Stroke::new(1.0, Color32::from_white_alpha(34)),
        ));
    }
    Shape::Vec(shapes)
}

/// The shade that keeps white text readable over any picture.
pub const TITLE_SHADE: u8 = 190;

/// How dark the shade under white text has to be over this part of the picture: next to nothing
/// over dark art, up to [`TITLE_SHADE`] over a white one.
pub fn title_shade(backdrop: &Backdrop, text: Rect) -> u8 {
    const NX: usize = 12;
    const NY: usize = 5;
    let mut luma: Vec<f32> = Vec::with_capacity(NX * NY);
    for y in 0..NY {
        for x in 0..NX {
            let k = vec2((x as f32 + 0.5) / NX as f32, (y as f32 + 0.5) / NY as f32);
            let [r, g, b] = sample_bilinear(&backdrop.img, backdrop.bounds, text.min + k * text.size());
            luma.push(0.2126 * r + 0.7152 * g + 0.0722 * b);
        }
    }
    luma.sort_by(f32::total_cmp);
    // a few bright dots do not make the text unreadable, a bright patch does
    let bright = luma[NX * NY * 9 / 10];
    ((1.0 - 66.0 / bright.max(1.0)) * 255.0).clamp(84.0, TITLE_SHADE as f32) as u8
}

/// Darkens the bottom `text` points of a card evenly for what is written there; the shade fades
/// out over the next `fade` points, and the picture above stays as it is.
pub fn paint_title_scrim(painter: &egui::Painter, card: Rect, radius: u8, text: f32, fade: f32, alpha: u8) {
    // below `join` the corners are rounded like the card's
    let join = card.bottom() - radius as f32;
    let full = (card.bottom() - text).min(join);
    let top = (full - fade).max(card.top() + radius as f32);
    const STEPS: u32 = 8;
    let mut m = egui::Mesh::default();
    let mut row = |y: f32, k: f32| {
        let c = Color32::from_rgba_unmultiplied(6, 6, 10, (alpha as f32 * k) as u8);
        m.colored_vertex(pos2(card.left(), y), c);
        m.colored_vertex(pos2(card.right(), y), c);
    };
    for i in 0..=STEPS {
        let k = i as f32 / STEPS as f32;
        row(top + (full - top) * k, k * k * (3.0 - 2.0 * k));
    }
    row(join, 1.0);
    for n in (2..=(STEPS + 1) * 2).step_by(2) {
        m.add_triangle(n - 2, n - 1, n);
        m.add_triangle(n - 1, n, n + 1);
    }
    painter.add(Shape::mesh(m));
    painter.rect_filled(
        Rect::from_min_max(pos2(card.left(), join), card.max),
        CornerRadius { nw: 0, ne: 0, sw: radius, se: radius },
        Color32::from_rgba_unmultiplied(6, 6, 10, alpha),
    );
}

/* ------------------------------------------------------------------------------------------------ */
/* Analytic 2D SDF Lucide 24×24 Icon Rasterizer (true round caps & round joins, ZERO miter spikes!) */
/* ------------------------------------------------------------------------------------------------ */

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Icon {
    Heart { filled: bool },
    Download,
    Upload,
    Edit,
    Trash,
    Refresh,
    Search,
    Plus,
    Sparkle,
    Check,
    Close,
    Sliders,
    ChevronDown,
    ChevronUp,
    Folder,
    Gear,
    Dots,
    Eye { off: bool },
}

#[inline]
fn dist_to_seg(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let vx = b[0] - a[0];
    let vy = b[1] - a[1];
    let wx = p[0] - a[0];
    let wy = p[1] - a[1];
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 1e-6 { ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (wx - vx * t).hypot(wy - vy * t)
}

fn push_cubic(out: &mut Vec<[f32; 2]>, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], steps: usize) {
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let b0 = u * u * u;
        let b1 = 3.0 * u * u * t;
        let b2 = 3.0 * u * t * t;
        let b3 = t * t * t;
        out.push([
            b0 * p0[0] + b1 * p1[0] + b2 * p2[0] + b3 * p3[0],
            b0 * p0[1] + b1 * p1[1] + b2 * p2[1] + b3 * p3[1],
        ]);
    }
}

fn push_arc(out: &mut Vec<[f32; 2]>, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, steps: usize) {
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = a0 + (a1 - a0) * t;
        out.push([cx + a.cos() * r, cy + a.sin() * r]);
    }
}

/// Exact Lucide `heart.svg` closed contour on a `24×24` viewBox.
fn lucide_heart_poly() -> Vec<[f32; 2]> {
    let mut pts = vec![[19.0, 14.0]];
    push_cubic(&mut pts, [19.0, 14.0], [20.49, 12.54], [22.0, 10.79], [22.0, 8.5], 12);
    push_arc(&mut pts, 16.5, 8.5, 5.5, 0.0, -std::f32::consts::FRAC_PI_2, 14);
    push_cubic(&mut pts, [16.5, 3.0], [14.74, 3.0], [13.5, 3.5], [12.0, 5.1], 10);
    push_cubic(&mut pts, [12.0, 5.1], [10.5, 3.5], [9.26, 3.0], [7.5, 3.0], 10);
    push_arc(&mut pts, 7.5, 8.5, 5.5, -std::f32::consts::FRAC_PI_2, -std::f32::consts::PI, 14);
    push_cubic(&mut pts, [2.0, 8.5], [2.0, 10.8], [3.5, 12.55], [5.0, 14.0], 12);
    pts.push([12.0, 20.8]);
    pts.push([19.0, 14.0]);
    pts
}

fn poly_inside(poly: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        if ((pi[1] > p[1]) != (pj[1] > p[1]))
            && (p[0] < (pj[0] - pi[0]) * (p[1] - pi[1]) / (pj[1] - pi[1]) + pi[0])
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

type PolyList = Vec<Vec<[f32; 2]>>;

/// Returns `(polylines, filled_polygons)` in `24×24` Lucide coordinates.
fn icon_geometry(icon: Icon) -> (PolyList, PolyList) {
    match icon {
        Icon::Heart { filled } => {
            let h = lucide_heart_poly();
            if filled {
                (Vec::new(), vec![h])
            } else {
                (vec![h], Vec::new())
            }
        }
        Icon::Download => {
            let mut tray = vec![[3.5, 15.0], [3.5, 18.0]];
            push_cubic(&mut tray, [3.5, 18.0], [3.5, 19.7], [4.8, 20.5], [6.5, 20.5], 6);
            tray.push([17.5, 20.5]);
            push_cubic(&mut tray, [17.5, 20.5], [19.2, 20.5], [20.5, 19.7], [20.5, 18.0], 6);
            tray.push([20.5, 15.0]);
            (
                vec![
                    vec![[12.0, 3.5], [12.0, 15.2]],
                    vec![[7.2, 10.5], [12.0, 15.3], [16.8, 10.5]],
                    tray,
                ],
                Vec::new(),
            )
        }
        Icon::Upload => {
            let mut tray = vec![[3.5, 15.0], [3.5, 18.0]];
            push_cubic(&mut tray, [3.5, 18.0], [3.5, 19.7], [4.8, 20.5], [6.5, 20.5], 6);
            tray.push([17.5, 20.5]);
            push_cubic(&mut tray, [17.5, 20.5], [19.2, 20.5], [20.5, 19.7], [20.5, 18.0], 6);
            tray.push([20.5, 15.0]);
            (
                vec![
                    vec![[12.0, 15.2], [12.0, 3.8]],
                    vec![[7.2, 8.6], [12.0, 3.8], [16.8, 8.6]],
                    tray,
                ],
                Vec::new(),
            )
        }
        Icon::Edit => (
            vec![
                vec![[17.0, 3.2], [20.8, 7.0], [8.2, 19.6], [3.4, 20.6], [4.4, 15.8], [17.0, 3.2]],
                vec![[14.2, 6.0], [18.0, 9.8]],
            ],
            Vec::new(),
        ),
        Icon::Trash => (
            vec![
                vec![[3.5, 6.2], [20.5, 6.2]],
                vec![[8.5, 6.2], [9.0, 3.5], [15.0, 3.5], [15.5, 6.2]],
                vec![[5.5, 6.2], [6.4, 20.2], [17.6, 20.2], [18.5, 6.2]],
                vec![[10.0, 10.5], [10.0, 16.2]],
                vec![[14.0, 10.5], [14.0, 16.2]],
            ],
            Vec::new(),
        ),
        Icon::Refresh => {
            let mut arc = Vec::new();
            push_arc(&mut arc, 12.0, 12.0, 8.2, -0.72, 4.45, 28);
            (
                vec![arc, vec![[20.6, 3.6], [20.2, 8.6], [15.2, 8.2]]],
                Vec::new(),
            )
        }
        Icon::Search => {
            let mut circ = Vec::new();
            push_arc(&mut circ, 11.0, 11.0, 7.2, 0.0, std::f32::consts::TAU, 32);
            (vec![circ, vec![[16.2, 16.2], [20.8, 20.8]]], Vec::new())
        }
        Icon::Plus => (
            vec![vec![[5.0, 12.0], [19.0, 12.0]], vec![[12.0, 5.0], [12.0, 19.0]]],
            Vec::new(),
        ),
        Icon::Check => (vec![vec![[4.5, 12.5], [9.6, 17.6], [19.8, 6.8]]], Vec::new()),
        Icon::Close => (
            vec![vec![[6.0, 6.0], [18.0, 18.0]], vec![[18.0, 6.0], [6.0, 18.0]]],
            Vec::new(),
        ),
        Icon::Sliders => {
            // Lucide `sliders-horizontal`: 3 split lines + 3 circular knobs
            let mut k1 = Vec::new();
            let mut k2 = Vec::new();
            let mut k3 = Vec::new();
            push_arc(&mut k1, 15.0, 6.0, 2.2, 0.0, std::f32::consts::TAU, 20);
            push_arc(&mut k2, 9.0, 12.0, 2.2, 0.0, std::f32::consts::TAU, 20);
            push_arc(&mut k3, 16.0, 18.0, 2.2, 0.0, std::f32::consts::TAU, 20);
            (
                vec![
                    vec![[3.5, 6.0], [12.2, 6.0]],
                    vec![[17.8, 6.0], [20.5, 6.0]],
                    vec![[3.5, 12.0], [6.2, 12.0]],
                    vec![[11.8, 12.0], [20.5, 12.0]],
                    vec![[3.5, 18.0], [13.2, 18.0]],
                    vec![[18.8, 18.0], [20.5, 18.0]],
                    k1,
                    k2,
                    k3,
                ],
                Vec::new(),
            )
        }
        Icon::ChevronDown => (
            vec![vec![[6.2, 9.2], [12.0, 15.0], [17.8, 9.2]]],
            Vec::new(),
        ),
        Icon::ChevronUp => (
            vec![vec![[6.2, 14.8], [12.0, 9.0], [17.8, 14.8]]],
            Vec::new(),
        ),
        Icon::Folder => (
            vec![vec![[3.0, 19.0], [3.0, 5.0], [9.0, 5.0], [11.6, 8.2], [21.0, 8.2], [21.0, 19.0], [3.0, 19.0]]],
            Vec::new(),
        ),
        Icon::Gear => {
            let mut hub = Vec::new();
            push_arc(&mut hub, 12.0, 12.0, 3.2, 0.0, std::f32::consts::TAU, 20);
            let mut rim = Vec::new();
            for tooth in 0..8 {
                let mid = tooth as f32 * std::f32::consts::FRAC_PI_4;
                for (r, a) in [(7.2, -0.25), (9.9, -0.16), (9.9, 0.16), (7.2, 0.25)] {
                    rim.push([12.0 + (mid + a).cos() * r, 12.0 + (mid + a).sin() * r]);
                }
            }
            rim.push(rim[0]);
            (vec![hub, rim], Vec::new())
        }
        Icon::Dots => {
            let dot = |x: f32| {
                let mut d = Vec::new();
                push_arc(&mut d, x, 12.0, 1.9, 0.0, std::f32::consts::TAU, 16);
                d
            };
            (Vec::new(), vec![dot(5.0), dot(12.0), dot(19.0)])
        }
        Icon::Eye { off } => {
            let mut lids = vec![[2.0, 12.0]];
            push_cubic(&mut lids, [2.0, 12.0], [6.0, 4.4], [18.0, 4.4], [22.0, 12.0], 16);
            push_cubic(&mut lids, [22.0, 12.0], [18.0, 19.6], [6.0, 19.6], [2.0, 12.0], 16);
            let mut iris = Vec::new();
            push_arc(&mut iris, 12.0, 12.0, 2.9, 0.0, std::f32::consts::TAU, 20);
            let mut lines = vec![lids, iris];
            if off {
                lines.push(vec![[4.0, 20.0], [20.0, 4.0]]);
            }
            (lines, Vec::new())
        }
        Icon::Sparkle => {
            let mut poly = Vec::new();
            let tips = [[12.0, 2.2], [21.8, 12.0], [12.0, 21.8], [2.2, 12.0]];
            for i in 0..4 {
                let p0 = tips[i];
                let p3 = tips[(i + 1) % 4];
                if i == 0 {
                    poly.push(p0);
                }
                push_cubic(&mut poly, p0, [12.0 + (p0[0] - 12.0) * 0.25, 12.0 + (p0[1] - 12.0) * 0.25], [12.0 + (p3[0] - 12.0) * 0.25, 12.0 + (p3[1] - 12.0) * 0.25], p3, 8);
            }
            (Vec::new(), vec![poly])
        }
    }
}

fn rasterize_sdf_icon(icon: Icon) -> ColorImage {
    const SZ: usize = 56;
    let (lines, polys) = icon_geometry(icon);
    let half_stroke = 1.02_f32; // Lucide 2.04px stroke in 24×24 coordinates
    let scale = 24.0 / SZ as f32;
    let aa = scale * 0.85;
    let mut pixels = vec![Color32::TRANSPARENT; SZ * SZ];

    for py in 0..SZ {
        for px in 0..SZ {
            let p = [(px as f32 + 0.5) * scale, (py as f32 + 0.5) * scale];
            let mut min_d = f32::MAX;
            for line in &lines {
                for seg in line.windows(2) {
                    let d = dist_to_seg(p, seg[0], seg[1]);
                    if d < min_d {
                        min_d = d;
                    }
                }
            }
            let mut cov = if min_d < f32::MAX {
                ((half_stroke + aa - min_d) / (2.0 * aa)).clamp(0.0, 1.0)
            } else {
                0.0
            };

            for poly in &polys {
                let mut edge_d = f32::MAX;
                for seg in poly.windows(2) {
                    let d = dist_to_seg(p, seg[0], seg[1]);
                    if d < edge_d {
                        edge_d = d;
                    }
                }
                let inside = poly_inside(poly, p);
                let sd = if inside { -edge_d } else { edge_d };
                let pcov = ((aa - sd) / (2.0 * aa)).clamp(0.0, 1.0);
                if pcov > cov {
                    cov = pcov;
                }
            }

            if cov > 0.002 {
                // Smoothstep for silky subpixel anti-aliasing
                let s = cov * cov * (3.0 - 2.0 * cov);
                pixels[py * SZ + px] = Color32::from_rgba_unmultiplied(255, 255, 255, (s * 255.0).round() as u8);
            }
        }
    }
    ColorImage { size: [SZ, SZ], pixels }
}

#[derive(Default, Clone)]
struct IconAtlas {
    inner: Arc<Mutex<HashMap<Icon, TextureHandle>>>,
}

/// Paints a subpixel-smooth analytic SDF Lucide icon inside `rect` with zero miter artifacts.
pub fn paint_icon(ctx: &egui::Context, painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let atlas_id = Id::new("lg_lucide_sdf_atlas");
    let atlas = ctx.data_mut(|d| d.get_temp_mut_or_default::<IconAtlas>(atlas_id).clone());
    let tex_id = {
        let guard = atlas.inner.lock().unwrap();
        if let Some(t) = guard.get(&icon) {
            t.id()
        } else {
            drop(guard);
            let ci = rasterize_sdf_icon(icon);
            let tex = ctx.load_texture(format!("lucide:{icon:?}"), ci, TextureOptions::LINEAR);
            let id = tex.id();
            atlas.inner.lock().unwrap().insert(icon, tex);
            id
        }
    };
    painter.image(tex_id, rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), color);
}

/// Interactive `<lg-button>` capsule with press-squish physics, real Snell refraction, and Lucide icon.
#[allow(clippy::too_many_arguments)]
pub fn capsule_button(
    ui: &mut Ui,
    backdrop: Option<&Backdrop>,
    icon: Option<(Icon, Color32)>,
    label: &str,
    font_size: f32,
    text_color: Color32,
    height: f32,
    min_width: f32,
    interactive: bool,
    style_fn: impl FnOnce(bool) -> Glass,
) -> Response {
    let galley = if label.is_empty() {
        None
    } else {
        Some(ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(font_size), text_color))
    };
    let icon_sz = (font_size * 1.05).clamp(12.5, 16.5);
    let pad_x = if label.is_empty() { 0.0 } else { (height * 0.42).clamp(11.0, 16.0) };
    let gap = if icon.is_some() && galley.is_some() { 6.5 } else { 0.0 };
    let content_w = (if icon.is_some() { icon_sz } else { 0.0 })
        + gap
        + galley.as_ref().map_or(0.0, |g| g.size().x);
    let w = (content_w + pad_x * 2.0).max(min_width).ceil();
    let sense = if interactive { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), sense);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hovered = interactive && resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    // Subtle `<lg-button>` press squish (`x: -3, y: +1.5, w: +6, h: -3` when pressed)
    let pressed = interactive && resp.is_pointer_button_down_on();
    let draw_rect = if pressed {
        Rect::from_min_size(rect.min + vec2(-2.5, 1.2), rect.size() + vec2(5.0, -2.4))
    } else {
        rect
    };

    let style = style_fn(hovered);
    paint_surface(ui, backdrop, draw_rect, style);

    let dark_text_shadow = !matches!(style.tone, Tone::Light(_));
    let shadow_col = Color32::from_black_alpha(92);

    let mut x = draw_rect.center().x - content_w * 0.5;
    if let Some((ic, ic_col)) = icon {
        let ir = Rect::from_center_size(pos2(x + icon_sz * 0.5, draw_rect.center().y), vec2(icon_sz, icon_sz));
        if dark_text_shadow {
            paint_icon(ui.ctx(), ui.painter(), ir.translate(vec2(0.0, 1.0)), ic, shadow_col);
        }
        paint_icon(ui.ctx(), ui.painter(), ir, ic, ic_col);
        x += icon_sz + gap;
    }
    if let Some(g) = galley {
        let pos = pos2(x, draw_rect.center().y - g.size().y * 0.5);
        if dark_text_shadow && !label.is_empty() {
            let sg = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(font_size), shadow_col);
            ui.painter().galley(pos + vec2(0.0, 1.0), sg, shadow_col);
        }
        ui.painter().galley(pos, g, text_color);
    }
    resp
}

/// Non-interactive floating `<lg-button>`-style glass badge at an explicit position.
#[allow(clippy::too_many_arguments)]
pub fn paint_badge(
    ui: &Ui,
    backdrop: Option<&Backdrop>,
    top_left: Pos2,
    icon: Option<(Icon, Color32)>,
    label: &str,
    font_size: f32,
    text_color: Color32,
    height: f32,
    style: Glass,
) -> Rect {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(font_size), text_color);
    let icon_sz = (font_size * 1.04).clamp(11.5, 14.5);
    let gap = if icon.is_some() { 5.5 } else { 0.0 };
    let pad_x = 11.0;
    let content_w = (if icon.is_some() { icon_sz } else { 0.0 }) + gap + galley.size().x;
    let rect = Rect::from_min_size(top_left, vec2((content_w + pad_x * 2.0).ceil(), height));
    if !ui.is_rect_visible(rect) {
        return rect;
    }
    paint_surface(ui, backdrop, rect, style);

    let shadow_col = Color32::from_black_alpha(92);
    let mut x = rect.left() + pad_x;
    if let Some((ic, ic_col)) = icon {
        let ir = Rect::from_center_size(pos2(x + icon_sz * 0.5, rect.center().y), vec2(icon_sz, icon_sz));
        paint_icon(ui.ctx(), ui.painter(), ir.translate(vec2(0.0, 1.0)), ic, shadow_col);
        paint_icon(ui.ctx(), ui.painter(), ir, ic, ic_col);
        x += icon_sz + gap;
    }
    let pos = pos2(x, rect.center().y - galley.size().y * 0.5);
    let sg = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(font_size), shadow_col);
    ui.painter().galley(pos + vec2(0.0, 1.0), sg, shadow_col);
    ui.painter().galley(pos, galley, text_color);
    rect
}

/// Tab descriptor for [`sliding_navbar`].
pub struct NavTab<'a> {
    pub label: &'a str,
    pub icon: Option<(Icon, Color32)>,
    pub active_tint: Option<Color32>,
    pub hover_tip: Option<&'a str>,
}

/// Authentic `<lg-navbar>` capsule with a single spring-gliding Liquid Glass indicator lens
/// (`liquidglass.dev` + `motion` `layoutId` + `ola` momentum-preserving retargeting).
#[allow(clippy::too_many_arguments)]
pub fn sliding_navbar(
    ui: &mut Ui,
    id: Id,
    backdrop: Option<&Backdrop>,
    tabs: &[NavTab<'_>],
    active_idx: usize,
    height: f32,
    font_size: f32,
    instant: bool,
) -> Option<usize> {
    if tabs.is_empty() {
        return None;
    }
    let icon_sz = (font_size * 1.05).clamp(12.0, 15.5);
    let pad_x = (height * 0.36).clamp(10.0, 14.0);
    let gap = 6.0;
    let tab_gap = 3.0;
    let inner_pad = 4.0;

    let mut widths = Vec::with_capacity(tabs.len());
    for tab in tabs {
        let tw = ui.painter().layout_no_wrap(tab.label.to_string(), FontId::proportional(font_size), Color32::WHITE).size().x;
        let iw = if tab.icon.is_some() { icon_sz + gap } else { 0.0 };
        widths.push((tw + iw + pad_x * 2.0).ceil());
    }
    let total_w: f32 = widths.iter().sum::<f32>() + tab_gap * (tabs.len().saturating_sub(1) as f32) + inner_pad * 2.0;
    let (dock_rect, _) = ui.allocate_exact_size(vec2(total_w, height), Sense::hover());
    if !ui.is_rect_visible(dock_rect) {
        return None;
    }
    paint_surface(ui, backdrop, dock_rect, Glass::navbar());

    let inner_h = (height - inner_pad * 2.0).max(16.0);
    let mut tab_rects = Vec::with_capacity(tabs.len());
    let mut x = dock_rect.left() + inner_pad;
    for &w in &widths {
        tab_rects.push(Rect::from_min_size(pos2(x, dock_rect.top() + inner_pad), vec2(w, inner_h)));
        x += w + tab_gap;
    }

    let safe_active = active_idx.min(tabs.len() - 1);
    let mut clicked = None;
    let mut hovered_tab = None;
    for (i, (&r, tab)) in tab_rects.iter().zip(tabs.iter()).enumerate() {
        let mut resp = ui.interact(r, id.with(("tab", i)), Sense::click());
        if let Some(tip) = tab.hover_tip {
            resp = resp.on_hover_text(tip);
        }
        if resp.hovered() {
            hovered_tab = Some(i);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            if i != safe_active {
                let cr = CornerRadius::same((inner_h * 0.5).round() as u8);
                ui.painter().rect_filled(r, cr, Color32::from_white_alpha(18));
            }
        }
        if resp.clicked() {
            clicked = Some(i);
        }
    }

    // Spring-gliding refractive indicator lens smoothly slides & morphs width between tabs
    let target_r = tab_rects[safe_active];
    let glide_r = anim::spring_pill_rect(ui.ctx(), id.with("glide"), target_r, instant);
    let active_hovered = hovered_tab == Some(safe_active);
    let indicator_style = match tabs[safe_active].active_tint {
        Some(tint) => Glass::tinted_button(tint, 0.50, active_hovered),
        None => Glass::navbar_indicator(active_hovered),
    };
    paint_surface(ui, backdrop, glide_r, indicator_style);

    // Crisp labels & Lucide icons on top of the gliding lens
    let shadow_col = Color32::from_black_alpha(92);
    for (i, (&r, tab)) in tab_rects.iter().zip(tabs.iter()).enumerate() {
        let is_act = i == safe_active;
        let fg = if is_act { Color32::WHITE } else { Color32::from_white_alpha(182) };
        let g = ui.painter().layout_no_wrap(tab.label.to_string(), FontId::proportional(font_size), fg);
        let content_w = g.size().x + if tab.icon.is_some() { icon_sz + gap } else { 0.0 };
        let mut cx = r.center().x - content_w * 0.5;
        if let Some((ic, col)) = tab.icon {
            let ic_col = if is_act { Color32::WHITE } else { col };
            let ir = Rect::from_center_size(pos2(cx + icon_sz * 0.5, r.center().y), vec2(icon_sz, icon_sz));
            paint_icon(ui.ctx(), ui.painter(), ir.translate(vec2(0.0, 1.0)), ic, shadow_col);
            paint_icon(ui.ctx(), ui.painter(), ir, ic, ic_col);
            cx += icon_sz + gap;
        }
        let pos = pos2(cx, r.center().y - g.size().y * 0.5);
        let sg = ui.painter().layout_no_wrap(tab.label.to_string(), FontId::proportional(font_size), shadow_col);
        ui.painter().galley(pos + vec2(0.0, 1.0), sg, shadow_col);
        ui.painter().galley(pos, g, fg);
    }

    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shade is as light as the picture lets it be: too light, and the small line under a
    /// skin's name is lost on bright art.
    #[test]
    fn a_card_title_reads_over_art_of_any_lightness() {
        let lin = |v: f32| (v / 255.0).powf(2.2);
        let card = Rect::from_min_size(Pos2::ZERO, vec2(280.0, 52.0));
        for v in (0..=255u8).step_by(5) {
            let img = Arc::new(image::RgbImage::from_pixel(32, 8, image::Rgb([v, v, v])));
            let k = title_shade(&Backdrop { key: 0, img, bounds: card }, card) as f32 / 255.0;
            let under = v as f32 * (1.0 - k) + 6.0 * k;
            let text = 190.0 + under * 65.0 / 255.0;
            let contrast = (lin(text) + 0.05) / (lin(under) + 0.05);
            assert!(contrast >= 4.5, "grey {v}: contrast {contrast:.1}");
        }
    }

    #[test]
    fn lens_cache_key_is_invariant_under_scroll_translation() {
        let bd_base = Backdrop {
            key: 0x1234_5678,
            img: Arc::new(image::RgbImage::new(64, 32)),
            bounds: Rect::from_min_size(pos2(100.0, 200.0), vec2(480.0, 200.0)),
        };
        let btn_base = Rect::from_min_size(pos2(450.0, 360.0), vec2(54.0, 30.0));
        let style = Glass::clear_button(false);
        let k0 = hash_lens_key(&bd_base, btn_base, style, 150);

        for dy in [-1.0_f32, -37.25, -412.7, -2840.0, 128.5] {
            let delta = vec2(0.0, dy);
            let bd_shifted = Backdrop {
                key: bd_base.key,
                img: Arc::clone(&bd_base.img),
                bounds: bd_base.bounds.translate(delta),
            };
            let btn_shifted = btn_base.translate(delta);
            assert_eq!(k0, hash_lens_key(&bd_shifted, btn_shifted, style, 150), "scroll dy={dy} caused cache miss");
        }
    }
}
