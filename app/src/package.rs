//! Portable `.skinlab` skin packages (ZIP): `skin.json`, relative picture files under `pictures/`,
//! and an optional `preview.jpg`. Used for local Export/Import and for the online Workshop.

use crate::config::{self, Fit, Skin, ZONES};
use crate::lang::t;
use crate::theme;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageReader};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const EXT: &str = "skinlab";
pub const MAX_PACKAGE_BYTES: usize = 12 * 1024 * 1024;
const MAX_IMPORT_BYTES: usize = 15 * 1024 * 1024;
const MAX_UNCOMPRESSED_BYTES: u64 = 48 * 1024 * 1024;
const MAX_ENTRIES: usize = 64;
const MAX_MANIFEST_BYTES: usize = 512 * 1024;
const MAX_PIC_DIM: u32 = 8192;
const COMPACT_THRESHOLD: usize = 2_500_000;
const ALLOWED_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "bmp", "gif"];

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: u32,
    #[serde(default)]
    app_version: String,
    skin: Skin,
}

/// Encodes a preview frame (RGBA) into a compact JPEG (<= 1280 px wide) for packages and uploads.
pub fn encode_preview_jpeg(img: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let dyn_img = DynamicImage::ImageRgba8(img.clone());
    let resized = if dyn_img.width() > 1280 {
        dyn_img.resize(1280, 1280, FilterType::Triangle)
    } else {
        dyn_img
    };
    let rgb = resized.to_rgb8();
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, 88);
    enc.encode_image(&rgb).map_err(|e| e.to_string())?;
    Ok(out)
}

/// If a picture is very large, tries a high-quality resize/re-encode so the package fits under 12 MB.
fn maybe_compact_picture(path: &Path, raw: Vec<u8>, ext: &str) -> (Vec<u8>, String) {
    if raw.len() <= COMPACT_THRESHOLD {
        return (raw, ext.to_string());
    }
    let Ok(img) = theme::open_image(path) else {
        return (raw, ext.to_string());
    };
    let img = if img.width().max(img.height()) > 2560 {
        img.resize(2560, 2560, FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let has_alpha = rgba.pixels().any(|p| p[3] < 250);
    if !has_alpha {
        let rgb = DynamicImage::ImageRgba8(rgba).to_rgb8();
        let mut out = Vec::new();
        if JpegEncoder::new_with_quality(&mut out, 90).encode_image(&rgb).is_ok() && out.len() < raw.len() {
            return (out, "jpg".to_string());
        }
    }
    (raw, ext.to_string())
}

fn clean_stem(path: &Path) -> String {
    let raw = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = match raw.rsplit_once('-') {
        Some((name, hash)) if hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()) && !name.is_empty() => name,
        _ => raw.as_str(),
    };
    let safe: String = stem
        .replace(' ', "_")
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .take(36)
        .collect();
    if safe.is_empty() { "picture".into() } else { safe }
}

/// Packs `skin` (with its active/draft colours, referenced pictures, and optional preview JPEG)
/// into `.skinlab` ZIP bytes.
pub fn export_bytes(skin: &Skin, preview_jpeg: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut packaged = skin.clone();
    packaged.colors = skin.wanted().clone();
    packaged.draft = None;
    packaged.workshop = None;

    let mut path_map: HashMap<String, String> = HashMap::new();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();

    for layer in &mut packaged.layers {
        if layer.picture.is_empty() {
            continue;
        }
        if let Some(rel) = path_map.get(&layer.picture) {
            layer.picture = rel.clone();
            continue;
        }
        let src = Path::new(&layer.picture);
        let raw = std::fs::read(src).map_err(|e| format!("{}: {e}", src.display()))?;
        let ext = src
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .filter(|e| ALLOWED_EXTS.contains(&e.as_str()))
            .unwrap_or_else(|| "png".into());
        let (bytes, final_ext) = maybe_compact_picture(src, raw, &ext);
        let idx = files.len() + 1;
        let rel = format!("pictures/{idx:02}-{}.{final_ext}", clean_stem(src));
        path_map.insert(layer.picture.clone(), rel.clone());
        files.push((rel.clone(), bytes));
        layer.picture = rel;
    }

    let manifest = Manifest {
        format: 1,
        app_version: crate::update::VERSION.to_string(),
        skin: packaged,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);

        zip.start_file("skin.json", deflated).map_err(|e| e.to_string())?;
        zip.write_all(&manifest_bytes).map_err(|e| e.to_string())?;

        for (rel, bytes) in &files {
            zip.start_file(rel, stored).map_err(|e| e.to_string())?;
            zip.write_all(bytes).map_err(|e| e.to_string())?;
        }
        if let Some(prev) = preview_jpeg {
            zip.start_file("preview.jpg", stored).map_err(|e| e.to_string())?;
            zip.write_all(prev).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }

    let out = cursor.into_inner();
    if out.len() > MAX_PACKAGE_BYTES {
        return Err(t(
            "Скин получился больше 12 МБ — попробуй уменьшить картинки или убрать лишние слои",
            "The skin package is over 12 MB — try smaller pictures or fewer layers",
        )
        .into());
    }
    Ok(out)
}

pub fn export_file(path: &Path, skin: &Skin, preview_jpeg: Option<&[u8]>) -> Result<(), String> {
    let bytes = export_bytes(skin, preview_jpeg)?;
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn is_safe_picture_entry(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("pictures/")?;
    if rest.is_empty()
        || rest.contains('/')
        || rest.contains('\\')
        || rest.contains(':')
        || rest.contains("..")
        || rest.starts_with('.')
        || rest.chars().any(char::is_control)
    {
        return None;
    }
    let (stem, ext) = rest.rsplit_once('.')?;
    let ext_low = ext.to_ascii_lowercase();
    if stem.is_empty() || !ALLOWED_EXTS.contains(&ext_low.as_str()) {
        return None;
    }
    Some((stem, ext))
}

fn read_bounded<R: Read>(r: R, limit: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut limited = r.take(limit.saturating_add(1));
    limited.read_to_end(&mut out).map_err(|e| e.to_string())?;
    if out.len() as u64 > limit {
        return Err(t("Архив скина слишком большой", "The skin archive is too large").into());
    }
    Ok(out)
}

/// Validates and imports a `.skinlab` archive into Skin Lab's local picture folder, returning the Skin.
pub fn import_bytes(data: &[u8]) -> Result<Skin, String> {
    import_bytes_with(data, config::import_picture_bytes)
}

fn import_bytes_with<F>(data: &[u8], mut store_picture: F) -> Result<Skin, String>
where
    F: FnMut(&str, &str, &[u8]) -> Result<String, String>,
{
    if data.len() > MAX_IMPORT_BYTES {
        return Err(t("Файл скина слишком большой (максимум 15 МБ)", "The skin file is too large (max 15 MB)").into());
    }
    let mut archive = ZipArchive::new(Cursor::new(data))
        .map_err(|_| t("Повреждённый или неверный файл .skinlab", "Invalid or damaged .skinlab file").to_string())?;
    if archive.len() > MAX_ENTRIES {
        return Err(t("В файле скина слишком много элементов", "The skin file has too many entries").into());
    }

    let mut total_read = 0u64;
    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut raw_pics: HashMap<String, (String, String, Vec<u8>)> = HashMap::new();

    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| e.to_string())?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        if name.starts_with('/') || name.contains('\\') || name.contains("..") || name.contains(':') {
            return Err(t("Небезопасный путь внутри файла скина", "Unsafe path inside the skin file").into());
        }
        let remaining = MAX_UNCOMPRESSED_BYTES.saturating_sub(total_read);
        if name == "skin.json" {
            let bytes = read_bounded(file, remaining.min(MAX_MANIFEST_BYTES as u64))?;
            total_read += bytes.len() as u64;
            manifest_bytes = Some(bytes);
        } else if matches!(name.as_str(), "preview.jpg" | "preview.jpeg" | "preview.png" | "preview.webp") {
            continue;
        } else if let Some((stem, ext)) = is_safe_picture_entry(&name) {
            let (stem, ext) = (stem.to_string(), ext.to_lowercase());
            let bytes = read_bounded(file, remaining)?;
            total_read += bytes.len() as u64;
            raw_pics.insert(name, (stem, ext, bytes));
        } else {
            return Err(format!("{}: {name}", t("Лишний файл в архиве скина", "Unexpected file in skin archive")));
        }
    }

    let manifest_bytes = manifest_bytes.ok_or_else(|| t("В архиве нет skin.json", "skin.json is missing from the archive").to_string())?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("{}: {e}", t("Не удалось прочитать skin.json", "Could not read skin.json")))?;
    if manifest.format != 1 {
        return Err(t("Неподдерживаемая версия формата .skinlab — обнови приложение", "Unsupported .skinlab format version — update the app").into());
    }

    let mut skin = manifest.skin;
    skin.draft = None;
    skin.workshop = None;
    skin.readable = skin.readable.clamp(0.0, 1.0);
    if skin.name.trim().is_empty() {
        skin.name = t("Импортированный скин", "Imported skin").to_string();
    }

    let mut imported_paths: HashMap<String, String> = HashMap::new();
    for layer in &mut skin.layers {
        if !ZONES.contains(&layer.zone.as_str()) {
            layer.zone = "window".into();
        }
        layer.blur = layer.blur.clamp(0.0, 60.0);
        layer.brightness = layer.brightness.clamp(0.0, 2.0);
        layer.opacity = layer.opacity.clamp(0.0, 1.0);
        layer.soft = layer.soft.clamp(0.0, 0.5);
        layer.rotate %= 4;
        if layer.fit == Fit::Cover {
            layer.zoom = layer.zoom.clamp(1.0, 6.0);
            layer.anchor = layer.anchor.map(|a| a.clamp(0.0, 1.0));
        } else {
            layer.zoom = layer.zoom.clamp(0.05, 6.0);
            layer.anchor = layer.anchor.map(|a| a.clamp(-1.0, 2.0));
        }
        if layer.picture.is_empty() {
            continue;
        }
        if let Some(local) = imported_paths.get(&layer.picture) {
            layer.picture = local.clone();
            continue;
        }
        let (stem, ext, bytes) = raw_pics
            .get(&layer.picture)
            .ok_or_else(|| format!("{}: {}", t("В архиве не хватает картинки", "Picture missing from archive"), layer.picture))?;
        let dims = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| e.to_string())?
            .into_dimensions()
            .map_err(|_| t("Повреждённая картинка в файле скина", "Corrupted picture inside the skin file").to_string())?;
        if dims.0 == 0 || dims.1 == 0 || dims.0 > MAX_PIC_DIM || dims.1 > MAX_PIC_DIM {
            return Err(t("Слишком большое разрешение картинки в скине", "Picture dimensions in skin are too large").into());
        }
        let local = store_picture(stem, ext, bytes)?;
        imported_paths.insert(layer.picture.clone(), local.clone());
        layer.picture = local;
    }

    Ok(skin)
}

pub fn import_file(path: &Path) -> Result<Skin, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    import_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Colors, Layer};

    fn make_png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([180, 90, 240, 255]));
        let mut out = Vec::new();
        DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn export_and_import_roundtrip() {
        let dir = std::env::temp_dir().join(format!("skinlab-pkg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pic = dir.join("manga-1234abcd.png");
        let png = make_png(32, 32);
        std::fs::write(&pic, &png).unwrap();

        let mut skin = Skin::new("Neon Manga");
        skin.colors = Colors { hue: 280.0, tint: 0.03, depth: 0.4, ..Colors::default() };
        skin.layers.push(Layer {
            picture: pic.to_string_lossy().into_owned(),
            zone: "lanes".into(),
            fit: Fit::Free,
            zoom: 0.7,
            ..Layer::default()
        });
        let preview = encode_preview_jpeg(&image::RgbaImage::from_pixel(64, 36, image::Rgba([40, 30, 60, 255]))).unwrap();
        let pkg = export_bytes(&skin, Some(&preview)).unwrap();

        let mut stored = Vec::new();
        let imported = import_bytes_with(&pkg, |stem, ext, bytes| {
            stored.push((stem.to_string(), ext.to_string(), bytes.to_vec()));
            Ok(format!("local/{stem}.{ext}"))
        })
        .unwrap();

        assert_eq!(imported.name, "Neon Manga");
        assert_eq!(imported.colors.hue, 280.0);
        assert_eq!(imported.layers.len(), 1);
        assert_eq!(imported.layers[0].zone, "lanes");
        assert_eq!(imported.layers[0].picture, "local/01-manga.png");
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].2, png);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_path_traversal_and_unexpected_files() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            zip.start_file("../evil.txt", opts).unwrap();
            zip.write_all(b"nope").unwrap();
            zip.finish().unwrap();
        }
        assert!(import_bytes_with(cursor.get_ref(), |_, _, _| Ok(String::new())).is_err());

        let mut cursor2 = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor2);
            let opts = SimpleFileOptions::default();
            zip.start_file("pictures/evil.exe", opts).unwrap();
            zip.write_all(b"MZ").unwrap();
            zip.finish().unwrap();
        }
        assert!(import_bytes_with(cursor2.get_ref(), |_, _, _| Ok(String::new())).is_err());
    }
}
