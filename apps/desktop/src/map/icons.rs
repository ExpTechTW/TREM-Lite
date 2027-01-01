//! The map's icons, drawn by tool/data/draw-map-icons.mjs: one square picture
//! under another.

/// An intensity level, 0–9, in a circle: a station, a town of a report.
pub fn circle(level: u8) -> usize {
    level.min(9).into()
}

/// An intensity level, 0–9, in a square: a town of a shake report.
pub fn square(level: u8) -> usize {
    10 + usize::from(level.min(9))
}

/// A long-period class, 1–4.
pub fn lpgm(level: u8) -> usize {
    19 + usize::from(level.clamp(1, 4))
}

/// An epicentre, or with `number` 1–4 one of several.
pub fn cross(number: usize) -> usize {
    24 + number.min(4)
}

const COUNT: u32 = 29;

/// Every picture's width, how many there are, and their premultiplied pixels.
pub fn pictures() -> Result<(u32, u32, Vec<u8>), String> {
    let png = include_bytes!("../../assets/map/icons.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .map_err(|e| e.to_string())?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("too large")?];
    let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
    if info.color_type != png::ColorType::Rgba || info.height != info.width * COUNT {
        return Err(format!("icons.png is {}×{}", info.width, info.height));
    }
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for part in &mut pixel[..3] {
            *part = ((u16::from(*part) * alpha + 127) / 255) as u8;
        }
    }
    Ok((info.width, COUNT, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_its_picture() {
        let (width, count, pixels) = pictures().unwrap();
        assert_eq!(pixels.len() as u32, width * width * 4 * count);
        let icons = [
            circle(9),
            square(0),
            square(9),
            lpgm(1),
            lpgm(4),
            cross(0),
            cross(9),
        ];
        assert_eq!(icons, [9, 10, 19, 20, 23, 24, 28]);
        assert!(icons.iter().all(|&i| (i as u32) < count));
        // The middle of the squares, in their levels' colours.
        let pixel = |icon: usize, x: usize, y: usize| {
            let at = ((icon * width as usize + y) * width as usize + x) * 4;
            [pixels[at], pixels[at + 1], pixels[at + 2]]
        };
        assert_eq!(pixel(square(4), 20, 20), [0xff, 0xc8, 0x00]);
        assert_eq!(pixel(lpgm(4), 20, 20), [0xa5, 0x00, 0x21]);
    }
}
