//! Interruptible critically/lightly damped spring physics for Notch Island motion.

use crate::notch_island::SurfacePhase;
use crate::notch_island::geometry::{DisplayStyle, IslandLayout, Rect};
use std::f64::consts::TAU;

const MIN_DT_SECS: f64 = 0.0;
const MAX_DT_SECS: f64 = 0.05;
const POS_EPSILON: f64 = 0.25;
const VEL_EPSILON: f64 = 1.5;

const CANVAS_PAD_X: f64 = 24.0;
const CANVAS_PAD_BOTTOM: f64 = 20.0;
const COLLAPSE_FADE_MS: f64 = 0.090;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpringParams {
    /// Apple-style response time in seconds (`omega = 2*pi / response`).
    pub response: f64,
    /// Damping ratio (`1.0` = critically damped / no overshoot; `< 1.0` = subtle bounce).
    pub damping: f64,
}

impl SpringParams {
    pub(crate) const EXPAND_W: Self = Self {
        response: 0.34,
        damping: 0.86,
    };
    pub(crate) const EXPAND_H: Self = Self {
        response: 0.36,
        damping: 0.84,
    };
    pub(crate) const COLLAPSE_W: Self = Self {
        response: 0.23,
        damping: 1.0,
    };
    pub(crate) const COLLAPSE_H: Self = Self {
        response: 0.23,
        damping: 1.0,
    };
    pub(crate) const RESIZE_H: Self = Self {
        response: 0.28,
        damping: 0.92,
    };
}

/// Analytical 1D damped harmonic oscillator: unconditionally stable for any `dt`
/// and preserves instantaneous `(value, velocity)` on mid-flight interruptions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spring1D {
    value: f64,
    velocity: f64,
    target: f64,
    params: SpringParams,
}

impl Spring1D {
    pub(crate) fn settled(value: f64, params: SpringParams) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            params,
        }
    }

    pub(crate) fn value(&self) -> f64 {
        self.value
    }

    #[cfg(test)]
    pub(crate) fn velocity(&self) -> f64 {
        self.velocity
    }

    pub(crate) fn set_target(&mut self, target: f64, params: SpringParams) {
        self.target = target;
        self.params = params;
    }

    pub(crate) fn is_settled(&self) -> bool {
        (self.value - self.target).abs() <= POS_EPSILON && self.velocity.abs() <= VEL_EPSILON
    }

    pub(crate) fn step(&mut self, dt: f64) -> bool {
        let dt = dt.clamp(MIN_DT_SECS, MAX_DT_SECS);
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        if dt <= 0.0 {
            return true;
        }

        let omega = TAU / self.params.response.max(0.05);
        let zeta = self.params.damping.max(0.05);
        let x0 = self.value - self.target;
        let v0 = self.velocity;

        let (x, v) = if (zeta - 1.0).abs() < 1e-4 {
            // Critically damped: x(t) = (x0 + (v0 + w*x0)*t) * e^(-w*t)
            let exp = (-omega * dt).exp();
            let b = v0 + omega * x0;
            let x = (x0 + b * dt) * exp;
            let v = (b - omega * (x0 + b * dt)) * exp;
            (x, v)
        } else if zeta < 1.0 {
            // Under-damped: x(t) = e^(-z*w*t) * (x0*cos(wd*t) + ((v0 + z*w*x0)/wd)*sin(wd*t))
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let decay = (-zeta * omega * dt).exp();
            let a = x0;
            let b = (v0 + zeta * omega * x0) / wd;
            let (sin, cos) = (wd * dt).sin_cos();
            let x = decay * (a * cos + b * sin);
            let v = decay * ((b * wd - zeta * omega * a) * cos - (a * wd + zeta * omega * b) * sin);
            (x, v)
        } else {
            // Over-damped
            let sqrt_term = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega * (zeta - sqrt_term);
            let r2 = -omega * (zeta + sqrt_term);
            let c1 = (v0 - r2 * x0) / (r1 - r2);
            let c2 = x0 - c1;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            let x = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;
            (x, v)
        };

        self.value = self.target + x;
        self.velocity = v;
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LowerContentMode {
    Hidden,
    FadingIn,
    Visible,
    FadingOut,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PresentationFrame {
    pub canvas_frame: Rect,
    /// Animated panel x in canvas-local coordinates (`cur_x - canvas_frame.x`; `0.0` when settled).
    pub origin_x: f64,
    /// Target layout's panel x in canvas-local coordinates (`target.panel_frame.x - canvas_frame.x`).
    pub content_dx: f64,
    pub island: IslandLayout,
    pub wings_alpha: f64,
    pub lower_alpha: f64,
    pub lower_slide_y: f64,
    pub lower_mode: LowerContentMode,
}

#[derive(Clone, Debug)]
pub(crate) struct IslandMotion {
    has_state: bool,
    hiding: bool,
    animating: bool,
    active_phase: SurfacePhase,
    target_layout: IslandLayout,
    canvas_frame: Rect,
    x: Spring1D,
    width: Spring1D,
    height: Spring1D,
    start_height: f64,
    start_bottom_radius: f64,
    start_has_lower: bool,
    target_has_lower: bool,
    elapsed_secs: f64,
    from_hidden: bool,
}

impl Default for IslandMotion {
    fn default() -> Self {
        let zero = Rect::new(0.0, 0.0, 0.0, 0.0);
        let empty = IslandLayout {
            panel_frame: zero,
            body_rect: zero,
            left_wing_rect: zero,
            right_wing_rect: zero,
            style: DisplayStyle::FloatingPill { corner_radius: 0.0 },
        };
        Self {
            has_state: false,
            hiding: false,
            animating: false,
            active_phase: SurfacePhase::Hidden,
            target_layout: empty,
            canvas_frame: zero,
            x: Spring1D::settled(0.0, SpringParams::EXPAND_W),
            width: Spring1D::settled(0.0, SpringParams::EXPAND_W),
            height: Spring1D::settled(0.0, SpringParams::EXPAND_H),
            start_height: 0.0,
            start_bottom_radius: 0.0,
            start_has_lower: false,
            target_has_lower: false,
            elapsed_secs: 0.0,
            from_hidden: true,
        }
    }
}

impl IslandMotion {
    pub(crate) fn is_animating(&self) -> bool {
        self.animating
    }

    pub(crate) fn is_hiding(&self) -> bool {
        self.hiding
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn transition_to(
        &mut self,
        target: IslandLayout,
        phase: SurfacePhase,
        screen_changed: bool,
        reduce_motion: bool,
    ) {
        let target_has_lower = matches!(phase, SurfacePhase::Peeking | SurfacePhase::Expanded);
        let was_visible = self.has_state && (!self.hiding || self.animating);
        let top_changed = self.has_state
            && (self.target_layout.panel_frame.max_y() - target.panel_frame.max_y()).abs() > 0.5;
        let style_changed =
            self.has_state && !same_style_kind(self.target_layout.style, target.style);

        if reduce_motion || screen_changed || top_changed || style_changed {
            self.snap_to(target, phase);
            return;
        }

        if !was_visible {
            let hidden = hidden_seed_frame(&target);
            self.has_state = true;
            self.hiding = false;
            self.active_phase = phase;
            self.target_layout = target;
            self.canvas_frame = union_canvas(&hidden, &target.panel_frame);
            self.x = Spring1D::settled(hidden.x, SpringParams::EXPAND_W);
            self.width = Spring1D::settled(hidden.width, SpringParams::EXPAND_W);
            self.height = Spring1D::settled(hidden.height, SpringParams::EXPAND_H);
            self.x.set_target(target.panel_frame.x, SpringParams::EXPAND_W);
            self.width
                .set_target(target.panel_frame.width, SpringParams::EXPAND_W);
            self.height
                .set_target(target.panel_frame.height, SpringParams::EXPAND_H);
            self.start_height = hidden.height;
            self.start_bottom_radius = layout_corner_radius(&target);
            self.start_has_lower = false;
            self.target_has_lower = target_has_lower;
            self.elapsed_secs = 0.0;
            self.from_hidden = true;
            self.animating =
                !(self.x.is_settled() && self.width.is_settled() && self.height.is_settled());
            if !self.animating {
                self.canvas_frame = target.panel_frame;
            }
            return;
        }

        let prev_has_lower = self.hiding.then_some(false).unwrap_or(self.start_has_lower || self.target_has_lower);
        let prev_was_lower_visible =
            !self.hiding && matches!(self.active_phase, SurfacePhase::Peeking | SurfacePhase::Expanded);

        let same_target = !self.hiding
            && self.active_phase == phase
            && self.target_layout == target;
        if same_target {
            return;
        }

        let current_frame = Rect::new(
            self.x.value(),
            target.panel_frame.max_y() - self.height.value().max(1.0),
            self.width.value().max(1.0),
            self.height.value().max(1.0),
        );
        let (w_params, h_params) = select_spring_params(self.active_phase, phase, self.hiding);

        self.start_height = self.height.value();
        self.start_bottom_radius = self.current_bottom_radius();
        self.start_has_lower = prev_was_lower_visible && prev_has_lower;
        self.target_has_lower = target_has_lower;
        self.elapsed_secs = 0.0;
        self.from_hidden = false;
        self.hiding = false;
        self.active_phase = phase;
        self.target_layout = target;
        self.canvas_frame = union_canvas(&current_frame, &target.panel_frame);
        self.x.set_target(target.panel_frame.x, w_params);
        self.width.set_target(target.panel_frame.width, w_params);
        self.height.set_target(target.panel_frame.height, h_params);
        self.animating =
            !(self.x.is_settled() && self.width.is_settled() && self.height.is_settled());
        if !self.animating {
            self.snap_to(target, phase);
        }
    }

    pub(crate) fn start_hide(&mut self, reduce_motion: bool) -> bool {
        if !self.has_state {
            self.hiding = false;
            self.animating = false;
            return false;
        }
        if reduce_motion {
            self.reset();
            return false;
        }
        if self.hiding {
            return self.animating;
        }
        let hidden = hidden_seed_frame(&self.target_layout);
        let current_frame = Rect::new(
            self.x.value(),
            self.target_layout.panel_frame.max_y() - self.height.value().max(1.0),
            self.width.value().max(1.0),
            self.height.value().max(1.0),
        );
        let was_lower = matches!(
            self.active_phase,
            SurfacePhase::Peeking | SurfacePhase::Expanded
        );
        self.start_height = self.height.value();
        self.start_bottom_radius = self.current_bottom_radius();
        self.start_has_lower = was_lower;
        self.target_has_lower = false;
        self.elapsed_secs = 0.0;
        self.from_hidden = false;
        self.hiding = true;
        self.canvas_frame = union_canvas(&current_frame, &hidden);
        self.x.set_target(hidden.x, SpringParams::COLLAPSE_W);
        self.width.set_target(hidden.width, SpringParams::COLLAPSE_W);
        self.height
            .set_target(hidden.height, SpringParams::COLLAPSE_H);
        self.animating =
            !(self.x.is_settled() && self.width.is_settled() && self.height.is_settled());
        if !self.animating {
            self.reset();
            return false;
        }
        true
    }

    /// Advances springs by `dt` seconds. Returns `true` if another frame is needed.
    pub(crate) fn step(&mut self, dt: f64) -> bool {
        if !self.animating {
            return false;
        }
        self.elapsed_secs += dt.clamp(MIN_DT_SECS, MAX_DT_SECS);
        let mx = self.x.step(dt);
        let mw = self.width.step(dt);
        let mh = self.height.step(dt);
        self.animating = mx || mw || mh;
        if !self.animating {
            if self.hiding {
                self.reset();
            } else {
                self.canvas_frame = self.target_layout.panel_frame;
            }
        }
        self.animating
    }

    pub(crate) fn presentation(&self) -> PresentationFrame {
        if !self.animating && !self.hiding {
            return PresentationFrame {
                canvas_frame: self.target_layout.panel_frame,
                origin_x: 0.0,
                content_dx: 0.0,
                island: self.target_layout,
                wings_alpha: 1.0,
                lower_alpha: if self.target_has_lower { 1.0 } else { 0.0 },
                lower_slide_y: 0.0,
                lower_mode: if self.target_has_lower {
                    LowerContentMode::Visible
                } else {
                    LowerContentMode::Hidden
                },
            };
        }

        let cur_x = self.x.value();
        let cur_w = self.width.value().max(1.0);
        let cur_h = self.height.value().max(1.0);
        let origin_x = cur_x - self.canvas_frame.x;
        let content_dx = self.target_layout.panel_frame.x - self.canvas_frame.x;
        let island = self.interpolate_island(origin_x, cur_x, cur_w, cur_h);
        let wings_alpha = self.compute_wings_alpha(cur_w);
        let (lower_mode, lower_alpha, lower_slide_y) = self.compute_lower_presentation(cur_h);

        PresentationFrame {
            canvas_frame: self.canvas_frame,
            origin_x,
            content_dx,
            island,
            wings_alpha,
            lower_alpha,
            lower_slide_y,
            lower_mode,
        }
    }

    fn snap_to(&mut self, target: IslandLayout, phase: SurfacePhase) {
        let target_has_lower = matches!(phase, SurfacePhase::Peeking | SurfacePhase::Expanded);
        self.has_state = true;
        self.hiding = false;
        self.animating = false;
        self.active_phase = phase;
        self.target_layout = target;
        self.canvas_frame = target.panel_frame;
        self.x = Spring1D::settled(target.panel_frame.x, SpringParams::EXPAND_W);
        self.width = Spring1D::settled(target.panel_frame.width, SpringParams::EXPAND_W);
        self.height = Spring1D::settled(target.panel_frame.height, SpringParams::EXPAND_H);
        self.start_height = target.panel_frame.height;
        self.start_bottom_radius = layout_corner_radius(&target);
        self.start_has_lower = target_has_lower;
        self.target_has_lower = target_has_lower;
        self.elapsed_secs = 0.0;
        self.from_hidden = false;
    }

    fn current_bottom_radius(&self) -> f64 {
        let from_h = self.start_height;
        let to_h = self.height.target;
        let target_r = layout_corner_radius(&self.target_layout);
        if (to_h - from_h).abs() < 0.5 {
            return target_r;
        }
        let t = ((self.height.value() - from_h) / (to_h - from_h)).clamp(0.0, 1.0);
        lerp(self.start_bottom_radius, target_r, t)
    }

    fn interpolate_island(
        &self,
        origin_x: f64,
        cur_x: f64,
        cur_w: f64,
        cur_h: f64,
    ) -> IslandLayout {
        let target = &self.target_layout;
        match target.style {
            DisplayStyle::Notched {
                camera_safe_rect,
                shoulder_radius,
                ..
            } => {
                let abs_cam_x = target.panel_frame.x + camera_safe_rect.x;
                let local_cam_x = (abs_cam_x - cur_x).clamp(shoulder_radius, (cur_w - shoulder_radius).max(shoulder_radius));
                let canvas_cam_x = origin_x + local_cam_x;
                let s = shoulder_radius.min(cur_w * 0.5);
                let left_wing_w = (canvas_cam_x - (origin_x + s)).max(0.0);
                let right_wing_x = canvas_cam_x + camera_safe_rect.width;
                let right_wing_w = ((origin_x + cur_w - s) - right_wing_x).max(0.0);
                let top_h = camera_safe_rect.height.min(cur_h);
                let bottom_radius = self.current_bottom_radius();

                IslandLayout {
                    panel_frame: Rect::new(origin_x, 0.0, cur_w, cur_h),
                    body_rect: Rect::new(origin_x + s, 0.0, (cur_w - 2.0 * s).max(0.0), cur_h),
                    left_wing_rect: Rect::new(origin_x + s, 0.0, left_wing_w, top_h),
                    right_wing_rect: Rect::new(right_wing_x, 0.0, right_wing_w, top_h),
                    style: DisplayStyle::Notched {
                        camera_safe_rect: Rect::new(
                            canvas_cam_x,
                            0.0,
                            camera_safe_rect.width,
                            top_h,
                        ),
                        shoulder_radius,
                        bottom_radius,
                    },
                }
            }
            DisplayStyle::FloatingPill { corner_radius } => {
                let top_h = target.left_wing_rect.height.min(cur_h);
                let total_w = target.panel_frame.width.max(1.0);
                let left_ratio = (target.left_wing_rect.width / total_w).clamp(0.0, 1.0);
                let left_w = cur_w * left_ratio;
                let right_w = (cur_w - left_w).max(0.0);
                let anim_radius = self.current_bottom_radius().min(corner_radius.max(self.start_bottom_radius));

                IslandLayout {
                    panel_frame: Rect::new(origin_x, 0.0, cur_w, cur_h),
                    body_rect: Rect::new(origin_x, 0.0, cur_w, cur_h),
                    left_wing_rect: Rect::new(origin_x, 0.0, left_w, top_h),
                    right_wing_rect: Rect::new(origin_x + left_w, 0.0, right_w, top_h),
                    style: DisplayStyle::FloatingPill {
                        corner_radius: anim_radius,
                    },
                }
            }
        }
    }

    fn compute_wings_alpha(&self, cur_w: f64) -> f64 {
        if self.hiding {
            if matches!(self.target_layout.style, DisplayStyle::FloatingPill { .. }) {
                let seed_w = hidden_seed_frame(&self.target_layout).width;
                let span = (self.target_layout.panel_frame.width - seed_w).max(1.0);
                return smoothstep(0.15, 0.90, ((cur_w - seed_w) / span).clamp(0.0, 1.0));
            }
            return smoothstep(0.0, 0.55, 1.0 - (self.elapsed_secs / 0.14).clamp(0.0, 1.0));
        }
        if self.from_hidden {
            if matches!(self.target_layout.style, DisplayStyle::FloatingPill { .. }) {
                let seed_w = hidden_seed_frame(&self.target_layout).width;
                let span = (self.target_layout.panel_frame.width - seed_w).max(1.0);
                return smoothstep(0.05, 0.80, ((cur_w - seed_w) / span).clamp(0.0, 1.0));
            }
            return smoothstep(0.05, 0.70, (self.elapsed_secs / 0.16).clamp(0.0, 1.0));
        }
        1.0
    }

    fn compute_lower_presentation(&self, cur_h: f64) -> (LowerContentMode, f64, f64) {
        if self.target_has_lower {
            if self.start_has_lower {
                // Staying in Peeking/Expanded (e.g., Peeking -> Expanded or row dismissed).
                let alpha = if (self.target_layout.panel_frame.height - self.start_height).abs() > 1.0
                {
                    smoothstep(0.10, 0.65, (self.elapsed_secs / 0.14).clamp(0.0, 1.0))
                        .max(0.35)
                } else {
                    1.0
                };
                return (LowerContentMode::Visible, alpha, 0.0);
            }
            // Compact/Hidden -> Peeking/Expanded
            let span = (self.target_layout.panel_frame.height - self.start_height).max(1.0);
            let h_progress = ((cur_h - self.start_height) / span).clamp(0.0, 1.0);
            let alpha = smoothstep(0.18, 0.76, h_progress);
            let slide_y = (1.0 - smoothstep(0.0, 0.85, h_progress)) * -8.0;
            return (LowerContentMode::FadingIn, alpha, slide_y);
        }

        if self.start_has_lower {
            // Peeking/Expanded -> Compact/Hidden: rapid 90ms fade-out snapshot
            let t = (self.elapsed_secs / COLLAPSE_FADE_MS).clamp(0.0, 1.0);
            let alpha = 1.0 - smoothstep(0.0, 1.0, t);
            let slide_y = smoothstep(0.0, 1.0, t) * -5.0;
            if alpha > 0.01 {
                return (LowerContentMode::FadingOut, alpha, slide_y);
            }
        }

        (LowerContentMode::Hidden, 0.0, 0.0)
    }
}

fn select_spring_params(
    from_phase: SurfacePhase,
    to_phase: SurfacePhase,
    was_hiding: bool,
) -> (SpringParams, SpringParams) {
    if was_hiding {
        return (SpringParams::EXPAND_W, SpringParams::EXPAND_H);
    }
    match (from_phase, to_phase) {
        (SurfacePhase::Compact, SurfacePhase::Peeking | SurfacePhase::Expanded)
        | (SurfacePhase::Peeking, SurfacePhase::Expanded) => {
            (SpringParams::EXPAND_W, SpringParams::EXPAND_H)
        }
        (SurfacePhase::Peeking | SurfacePhase::Expanded, SurfacePhase::Compact) => {
            (SpringParams::COLLAPSE_W, SpringParams::COLLAPSE_H)
        }
        _ => (SpringParams::COLLAPSE_W, SpringParams::RESIZE_H),
    }
}

fn same_style_kind(a: DisplayStyle, b: DisplayStyle) -> bool {
    matches!(
        (a, b),
        (DisplayStyle::Notched { .. }, DisplayStyle::Notched { .. })
            | (
                DisplayStyle::FloatingPill { .. },
                DisplayStyle::FloatingPill { .. }
            )
    )
}

fn layout_corner_radius(layout: &IslandLayout) -> f64 {
    match layout.style {
        DisplayStyle::Notched { bottom_radius, .. } => bottom_radius,
        DisplayStyle::FloatingPill { corner_radius } => corner_radius,
    }
}

fn hidden_seed_frame(target: &IslandLayout) -> Rect {
    let top_y = target.panel_frame.max_y();
    match target.style {
        DisplayStyle::Notched {
            camera_safe_rect,
            shoulder_radius,
            ..
        } => {
            let w = camera_safe_rect.width + 2.0 * shoulder_radius;
            let h = camera_safe_rect.height.min(target.panel_frame.height);
            let x = target.panel_frame.x + camera_safe_rect.x - shoulder_radius;
            Rect::new(x, top_y - h, w, h)
        }
        DisplayStyle::FloatingPill { .. } => {
            let h = (target.left_wing_rect.height * 0.72).max(16.0);
            let w = (target.panel_frame.width * 0.65).max(36.0);
            let x = target.panel_frame.x + (target.panel_frame.width - w) * 0.5;
            Rect::new(x, top_y - h, w, h)
        }
    }
}

fn union_canvas(a: &Rect, b: &Rect) -> Rect {
    let top_y = a.max_y().max(b.max_y());
    let min_x = a.x.min(b.x) - CANVAS_PAD_X;
    let max_x = a.max_x().max(b.max_x()) + CANVAS_PAD_X;
    let max_h = a.height.max(b.height) + CANVAS_PAD_BOTTOM;
    Rect::new(min_x, top_y - max_h, (max_x - min_x).max(1.0), max_h)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch_island::geometry::{
        ScreenMetrics, compute_compact_layout, compute_expanded_layout, compute_peek_layout,
    };
    use crate::notch_island::{AgentEntry, AgentStatus, ParentGroup};

    fn notched_screen() -> ScreenMetrics {
        ScreenMetrics {
            frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
            safe_area_top: 32.0,
            aux_top_left: Rect::new(0.0, 950.0, 663.0, 32.0),
            aux_top_right: Rect::new(848.0, 950.0, 664.0, 32.0),
            is_main: true,
        }
    }

    fn pill_screen() -> ScreenMetrics {
        ScreenMetrics {
            frame: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            safe_area_top: 0.0,
            aux_top_left: Rect::new(0.0, 0.0, 0.0, 0.0),
            aux_top_right: Rect::new(0.0, 0.0, 0.0, 0.0),
            is_main: true,
        }
    }

    fn sample_groups() -> Vec<ParentGroup> {
        vec![
            ParentGroup::from_parts(
                AgentEntry {
                    address: "p1".into(),
                    parent_address: None,
                    app: Some("claude-code".into()),
                    name: "Fix tests".into(),
                    space_name: "Herdr".into(),
                    tab_name: "Core".into(),
                    tab_named: true,
                    many_in_space: false,
                    status: AgentStatus::Blocked,
                    seq: 1,
                },
                Vec::new(),
            )
            .unwrap(),
        ]
    }

    #[test]
    fn spring_settles_smoothly_and_preserves_continuity_on_retarget() {
        let mut spring = Spring1D::settled(32.0, SpringParams::EXPAND_H);
        spring.set_target(240.0, SpringParams::EXPAND_H);
        let dt = 1.0 / 120.0;
        for _ in 0..12 {
            assert!(spring.step(dt));
        }
        let pos_at_interrupt = spring.value();
        let vel_at_interrupt = spring.velocity();
        assert!(pos_at_interrupt > 32.0 && pos_at_interrupt < 240.0);
        assert!(vel_at_interrupt > 0.0);

        // Mid-flight reverse back to 32.0 with critical damping keeps position & velocity continuous.
        spring.set_target(32.0, SpringParams::COLLAPSE_H);
        assert_eq!(spring.value(), pos_at_interrupt);
        assert_eq!(spring.velocity(), vel_at_interrupt);

        let mut min_val = pos_at_interrupt;
        for _ in 0..240 {
            let active = spring.step(dt);
            min_val = min_val.min(spring.value());
            if !active {
                break;
            }
        }
        assert!(!spring.is_animating_check() || spring.is_settled());
        assert_eq!(spring.value(), 32.0);
        assert_eq!(spring.velocity(), 0.0);
        // Critically damped collapse never overshoots noticeably below 32.0.
        assert!(min_val >= 31.7, "unexpected collapse undershoot {min_val}");
    }

    #[test]
    fn expand_and_collapse_preserve_alignment_and_zero_jump_on_settle() {
        let screen = notched_screen();
        let compact = compute_compact_layout(&screen);
        let expanded = compute_expanded_layout(&screen, &sample_groups()).island;

        let mut motion = IslandMotion::default();
        motion.transition_to(compact, SurfacePhase::Compact, false, true);
        assert!(!motion.is_animating());

        // Trigger smooth expansion.
        motion.transition_to(expanded, SurfacePhase::Expanded, false, false);
        assert!(motion.is_animating());

        let frame0 = motion.presentation();
        assert_eq!(frame0.canvas_frame.max_y(), expanded.panel_frame.max_y());
        assert!(frame0.canvas_frame.width >= expanded.panel_frame.width);

        let mut ticks = 0;
        while motion.step(1.0 / 120.0) {
            ticks += 1;
            let p = motion.presentation();
            assert_eq!(p.canvas_frame.max_y(), expanded.panel_frame.max_y());
            assert!(p.lower_alpha >= 0.0 && p.lower_alpha <= 1.0);
            assert!(ticks < 300, "expand spring failed to converge");
        }
        assert!(ticks > 10);
        let settled = motion.presentation();
        assert_eq!(settled.canvas_frame, expanded.panel_frame);
        assert_eq!(settled.origin_x, 0.0);
        assert_eq!(settled.content_dx, 0.0);
        assert_eq!(settled.island, expanded);
        assert_eq!(settled.lower_alpha, 1.0);

        // Collapse back to compact: lower content fades out monotonically over ~90ms without bounce.
        motion.transition_to(compact, SurfacePhase::Compact, false, false);
        assert!(motion.is_animating());
        let mut prev_alpha = 1.0;
        let mut saw_fading_out = false;
        let mut min_h = expanded.panel_frame.height;
        while motion.step(1.0 / 120.0) {
            let p = motion.presentation();
            min_h = min_h.min(p.island.panel_frame.height);
            if p.lower_mode == LowerContentMode::FadingOut {
                saw_fading_out = true;
                assert!(p.lower_alpha <= prev_alpha + 1e-6);
                prev_alpha = p.lower_alpha;
            }
        }
        assert!(saw_fading_out);
        assert!(min_h >= compact.panel_frame.height - 0.5);
        assert_eq!(motion.presentation().canvas_frame, compact.panel_frame);
        assert_eq!(motion.presentation().lower_alpha, 0.0);
    }

    #[test]
    fn reduce_motion_and_screen_change_snap_immediately() {
        let screen = notched_screen();
        let compact = compute_compact_layout(&screen);
        let peek = compute_peek_layout(&screen).island;

        let mut motion = IslandMotion::default();
        motion.transition_to(compact, SurfacePhase::Compact, false, true);
        motion.transition_to(peek, SurfacePhase::Peeking, false, true);
        assert!(!motion.is_animating());
        assert_eq!(motion.presentation().canvas_frame, peek.panel_frame);
        assert_eq!(motion.presentation().lower_alpha, 1.0);

        // Switching displays snaps cleanly instead of flying across monitors.
        let other = compute_compact_layout(&pill_screen());
        motion.transition_to(other, SurfacePhase::Compact, true, false);
        assert!(!motion.is_animating());
        assert_eq!(motion.presentation().canvas_frame, other.panel_frame);
    }

    #[test]
    fn hide_cycle_completes_or_reverses_smoothly_when_reactivated() {
        let screen = notched_screen();
        let compact = compute_compact_layout(&screen);

        let mut motion = IslandMotion::default();
        // Appearing from Hidden starts inside notch width and expands out.
        motion.transition_to(compact, SurfacePhase::Compact, false, false);
        assert!(motion.is_animating());
        let start_w = motion.presentation().island.panel_frame.width;
        assert!(start_w < compact.panel_frame.width);

        for _ in 0..200 {
            if !motion.step(1.0 / 120.0) {
                break;
            }
        }
        assert!(!motion.is_animating());

        // Hiding shrinks back toward the notch and cancels cleanly if an agent activates mid-hide.
        assert!(motion.start_hide(false));
        assert!(motion.is_hiding());
        assert!(motion.step(1.0 / 120.0));
        assert!(motion.is_hiding());

        motion.transition_to(compact, SurfacePhase::Compact, false, false);
        assert!(!motion.is_hiding());
        assert!(motion.is_animating());

        // Letting hide run to completion clears hiding state.
        assert!(motion.start_hide(false));
        while motion.step(1.0 / 120.0) {}
        assert!(!motion.is_hiding());
        assert!(!motion.is_animating());
    }
}

#[cfg(test)]
trait SpringTestExt {
    fn is_animating_check(&self) -> bool;
}

#[cfg(test)]
impl SpringTestExt for Spring1D {
    fn is_animating_check(&self) -> bool {
        !self.is_settled()
    }
}
