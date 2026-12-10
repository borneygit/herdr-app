//! Pure screen-selection and Notch Island geometry calculations (cross-platform).

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub(crate) const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub(crate) const fn max_x(&self) -> f64 {
        self.x + self.width
    }

    pub(crate) const fn max_y(&self) -> f64 {
        self.y + self.height
    }

    #[cfg(test)]
    pub(crate) const fn center_x(&self) -> f64 {
        self.x + self.width * 0.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScreenMetrics {
    pub frame: Rect,
    pub visible_frame: Rect,
    pub safe_area_top: f64,
    pub aux_top_left: Rect,
    pub aux_top_right: Rect,
    pub is_main: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NotchArea {
    pub camera_left: f64,
    pub camera_right: f64,
    pub camera_width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DisplayStyle {
    Notched {
        camera_safe_rect: Rect,
        shoulder_radius: f64,
        bottom_radius: f64,
    },
    FloatingPill {
        corner_radius: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct IslandLayout {
    pub panel_frame: Rect,
    pub body_rect: Rect,
    pub left_wing_rect: Rect,
    pub right_wing_rect: Rect,
    pub style: DisplayStyle,
}

pub(crate) const SHOULDER_RADIUS: f64 = 10.0;
pub(crate) const COMPACT_WING_WIDTH: f64 = 52.0;
pub(crate) const NOTCH_BOTTOM_RADIUS: f64 = 14.0;
pub(crate) const MIN_NOTCH_HEIGHT: f64 = 28.0;
pub(crate) const MAX_NOTCH_HEIGHT: f64 = 48.0;
pub(crate) const MIN_CAMERA_WIDTH: f64 = 40.0;
pub(crate) const PILL_WIDTH: f64 = 108.0;
pub(crate) const PILL_HEIGHT: f64 = 30.0;
pub(crate) const PILL_TOP_INSET: f64 = 8.0;

pub(crate) fn select_screen(screens: &[ScreenMetrics]) -> Option<&ScreenMetrics> {
    screens
        .iter()
        .find(|screen| screen.is_main)
        .or_else(|| {
            screens.iter().find(|screen| {
                screen.frame.x <= 0.0
                    && screen.frame.max_x() > 0.0
                    && screen.frame.y <= 0.0
                    && screen.frame.max_y() > 0.0
            })
        })
        .or_else(|| screens.first())
}

pub(crate) fn detect_notch(screen: &ScreenMetrics) -> Option<NotchArea> {
    if screen.safe_area_top <= 0.0
        || screen.aux_top_left.width <= 0.0
        || screen.aux_top_right.width <= 0.0
    {
        return None;
    }
    let camera_left = screen.aux_top_left.max_x();
    let camera_right = screen.aux_top_right.x;
    let camera_width = camera_right - camera_left;
    if camera_width < MIN_CAMERA_WIDTH
        || camera_left < screen.frame.x
        || camera_right > screen.frame.max_x()
    {
        return None;
    }
    Some(NotchArea {
        camera_left,
        camera_right,
        camera_width,
        height: screen
            .safe_area_top
            .clamp(MIN_NOTCH_HEIGHT, MAX_NOTCH_HEIGHT),
    })
}

pub(crate) fn compute_compact_layout(screen: &ScreenMetrics) -> IslandLayout {
    if let Some(notch) = detect_notch(screen) {
        let avail_left = (notch.camera_left - screen.frame.x - SHOULDER_RADIUS).max(0.0);
        let avail_right = (screen.frame.max_x() - notch.camera_right - SHOULDER_RADIUS).max(0.0);
        let wing_width = COMPACT_WING_WIDTH.min(avail_left).min(avail_right);
        let body_width = notch.camera_width + 2.0 * wing_width;
        let panel_width = body_width + 2.0 * SHOULDER_RADIUS;
        let panel_height = notch.height;
        let panel_x = notch.camera_left - wing_width - SHOULDER_RADIUS;
        let panel_y = screen.frame.max_y() - panel_height;

        return IslandLayout {
            panel_frame: Rect::new(panel_x, panel_y, panel_width, panel_height),
            body_rect: Rect::new(SHOULDER_RADIUS, 0.0, body_width, panel_height),
            left_wing_rect: Rect::new(SHOULDER_RADIUS, 0.0, wing_width, panel_height),
            right_wing_rect: Rect::new(
                SHOULDER_RADIUS + wing_width + notch.camera_width,
                0.0,
                wing_width,
                panel_height,
            ),
            style: DisplayStyle::Notched {
                camera_safe_rect: Rect::new(
                    SHOULDER_RADIUS + wing_width,
                    0.0,
                    notch.camera_width,
                    panel_height,
                ),
                shoulder_radius: SHOULDER_RADIUS,
                bottom_radius: NOTCH_BOTTOM_RADIUS,
            },
        };
    }
    let panel_width = PILL_WIDTH.min((screen.frame.width - 16.0).max(0.0));
    let panel_height = PILL_HEIGHT;
    let panel_x = screen.frame.x + (screen.frame.width - panel_width) * 0.5;
    let panel_y = screen.frame.max_y() - PILL_TOP_INSET - panel_height;

    IslandLayout {
        panel_frame: Rect::new(panel_x, panel_y, panel_width, panel_height),
        body_rect: Rect::new(0.0, 0.0, panel_width, panel_height),
        left_wing_rect: Rect::new(0.0, 0.0, panel_width * 0.55, panel_height),
        right_wing_rect: Rect::new(panel_width * 0.55, 0.0, panel_width * 0.45, panel_height),
        style: DisplayStyle::FloatingPill {
            corner_radius: panel_height * 0.5,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mbp_14_screen(x: f64, y: f64, is_main: bool) -> ScreenMetrics {
        ScreenMetrics {
            frame: Rect::new(x, y, 1512.0, 982.0),
            visible_frame: Rect::new(x, y + 65.0, 1512.0, 884.0),
            safe_area_top: 32.0,
            aux_top_left: Rect::new(x, y + 950.0, 663.0, 32.0),
            aux_top_right: Rect::new(x + 848.0, y + 950.0, 664.0, 32.0),
            is_main,
        }
    }

    fn external_screen(x: f64, y: f64, width: f64, height: f64, is_main: bool) -> ScreenMetrics {
        ScreenMetrics {
            frame: Rect::new(x, y, width, height),
            visible_frame: Rect::new(x, y, width, height - 25.0),
            safe_area_top: 0.0,
            aux_top_left: Rect::new(0.0, 0.0, 0.0, 0.0),
            aux_top_right: Rect::new(0.0, 0.0, 0.0, 0.0),
            is_main,
        }
    }

    #[test]
    fn select_screen_prefers_main_then_origin_then_first() {
        assert_eq!(select_screen(&[]), None);

        let left_ext = external_screen(-1920.0, 0.0, 1920.0, 1080.0, false);
        let origin_mbp = mbp_14_screen(0.0, 0.0, false);
        let right_main = external_screen(1512.0, 0.0, 2560.0, 1440.0, true);

        let screens_all = [left_ext, origin_mbp, right_main];
        let chosen = select_screen(&screens_all).unwrap();
        assert_eq!(chosen.frame, right_main.frame);

        let screens_no_main = [left_ext, origin_mbp];
        let chosen_origin = select_screen(&screens_no_main).unwrap();
        assert_eq!(chosen_origin.frame, origin_mbp.frame);

        let displaced = external_screen(200.0, 200.0, 1920.0, 1080.0, false);
        let screens_displaced = [left_ext, displaced];
        let chosen_first = select_screen(&screens_displaced).unwrap();
        assert_eq!(chosen_first.frame, left_ext.frame);
    }

    #[test]
    fn detect_notch_extracts_camera_zone_and_rejects_degenerate_screens() {
        let mbp14 = mbp_14_screen(0.0, 0.0, true);
        assert_eq!(
            detect_notch(&mbp14),
            Some(NotchArea {
                camera_left: 663.0,
                camera_right: 848.0,
                camera_width: 185.0,
                height: 32.0,
            })
        );

        let mbp16_offset = ScreenMetrics {
            frame: Rect::new(-1728.0, 120.0, 1728.0, 1117.0),
            visible_frame: Rect::new(-1728.0, 185.0, 1728.0, 1014.0),
            safe_area_top: 38.0,
            aux_top_left: Rect::new(-1728.0, 1199.0, 756.0, 38.0),
            aux_top_right: Rect::new(-756.0, 1199.0, 756.0, 38.0),
            is_main: false,
        };
        assert_eq!(
            detect_notch(&mbp16_offset),
            Some(NotchArea {
                camera_left: -972.0,
                camera_right: -756.0,
                camera_width: 216.0,
                height: 38.0,
            })
        );

        let ext = external_screen(0.0, 0.0, 2560.0, 1440.0, true);
        assert_eq!(detect_notch(&ext), None);

        let zero_aux = ScreenMetrics {
            aux_top_left: Rect::new(0.0, 950.0, 0.0, 32.0),
            ..mbp14
        };
        assert_eq!(detect_notch(&zero_aux), None);

        let inverted_aux = ScreenMetrics {
            aux_top_left: Rect::new(0.0, 950.0, 900.0, 32.0),
            aux_top_right: Rect::new(848.0, 950.0, 664.0, 32.0),
            ..mbp14
        };
        assert_eq!(detect_notch(&inverted_aux), None);

        let narrow_camera = ScreenMetrics {
            aux_top_left: Rect::new(0.0, 950.0, 740.0, 32.0),
            aux_top_right: Rect::new(770.0, 950.0, 742.0, 32.0),
            ..mbp14
        };
        assert_eq!(detect_notch(&narrow_camera), None);
    }

    #[test]
    fn compute_compact_layout_frames_notched_camera_zone_across_origins() {
        let mbp14 = mbp_14_screen(0.0, 0.0, true);
        let layout14 = compute_compact_layout(&mbp14);
        assert_eq!(layout14.panel_frame, Rect::new(601.0, 950.0, 309.0, 32.0));
        assert_eq!(layout14.panel_frame.max_y(), mbp14.frame.max_y());
        assert_eq!(layout14.body_rect, Rect::new(10.0, 0.0, 289.0, 32.0));
        assert_eq!(layout14.left_wing_rect, Rect::new(10.0, 0.0, 52.0, 32.0));
        assert_eq!(layout14.right_wing_rect, Rect::new(247.0, 0.0, 52.0, 32.0));
        let DisplayStyle::Notched {
            camera_safe_rect,
            shoulder_radius,
            bottom_radius,
        } = layout14.style
        else {
            panic!("expected notched style");
        };
        assert_eq!(shoulder_radius, SHOULDER_RADIUS);
        assert_eq!(bottom_radius, NOTCH_BOTTOM_RADIUS);
        assert_eq!(camera_safe_rect, Rect::new(62.0, 0.0, 185.0, 32.0));
        assert!(layout14.left_wing_rect.max_x() <= camera_safe_rect.x);
        assert!(layout14.right_wing_rect.x >= camera_safe_rect.max_x());
        assert_eq!(
            layout14.panel_frame.x + camera_safe_rect.x,
            mbp14.aux_top_left.max_x()
        );
        assert_eq!(
            layout14.panel_frame.x + camera_safe_rect.max_x(),
            mbp14.aux_top_right.x
        );

        let mbp16_neg = ScreenMetrics {
            frame: Rect::new(-1728.0, -120.0, 1728.0, 1117.0),
            visible_frame: Rect::new(-1728.0, -55.0, 1728.0, 1014.0),
            safe_area_top: 38.0,
            aux_top_left: Rect::new(-1728.0, 959.0, 756.0, 38.0),
            aux_top_right: Rect::new(-756.0, 959.0, 756.0, 38.0),
            is_main: true,
        };
        let layout16 = compute_compact_layout(&mbp16_neg);
        assert_eq!(layout16.panel_frame.max_y(), mbp16_neg.frame.max_y());
        assert_eq!(layout16.panel_frame, Rect::new(-1034.0, 959.0, 340.0, 38.0));
    }

    #[test]
    fn compute_compact_layout_centers_floating_pill_and_clamps_narrow_displays() {
        let ext_right = external_screen(1512.0, -200.0, 2560.0, 1440.0, true);
        let pill = compute_compact_layout(&ext_right);
        assert_eq!(pill.panel_frame, Rect::new(2738.0, 1202.0, 108.0, 30.0));
        assert_eq!(pill.panel_frame.center_x(), ext_right.frame.center_x());
        assert_eq!(
            pill.panel_frame.max_y(),
            ext_right.frame.max_y() - PILL_TOP_INSET
        );
        assert_eq!(pill.body_rect, Rect::new(0.0, 0.0, 108.0, 30.0));
        assert_eq!(
            pill.style,
            DisplayStyle::FloatingPill {
                corner_radius: 15.0
            }
        );
        assert!(pill.left_wing_rect.max_x() <= pill.right_wing_rect.x);

        let narrow_ext = external_screen(-80.0, 0.0, 80.0, 600.0, true);
        let clamped_pill = compute_compact_layout(&narrow_ext);
        assert_eq!(clamped_pill.panel_frame.width, 64.0);
        assert!(clamped_pill.panel_frame.x >= narrow_ext.frame.x);
        assert!(clamped_pill.panel_frame.max_x() <= narrow_ext.frame.max_x());

        let narrow_notched = ScreenMetrics {
            frame: Rect::new(0.0, 0.0, 240.0, 800.0),
            visible_frame: Rect::new(0.0, 0.0, 240.0, 768.0),
            safe_area_top: 32.0,
            aux_top_left: Rect::new(0.0, 768.0, 30.0, 32.0),
            aux_top_right: Rect::new(210.0, 768.0, 30.0, 32.0),
            is_main: true,
        };
        let clamped_notched = compute_compact_layout(&narrow_notched);
        assert!(clamped_notched.panel_frame.x >= narrow_notched.frame.x);
        assert!(clamped_notched.panel_frame.max_x() <= narrow_notched.frame.max_x());
        assert_eq!(clamped_notched.left_wing_rect.width, 20.0);
        assert_eq!(clamped_notched.right_wing_rect.width, 20.0);
    }
}
