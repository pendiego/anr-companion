//! The covers of games. Launchers keep them on the PC, so nothing is downloaded and nobody learns which games there
//! are.

use std::{
    fs,
    path::{Path, PathBuf},
};

use image::{DynamicImage, ImageReader, codecs::jpeg::JpegEncoder, imageops::FilterType};
use sha2::{Digest, Sha256};

/// Three wide and four tall, for the biggest one the app shows, on a screen at 150 %.
pub const SHOWN: [u32; 2] = [360, 480];
/// What is kept of a picture the user chose.
const KEPT: [u32; 2] = [600, 800];

/// Everything in a folder. None when it is not one.
fn inside(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path())
}

/// A game's cover in this Steam: the one somebody chose there, or the one Steam downloaded.
pub fn of_steam(steam: &Path, id: u32) -> Option<PathBuf> {
    let ends = ["png", "jpg", "jpeg", "webp"];
    let mut chosen =
        inside(&steam.join("userdata")).flat_map(|user| ends.map(|end| user.join(format!("config/grid/{id}p.{end}"))));
    let cache = steam.join("appcache/librarycache");
    // In the game's folder, or one further down with a name made from the picture. Some have a language at the end.
    let portrait = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("library_600x900") || name.starts_with("library_capsule")
    };
    let downloaded = || {
        let own = inside(&cache.join(id.to_string()));
        own.flat_map(|path| inside(&path).chain([path.clone()]).collect::<Vec<_>>()).filter(portrait).min()
    };
    let old = || Some(cache.join(format!("{id}_library_600x900.jpg"))).filter(|path| path.is_file());
    chosen.find(|path| path.is_file()).or_else(downloaded).or_else(old)
}

/// The name for a file with this in it.
pub fn hash(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Reads a picture, cut to fill `width` by `height` when a side is bigger, and never enlarged. By its content: not
/// every launcher gives its files an extension. WebP works too, because GPUI turns it on.
fn read(path: &Path, [width, height]: [u32; 2]) -> Option<DynamicImage> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let picture = reader.decode().map_err(|error| log::warn!("cover: {error}")).ok()?;
    let (w, h) = (picture.width(), picture.height());
    if w <= width && h <= height {
        return Some(picture);
    }
    // The ends of a long side go first: filling with all of it could make a huge picture on the way.
    let cut_w = w.min(h.saturating_mul(width) / height).max(1);
    let cut_h = h.min(w.saturating_mul(height) / width).max(1);
    let picture = picture.crop_imm((w - cut_w) / 2, (h - cut_h) / 2, cut_w, cut_h);
    let bigger = cut_w > width || cut_h > height;
    Some(if bigger { picture.resize_to_fill(width, height, FilterType::Triangle) } else { picture })
}

/// A cover at the size it is shown, as GPUI wants it: blue first.
pub fn load(path: &Path) -> Option<image::RgbaImage> {
    let mut pixels = read(path, SHOWN)?.into_rgba8();
    pixels.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
    Some(pixels)
}

/// The copy to keep of a picture the user chose, so it stays when the file goes. None when it is not a picture.
pub fn copy(path: &Path) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    read(path, KEPT)?.into_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut out, 90)).ok()?;
    Some(out)
}
