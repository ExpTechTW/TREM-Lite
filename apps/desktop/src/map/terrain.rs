//! The relief: a terrain tile (Mapbox Terrain-RGB) as a picture of its light
//! and shadow, laid over the base map. The arithmetic is MapLibre's hillshade
//! ("standard", with the style's direction and exaggeration), worked out for
//! each pixel here, off the drawing thread, instead of in a shader.

use std::f32::consts::PI;

use super::camera;

/// The light comes from the north-north-west, degrees clockwise from north.
const DIRECTION: f32 = 335.0;
const EXAGGERATION: f32 = 0.3;

/// A square picture in premultiplied RGBA.
pub struct Picture {
    pub size: u32,
    pub pixels: Vec<u8>,
}

/// The heights in a tile, in metres, and its width.
fn heights(png: &[u8]) -> Result<(usize, Vec<f32>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let size = reader.output_buffer_size().ok_or("too large")?;
    let mut buffer = vec![0; size];
    let info = reader.next_frame(&mut buffer).map_err(|e| e.to_string())?;
    let channels = info.color_type.samples();
    if channels < 3 || info.width != info.height || info.width < 2 {
        return Err(format!(
            "{:?} {}×{}",
            info.color_type, info.width, info.height
        ));
    }
    let height = |p: &[u8]| {
        let [r, g, b] = [p[0], p[1], p[2]].map(f32::from);
        r * 6553.6 + g * 25.6 + b * 0.1 - 10_000.0
    };
    let pixels = buffer[..info.buffer_size()].chunks_exact(channels);
    Ok((info.width as usize, pixels.map(height).collect()))
}

/// The tile's relief. `z` and `y` are the tile's own.
pub fn shade(png: &[u8], z: u32, y: u32) -> Result<Picture, String> {
    let (size, heights) = heights(png)?;
    // One more pixel on every side, carrying on the slope at the edge, so that
    // neighbouring tiles meet without a seam.
    let wide = size + 2;
    let mut padded = vec![0.0f32; wide * wide];
    for row in 0..size {
        let line = &heights[row * size..][..size];
        let out = &mut padded[(row + 1) * wide..][..wide];
        out[1..=size].copy_from_slice(line);
        out[0] = 2.0 * line[0] - line[1];
        out[size + 1] = 2.0 * line[size - 1] - line[size - 2];
    }
    for x in 0..wide {
        let at = |row: usize| padded[row * wide + x];
        let (top, bottom) = (2.0 * at(1) - at(2), 2.0 * at(size) - at(size - 1));
        padded[x] = top;
        padded[(size + 1) * wide + x] = bottom;
    }

    // Slopes are exaggerated at low zooms, where they would barely show.
    let zoom = z as f32;
    let factor = match zoom {
        z if z < 2.0 => 0.4,
        z if z < 4.5 => 0.35,
        _ => 0.3,
    };
    let exaggeration = (zoom - 15.0).min(0.0) * factor;
    let scale = size as f32 / (exaggeration + (28.2562 - zoom)).exp2();

    let azimuth = DIRECTION.to_radians() + PI;
    let base = 1.875 - EXAGGERATION * 1.75;
    let most = 0.5 * PI;
    let steepest = base.powf(most) - 1.0;
    let strength = EXAGGERATION * 2.0;

    let mut pixels = Vec::with_capacity(size * size * 4);
    for row in 0..size {
        let world = (f64::from(y) + (row as f64 + 0.5) / size as f64) / f64::from(z).exp2();
        let mercator = camera::latitude(world).to_radians().cos() as f32;
        let [above, here, below] = [0, 1, 2].map(|n| &padded[(row + n) * wide..][..wide]);
        for x in 1..=size {
            let (a, b, c) = (above[x - 1], above[x], above[x + 1]);
            let (d, f) = (here[x - 1], here[x + 1]);
            let (g, h, i) = (below[x - 1], below[x], below[x + 1]);
            let slope = |v: f32| (v * scale).clamp(-4.0, 4.0) / mercator;
            let dx = slope((c + f + f + i) - (a + d + d + g));
            let dy = slope((g + h + h + i) - (a + b + b + c));

            let steep = (0.625 * dx.hypot(dy)).atan();
            let aspect = if dx != 0.0 {
                dy.atan2(-dx)
            } else {
                most * if dy > 0.0 { 1.0 } else { -1.0 }
            };
            let steep = (base.powf(steep) - 1.0) / steepest * most;
            // Black for what the slope darkens by itself, then from black to
            // white by how it faces the light.
            let accent = (1.0 - steep.cos()) * strength;
            let light = (((aspect + azimuth) / PI + 0.5).rem_euclid(2.0) - 1.0).abs();
            let alpha = steep.sin() * strength;
            let white = light * alpha;
            let alpha = accent * (1.0 - alpha) + alpha;
            let byte = |v: f32| (v * 255.0 + 0.5) as u8;
            pixels.extend([byte(white), byte(white), byte(white), byte(alpha)]);
        }
    }
    Ok(Picture {
        size: size as u32,
        pixels,
    })
}

#[cfg(test)]
pub mod write {
    /// A terrain tile of these heights.
    pub fn tile(size: u32, height: impl Fn(u32, u32) -> f64) -> Vec<u8> {
        let mut pixels = Vec::new();
        for y in 0..size {
            for x in 0..size {
                let n = ((height(x, y) + 10_000.0) * 10.0) as u32;
                pixels.extend([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
            }
        }
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, size, size);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_ground_has_no_relief() {
        let picture = shade(&write::tile(16, |_, _| 120.0), 9, 220).unwrap();
        assert_eq!(picture.size, 16);
        assert!(picture.pixels.iter().all(|&p| p == 0));
    }

    #[test]
    fn a_slope_facing_the_light_is_lit_and_its_back_is_dark() {
        // A ridge that runs across: the light is from the north, the top.
        let ridge = |_: u32, y: u32| 9_000.0 - 1_100.0 * (f64::from(y) - 7.5).abs();
        let picture = shade(&write::tile(16, ridge), 9, 220).unwrap();
        let pixel = |x: usize, y: usize| &picture.pixels[(y * 16 + x) * 4..][..4];
        let (north, south) = (pixel(8, 3), pixel(8, 12));
        assert!(north[0] > 40 && south[0] < 10, "{north:?} {south:?}");
        assert!(south[3] > 40);
        // The edge is lit like the slope it is part of.
        assert_eq!(pixel(8, 0), pixel(8, 3));
        assert_eq!(pixel(0, 3), north);
    }

    #[test]
    fn what_is_no_terrain_tile_is_an_error() {
        assert!(shade(b"<html>", 9, 220).is_err());
    }
}
