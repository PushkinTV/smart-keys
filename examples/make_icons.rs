//! Складывает иконки в папку `assets`: `cargo run --release --example make_icons`.
//! Нужны сборщикам пакетов; самой программе картинки не нужны, она рисует их сама.

use smart_keys::icon::{self, Tray};
use std::fs;
use std::path::Path;

fn png(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    let mut writer = encoder.write_header().expect("заголовок PNG");
    writer.write_image_data(rgba).expect("точки PNG");
    writer.finish().expect("конец PNG");
    out
}

/// Иконка Windows: несколько картинок в одном файле.
fn ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|s| png(*s, &icon::app(*s))).collect();
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut at = 6 + 16 * sizes.len();
    for (size, image) in sizes.iter().zip(&images) {
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(image.len() as u32).to_le_bytes());
        out.extend_from_slice(&(at as u32).to_le_bytes());
        at += image.len();
    }
    images.into_iter().for_each(|i| out.extend(i));
    out
}

/// Иконка macOS. Самые мелкие картинки — для экранов Retina: в виде PNG macOS понимает
/// только их, а вместо обычных 16 и 32 точек показала бы цветной шум.
fn icns() -> Vec<u8> {
    let kinds: &[(&[u8; 4], u32)] =
        &[(b"ic11", 32), (b"ic12", 64), (b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024)];
    let mut body = Vec::new();
    for (kind, size) in kinds {
        let image = png(*size, &icon::app(*size));
        body.extend_from_slice(*kind);
        body.extend_from_slice(&(image.len() as u32 + 8).to_be_bytes());
        body.extend(image);
    }
    let mut out = b"icns".to_vec();
    out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    out.extend(body);
    out
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().unwrap_or("assets".into());
    let dir = Path::new(&dir);
    fs::create_dir_all(dir)?;
    fs::write(dir.join("smart-keys.ico"), ico(&[16, 20, 24, 32, 48, 64, 256]))?;
    fs::write(dir.join("smart-keys.icns"), icns())?;
    for size in [48, 128, 256] {
        fs::write(dir.join(format!("smart-keys-{size}.png")), png(size, &icon::app(size)))?;
    }
    // Как выглядят иконки в трее — посмотреть глазами.
    if args.next().is_some_and(|a| a == "--preview") {
        for size in [16, 18, 20, 22, 24, 28, 32, 36, 44, 64] {
            for (name, look) in [
                ("on", Tray::On),
                ("off", Tray::Paused),
                ("template", Tray::Template),
                ("template-off", Tray::TemplatePaused),
            ] {
                fs::write(dir.join(format!("tray-{name}-{size}.png")), png(size, &icon::tray(size, look)))?;
            }
        }
    }
    Ok(())
}
