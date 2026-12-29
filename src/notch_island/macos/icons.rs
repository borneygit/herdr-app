//! Cached NSImage conversions of GPUI-rasterized agent brand icons for AppKit drawing.

use crate::notch_island::icons::rasterize_agent_icon_rgba;
use objc2::{AnyThread, rc::Retained};
use objc2_app_kit::{NSBitmapImageRep, NSCalibratedRGBColorSpace, NSImage};
use objc2_foundation::NSSize;
use std::collections::HashMap;

pub(super) struct CachedIcon {
    pub image: Retained<NSImage>,
    pub tile_rgb: [f64; 3],
}

pub(super) struct MacIconCache {
    svg_renderer: gpui::SvgRenderer,
    entries: HashMap<(String, u32), CachedIcon>,
}

impl MacIconCache {
    pub(super) fn new(svg_renderer: gpui::SvgRenderer) -> Self {
        Self {
            svg_renderer,
            entries: HashMap::new(),
        }
    }

    pub(super) fn get_or_load(
        &mut self,
        app: Option<&str>,
        point_size: f64,
    ) -> Option<&CachedIcon> {
        if !point_size.is_finite() || point_size <= 0.0 {
            return None;
        }
        let pixel_size = (point_size * 2.0).round() as u32;
        if pixel_size == 0 {
            return None;
        }
        let spec = crate::programs::agent_icon_spec(app);
        let cache_key = (spec.key, pixel_size);
        if !self.entries.contains_key(&cache_key) {
            let icon = rasterize_agent_icon_rgba(&self.svg_renderer, app, pixel_size)?;
            let image = build_ns_image(icon.width, icon.height, &icon.rgba, point_size)?;
            let tile_rgb = [
                f64::from(icon.tile_rgb[0]) / 255.0,
                f64::from(icon.tile_rgb[1]) / 255.0,
                f64::from(icon.tile_rgb[2]) / 255.0,
            ];
            self.entries
                .insert(cache_key.clone(), CachedIcon { image, tile_rgb });
        }
        self.entries.get(&cache_key)
    }
}

fn build_ns_image(
    width: u32,
    height: u32,
    rgba: &[u8],
    point_size: f64,
) -> Option<Retained<NSImage>> {
    let w = isize::try_from(width).ok().filter(|&v| v > 0)?;
    let h = isize::try_from(height).ok().filter(|&v| v > 0)?;
    let bytes_per_row = w.checked_mul(4)?;
    let byte_len = usize::try_from(bytes_per_row.checked_mul(h)?).ok()?;
    if rgba.len() != byte_len {
        return None;
    }

    // SAFETY: Passing `null_mut()` for `planes` instructs AppKit to allocate and own the
    // `w * h * 4` RGBA backing buffer; `NSCalibratedRGBColorSpace` is a valid AppKit constant.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            w,
            h,
            8,
            4,
            true,
            false,
            NSCalibratedRGBColorSpace,
            bytes_per_row,
            32,
        )
    }?;

    let dst_ptr = rep.bitmapData();
    if dst_ptr.is_null() {
        return None;
    }
    // SAFETY: `rep` just allocated `byte_len` (`w * h * 4`) contiguous bytes owned by `rep`,
    // and we write exclusively within that range while holding unique access to the new `rep`.
    let dst = unsafe { std::slice::from_raw_parts_mut(dst_ptr, byte_len) };
    for (src_px, dst_px) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0)
    {
        let a = u16::from(src_px[3]);
        dst_px[0] = ((u16::from(src_px[0]) * a + 127) / 255) as u8;
        dst_px[1] = ((u16::from(src_px[1]) * a + 127) / 255) as u8;
        dst_px[2] = ((u16::from(src_px[2]) * a + 127) / 255) as u8;
        dst_px[3] = src_px[3];
    }

    let size = NSSize::new(point_size, point_size);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&rep);
    image.setSize(size);
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSSize;
    use std::sync::Arc;

    #[test]
    fn mac_icon_cache_builds_nsimages_and_reuses_cached_entries() {
        let mut cache = MacIconCache::new(gpui::SvgRenderer::new(Arc::new(())));

        for app in [
            Some("claude-code"),
            Some("codex"),
            Some("pi"),
            Some("freehand"),
            Some("unknown-agent"),
            None,
        ] {
            let cached = cache
                .get_or_load(app, 18.0)
                .unwrap_or_else(|| panic!("expected cached NSImage for {app:?}"));
            assert_eq!(cached.image.size(), NSSize::new(18.0, 18.0));
            assert_eq!(cached.image.representations().len(), 1);
        }

        assert_eq!(cache.entries.len(), 5);
        assert!(cache.entries.contains_key(&("claude".to_owned(), 36)));
        assert!(cache.entries.contains_key(&("codex".to_owned(), 36)));
        assert!(cache.entries.contains_key(&("pi".to_owned(), 36)));
        assert!(cache.entries.contains_key(&("freehand".to_owned(), 36)));
        assert!(cache.entries.contains_key(&("agent".to_owned(), 36)));

        let first_ptr =
            std::ptr::from_ref(&*cache.get_or_load(Some("claude-code"), 18.0).unwrap().image);
        let second_ptr =
            std::ptr::from_ref(&*cache.get_or_load(Some("claude"), 18.0).unwrap().image);
        assert_eq!(first_ptr, second_ptr);
        assert_eq!(cache.entries.len(), 5);
    }
}
