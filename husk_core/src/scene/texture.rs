//! Images that objects wear on their base colour (Materials step 3).
//!
//! An image is read once into plain RGBA bytes (8 bits a channel, sRGB
//! colours, straight alpha) and shared: the scene, the undo history and the
//! renderer all hold the same `Arc`, so nothing copies pixels. Every refusal
//! is a plain message, never a panic: a file that is not a picture, a picture
//! that is far too big, or one that would not fit in the memory budget.

use std::io::Cursor;

use image::imageops::FilterType;

/// An image is made smaller on load when its longest side is over this.
pub const MAX_SIDE: u32 = 2048;

/// A file whose picture is wider or taller than this is refused before it is
/// decoded.
pub const MAX_SOURCE_SIDE: u32 = 16384;

/// A file whose picture has more pixels than this is refused before it is
/// decoded (25 megapixels: 5000 x 5000).
pub const MAX_SOURCE_PIXELS: u64 = 25_000_000;

/// The most memory (bytes of pixels) the scene's images may use together,
/// counting the ones the undo history still holds.
pub const MAX_TOTAL_BYTES: usize = 256 * 1024 * 1024;

/// A picture file bigger than this is refused before it is read.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// The most memory the decoder itself may ask for while reading one file.
const DECODE_ALLOC_LIMIT: u64 = 400 * 1024 * 1024;

/// A decoded image: `pixels` holds `width * height` pixels of 4 bytes each
/// (red, green, blue, alpha), the first row being the top of the image.
pub struct ImageData {
    pub name: String,
    /// The picture stored as a PNG, made the first time it is asked for (see
    /// `png_bytes`) and kept, so saving again costs nothing.
    png_cache: std::sync::Mutex<Option<std::sync::Arc<Vec<u8>>>>,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for ImageData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ImageData({:?}, {}x{})", self.name, self.width, self.height)
    }
}

impl ImageData {
    /// An image from RGBA bytes. Refused, with a reason, when the image has no
    /// pixels or the number of bytes does not fit its size.
    pub fn from_rgba(
        name: &str,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> Result<ImageData, String> {
        if width == 0 || height == 0 {
            return Err(String::from("The image has no pixels"));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|count| count.checked_mul(4));
        if expected != Some(pixels.len()) {
            return Err(String::from("The image's pixels do not fit its size"));
        }
        Ok(ImageData {
            name: name.to_string(),
            png_cache: std::sync::Mutex::new(None),
            width,
            height,
            pixels,
        })
    }

    /// The picture as the bytes of a PNG file (fast compression), for saving it in
    /// a project or a GLB. Made the first time and kept after that.
    pub fn png_bytes(&self) -> Result<std::sync::Arc<Vec<u8>>, String> {
        use image::ImageEncoder;
        let mut cache = self
            .png_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(bytes) = cache.as_ref() {
            return Ok(bytes.clone());
        }
        let expected = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|count| count.checked_mul(4));
        if expected != Some(self.pixels.len()) {
            return Err(String::from("The image's pixels do not fit its size"));
        }
        let mut out: Vec<u8> = Vec::new();
        image::codecs::png::PngEncoder::new_with_quality(
            &mut out,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Adaptive,
        )
        .write_image(
            &self.pixels,
            self.width,
            self.height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("Could not store the image '{}': {e}", self.name))?;
        let bytes = std::sync::Arc::new(out);
        *cache = Some(bytes.clone());
        Ok(bytes)
    }

    /// How many bytes of memory the pixels take.
    pub fn byte_len(&self) -> usize {
        self.pixels.len()
    }

    /// Like `mip_levels`, for a picture that holds numbers and not colours (a
    /// normal map, roughness...): each pixel of a smaller copy is the plain
    /// average of the pixels it covers.
    pub fn mip_levels_linear(&self) -> Vec<MipLevel> {
        let mut levels: Vec<MipLevel> = Vec::new();
        let mut previous = (self.width, self.height);
        for (width, height) in mip_sizes(self.width, self.height) {
            let source: &[u8] = match levels.last() {
                Some(level) => &level.pixels,
                None => &self.pixels,
            };
            let pixels = halve_plain(source, previous.0, previous.1, width, height);
            levels.push(MipLevel {
                width,
                height,
                pixels,
            });
            previous = (width, height);
        }
        levels
    }

    /// The smaller copies of the image, from half size down to 1 x 1 (the full
    /// size one is not repeated), for the GPU's mipmaps. Each pixel is the
    /// average of the pixels it covers, worked out in linear light so a
    /// far-away texture does not turn too dark.
    pub fn mip_levels(&self) -> Vec<MipLevel> {
        let lut = srgb_lut();
        let mut levels: Vec<MipLevel> = Vec::new();
        let mut previous = (self.width, self.height);
        for (width, height) in mip_sizes(self.width, self.height) {
            let source: &[u8] = match levels.last() {
                Some(level) => &level.pixels,
                None => &self.pixels,
            };
            let pixels = halve(source, previous.0, previous.1, width, height, &lut);
            levels.push(MipLevel {
                width,
                height,
                pixels,
            });
            previous = (width, height);
        }
        levels
    }
}

/// One smaller copy of an image (see `ImageData::mip_levels`).
pub struct MipLevel {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Why a picture of this size is refused, or Ok when it may be decoded.
pub fn check_source_size(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err(String::from("The image has no pixels"));
    }
    if width > MAX_SOURCE_SIDE || height > MAX_SOURCE_SIDE {
        return Err(format!(
            "The image is {width} x {height} pixels; Husk reads images up to {MAX_SOURCE_SIDE} pixels on a side. Make it smaller and try again"
        ));
    }
    let pixels = width as u64 * height as u64;
    if pixels > MAX_SOURCE_PIXELS {
        return Err(format!(
            "The image is {:.1} megapixels ({width} x {height}); Husk reads images up to {} megapixels. Make it smaller and try again",
            pixels as f64 / 1_000_000.0,
            MAX_SOURCE_PIXELS / 1_000_000
        ));
    }
    Ok(())
}

/// The size an image of `width` x `height` is made when its longest side may be
/// at most `max_side`: the same shape, at least 1 pixel each way.
pub fn downscaled_size(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= max_side || longest == 0 {
        return (width, height);
    }
    let scale = max_side as f64 / longest as f64;
    (
        ((width as f64 * scale).round().max(1.0)) as u32,
        ((height as f64 * scale).round().max(1.0)) as u32,
    )
}

/// RGBA pixels made smaller so that the longest side is at most `max_side`
/// (see `downscaled_size`). Pixels that are small enough come back as they are.
pub fn shrink_rgba(
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    max_side: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    let (target_width, target_height) = downscaled_size(width, height, max_side);
    if (target_width, target_height) == (width, height) {
        return Ok((width, height, pixels));
    }
    let buffer = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| String::from("The image's pixels do not fit its size"))?;
    let resized =
        image::imageops::resize(&buffer, target_width, target_height, FilterType::Triangle);
    Ok((target_width, target_height, resized.into_raw()))
}

/// Reads a PNG or JPG file's bytes into an image. The size is read from the
/// file's header first, and a picture that is far too big is refused before
/// anything is decoded. A picture over `MAX_SIDE` is made smaller; the second
/// value is then a message saying so.
pub fn decode_image(bytes: &[u8], name: &str) -> Result<(ImageData, Option<String>), String> {
    if bytes.is_empty() {
        return Err(String::from("The file is empty"));
    }
    let probe = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Could not read the image: {e}"))?;
    if probe.format().is_none() {
        return Err(String::from(
            "This is not a picture Husk can read: use a PNG or a JPG file",
        ));
    }
    let (width, height) = probe
        .into_dimensions()
        .map_err(|e| format!("Could not read the image: {e}"))?;
    check_source_size(width, height)?;

    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Could not read the image: {e}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(DECODE_ALLOC_LIMIT);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|e| format!("Could not read the image: {e}"))?;
    let rgba = decoded.into_rgba8();
    let (source_width, source_height) = rgba.dimensions();
    let (width, height, pixels) =
        shrink_rgba(source_width, source_height, rgba.into_raw(), MAX_SIDE)?;
    let note = if (width, height) != (source_width, source_height) {
        Some(format!(
            "The image was {source_width} x {source_height}; it was made smaller ({width} x {height}) so Husk can keep it in memory"
        ))
    } else {
        None
    };
    Ok((ImageData::from_rgba(name, width, height, pixels)?, note))
}

/// Reads a PNG or JPG file from disk into an image (see `decode_image`). A file
/// that is missing, unreadable or over `MAX_FILE_BYTES` is refused with a
/// message. The image is named after the file.
pub fn read_image_file(path: &str) -> Result<(ImageData, Option<String>), String> {
    let length = std::fs::metadata(path)
        .map_err(|e| format!("Could not read {path}: {e}"))?
        .len();
    if length > MAX_FILE_BYTES {
        return Err(format!(
            "The file is {} MB; Husk reads picture files up to {} MB",
            length / 1_048_576,
            MAX_FILE_BYTES / 1_048_576
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read {path}: {e}"))?;
    let name = std::path::Path::new(path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Image")
        .to_string();
    decode_image(&bytes, &name)
}

/// What a picture of a material set is for (see `choose_pbr_files`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PbrTarget {
    Colour,
    Normal,
    Roughness,
    Metalness,
    Occlusion,
    Emissive,
}

impl PbrTarget {
    /// The extra map this is, or None for the base colour.
    pub fn map_kind(self) -> Option<super::material::MapKind> {
        use super::material::MapKind;
        match self {
            PbrTarget::Colour => None,
            PbrTarget::Normal => Some(MapKind::Normal),
            PbrTarget::Roughness => Some(MapKind::Roughness),
            PbrTarget::Metalness => Some(MapKind::Metalness),
            PbrTarget::Occlusion => Some(MapKind::Occlusion),
            PbrTarget::Emissive => Some(MapKind::Emissive),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PbrTarget::Colour => "colour",
            PbrTarget::Normal => "normal",
            PbrTarget::Roughness => "roughness",
            PbrTarget::Metalness => "metalness",
            PbrTarget::Occlusion => "occlusion",
            PbrTarget::Emissive => "emission",
        }
    }
}

/// What a file name says a picture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PbrPart {
    Colour,
    Normal,
    Roughness,
    Metalness,
    Occlusion,
    Emissive,
    /// Occlusion in red, roughness in green, metalness in blue (`_orm`, `_arm`).
    Packed,
    /// Roughness in green and metalness in blue (glTF's own).
    Finish,
    /// Height, displacement, bump: not used yet.
    Unused,
}

/// What a picture file is for, from its name, and whether it is a DirectX normal
/// map. None for a file that is not a PNG or JPG, or whose name says nothing. The
/// last word of the name that Husk knows decides (`brick_2k_normal_gl.png`).
fn pbr_part_of(file_name: &str) -> Option<(PbrPart, bool)> {
    let lower = file_name.to_lowercase();
    let (stem, extension) = lower.rsplit_once('.')?;
    if !matches!(extension, "png" | "jpg" | "jpeg") {
        return None;
    }
    let words: Vec<&str> = stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let directx = words
        .iter()
        .any(|word| matches!(*word, "dx" | "directx" | "normaldx"));
    for word in words.iter().rev() {
        let part = match *word {
            "color" | "colour" | "albedo" | "basecolor" | "basecolour" | "diffuse" | "diff"
            | "col" | "base" => PbrPart::Colour,
            "normal" | "normaldx" | "normalgl" | "nor" | "nrm" | "norm" => PbrPart::Normal,
            "roughness" | "rough" | "rgh" => PbrPart::Roughness,
            "metalness" | "metallic" | "metal" | "mtl" => PbrPart::Metalness,
            "ao" | "occlusion" | "ambientocclusion" => PbrPart::Occlusion,
            "emissive" | "emission" | "emit" | "glow" => PbrPart::Emissive,
            "orm" | "arm" => PbrPart::Packed,
            "metallicroughness" | "metalroughness" => PbrPart::Finish,
            "height" | "displacement" | "disp" | "bump" => PbrPart::Unused,
            _ => continue,
        };
        return Some((part, directx));
    }
    None
}

/// The pictures chosen from a folder: for each use, the number of the file
/// (in the list of names given), and what the user should be told.
#[derive(Debug, Default)]
pub struct PbrChoice {
    pub targets: Vec<(PbrTarget, usize)>,
    pub notes: Vec<String>,
}

fn pick_part(
    found: &[(PbrPart, usize, bool)],
    names: &[String],
    part: PbrPart,
    label: &str,
    notes: &mut Vec<String>,
) -> Option<usize> {
    let mut same: Vec<&(PbrPart, usize, bool)> =
        found.iter().filter(|entry| entry.0 == part).collect();
    if same.iter().any(|entry| !entry.2) {
        same.retain(|entry| !entry.2);
    }
    let chosen = **same.first()?;
    if chosen.2 {
        notes.push(format!(
            "'{}' is a DirectX normal map: the bumps may look inverted",
            names[chosen.1]
        ));
    }
    if same.len() > 1 {
        notes.push(format!(
            "Several pictures fit the {label}: used '{}'",
            names[chosen.1]
        ));
    }
    Some(chosen.1)
}

/// Chooses which file of a folder is the colour, the normal map, and so on, from
/// the file names alone. A picture of its own beats a packed one, an OpenGL normal
/// map beats a DirectX one, and files are taken in name order.
pub fn choose_pbr_files(names: &[String]) -> PbrChoice {
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by_key(|&index| names[index].to_lowercase());
    let mut found: Vec<(PbrPart, usize, bool)> = Vec::new();
    let mut unknown: Vec<&str> = Vec::new();
    for &index in &order {
        match pbr_part_of(&names[index]) {
            Some((part, directx)) => found.push((part, index, directx)),
            None => {
                let lower = names[index].to_lowercase();
                if lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
                    unknown.push(&names[index]);
                }
            }
        }
    }
    let mut notes: Vec<String> = Vec::new();
    let colour = pick_part(&found, names, PbrPart::Colour, "colour", &mut notes);
    let normal = pick_part(&found, names, PbrPart::Normal, "normal map", &mut notes);
    let rough = pick_part(&found, names, PbrPart::Roughness, "roughness", &mut notes);
    let metal = pick_part(&found, names, PbrPart::Metalness, "metalness", &mut notes);
    let occlusion = pick_part(&found, names, PbrPart::Occlusion, "occlusion", &mut notes);
    let glow = pick_part(&found, names, PbrPart::Emissive, "emission", &mut notes);
    let packed = pick_part(&found, names, PbrPart::Packed, "packed set", &mut notes);
    let finish = pick_part(&found, names, PbrPart::Finish, "packed finish", &mut notes);
    let mut targets: Vec<(PbrTarget, usize)> = Vec::new();
    let mut add = |target: PbrTarget, file: Option<usize>| {
        if let Some(file) = file {
            targets.push((target, file));
        }
    };
    add(PbrTarget::Colour, colour);
    add(PbrTarget::Normal, normal);
    add(PbrTarget::Roughness, rough.or(finish).or(packed));
    add(PbrTarget::Metalness, metal.or(finish).or(packed));
    add(PbrTarget::Occlusion, occlusion.or(packed));
    add(PbrTarget::Emissive, glow);
    for entry in found.iter().filter(|entry| entry.0 == PbrPart::Unused) {
        notes.push(format!("Not used yet (height maps): {}", names[entry.1]));
    }
    if !unknown.is_empty() {
        let shown: Vec<&str> = unknown.iter().copied().take(3).collect();
        let more = unknown.len() - shown.len();
        let tail = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        notes.push(format!("Not recognised: {}{tail}", shown.join(", ")));
    }
    PbrChoice { targets, notes }
}

/// The sizes of the smaller copies of an image of `width` x `height`: half size
/// (rounded down, at least 1) again and again until 1 x 1. Empty for 1 x 1.
pub fn mip_sizes(width: u32, height: u32) -> Vec<(u32, u32)> {
    let mut sizes = Vec::new();
    let (mut w, mut h) = (width.max(1), height.max(1));
    while w > 1 || h > 1 {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        sizes.push((w, h));
    }
    sizes
}

/// The standard sRGB curve, from a colour value (0 to 1) to linear light.
  pub(crate) fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The standard sRGB curve backwards on a number: linear light to a colour
/// value, both from 0 to 1. A number outside is held inside, and 1 stays 1.
pub(crate) fn linear_to_srgb(v: f32) -> f32 {
    let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    if v >= 1.0 {
        1.0
    } else if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// The standard sRGB curve backwards: linear light (0 to 1) to a colour byte.
fn linear_to_srgb_u8(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let c = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

fn srgb_lut() -> [f32; 256] {
    let mut table = [0.0f32; 256];
    for (index, value) in table.iter_mut().enumerate() {
        *value = srgb_to_linear(index as f32 / 255.0);
    }
    table
}

/// One smaller copy of a picture of numbers: every pixel is the plain average
/// (rounded) of the block of source pixels it covers; an odd side gives the last
/// block three pixels.
fn halve_plain(
    source: &[u8],
    width: u32,
    height: u32,
    next_width: u32,
    next_height: u32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(next_width as usize * next_height as usize * 4);
    for y in 0..next_height {
        let y_start = y * 2;
        let y_end = if y + 1 == next_height { height } else { y_start + 2 };
        for x in 0..next_width {
            let x_start = x * 2;
            let x_end = if x + 1 == next_width { width } else { x_start + 2 };
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for source_y in y_start..y_end {
                for source_x in x_start..x_end {
                    let at = (source_y as usize * width as usize + source_x as usize) * 4;
                    for channel in 0..4 {
                        sum[channel] += source[at + channel] as u32;
                    }
                    count += 1;
                }
            }
            for channel in 0..4 {
                out.push(((sum[channel] + count / 2) / count) as u8);
            }
        }
    }
    out
}

/// One smaller copy: every pixel of it is the average of the block of source
/// pixels it covers. An odd side gives the last block three pixels, so no
/// source pixel is left out.
fn halve(
    source: &[u8],
    width: u32,
    height: u32,
    next_width: u32,
    next_height: u32,
    lut: &[f32; 256],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(next_width as usize * next_height as usize * 4);
    for y in 0..next_height {
        let y_start = y * 2;
        let y_end = if y + 1 == next_height { height } else { y_start + 2 };
        for x in 0..next_width {
            let x_start = x * 2;
            let x_end = if x + 1 == next_width { width } else { x_start + 2 };
            let mut sum = [0.0f32; 4];
            let mut count = 0.0f32;
            for source_y in y_start..y_end {
                for source_x in x_start..x_end {
                    let at = (source_y as usize * width as usize + source_x as usize) * 4;
                    sum[0] += lut[source[at] as usize];
                    sum[1] += lut[source[at + 1] as usize];
                    sum[2] += lut[source[at + 2] as usize];
                    sum[3] += source[at + 3] as f32 / 255.0;
                    count += 1.0;
                }
            }
            out.push(linear_to_srgb_u8(sum[0] / count));
            out.push(linear_to_srgb_u8(sum[1] / count));
            out.push(linear_to_srgb_u8(sum[2] / count));
            out.push((sum[3] / count * 255.0).round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes(width: u32, height: u32, pixels: Vec<u8>) -> Vec<u8> {
        let buffer = image::RgbaImage::from_raw(width, height, pixels).unwrap();
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(buffer)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn a_folders_files_are_matched_to_their_uses_by_name() {
        let names: Vec<String> = [
            "Brick_Color.png",
            "Brick_NormalDX.png",
            "Brick_NormalGL.png",
            "Brick_Roughness.jpg",
            "Brick_AmbientOcclusion.png",
            "Brick_Displacement.png",
            "Brick_Metalness.png",
            "readme.txt",
            "preview.jpg",
        ]
        .iter()
        .map(|name| name.to_string())
        .collect();
        let choice = choose_pbr_files(&names);
        let file = |target: PbrTarget| {
            choice
                .targets
                .iter()
                .find(|(found, _)| *found == target)
                .map(|(_, index)| names[*index].as_str())
        };
        assert_eq!(file(PbrTarget::Colour), Some("Brick_Color.png"));
        assert_eq!(file(PbrTarget::Normal), Some("Brick_NormalGL.png"));
        assert_eq!(file(PbrTarget::Roughness), Some("Brick_Roughness.jpg"));
        assert_eq!(file(PbrTarget::Metalness), Some("Brick_Metalness.png"));
        assert_eq!(file(PbrTarget::Occlusion), Some("Brick_AmbientOcclusion.png"));
        assert_eq!(file(PbrTarget::Emissive), None);
        assert!(choice.notes.iter().any(|note| note.contains("Brick_Displacement")));
        assert!(choice.notes.iter().any(|note| note.contains("preview.jpg")));
        assert!(!choice.notes.iter().any(|note| note.contains("DirectX")));
    }

    #[test]
    fn a_packed_picture_fills_what_has_no_picture_of_its_own() {
        let names: Vec<String> = ["wall_albedo.png", "wall_arm_2k.png"]
            .iter()
            .map(|name| name.to_string())
            .collect();
        let choice = choose_pbr_files(&names);
        assert_eq!(
            choice.targets,
            vec![
                (PbrTarget::Colour, 0),
                (PbrTarget::Roughness, 1),
                (PbrTarget::Metalness, 1),
                (PbrTarget::Occlusion, 1),
            ]
        );
        // A picture of its own wins over the packed one for that use.
        let names: Vec<String> = ["a_orm.png", "a_roughness.png"]
            .iter()
            .map(|name| name.to_string())
            .collect();
        let choice = choose_pbr_files(&names);
        assert!(choice.targets.contains(&(PbrTarget::Roughness, 1)));
        assert!(choice.targets.contains(&(PbrTarget::Metalness, 0)));
        assert!(choice.targets.contains(&(PbrTarget::Occlusion, 0)));
    }

    #[test]
    fn a_directx_normal_map_is_used_alone_with_a_warning_and_a_folder_of_nothing_gives_nothing() {
        let names = vec![String::from("tile_normal_dx.png")];
        let choice = choose_pbr_files(&names);
        assert_eq!(choice.targets, vec![(PbrTarget::Normal, 0)]);
        assert!(choice.notes.iter().any(|note| note.contains("DirectX")));

        let names: Vec<String> = ["notes.txt", "photo.jpg", "model.glb"]
            .iter()
            .map(|name| name.to_string())
            .collect();
        assert!(choose_pbr_files(&names).targets.is_empty());
        assert!(choose_pbr_files(&[]).targets.is_empty());
    }

    #[test]
    fn an_image_file_is_read_from_disk_and_a_missing_one_is_refused() {
        let path = std::env::temp_dir()
            .join(format!("husk_texture_test_{}.png", std::process::id()))
            .to_string_lossy()
            .to_string();
        std::fs::write(&path, png_bytes(2, 2, vec![255; 16])).unwrap();
        let (image, _) = read_image_file(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!((image.width, image.height), (2, 2));
        assert!(image.name.starts_with("husk_texture_test"));
        assert!(read_image_file("no/such/file.png").is_err());
    }

    #[test]
    fn a_picture_stored_as_a_png_reads_back_exactly_and_is_made_only_once() {
        let mut pixels = Vec::new();
        for y in 0..8u8 {
            for x in 0..8u8 {
                pixels.extend_from_slice(&[x * 30, y * 30, (x ^ y) * 20, 255 - x * 5]);
            }
        }
        let image = ImageData::from_rgba("stored", 8, 8, pixels.clone()).unwrap();
        let first = image.png_bytes().unwrap();
        let second = image.png_bytes().unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        let (back, note) = decode_image(&first, "stored").unwrap();
        assert!(note.is_none());
        assert_eq!((back.width, back.height), (8, 8));
        assert_eq!(back.pixels, pixels);
    }

    #[test]
    #[ignore]
    fn saving_a_2048_picture_costs_this_much() {
        // A smooth gradient with a little noise: a fair stand-in for a photo.
        let mut state = 12345u32;
        let mut pixels = Vec::with_capacity(2048 * 2048 * 4);
        for i in 0..(2048u32 * 2048) {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (state >> 28) as u8;
            let x = (i % 2048) as u8;
            let y = (i / 2048 / 8) as u8;
            pixels.extend_from_slice(&[x / 2 + noise, y / 2 + noise, 128 + noise, 255]);
        }
        let image = ImageData::from_rgba("big", 2048, 2048, pixels).unwrap();
        let start = std::time::Instant::now();
        let bytes = image.png_bytes().unwrap();
        println!(
            "Husk: a 2048 x 2048 picture takes {} KB as a PNG and {} ms to make (raw: {} KB)",
            bytes.len() / 1024,
            start.elapsed().as_millis(),
            image.byte_len() / 1024
        );
        let start = std::time::Instant::now();
        let (back, _) = decode_image(&bytes, "big").unwrap();
        println!("Husk: reading it back takes {} ms", start.elapsed().as_millis());
        assert_eq!(back.pixels, image.pixels);
    }

    #[test]
    fn the_shrunk_size_keeps_the_shape_and_never_goes_under_one_pixel() {
        assert_eq!(downscaled_size(4096, 2048, 2048), (2048, 1024));
        assert_eq!(downscaled_size(2048, 2048, 2048), (2048, 2048));
        assert_eq!(downscaled_size(100, 50, 2048), (100, 50));
        assert_eq!(downscaled_size(3000, 1, 2048), (2048, 1));
        assert_eq!(downscaled_size(1, 5000, 2048), (1, 2048));
        assert_eq!(downscaled_size(2100, 10, 2048), (2048, 10));
    }

    #[test]
    fn a_picture_that_is_far_too_big_is_refused_by_its_size_alone() {
        assert!(check_source_size(5000, 5000).is_ok());
        assert!(check_source_size(5001, 5000).is_err());
        assert!(check_source_size(16384, 1).is_ok());
        assert!(check_source_size(16385, 1).is_err());
        assert!(check_source_size(0, 10).is_err());
        assert!(check_source_size(10, 0).is_err());
        assert!(check_source_size(40000, 40000).is_err());
    }

    #[test]
    fn pixels_must_fit_the_size_of_the_image() {
        assert!(ImageData::from_rgba("a", 2, 2, vec![0; 16]).is_ok());
        assert!(ImageData::from_rgba("a", 2, 2, vec![0; 15]).is_err());
        assert!(ImageData::from_rgba("a", 2, 2, vec![0; 20]).is_err());
        assert!(ImageData::from_rgba("a", 0, 2, vec![]).is_err());
        assert!(ImageData::from_rgba("a", 2, 0, vec![]).is_err());
        assert_eq!(ImageData::from_rgba("a", 3, 2, vec![0; 24]).unwrap().byte_len(), 24);
    }

    #[test]
    fn a_small_png_is_read_back_exactly() {
        // Four different pixels: red, green / blue, a half see-through white.
        let pixels = vec![
            255, 0, 0, 255, 0, 255, 0, 255, //
            0, 0, 255, 255, 255, 255, 255, 128,
        ];
        let (image, note) = decode_image(&png_bytes(2, 2, pixels.clone()), "tiny").unwrap();
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(image.pixels, pixels);
        assert_eq!(image.name, "tiny");
        assert!(note.is_none());
    }

    #[test]
    fn a_picture_over_the_size_limit_is_made_smaller_and_says_so() {
        let pixels: Vec<u8> = [10u8, 20, 30, 255].repeat(2100 * 10);
        let (image, note) = decode_image(&png_bytes(2100, 10, pixels), "wide").unwrap();
        assert_eq!((image.width, image.height), (2048, 10));
        assert_eq!(image.pixels.len(), 2048 * 10 * 4);
        assert!(note.is_some());
        // A flat colour stays that colour, give or take rounding.
        for (got, want) in image.pixels[..4].iter().zip([10u8, 20, 30, 255]) {
            assert!((*got as i32 - want as i32).abs() <= 1);
        }
    }

    #[test]
    fn bytes_that_are_not_a_picture_are_refused_with_a_message() {
        assert!(decode_image(b"not a picture at all", "x").is_err());
        assert!(decode_image(&[], "x").is_err());
        // A PNG cut short is refused too.
        let good = png_bytes(2, 2, vec![255; 16]);
        assert!(decode_image(&good[..good.len() / 2], "x").is_err());
    }

    #[test]
    fn a_picture_of_numbers_is_averaged_plainly_and_not_in_linear_light() {
        // Black and white average to the middle, 128, not the 188 colours give.
        let pixels = vec![
            0, 0, 0, 255, 255, 255, 255, 255, //
            0, 0, 0, 255, 255, 255, 255, 255,
        ];
        let image = ImageData::from_rgba("a", 2, 2, pixels).unwrap();
        let levels = image.mip_levels_linear();
        assert_eq!(levels.len(), 1);
        assert_eq!(&levels[0].pixels[..4], &[128, 128, 128, 255]);
        // An odd size leaves no pixel out: 255, 0 and 0 average to 85.
        let row = ImageData::from_rgba(
            "b",
            3,
            1,
            vec![255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255],
        )
        .unwrap();
        assert_eq!(row.mip_levels_linear()[0].pixels[0], 85);
    }

    #[test]
    fn the_smaller_copies_halve_down_to_one_pixel() {
        assert_eq!(mip_sizes(5, 3), vec![(2, 1), (1, 1)]);
        assert_eq!(mip_sizes(4, 4), vec![(2, 2), (1, 1)]);
        assert_eq!(mip_sizes(1, 8), vec![(1, 4), (1, 2), (1, 1)]);
        assert!(mip_sizes(1, 1).is_empty());
        assert_eq!(mip_sizes(2048, 2048).len(), 11);
    }

    #[test]
    fn every_smaller_copy_has_the_right_number_of_pixels() {
        let image = ImageData::from_rgba("a", 5, 3, vec![100; 5 * 3 * 4]).unwrap();
        let levels = image.mip_levels();
        assert_eq!(levels.len(), 2);
        for level in &levels {
            assert_eq!(level.pixels.len(), (level.width * level.height * 4) as usize);
        }
        assert_eq!((levels[0].width, levels[0].height), (2, 1));
        assert_eq!((levels[1].width, levels[1].height), (1, 1));
    }

    #[test]
    fn black_and_white_average_in_linear_light_not_in_colour_values() {
        // Two columns, black and white. Half the light is 188 as a colour
        // value, not 128.
        let pixels = vec![
            0, 0, 0, 255, 255, 255, 255, 255, //
            0, 0, 0, 255, 255, 255, 255, 255,
        ];
        let image = ImageData::from_rgba("a", 2, 2, pixels).unwrap();
        let levels = image.mip_levels();
        assert_eq!(levels.len(), 1);
        let pixel = &levels[0].pixels;
        for channel in 0..3 {
            assert!((187..=188).contains(&pixel[channel]), "{}", pixel[channel]);
        }
        assert_eq!(pixel[3], 255);
    }

    #[test]
    fn an_odd_size_leaves_no_source_pixel_out() {
        // Three pixels in a row, white then two black: a third of the light is
        // about 156 as a colour value. If the last pixel were skipped it would
        // be 188, and if the first were it would be 0.
        let pixels = vec![
            255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255,
        ];
        let image = ImageData::from_rgba("a", 3, 1, pixels).unwrap();
        let levels = image.mip_levels();
        assert_eq!(levels.len(), 1);
        assert!((155..=157).contains(&levels[0].pixels[0]), "{}", levels[0].pixels[0]);
    }
}