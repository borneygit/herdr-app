//! Cross-platform SVG rasterization for Notch Island agent icons via GPUI's SvgRenderer.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

pub(crate) const DEFAULT_TILE_RGB: [u8; 3] = [0x1c, 0x1d, 0x21];
pub(crate) const DEFAULT_TINT_RGB: [u8; 3] = [0xff, 0xff, 0xff];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RasterizedIcon {
    pub key: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub tile_rgb: [u8; 3],
}

pub(crate) fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let raw = hex.trim().strip_prefix('#')?;
    match raw.len() {
        3 => {
            let mut rgb = [0u8; 3];
            for (slot, ch) in rgb.iter_mut().zip(raw.as_bytes()) {
                let nibble = u8::from_str_radix(std::str::from_utf8(&[*ch]).ok()?, 16).ok()?;
                *slot = nibble * 17;
            }
            Some(rgb)
        }
        6 => {
            let r = u8::from_str_radix(&raw[0..2], 16).ok()?;
            let g = u8::from_str_radix(&raw[2..4], 16).ok()?;
            let b = u8::from_str_radix(&raw[4..6], 16).ok()?;
            Some([r, g, b])
        }
        _ => None,
    }
}

pub(crate) fn rasterize_agent_icon_rgba(
    renderer: &gpui::SvgRenderer,
    app: Option<&str>,
    pixel_size: u32,
) -> Option<RasterizedIcon> {
    let px = i32::try_from(pixel_size).ok().filter(|&p| p > 0)?;
    let spec = crate::programs::agent_icon_spec(app);
    let parsed_primary =
        crate::programs::icon_bytes(&spec.icon).and_then(|bytes| renderer.parse_svg(&bytes).ok());

    let (effective_spec, parsed) = match parsed_primary {
        Some(parsed) => (spec, parsed),
        None => {
            let fallback_spec = crate::programs::agent_icon_spec(None);
            let bytes = crate::programs::icon_bytes("icons/agent.svg")?;
            let parsed = renderer.parse_svg(&bytes).ok()?;
            (fallback_spec, parsed)
        }
    };

    let target = gpui::size(gpui::DevicePixels(px), gpui::DevicePixels(px));
    let image = renderer
        .render_parsed(&parsed, gpui::SvgSize::Size(target))
        .ok()?;
    let img_size = image.size(0);
    let width = u32::try_from(i32::from(img_size.width))
        .ok()
        .filter(|&w| w > 0)?;
    let height = u32::try_from(i32::from(img_size.height))
        .ok()
        .filter(|&h| h > 0)?;
    let bgra = image.as_bytes(0)?;
    let expected_len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if bgra.len() != expected_len {
        return None;
    }

    let tint_rgb = effective_spec
        .color
        .as_deref()
        .and_then(parse_hex_rgb)
        .unwrap_or(DEFAULT_TINT_RGB);
    let mut rgba = Vec::with_capacity(expected_len);
    if effective_spec.tint {
        for px in bgra.as_chunks::<4>().0 {
            if px[3] == 0 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                rgba.extend_from_slice(&[tint_rgb[0], tint_rgb[1], tint_rgb[2], px[3]]);
            }
        }
    } else {
        // `gpui::SvgRenderer::render_parsed` outputs un-premultiplied (straight) BGRA via `swap_rgba_pa_to_bgra`.
        for px in bgra.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }

    let tile_rgb = effective_spec
        .tile
        .as_deref()
        .and_then(parse_hex_rgb)
        .unwrap_or(DEFAULT_TILE_RGB);

    Some(RasterizedIcon {
        key: effective_spec.key,
        width,
        height,
        rgba,
        tile_rgb,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn parse_hex_rgb_parses_valid_hex_and_rejects_invalid() {
        assert_eq!(parse_hex_rgb("#D97757"), Some([0xD9, 0x77, 0x57]));
        assert_eq!(parse_hex_rgb("#1c1d21"), Some([0x1c, 0x1d, 0x21]));
        assert_eq!(parse_hex_rgb("#fff"), Some([0xff, 0xff, 0xff]));
        assert_eq!(parse_hex_rgb("1c1d21"), None);
        assert_eq!(parse_hex_rgb("#12"), None);
        assert_eq!(parse_hex_rgb("#zzzzzz"), None);
    }

    #[test]
    fn rasterize_agent_icons_handles_brands_and_tinted_fallback() {
        let renderer = gpui::SvgRenderer::new(Arc::new(()));

        for app in [
            Some("claude-code"),
            Some("codex"),
            Some("pi"),
            Some("unknown-agent"),
            None,
        ] {
            let icon = rasterize_agent_icon_rgba(&renderer, app, 36)
                .unwrap_or_else(|| panic!("expected rasterized icon for {app:?}"));
            assert!(icon.width > 0);
            assert!(icon.height > 0);
            assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
            assert!(
                icon.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 0),
                "expected non-zero alpha for {app:?}"
            );
        }

        let claude = rasterize_agent_icon_rgba(&renderer, Some("claude-code"), 36).unwrap();
        assert_eq!(claude.key, "claude");
        assert!(
            claude.rgba.as_chunks::<4>().0.iter().any(|px| {
                px[3] > 200
                    && px[0] >= 205
                    && (105..=135).contains(&px[1])
                    && (75..=100).contains(&px[2])
            }),
            "expected Claude brand orange #D97757 pixels"
        );
        assert!(
            claude
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| (10..=200).contains(&px[3]) && px[0] > px[3]),
            "expected un-premultiplied (straight) RGBA edge pixels for Claude brand icon"
        );

        for fallback_app in [None, Some("unknown-agent")] {
            let fallback = rasterize_agent_icon_rgba(&renderer, fallback_app, 36).unwrap();
            assert_eq!(fallback.key, "agent");
            for px in fallback.rgba.as_chunks::<4>().0 {
                if px[3] > 0 {
                    assert_eq!([px[0], px[1], px[2]], [0xd6, 0xd8, 0xdb]);
                }
            }
        }

        assert_eq!(
            rasterize_agent_icon_rgba(&renderer, Some("claude"), 0),
            None
        );
    }

    #[test]
    fn rasterize_freehand_icon_preserves_gradients_and_white_mark() {
        let renderer = gpui::SvgRenderer::new(Arc::new(()));
        let icon = rasterize_agent_icon_rgba(&renderer, Some("freehand"), 36)
            .expect("expected rasterized Freehand icon");
        assert_eq!(icon.key, "freehand");
        assert_eq!(icon.tile_rgb, [0x1c, 0x1d, 0x21]);
        assert_eq!((icon.width, icon.height), (36, 36));
        assert_eq!(icon.rgba[3], 0, "expected transparent rounded corner (0,0)");

        let pixels = icon.rgba.as_chunks::<4>().0;
        assert!(
            pixels
                .iter()
                .any(|px| px[3] > 220 && px[0] >= 245 && px[1] >= 245 && px[2] >= 245),
            "expected white calligraphic mark pixels"
        );
        assert!(
            pixels
                .iter()
                .any(|px| px[3] > 200 && px[0] > 180 && px[2] < 180),
            "expected warm gradient pixels"
        );
        assert!(
            pixels
                .iter()
                .any(|px| px[3] > 200 && px[2] > 160 && px[0] < 180),
            "expected cool gradient pixels"
        );
    }
}
