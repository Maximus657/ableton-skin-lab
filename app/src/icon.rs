//! The app icon: Void obsidian chromatic split-"A" squircle embedded from `assets/icon.png`.
//! Used for the window icon, the top-bar brand mark, and the Windows tray icon (the `.exe`
//! Explorer/taskbar icon is compiled from the matching multi-size `assets/app.ico` in `build.rs`).

use image::imageops::FilterType;

const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

/// Straight (not premultiplied) RGBA, rows top to bottom.
pub fn rgba(size: u32) -> Vec<u8> {
    if let Ok(img) = image::load_from_memory(ICON_PNG) {
        let resized = if img.width() == size && img.height() == size {
            img.to_rgba8()
        } else {
            img.resize_exact(size, size, FilterType::Lanczos3).to_rgba8()
        };
        return resized.into_raw();
    }
    vec![0u8; (size * size * 4) as usize]
}
