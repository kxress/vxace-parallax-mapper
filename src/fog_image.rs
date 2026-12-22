// An image the map view draws, such as a fog from Graphics/Fogs or a
// sprite of tiles, with one copy per map view zoom.

use std::path::Path;
use std::sync::OnceLock;

/// Pixels as premultiplied BGRA, packed as 0xAARRGGBB to match a 32-bit DIB.
pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u32>,
}

pub struct FogImage {
    /// Index 0 is the image at 1:1, then 1:2, 1:4 and 1:8.
    zooms: [OnceLock<Pixels>; 4],
}

impl FogImage {
    pub fn load(path: &Path) -> Result<FogImage, String> {
        Ok(FogImage::new(Pixels::load(path)?))
    }

    pub fn new(pixels: Pixels) -> FogImage {
        let image = FogImage { zooms: Default::default() };
        let _ = image.zooms[0].set(pixels);
        image
    }

    /// The image scaled by 1 / 2^zoom, averaging each square of pixels.
    pub fn at_zoom(&self, zoom: usize) -> &Pixels {
        self.zooms[zoom].get_or_init(|| shrink(self.zooms[0].get().unwrap(), 1 << zoom))
    }
}

impl Pixels {
    /// A transparent image.
    pub fn new(width: usize, height: usize) -> Pixels {
        Pixels { width, height, data: vec![0; width * height] }
    }

    pub fn load(path: &Path) -> Result<Pixels, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; reader.output_buffer_size()];
        let frame = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let (width, height) = (frame.width as usize, frame.height as usize);
        let channels = frame.color_type.samples();
        let data = buf[..frame.buffer_size()]
            .chunks_exact(channels)
            .map(|p| {
                let (r, g, b, a) = match p.len() {
                    1 => (p[0], p[0], p[0], 255),
                    2 => (p[0], p[0], p[0], p[1]),
                    3 => (p[0], p[1], p[2], 255),
                    _ => (p[0], p[1], p[2], p[3]),
                };
                pack(mul(r, a), mul(g, a), mul(b, a), a)
            })
            .collect();
        Ok(Pixels { width, height, data })
    }

    /// Writes the image as an RGBA PNG.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        let mut rgba = Vec::with_capacity(self.data.len() * 4);
        for &p in &self.data {
            let a = (p >> 24) as u8;
            let channel = |shift: u32| {
                let c = (p >> shift) as u8 as u32;
                if a == 0 {
                    0
                } else {
                    ((c * 255 + a as u32 / 2) / a as u32).min(255) as u8
                }
            };
            rgba.extend([channel(16), channel(8), channel(0), a]);
        }
        writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())
    }

    /// The color at (`x`, `y`), between the pixels around it. The middle of
    /// the first pixel is at 0.5.
    pub fn sample(&self, x: f32, y: f32) -> u32 {
        let (x, y) = ((x - 0.5).clamp(0.0, (self.width - 1) as f32), (y - 0.5).clamp(0.0, (self.height - 1) as f32));
        let (left, top) = (x as usize, y as usize);
        let (right, bottom) = ((left + 1).min(self.width - 1), (top + 1).min(self.height - 1));
        let (fx, fy) = (((x - left as f32) * 256.0) as u32, ((y - top as f32) * 256.0) as u32);
        let at = |x: usize, y: usize| self.data[y * self.width + x];
        let (a, b, c, d) = (at(left, top), at(right, top), at(left, bottom), at(right, bottom));
        // Two channels at a time, each with 16 bits to grow in.
        let mix = |shift: u32| {
            let part = |p: u32| p >> shift & 0xff_00ff;
            let upper = (part(a) * (256 - fx) + part(b) * fx) >> 8 & 0xff_00ff;
            let lower = (part(c) * (256 - fx) + part(d) * fx) >> 8 & 0xff_00ff;
            (upper * (256 - fy) + lower * fy) >> 8 & 0xff_00ff
        };
        mix(0) | mix(8) << 8
    }

    /// Draws the `width` by `height` pixels of `src` at (`src_x`, `src_y`)
    /// over this image at (`x`, `y`), clipped to both images.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, x: i64, y: i64, src: &Pixels, src_x: usize, src_y: usize, width: usize, height: usize) {
        for row in 0..height as i64 {
            let (dy, sy) = (y + row, src_y as i64 + row);
            if dy < 0 || dy >= self.height as i64 || sy >= src.height as i64 {
                continue;
            }
            for col in 0..width as i64 {
                let (dx, sx) = (x + col, src_x as i64 + col);
                if dx < 0 || dx >= self.width as i64 || sx >= src.width as i64 {
                    continue;
                }
                let s = src.data[sy as usize * src.width + sx as usize];
                let d = &mut self.data[dy as usize * self.width + dx as usize];
                *d = over(*d, s);
            }
        }
    }
}

/// Premultiplied `src` over `dst`.
pub fn over(dst: u32, src: u32) -> u32 {
    let alpha = (src >> 24) as u8;
    if alpha == 255 {
        return src;
    }
    if alpha == 0 {
        return dst;
    }
    let mut out = 0;
    for shift in [0, 8, 16, 24] {
        let v = ((src >> shift) as u8).saturating_add(mul((dst >> shift) as u8, 255 - alpha));
        out |= (v as u32) << shift;
    }
    out
}

/// The image `factor` times smaller, averaging each square of pixels.
pub fn shrink(src: &Pixels, factor: usize) -> Pixels {
    let width = src.width.div_ceil(factor);
    let height = src.height.div_ceil(factor);
    let mut data = Vec::with_capacity(width * height);
    for y in 0..height {
        let rows = y * factor..((y + 1) * factor).min(src.height);
        for x in 0..width {
            let cols = x * factor..((x + 1) * factor).min(src.width);
            let mut sum = [0u32; 4];
            for sy in rows.clone() {
                for &p in &src.data[sy * src.width + cols.start..sy * src.width + cols.end] {
                    for (i, s) in sum.iter_mut().enumerate() {
                        *s += (p >> (8 * i)) & 0xff;
                    }
                }
            }
            let n = (rows.len() * cols.len()) as u32;
            let avg = |i: usize| ((sum[i] + n / 2) / n) as u8;
            data.push(pack(avg(2), avg(1), avg(0), avg(3)));
        }
    }
    Pixels { width, height, data }
}

pub fn pack(r: u8, g: u8, b: u8, a: u8) -> u32 {
    (a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// x * y / 255, rounded.
pub fn mul(x: u8, y: u8) -> u8 {
    let t = x as u32 * y as u32 + 128;
    ((t + (t >> 8)) >> 8) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn over_keeps_opaque_pixels_and_mixes_half_transparent_ones() {
        assert_eq!(over(0xff00_00ff, 0xffff_0000), 0xffff_0000);
        assert_eq!(over(0xff00_00ff, 0), 0xff00_00ff);
        // Half transparent red, premultiplied, over opaque blue.
        assert_eq!(over(0xff00_00ff, 0x8080_0000), 0xff80_007f);
    }

    #[test]
    fn draw_clips_to_the_target() {
        let mut target = Pixels::new(4, 4);
        let src = Pixels { width: 2, height: 2, data: vec![0xffff_ffff; 4] };
        target.draw(3, -1, &src, 0, 0, 2, 2);
        let lit: Vec<usize> = (0..16).filter(|&i| target.data[i] != 0).collect();
        assert_eq!(lit, [3]);
    }

    #[test]
    fn saved_png_loads_back_the_same() {
        let path = std::env::temp_dir().join(format!("vxace-parallax-mapper-test-{}.png", std::process::id()));
        let image = Pixels { width: 2, height: 1, data: vec![0xff10_2030, 0x8040_0000] };
        image.save(&path).unwrap();
        let loaded = Pixels::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!((loaded.width, loaded.height), (2, 1));
        assert_eq!(loaded.data, image.data);
    }
}
