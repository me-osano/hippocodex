//! Embedded subset TTF bytes and GPUI registration.

use std::borrow::Cow;

// Paths are one level deeper than the old src/fonts.rs location.
const FONT_BYTES: &[&[u8]] = &[
    include_bytes!("../../../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../../../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../../../../assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../../../../assets/fonts/Inter-BoldItalic.ttf"),
    include_bytes!("../../../../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../../../../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../../../../assets/fonts/Geist-SemiBold.ttf"),
    include_bytes!("../../../../assets/fonts/Geist-Bold.ttf"),
    include_bytes!("../../../../assets/fonts/Geist-Italic.ttf"),
    include_bytes!("../../../../assets/fonts/Geist-BoldItalic.ttf"),
    include_bytes!("../../../../assets/fonts/GoogleSans-Regular.ttf"),
    include_bytes!("../../../../assets/fonts/GoogleSans-Medium.ttf"),
    include_bytes!("../../../../assets/fonts/GoogleSans-SemiBold.ttf"),
    include_bytes!("../../../../assets/fonts/GoogleSans-Bold.ttf"),
    include_bytes!("../../../../assets/fonts/GoogleSans-Italic.ttf"),
    include_bytes!("../../../../assets/fonts/GoogleSans-BoldItalic.ttf"),
    include_bytes!("../../../../assets/fonts/ComicRelief-Regular.ttf"),
    include_bytes!("../../../../assets/fonts/ComicRelief-Bold.ttf"),
    include_bytes!("../../../../assets/fonts/Handwriting-Regular.ttf"),
    include_bytes!("../../../../assets/fonts/Handwriting-Medium.ttf"),
    include_bytes!("../../../../assets/fonts/Handwriting-SemiBold.ttf"),
    include_bytes!("../../../../assets/fonts/Handwriting-Bold.ttf"),
];

/// Register all bundled fonts with GPUI's text system. Call once at
/// startup before opening windows; failures leave system fonts in place.
pub fn register_fonts(cx: &mut gpui::App) {
    let fonts: Vec<Cow<'static, [u8]>> = FONT_BYTES.iter().map(|b| Cow::Borrowed(*b)).collect();
    let _ = cx.text_system().add_fonts(fonts);
}
