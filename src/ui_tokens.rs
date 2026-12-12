//! Shared desktop UI geometry and alpha tokens so native terminal views,
//! layout splitters, and GPUI-Kit mods render with one consistent visual language.

pub(crate) const SCROLLBAR_THUMB_WIDTH: f32 = 4.0;
pub(crate) const SCROLLBAR_THUMB_HOVER_WIDTH: f32 = 6.0;
pub(crate) const SCROLLBAR_THUMB_ACTIVE_WIDTH: f32 = 6.0;
pub(crate) const SCROLLBAR_THUMB_INSET: f32 = 3.0;
pub(crate) const SCROLLBAR_THUMB_RADIUS: f32 = 999.0;
pub(crate) const SCROLLBAR_THUMB_ALPHA_REST: f32 = 0.55;
pub(crate) const SCROLLBAR_THUMB_ALPHA_ACTIVE: f32 = 0.85;

pub(crate) const DIVIDER_INSET_MIN: f32 = 6.0;
pub(crate) const DIVIDER_INSET_DEFAULT: f32 = 8.0;
pub(crate) const DIVIDER_INSET_MAX: f32 = 12.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollbar_and_divider_tokens_preserve_capsule_invariants() {
        assert!(SCROLLBAR_THUMB_WIDTH > 0.0);
        assert!(SCROLLBAR_THUMB_HOVER_WIDTH >= SCROLLBAR_THUMB_WIDTH);
        assert!(SCROLLBAR_THUMB_ACTIVE_WIDTH >= SCROLLBAR_THUMB_HOVER_WIDTH);
        assert!(SCROLLBAR_THUMB_INSET >= 2.0);
        assert!(SCROLLBAR_THUMB_RADIUS >= 999.0);
        assert!(0.0 < SCROLLBAR_THUMB_ALPHA_REST);
        assert!(SCROLLBAR_THUMB_ALPHA_REST < SCROLLBAR_THUMB_ALPHA_ACTIVE);
        assert!(SCROLLBAR_THUMB_ALPHA_ACTIVE <= 1.0);
        assert!(DIVIDER_INSET_MIN <= DIVIDER_INSET_DEFAULT);
        assert!(DIVIDER_INSET_DEFAULT <= DIVIDER_INSET_MAX);
    }
}
