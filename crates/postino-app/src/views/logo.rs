//! The Postino logo (#312): the app icon, `packaging/icons/postino.svg`, drawn in the title bar,
//! the welcome tab, the launcher and the About pane.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::*;

/// The master icon, 256 x 256.
const SVG: &str = include_str!("../../../../packaging/icons/postino.svg");

/// How many pixels the SVG is rasterized at per logical pixel of the logo. gpui rasterizes an SVG
/// image once, at its own size, and scales the bitmap: drawn at four times the logo's size it stays
/// sharp on a 2x display, and the scale down is mild enough to keep the edges smooth.
const OVERSAMPLE: f32 = 4.0;

thread_local! {
    /// One image per logo size, so each size is rasterized once and not on every frame.
    static IMAGES: RefCell<HashMap<u32, Arc<Image>>> = RefCell::new(HashMap::new());
}

/// The logo, `size` logical pixels square.
pub(crate) fn app_logo(size: f32) -> Img {
    let pixels = (size * OVERSAMPLE).round() as u32;
    let image = IMAGES.with(|images| {
        images
            .borrow_mut()
            .entry(pixels)
            .or_insert_with(|| {
                let svg = SVG.replacen(
                    "width=\"256\" height=\"256\"",
                    &format!("width=\"{pixels}\" height=\"{pixels}\""),
                    1,
                );
                Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
            })
            .clone()
    });
    img(image).flex_none().size(px(size))
}

#[cfg(test)]
mod tests {
    use super::SVG;

    #[test]
    fn the_master_icon_has_the_size_the_logo_replaces() {
        // `replacen` changes the first match: the root element's, before the tile's.
        assert!(
            SVG.starts_with(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"256\" height=\"256\""
            )
        );
    }
}
