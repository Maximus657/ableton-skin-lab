//! Lightweight velocity-preserving spring & easing engine for Ableton Skin Lab's Rust/egui UI.
//! Inspired by `franciscop/ola` (momentum-preserving retargeting), `motiondivision/motion`
//! (spring layout transitions), and `juliangarnier/anime` v4 (snappy easing curves).
//!
//! Zero external dependencies, sub-stepped for 60–240 Hz frame-rate independence, and automatically
//! stops requesting repaints the instant a spring settles (0% idle CPU).

use eframe::egui::{self, pos2, vec2, Id, Rect};

/// Harmonic spring constants (`stiffness`, `damping`).
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    /// Crisp Apple-style `<lg-navbar>` sliding pill (~170 ms settle, imperceptible micro-overshoot).
    pub const SNAPPY: Self = Self { stiffness: 480.0, damping: 34.0 };
    /// Smooth drawer / shelf & card hover lift (~220 ms critically-damped feel).
    pub const SMOOTH: Self = Self { stiffness: 320.0, damping: 30.0 };
    /// Extra-fast tactile micro-interaction (button hover glow / border lift, ~120 ms).
    pub const TACTILE: Self = Self { stiffness: 620.0, damping: 44.0 };
}

#[derive(Clone, Copy, Debug)]
pub struct SpringState {
    pub pos: f32,
    pub vel: f32,
    pub settled: bool,
}

impl SpringState {
    pub fn new(initial: f32) -> Self {
        Self { pos: initial, vel: 0.0, settled: true }
    }

    /// Advances the spring toward `target` over `dt` seconds using fixed 4 ms sub-steps for
    /// unconditional stability at any refresh rate. Returns `true` while still animating.
    pub fn step(&mut self, target: f32, dt: f32, cfg: Spring) -> bool {
        let dt = dt.clamp(0.0, 0.064);
        if (target - self.pos).abs() < 0.002 && self.vel.abs() < 0.01 {
            self.pos = target;
            self.vel = 0.0;
            self.settled = true;
            return false;
        }
        if dt <= 0.0 {
            self.settled = false;
            return true;
        }
        const MAX_SUBSTEP: f32 = 0.004;
        let steps = ((dt / MAX_SUBSTEP).ceil() as usize).clamp(1, 16);
        let h = dt / steps as f32;
        for _ in 0..steps {
            let force = (target - self.pos) * cfg.stiffness - self.vel * cfg.damping;
            self.vel += force * h;
            self.pos += self.vel * h;
        }
        let eps_pos = (target.abs().max(1.0) * 0.0005).max(0.004);
        if (target - self.pos).abs() <= eps_pos && self.vel.abs() <= eps_pos * 12.0 {
            self.pos = target;
            self.vel = 0.0;
            self.settled = true;
            false
        } else {
            self.settled = false;
            true
        }
    }
}

/// Smoothly animates a scalar `f32` in `egui` temporary memory with `ola`/`motion` spring physics.
/// When `instant` is true (e.g. screenshot mode), snaps immediately to `target`.
pub fn spring_f32(ctx: &egui::Context, id: Id, target: f32, cfg: Spring, instant: bool) -> f32 {
    if instant {
        ctx.data_mut(|d| d.insert_temp(id, SpringState::new(target)));
        return target;
    }
    let dt = ctx.input(|i| i.stable_dt);
    let mut active = false;
    let out = ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_insert_with(id, || SpringState::new(target));
        active = st.step(target, dt, cfg);
        st.pos
    });
    if active {
        ctx.request_repaint();
    }
    out
}

#[derive(Clone, Copy)]
struct SpanState {
    left: SpringState,
    width: SpringState,
}

/// Smoothly glides a horizontal pill rect (`left`, `width`) inside a `<lg-navbar>` with spring physics,
/// preserving momentum when rapidly clicking across tabs (just like `liquidglass.dev` + `motion` `layoutId`).
pub fn spring_pill_rect(ctx: &egui::Context, id: Id, target: Rect, instant: bool) -> Rect {
    if instant {
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                SpanState {
                    left: SpringState::new(target.left()),
                    width: SpringState::new(target.width()),
                },
            );
        });
        return target;
    }
    let dt = ctx.input(|i| i.stable_dt);
    let mut active = false;
    let (l, w) = ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_insert_with(id, || SpanState {
            left: SpringState::new(target.left()),
            width: SpringState::new(target.width()),
        });
        // If window resized or dock jumped far (> 900 px), snap cleanly instead of flying across screen
        if (st.left.pos - target.left()).abs() > 900.0 {
            st.left = SpringState::new(target.left());
            st.width = SpringState::new(target.width());
            return (target.left(), target.width());
        }
        let a1 = st.left.step(target.left(), dt, Spring::SNAPPY);
        let a2 = st.width.step(target.width(), dt, Spring::SNAPPY);
        active = a1 || a2;
        (st.left.pos, st.width.pos.max(8.0))
    });
    if active {
        ctx.request_repaint();
    }
    Rect::from_min_size(pos2(l, target.top()), vec2(w, target.height()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_settles_smoothly_and_stops() {
        let mut s = SpringState::new(0.0);
        let mut moving = true;
        for _ in 0..80 {
            moving = s.step(100.0, 1.0 / 60.0, Spring::SNAPPY);
        }
        assert!(!moving, "spring should settle within ~1.3s");
        assert!((s.pos - 100.0).abs() < 0.01);
        assert_eq!(s.vel, 0.0);
    }

    #[test]
    fn retargeting_mid_flight_preserves_continuity() {
        let mut s = SpringState::new(0.0);
        for _ in 0..8 {
            s.step(120.0, 1.0 / 60.0, Spring::SNAPPY);
        }
        let pos_before = s.pos;
        assert!(s.vel > 50.0, "should have positive velocity mid-flight");
        // Retarget backwards like rapid tab clicking — must not teleport discontinuously
        s.step(20.0, 1.0 / 60.0, Spring::SNAPPY);
        assert!((s.pos - pos_before).abs() < 15.0, "retargeting must remain continuous");
    }
}
