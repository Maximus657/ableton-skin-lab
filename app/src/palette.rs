//! The editor's own colours, made from the active skin's: panels take the skin's grey tint, buttons
//! and outlines its accents, and the whole window sits on a soft glow of the preview. So the app
//! wears the colours of the pictures loaded into it, and fades to the next ones.

use crate::config::{self, Colors};
use crate::theme;
use eframe::egui::{self, pos2, Color32, ColorImage, Pos2, Rect, Stroke, TextureHandle, TextureOptions};
use std::cell::Cell;
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

/// How much each panel covers the glow behind it.
pub const TOP_ALPHA: f32 = 0.94;
pub const SIDE_ALPHA: f32 = 0.86;
pub const STAGE_ALPHA: f32 = 0.78;

const FADE_SECS: f32 = 0.28;
const DITHER_W: usize = 320;
const DITHER_H: usize = 180;

const BAYER4: [[f32; 4]; 4] = [
    [0.0 / 16.0, 8.0 / 16.0, 2.0 / 16.0, 10.0 / 16.0],
    [12.0 / 16.0, 4.0 / 16.0, 14.0 / 16.0, 6.0 / 16.0],
    [3.0 / 16.0, 11.0 / 16.0, 1.0 / 16.0, 9.0 / 16.0],
    [15.0 / 16.0, 7.0 / 16.0, 13.0 / 16.0, 5.0 / 16.0],
];

macro_rules! palette {
    ($($name:ident),+ $(,)?) => {
        #[derive(Clone, Copy, PartialEq)]
        pub struct Pal { $(pub $name: Color32),+ }

        impl Pal {
            fn mix(self, to: Pal, k: f32) -> Pal {
                Pal { $($name: self.$name.lerp_to_gamma(to.$name, k)),+ }
            }
        }
    };
}

palette!(
    accent, accent2,     // vibrant skin accents for highlights & links
    fill, on_fill,       // primary action button (Add picture, etc.)
    fill2, on_fill2,     // secondary hero CTA (Apply to Live)
    select,              // selected rows
    top, side, stage, window, deep, row, row_hover, line, knob, hover, hover_knob,
    text, strong, title, weak,
);

impl Pal {
    /// Swiss Void obsidian shell paired with vivid skin-reactive accents; stays WCAG-readable for any skin.
    pub fn of(c: &Colors) -> Pal {
        // Default brand pair before a skin brings its own colours: Prism Cobalt + Flare
        let brand = Colors { hue: 228.0, tint: 0.010, accent1: [48, 108, 255], accent2: [255, 86, 52], ..Colors::default() };
        let c = if *c == Colors::default() { &brand } else { c };
        let (l1, c1, h1) = theme::to_lch(c.accent1);
        let (l2, c2, h2) = theme::to_lch(c.accent2);
        // Keep structural Void surfaces ultra-clean obsidian with only a whisper of the skin's hue
        let (ph, pc) = if c.tint > 0.006 { ((c.hue as f64).to_radians(), c.tint as f64) } else { (h1, 0.012 * (c1 / 0.08).min(1.0)) };
        let spc = (pc * 0.16).min(0.007);
        let rgb = |l: f64, ch: f64, h: f64| {
            let [r, g, b] = theme::lch(l, ch, h);
            Color32::from_rgb(r, g, b)
        };
        let bg = |l: f64| rgb(l, spc, ph);
        let button_pair = |l: f64, ch: f64, h: f64| {
            let bright = l >= 0.68;
            let fill = rgb(if bright { l.clamp(0.74, 0.88) } else { l.clamp(0.46, 0.56) }, ch, h);
            let on = if bright { rgb(0.14, ch.min(0.03), h) } else { Color32::from_rgb(252, 252, 255) };
            (fill, on)
        };
        let (fill, on_fill) = button_pair(l1, c1, h1);
        let (fill2, on_fill2) = button_pair(l2, c2, h2);
        Pal {
            accent: rgb(l1.clamp(0.70, 0.90), c1, h1),
            accent2: rgb(l2.clamp(0.68, 0.88), c2, h2),
            fill,
            on_fill,
            fill2,
            on_fill2,
            select: rgb(0.26, c1.min(0.07), h1),
            stage: bg(0.125),
            top: bg(0.142),
            deep: bg(0.152),
            side: bg(0.168),
            window: bg(0.178),
            row: bg(0.205),
            row_hover: bg(0.242),
            line: bg(0.275),
            knob: bg(0.315),
            hover: bg(0.265),
            hover_knob: bg(0.365),
            text: Color32::from_rgb(232, 232, 239),
            strong: Color32::from_rgb(245, 245, 250),
            title: Color32::from_rgb(255, 255, 255),
            weak: Color32::from_rgb(138, 138, 152),
        }
    }
}

thread_local! {
    static PAL: Cell<Pal> = Cell::new(Pal::of(&Colors::default()));
}

/// The colours the window shows now.
pub fn pal() -> Pal {
    PAL.with(Cell::get)
}

/// Puts on `p`: for the code that draws, for egui's widgets and, with `caption`, for the title bar.
pub fn wear(ctx: &egui::Context, p: Pal, caption: bool) {
    PAL.with(|c| c.set(p));
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = p.side;
        v.window_fill = p.window;
        v.window_stroke.color = p.line;
        v.extreme_bg_color = p.deep;
        v.faint_bg_color = p.row;
        v.hyperlink_color = p.accent;
        v.text_cursor.stroke.color = p.accent;
        let w = &mut v.widgets;
        w.noninteractive.weak_bg_fill = p.side;
        w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
        w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
        w.inactive.weak_bg_fill = p.row;
        w.inactive.bg_fill = p.knob;
        w.inactive.bg_stroke = Stroke::new(1.0, p.line);
        w.inactive.fg_stroke = Stroke::new(1.0, p.strong);
        w.hovered.weak_bg_fill = p.row_hover;
        w.hovered.bg_fill = p.hover_knob;
        w.hovered.bg_stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.8));
        w.active.weak_bg_fill = p.select;
        w.active.bg_fill = p.select;
        w.open.weak_bg_fill = p.row_hover;
        w.open.bg_stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.75));
    });
    if caption {
        title_bar(&p);
    }
}

/// Sliders and picked items shine in the accent. But selected text keeps its light colour, so while
/// a text field has the keyboard the selection has to be the deep one.
pub fn light_selection(ctx: &egui::Context) {
    let p = pal();
    let focus = ctx.memory(|m| m.focused());
    let typing = focus.is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some());
    ctx.all_styles_mut(|s| {
        s.visuals.selection.bg_fill = if typing { p.select } else { p.fill };
        s.visuals.selection.stroke = Stroke::new(1.0, if typing { p.title } else { p.on_fill });
    });
}

/// The title bar in the top panel's colour. Windows 10 ignores this and keeps its own.
fn title_bar(p: &Pal) {
    let bgr = |c: Color32| c.r() as u32 | (c.g() as u32) << 8 | (c.b() as u32) << 16;
    unsafe {
        let Ok(h) = FindWindowW(config::EDITOR_CLASS, config::EDITOR_TITLE) else { return };
        for (attr, v) in [
            // light buttons on the dark bar
            (DWMWA_USE_IMMERSIVE_DARK_MODE, 1),
            (DWMWA_CAPTION_COLOR, bgr(p.top)),
            (DWMWA_TEXT_COLOR, bgr(p.text)),
            (DWMWA_BORDER_COLOR, bgr(p.line)),
        ] {
            let _ = DwmSetWindowAttribute(h, attr, &v as *const u32 as _, 4);
        }
    }
}

/// A change of colours under way.
pub struct Fade {
    from: Pal,
    to: Pal,
    t: f32,
}

impl Fade {
    pub fn new(p: Pal) -> Fade {
        Fade { from: p, to: p, t: 1.0 }
    }

    /// The colours for this frame, if they are still changing. Called with a new `to` every frame
    /// (a slider being dragged), it follows closely instead of restarting slowly.
    pub fn step(&mut self, to: Pal, dt: f32) -> Option<Pal> {
        if to != self.to {
            *self = Fade { from: pal(), to, t: 0.0 };
        }
        if self.t >= 1.0 {
            return None;
        }
        self.t = (self.t + dt / FADE_SECS).min(1.0);
        Some(self.from.mix(self.to, 1.0 - (1.0 - self.t).powi(3)))
    }
}

#[cfg(test)]
fn glow_color(rgb: [u8; 3]) -> [u8; 3] {
    let (l, c, h) = theme::to_lch(rgb);
    let c = (c * 1.55).min(0.085);
    theme::lch(0.11 + 0.85 * c + 0.03 * l, c, h)
}

/// Extracts the 4 liquid-light wave stops `[deep, primary, ice, secondary]` directly from the
/// user's attached covers in the rendered preview image (so the dynamic dithered backdrop always
/// reflects the exact artwork being crafted).
pub fn glow_of(img: &image::RgbaImage) -> Vec<[f32; 3]> {
    const BINS: usize = 24;
    let mut weight = [0.0f64; BINS];
    let mut sum_l = [0.0f64; BINS];
    let mut sum_c = [0.0f64; BINS];
    let mut sum_cos = [0.0f64; BINS];
    let mut sum_sin = [0.0f64; BINS];

    let (w, h) = (img.width() as usize, img.height() as usize);
    let step = (w.max(h) / 180).max(2);
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let p = img.get_pixel(x as u32, y as u32).0;
            let (l, c, hue) = theme::to_lch([p[0], p[1], p[2]]);
            if c < 0.042 || !(0.14..=0.94).contains(&l) {
                continue;
            }
            let deg = hue.to_degrees().rem_euclid(360.0);
            let bin = ((deg / (360.0 / BINS as f64)) as usize).min(BINS - 1);
            let wgt = c.powf(1.85) * (0.45 + 0.55 * (1.0 - (l - 0.58).abs()));
            weight[bin] += wgt;
            sum_l[bin] += l * wgt;
            sum_c[bin] += c * wgt;
            sum_cos[bin] += hue.cos() * wgt;
            sum_sin[bin] += hue.sin() * wgt;
        }
    }

    let bin_lch = |b: usize| -> (f64, f64, f64) {
        let wgt = weight[b].max(1e-9);
        (sum_l[b] / wgt, sum_c[b] / wgt, sum_sin[b].atan2(sum_cos[b]))
    };

    let best1 = (0..BINS)
        .filter(|&b| weight[b] > 0.02)
        .max_by(|&a, &b| weight[a].total_cmp(&weight[b]));

    let Some(b1) = best1 else {
        // Monochrome / empty cover: clean silver-ice & slate Void wave
        return vec![
            [18.0, 20.0, 30.0],
            [92.0, 108.0, 148.0],
            [196.0, 208.0, 232.0],
            [140.0, 134.0, 168.0],
        ];
    };

    let (_, c1, h1) = bin_lch(b1);
    let hue_dist = |a: f64, b: f64| -> f64 {
        let d = (a - b).abs().rem_euclid(std::f64::consts::TAU);
        d.min(std::f64::consts::TAU - d)
    };
    let best2 = (0..BINS)
        .filter(|&b| weight[b] > weight[b1] * 0.008)
        .filter(|&b| hue_dist(bin_lch(b).2, h1) >= 52.0f64.to_radians())
        .max_by(|&a, &b| weight[a].total_cmp(&weight[b]));

    let (c2, h2) = match best2 {
        Some(b2) => {
            let (_, c, h) = bin_lch(b2);
            (c, h)
        }
        None => {
            // Single-hue cover: create an atmospheric analogous-warm counter-hue
            (c1 * 0.85, h1 + 135.0f64.to_radians())
        }
    };

    let to_f32 = |rgb: [u8; 3]| [rgb[0] as f32, rgb[1] as f32, rgb[2] as f32];
    let deep = theme::lch(0.22, (c1 * 0.75).clamp(0.05, 0.11), h1);
    let primary = theme::lch(0.58, (c1 * 1.15).clamp(0.14, 0.23), h1);
    let ice = theme::lch(0.84, (c1 * 0.45).clamp(0.04, 0.095), h1);
    let secondary = theme::lch(0.66, (c2 * 1.15).clamp(0.14, 0.24), h2);
    vec![to_f32(deep), to_f32(primary), to_f32(ice), to_f32(secondary)]
}

/// The window's dynamic Prism backdrop: a sculpted, gently flowing Bayer 4x4 pixel-dithered
/// liquid-light wave driven directly by the dominant colours of the user's attached covers.
pub struct Glow {
    tex: TextureHandle,
    now: Vec<[f32; 3]>,
    pub want: Vec<[f32; 3]>,
    phase: f32,
    since_frame: f32,
    last_rect: Rect,
    resize_pause: f32,
}

/// Renders the animated Bayer 4x4 ordered-dithered liquid-light wave from `[deep, primary, ice, secondary]`.
fn glow_image(stops: &[[f32; 3]], phase: f32) -> ColorImage {
    let void = [9.0f32, 9.0, 12.0];
    let deep = stops.first().copied().unwrap_or([18.0, 24.0, 48.0]);
    let primary = stops.get(1).copied().unwrap_or([48.0, 108.0, 255.0]);
    let ice = stops.get(2).copied().unwrap_or([198.0, 218.0, 255.0]);
    let secondary = stops.get(3).copied().unwrap_or([255.0, 92.0, 56.0]);
    let hot = [
        (secondary[0] * 0.68 + 255.0 * 0.32).min(255.0),
        (secondary[1] * 0.68 + 248.0 * 0.32).min(255.0),
        (secondary[2] * 0.68 + 240.0 * 0.32).min(255.0),
    ];

    let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    };

    // Precompute per-column terms so the animated Bayer pass stays blazing fast (<1 ms)
    let mut xs = [0.0f32; DITHER_W];
    let mut x_warp_y = [0.0f32; DITHER_W];
    let mut x_mask = [0.0f32; DITHER_W];
    let mut x_env2 = [0.0f32; DITHER_W];
    let mut x_core2 = [0.0f32; DITHER_W];
    let mut x_curve2 = [0.0f32; DITHER_W];
    let t = phase;
    let drift_x = 0.032 * (t * 0.55).sin();
    let drift_y2 = 0.075 * (t * 0.62 + 0.9).sin();

    for px in 0..DITHER_W {
        let x = (px as f32 + 0.5) / DITHER_W as f32;
        xs[px] = x;
        x_warp_y[px] = 0.034 * (x * 4.6 - t * 0.85).cos() + 0.016 * (x * 7.8 + t * 0.52).sin();
        let left_fade = ((x - 0.16) / 0.25).clamp(0.0, 1.0);
        let left_fade = left_fade * left_fade * (3.0 - 2.0 * left_fade);
        let right_fade = ((1.06 - x) / 0.22).clamp(0.0, 1.0);
        x_mask[px] = left_fade * right_fade;

        let cx2 = 0.68 + 0.04 * (t * 0.48).cos();
        x_env2[px] = (-(((x - cx2) / 0.20).powi(2))).exp();
        x_core2[px] = (-(((x - (cx2 + 0.02)) / 0.12).powi(2))).exp();
        x_curve2[px] = 0.58 + drift_y2 - 0.15 * (x - cx2) + 0.048 * (x * 5.1 + t * 0.92).sin();
    }

    let mut bytes = Vec::with_capacity(DITHER_W * DITHER_H * 3);
    for py in 0..DITHER_H {
        let y = (py as f32 + 0.5) / DITHER_H as f32;
        let y_warp_x = 0.046 * (y * 4.8 - t * 0.95).sin() + 0.022 * (y * 8.2 + t * 0.65).cos();
        let curve1_base = 0.44 + drift_x + 0.24 * y + 0.062 * (y * 3.5 - t * 0.82).sin();
        let core1_y = (1.0 - (y - (0.38 + 0.10 * (t * 0.5).sin())).abs() * 1.12).clamp(0.0, 1.0);
        let footer_y = ((y - 0.71) / 0.14).clamp(0.0, 1.0);
        let bayer_row = &BAYER4[py & 3];

        for px in 0..DITHER_W {
            let x = xs[px];
            let wx = x + y_warp_x;
            let wy = y + x_warp_y[px];

            // Primary sweeping liquid-light ribbon (Accent 1 + Ice core)
            let d1 = (wx - curve1_base).abs();
            let e1 = (-((d1 / 0.15).powi(2))).exp();
            let core1 = (-((d1 / 0.064).powi(2))).exp() * core1_y;

            // Secondary crossing liquid ribbon (Accent 2 from attached covers)
            let d2 = (wy - x_curve2[px]).abs();
            let e2 = (-((d2 / 0.155).powi(2))).exp() * x_env2[px];
            let core2 = (-((d2 / 0.068).powi(2))).exp() * x_core2[px];

            let footer_guard = 1.0 - ((0.64 - x) / 0.16).clamp(0.0, 1.0) * footer_y;
            let mask = x_mask[px] * footer_guard;

            let w1 = (e1 * mask).clamp(0.0, 1.0);
            let w2 = (e2 * mask * 1.15).clamp(0.0, 1.0);
            let total = (w1 + w2).clamp(0.0, 1.0);

            let c1 = if core1 > 0.01 {
                lerp3(primary, ice, (core1 * 0.74).clamp(0.0, 1.0))
            } else {
                lerp3(deep, primary, (w1 * 1.35).clamp(0.0, 1.0))
            };
            let c2 = lerp3(secondary, hot, (core2 * 0.45).clamp(0.0, 1.0));
            let mix2 = (w2 / (w1 + w2 + 1e-4)).clamp(0.0, 1.0);
            let wave_rgb = lerp3(c1, c2, mix2.powf(0.80));

            // Ordered Bayer 4x4 halftone dots locked to pixel grid while liquid light flows underneath
            let bayer = bayer_row[px & 3];
            let dither_amt = total.powf(0.88);
            let levels = 7.0;
            let q_alpha = ((dither_amt * levels + (bayer - 0.5) * 0.96).floor() / levels).clamp(0.0, 1.0);
            let col = lerp3(void, wave_rgb, q_alpha);

            for ch in col {
                let v = (ch / 255.0 * 14.0 + (bayer - 0.5) * 0.65).round().clamp(0.0, 14.0) / 14.0 * 255.0;
                bytes.push(v.round() as u8);
            }
        }
    }
    ColorImage::from_rgb([DITHER_W, DITHER_H], &bytes)
}

impl Glow {
    pub fn new(ctx: &egui::Context, cells: Vec<[f32; 3]>) -> Glow {
        let tex = ctx.load_texture("glow", glow_image(&cells, 0.0), TextureOptions::NEAREST);
        Glow {
            tex,
            want: cells.clone(),
            now: cells,
            phase: 0.0,
            since_frame: 0.0,
            last_rect: Rect::NOTHING,
            resize_pause: 0.0,
        }
    }

    pub fn paint(&mut self, ctx: &egui::Context, painter: &egui::Painter, dt: f32, animate: bool, focused: bool) {
        let screen = ctx.screen_rect();
        if self.last_rect != Rect::NOTHING && (self.last_rect.size() - screen.size()).length_sq() > 1.0 {
            // Pause CPU texture uploads during active window drag so resizing stays locked at max FPS
            self.resize_pause = 0.14;
        }
        self.last_rect = screen;
        if self.resize_pause > 0.0 {
            self.resize_pause = (self.resize_pause - dt.clamp(0.0, 0.05)).max(0.0);
        }

        let mut dirty = false;
        if self.now.len() != self.want.len() {
            self.now = self.want.clone();
            dirty = true;
        } else if self.now != self.want {
            let k = 1.0 - (-dt / 0.18).exp();
            for (a, b) in self.now.iter_mut().flatten().zip(self.want.iter().flatten()) {
                *a += (b - *a) * k;
                if (b - *a).abs() < 0.6 {
                    *a = *b;
                }
            }
            dirty = true;
        }

        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let resizing = self.resize_pause > 0.0;
        if animate && !minimized && !resizing {
            let step_dt = dt.clamp(0.0, 0.1);
            self.phase = (self.phase + step_dt * 0.72) % (std::f32::consts::TAU * 60.0);
            self.since_frame += step_dt;
            let interval = if focused { 1.0 / 24.0 } else { 1.0 / 8.0 };
            if dirty || self.since_frame >= interval {
                self.since_frame = 0.0;
                self.tex.set(glow_image(&self.now, self.phase), TextureOptions::NEAREST);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(if focused { 42 } else { 125 }));
        } else if resizing && animate {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        } else if dirty && !resizing {
            self.tex.set(glow_image(&self.now, self.phase), TextureOptions::NEAREST);
            ctx.request_repaint();
        }
        painter.image(self.tex.id(), screen, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f64 {
        let f = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// A panel's colour as it ends up over the glow.
    fn over(panel: Color32, alpha: f32, back: [u8; 3]) -> Color32 {
        let m = |p: u8, b: u8| (p as f32 * alpha + b as f32 * (1.0 - alpha)).round() as u8;
        Color32::from_rgb(m(panel.r(), back[0]), m(panel.g(), back[1]), m(panel.b(), back[2]))
    }

    /// An endless fade would keep the window repainting for nothing.
    #[test]
    fn a_fade_ends_on_the_new_colours_and_stops() {
        let (a, b) = (Pal::of(&Colors::default()), Pal::of(&Colors { accent1: [255, 255, 0], tint: 0.06, ..Colors::default() }));
        let mut fade = Fade::new(a);
        assert!(fade.step(a, 0.016).is_none());
        let mut last = a;
        for _ in 0..(FADE_SECS / 0.016) as usize + 2 {
            if let Some(p) = fade.step(b, 0.016) {
                last = p;
            }
        }
        assert!(last == b && fade.step(b, 0.016).is_none());
    }

    #[test]
    fn readable_whatever_a_picture_brings() {
        let picture: [[u8; 3]; 13] = [
            [255, 255, 255], [0, 0, 0], [128, 128, 128], [222, 222, 222], [40, 20, 10], [255, 255, 0], [255, 0, 0],
            [0, 255, 0], [0, 0, 255], [0, 255, 255], [255, 0, 255], [160, 120, 255], [238, 132, 204],
        ];
        for accent in picture {
            for hue in [0.0, 60.0, 120.0, 180.0, 240.0, 300.0] {
                for tint in [0.0, 0.03, 0.06] {
                    for depth in [0.0, 0.5, 1.0] {
                        let c = Colors { accent1: accent, accent2: accent, hue, tint, depth, manual: true, ..Colors::default() };
                        let p = Pal::of(&c);
                        let case = format!("accent {accent:?} hue {hue} tint {tint} depth {depth}");
                        assert!(contrast(p.on_fill, p.fill) >= 4.5, "button text: {case}");
                        assert!(contrast(p.on_fill2, p.fill2) >= 4.5, "secondary button text: {case}");
                        assert!(contrast(p.title, p.select) >= 4.5, "selected item: {case}");
                        assert!(contrast(p.text, p.select) >= 4.5, "selected row: {case}");
                        assert!(contrast(p.text, p.row_hover) >= 4.5, "row: {case}");
                        assert!(contrast(p.strong, p.hover) >= 4.5, "hovered button: {case}");
                        for lit in picture.map(glow_color) {
                            let side = over(p.side, SIDE_ALPHA, lit);
                            let stage = over(p.stage, STAGE_ALPHA, lit);
                            assert!(contrast(p.text, side) >= 4.5, "text on the side panel over {lit:?}: {case}");
                            assert!(contrast(p.weak, side) >= 4.5, "notes on the side panel over {lit:?}: {case}");
                            assert!(contrast(p.accent, over(p.top, TOP_ALPHA, lit)) >= 4.5, "the name on the top bar over {lit:?}: {case}");
                            assert!(contrast(p.weak, stage) >= 4.5, "the footer over {lit:?}: {case}");
                            assert!(contrast(p.accent, stage) >= 3.0, "links over {lit:?}: {case}");
                        }
                    }
                }
            }
        }
    }
}
