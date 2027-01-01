//! Mapbox Vector Tiles, the parts of the format the base map uses: polygons,
//! and a feature's `CODE`.
//! <https://github.com/mapbox/vector-tile-spec/tree/master/2.1>

/// A protobuf message being read. Anything malformed ends it early.
#[derive(Clone, Copy)]
struct Reader<'a>(&'a [u8]);

enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

impl<'a> Reader<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.0.split_first()?;
            self.0 = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    /// The next field, and its number.
    fn field(&mut self) -> Option<(u64, Field<'a>)> {
        let key = self.varint()?;
        let field = match key & 7 {
            0 => Field::Number(self.varint()?),
            1 => {
                let bytes = self.take(8)?.try_into().ok()?;
                Field::Number(u64::from_le_bytes(bytes))
            }
            2 => {
                let count = usize::try_from(self.varint()?).ok()?;
                Field::Bytes(self.take(count)?)
            }
            5 => {
                let bytes = self.take(4)?.try_into().ok()?;
                Field::Number(u32::from_le_bytes(bytes).into())
            }
            _ => return None,
        };
        Some((key >> 3, field))
    }
}

/// A packed run of varints.
fn numbers(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let mut reader = Reader(bytes);
    std::iter::from_fn(move || reader.varint().map(|n| n as u32))
}

pub type Point = [i32; 2];

pub struct Feature {
    /// The town's code, in the `town` layer.
    pub code: Option<u32>,
    /// Closed rings, without the first point repeated at the end.
    pub rings: Vec<Vec<Point>>,
}

pub struct Layer {
    pub name: String,
    /// The tile's width in the units of its points.
    pub extent: u32,
    pub features: Vec<Feature>,
}

const POLYGON: u64 = 3;

fn geometry(bytes: &[u8]) -> Vec<Vec<Point>> {
    let unzigzag = |n: u32| (n >> 1) as i32 ^ -((n & 1) as i32);
    let mut rings: Vec<Vec<Point>> = Vec::new();
    let mut at = [0i32, 0];
    let mut words = numbers(bytes);
    while let Some(command) = words.next() {
        let (id, count) = (command & 7, command >> 3);
        match id {
            // MoveTo starts a ring, LineTo goes on with it.
            1 | 2 => {
                for _ in 0..count {
                    let (Some(dx), Some(dy)) = (words.next(), words.next()) else {
                        return rings;
                    };
                    at[0] = at[0].wrapping_add(unzigzag(dx));
                    at[1] = at[1].wrapping_add(unzigzag(dy));
                    if id == 1 {
                        rings.push(Vec::new());
                    }
                    if let Some(ring) = rings.last_mut() {
                        ring.push(at);
                    }
                }
            }
            // ClosePath.
            7 => {}
            _ => return rings,
        }
    }
    rings
}

/// A value as a code: the tiles write it as a string or a number.
fn code(value: &[u8]) -> Option<u32> {
    let mut reader = Reader(value);
    while let Some((number, field)) = reader.field() {
        return match (number, field) {
            (1, Field::Bytes(text)) => std::str::from_utf8(text).ok()?.trim().parse().ok(),
            (2, Field::Number(n)) => Some(f32::from_bits(n as u32) as u32),
            (3, Field::Number(n)) => Some(f64::from_bits(n) as u32),
            (4 | 5, Field::Number(n)) => u32::try_from(n).ok(),
            (6, Field::Number(n)) => u32::try_from(n >> 1).ok(),
            _ => continue,
        };
    }
    None
}

fn layer(bytes: &[u8]) -> Layer {
    let (mut name, mut extent) = (String::new(), 4096);
    let (mut features, mut code_key, mut keys) = (Vec::new(), None, 0);
    let mut values = Vec::new();
    let mut reader = Reader(bytes);
    while let Some((number, field)) = reader.field() {
        match (number, field) {
            (1, Field::Bytes(text)) => name = String::from_utf8_lossy(text).into_owned(),
            (2, Field::Bytes(feature)) => features.push(feature),
            (3, Field::Bytes(key)) => {
                if key == b"CODE" {
                    code_key = Some(keys);
                }
                keys += 1;
            }
            (4, Field::Bytes(value)) => values.push(value),
            (5, Field::Number(n)) => extent = n as u32,
            _ => {}
        }
    }

    let read = |bytes: &[u8]| {
        let (mut tags, mut shape, mut kind): (&[u8], &[u8], u64) = (&[], &[], 0);
        let mut reader = Reader(bytes);
        while let Some((number, field)) = reader.field() {
            match (number, field) {
                (2, Field::Bytes(b)) => tags = b,
                (3, Field::Number(n)) => kind = n,
                (4, Field::Bytes(b)) => shape = b,
                _ => {}
            }
        }
        let tags: Vec<u32> = numbers(tags).collect();
        let value = tags
            .chunks_exact(2)
            .find(|pair| Some(pair[0]) == code_key)
            .and_then(|pair| values.get(pair[1] as usize));
        (kind == POLYGON).then(|| Feature {
            code: value.and_then(|v| code(v)),
            rings: geometry(shape),
        })
    };
    Layer {
        features: features.into_iter().filter_map(read).collect(),
        name,
        extent: extent.max(1),
    }
}

pub fn read(tile: &[u8]) -> Vec<Layer> {
    let mut layers = Vec::new();
    let mut reader = Reader(tile);
    while let Some((number, field)) = reader.field() {
        if let (3, Field::Bytes(bytes)) = (number, field) {
            layers.push(layer(bytes));
        }
    }
    layers
}

#[cfg(test)]
pub mod write {
    //! Just enough of a writer to test the reader and what is built on it.

    fn varint(out: &mut Vec<u8>, mut n: u64) {
        while n > 0x7f {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }

    fn bytes(out: &mut Vec<u8>, number: u64, body: &[u8]) {
        varint(out, number << 3 | 2);
        varint(out, body.len() as u64);
        out.extend(body);
    }

    /// A layer of polygons, each with its code and rings.
    pub fn layer(name: &str, features: &[(u32, &[&[[i32; 2]]])]) -> Vec<u8> {
        let mut layer = Vec::new();
        bytes(&mut layer, 1, name.as_bytes());
        bytes(&mut layer, 3, b"NAME");
        bytes(&mut layer, 3, b"CODE");
        for (n, (code, rings)) in features.iter().enumerate() {
            let zigzag = |n: i32| (n << 1 ^ n >> 31) as u32 as u64;
            let mut shape = Vec::new();
            let mut at = [0, 0];
            for ring in *rings {
                for (n, point) in ring.iter().enumerate() {
                    if n < 2 {
                        let count = if n == 0 { 1 } else { ring.len() as u64 - 1 };
                        varint(&mut shape, count << 3 | [1, 2][n]);
                    }
                    varint(&mut shape, zigzag(point[0] - at[0]));
                    varint(&mut shape, zigzag(point[1] - at[1]));
                    at = *point;
                }
                varint(&mut shape, 1 << 3 | 7);
            }
            let mut feature = Vec::new();
            bytes(&mut feature, 2, &[1, n as u8]);
            varint(&mut feature, 3 << 3);
            varint(&mut feature, 3);
            bytes(&mut feature, 4, &shape);
            bytes(&mut layer, 2, &feature);
            let mut value = Vec::new();
            bytes(&mut value, 1, code.to_string().as_bytes());
            bytes(&mut layer, 4, &value);
        }
        varint(&mut layer, 5 << 3);
        varint(&mut layer, 4096);
        let mut tile = Vec::new();
        bytes(&mut tile, 3, &layer);
        tile
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_reads_back() {
        let outer: &[Point] = &[[0, 0], [4096, 0], [4096, 4096], [-80, 4096]];
        let hole: &[Point] = &[[10, 10], [10, 20], [20, 20]];
        let mut tile = write::layer("town", &[(970, &[outer, hole]), (260, &[outer])]);
        tile.extend(write::layer("city", &[(0, &[hole])]));
        let layers = read(&tile);
        assert_eq!(layers.len(), 2);
        assert_eq!((layers[0].name.as_str(), layers[0].extent), ("town", 4096));
        let codes: Vec<_> = layers[0].features.iter().map(|f| f.code).collect();
        assert_eq!(codes, [Some(970), Some(260)]);
        assert_eq!(layers[0].features[0].rings, [outer.to_vec(), hole.to_vec()]);
        assert_eq!(layers[1].name, "city");
    }

    #[test]
    fn a_broken_tile_reads_as_far_as_it_goes() {
        let tile = write::layer("town", &[(970, &[&[[0, 0], [9, 0], [9, 9]]])]);
        for end in 0..tile.len() {
            read(&tile[..end]);
        }
        read(&[0xff; 64]);
        read(b"<html>not a tile</html>");
    }
}
