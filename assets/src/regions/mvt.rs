//! A Mapbox Vector Tile written by hand: one layer of polygons with string
//! and integer properties is all the regions need, and that much of the
//! format is a page of protobuf (specification 2.1). No generated code and
//! no dependency: the wire format is varints and length-prefixed bytes.
//!
//! The caller hands rings already wound the way the format asks: an
//! outline clockwise as drawn with y pointing down (a positive area by the
//! surveyor's formula), each of its holes the other way, an outline
//! followed by its own holes.

use std::collections::HashMap;

/// A point in tile units: 0 to the layer's extent across the tile, and a
/// little outside it for the buffer.
pub type Point = [i32; 2];

/// A property's value. An integer goes out as `int_value`, the field the
/// basemap's own tiles use for theirs, so a reader of those reads these.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Value {
    Text(String),
    Integer(i64),
}

/// One layer being filled, and with it the tile: the regions' tiles hold
/// one layer each.
pub struct Layer {
    name: String,
    extent: u32,
    keys: Vec<String>,
    key_numbers: HashMap<String, u32>,
    values: Vec<Value>,
    value_numbers: HashMap<Value, u32>,
    /// The features so far, each already a length-prefixed field of the layer.
    features: Vec<u8>,
    count: usize,
}

// The wire types of the fields written here.
const VARINT: u32 = 0;
const BYTES: u32 = 2;

// Geometry commands: the id in the low three bits, the count above.
const MOVE_TO: u32 = 1;
const LINE_TO: u32 = 2;
const CLOSE_PATH: u32 = 7;

/// The geometry type of a polygon feature.
const POLYGON: u64 = 3;

impl Layer {
    pub fn new(name: &str, extent: u32) -> Layer {
        Layer {
            name: name.to_owned(),
            extent,
            keys: Vec::new(),
            key_numbers: HashMap::new(),
            values: Vec::new(),
            value_numbers: HashMap::new(),
            features: Vec::new(),
            count: 0,
        }
    }

    /// How many features the layer holds; a tile with none is not written.
    pub fn feature_count(&self) -> usize {
        self.count
    }

    /// A polygon feature: its properties and its rings, in order. A ring
    /// is at least three points and is not closed by repeating the first.
    pub fn polygon(&mut self, properties: &[(&str, Value)], rings: &[Vec<Point>]) {
        let mut tags = Vec::with_capacity(properties.len() * 2);
        for (key, value) in properties {
            varint(&mut tags, u64::from(self.key(key)));
            varint(&mut tags, u64::from(self.value(value)));
        }
        let mut geometry = Vec::new();
        // The cursor runs on from ring to ring: every point is a step from
        // the one before it, across the whole feature.
        let mut cursor = [0i32, 0i32];
        for ring in rings {
            let Some((first, rest)) = ring.split_first() else { continue };
            command(&mut geometry, MOVE_TO, 1);
            step(&mut geometry, &mut cursor, *first);
            command(&mut geometry, LINE_TO, rest.len() as u32);
            for point in rest {
                step(&mut geometry, &mut cursor, *point);
            }
            command(&mut geometry, CLOSE_PATH, 1);
        }
        let mut feature = Vec::with_capacity(tags.len() + geometry.len() + 8);
        bytes_field(&mut feature, 2, &tags);
        varint_field(&mut feature, 3, POLYGON);
        bytes_field(&mut feature, 4, &geometry);
        bytes_field(&mut self.features, 2, &feature);
        self.count += 1;
    }

    /// The tile: this one layer, uncompressed.
    pub fn into_tile(self) -> Vec<u8> {
        let mut layer = Vec::with_capacity(self.features.len() + 256);
        bytes_field(&mut layer, 1, self.name.as_bytes());
        layer.extend_from_slice(&self.features);
        for key in &self.keys {
            bytes_field(&mut layer, 3, key.as_bytes());
        }
        for value in &self.values {
            let mut message = Vec::new();
            match value {
                Value::Text(text) => bytes_field(&mut message, 1, text.as_bytes()),
                // A negative int64 is its two's complement as a varint.
                Value::Integer(number) => varint_field(&mut message, 4, *number as u64),
            }
            bytes_field(&mut layer, 4, &message);
        }
        varint_field(&mut layer, 5, u64::from(self.extent));
        // The version of the specification: 2, which makes the winding rule binding.
        varint_field(&mut layer, 15, 2);
        let mut tile = Vec::with_capacity(layer.len() + 8);
        bytes_field(&mut tile, 3, &layer);
        tile
    }

    // A key's number in the layer's table, added on first use. The tables
    // fill in the order the features come, so the same features give the
    // same bytes.
    fn key(&mut self, key: &str) -> u32 {
        if let Some(number) = self.key_numbers.get(key) {
            return *number;
        }
        let number = self.keys.len() as u32;
        self.keys.push(key.to_owned());
        self.key_numbers.insert(key.to_owned(), number);
        number
    }

    fn value(&mut self, value: &Value) -> u32 {
        if let Some(number) = self.value_numbers.get(value) {
            return *number;
        }
        let number = self.values.len() as u32;
        self.values.push(value.clone());
        self.value_numbers.insert(value.clone(), number);
        number
    }
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn varint_field(out: &mut Vec<u8>, field: u32, value: u64) {
    varint(out, u64::from(field << 3 | VARINT));
    varint(out, value);
}

fn bytes_field(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    varint(out, u64::from(field << 3 | BYTES));
    varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn command(out: &mut Vec<u8>, id: u32, count: u32) {
    varint(out, u64::from(count << 3 | id));
}

// One point as the step from the cursor to it, each axis zigzag-encoded
// so a small step either way is a small number.
fn step(out: &mut Vec<u8>, cursor: &mut Point, to: Point) {
    for axis in 0..2 {
        let delta = to[axis] - cursor[axis];
        varint(out, u64::from(((delta << 1) ^ (delta >> 31)) as u32));
    }
    *cursor = to;
}

/// Twice the area a ring encloses, by the surveyor's formula, in the
/// tile's own axes (y down): positive for an outline as the format wants
/// it, negative for a hole.
pub fn area2(ring: &[Point]) -> i64 {
    let mut sum = 0i64;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        sum += i64::from(a[0]) * i64::from(b[1]) - i64::from(b[0]) * i64::from(a[1]);
    }
    sum
}

/// The reader the tests check the writer with: enough of the format to
/// get back what `Layer` put in, written from the specification and not
/// from the writer, so a mistake in one is not repeated in the other.
#[cfg(test)]
pub mod read {
    use std::collections::BTreeMap;

    use super::{Point, Value};

    #[derive(Debug, PartialEq)]
    pub struct Feature {
        pub properties: BTreeMap<String, Value>,
        pub rings: Vec<Vec<Point>>,
    }

    impl Feature {
        pub fn text(&self, key: &str) -> &str {
            match self.properties.get(key) {
                Some(Value::Text(text)) => text,
                other => panic!("{key} is {other:?}, not text"),
            }
        }

        pub fn integer(&self, key: &str) -> i64 {
            match self.properties.get(key) {
                Some(Value::Integer(number)) => *number,
                other => panic!("{key} is {other:?}, not an integer"),
            }
        }
    }

    #[derive(Debug, PartialEq)]
    pub struct Layer {
        pub name: String,
        pub extent: u32,
        pub version: u32,
        pub features: Vec<Feature>,
    }

    struct Fields<'a> {
        bytes: &'a [u8],
    }

    enum Field<'a> {
        Varint(u64),
        Bytes(&'a [u8]),
    }

    impl<'a> Fields<'a> {
        fn varint(&mut self) -> u64 {
            let mut value = 0u64;
            let mut shift = 0;
            loop {
                let (byte, rest) = self.bytes.split_first().expect("a varint ends inside the message");
                self.bytes = rest;
                value |= u64::from(byte & 0x7f) << shift;
                if byte & 0x80 == 0 {
                    return value;
                }
                shift += 7;
            }
        }
    }

    impl<'a> Iterator for Fields<'a> {
        type Item = (u32, Field<'a>);

        fn next(&mut self) -> Option<(u32, Field<'a>)> {
            if self.bytes.is_empty() {
                return None;
            }
            let key = self.varint();
            let field = (key >> 3) as u32;
            match key & 7 {
                0 => Some((field, Field::Varint(self.varint()))),
                2 => {
                    let length = self.varint() as usize;
                    let (bytes, rest) = self.bytes.split_at(length);
                    self.bytes = rest;
                    Some((field, Field::Bytes(bytes)))
                }
                wire => panic!("wire type {wire} is not one the writer uses"),
            }
        }
    }

    fn packed(bytes: &[u8]) -> Vec<u32> {
        let mut fields = Fields { bytes };
        let mut out = Vec::new();
        while !fields.bytes.is_empty() {
            out.push(fields.varint() as u32);
        }
        out
    }

    fn rings(geometry: &[u32]) -> Vec<Vec<Point>> {
        let mut rings = Vec::new();
        let mut cursor = [0i32, 0i32];
        let mut at = 0;
        while at < geometry.len() {
            let (id, count) = (geometry[at] & 7, geometry[at] >> 3);
            at += 1;
            match id {
                1 | 2 => {
                    for _ in 0..count {
                        for axis in 0..2 {
                            let value = geometry[at + axis];
                            cursor[axis] += ((value >> 1) as i32) ^ -((value & 1) as i32);
                        }
                        at += 2;
                        if id == 1 {
                            rings.push(Vec::new());
                        }
                        rings.last_mut().expect("a line starts with a move").push(cursor);
                    }
                }
                7 => assert_eq!(count, 1, "a path is closed once"),
                other => panic!("command {other} unknown"),
            }
        }
        rings
    }

    /// The layers of an uncompressed tile.
    pub fn tile(bytes: &[u8]) -> Vec<Layer> {
        let mut layers = Vec::new();
        for (field, value) in (Fields { bytes }) {
            let (3, Field::Bytes(layer)) = (field, value) else { panic!("a tile holds layers only") };
            let mut name = String::new();
            let mut extent = 4096;
            let mut version = 1;
            let mut keys = Vec::new();
            let mut values = Vec::new();
            let mut features = Vec::new();
            for (field, value) in (Fields { bytes: layer }) {
                match (field, value) {
                    (1, Field::Bytes(b)) => name = String::from_utf8(b.to_vec()).unwrap(),
                    (2, Field::Bytes(b)) => features.push(b),
                    (3, Field::Bytes(b)) => keys.push(String::from_utf8(b.to_vec()).unwrap()),
                    (4, Field::Bytes(b)) => {
                        let (field, value) = (Fields { bytes: b }).next().expect("a value has one field");
                        values.push(match (field, value) {
                            (1, Field::Bytes(text)) => Value::Text(String::from_utf8(text.to_vec()).unwrap()),
                            (4, Field::Varint(number)) => Value::Integer(number as i64),
                            (field, _) => panic!("value field {field} is not one the writer uses"),
                        });
                    }
                    (5, Field::Varint(v)) => extent = v as u32,
                    (15, Field::Varint(v)) => version = v as u32,
                    (field, _) => panic!("layer field {field} unknown"),
                }
            }
            let features = features
                .into_iter()
                .map(|feature| {
                    let mut properties = BTreeMap::new();
                    let mut geometry = Vec::new();
                    for (field, value) in (Fields { bytes: feature }) {
                        match (field, value) {
                            (2, Field::Bytes(b)) => {
                                for pair in packed(b).chunks(2) {
                                    properties.insert(keys[pair[0] as usize].clone(), values[pair[1] as usize].clone());
                                }
                            }
                            (3, Field::Varint(kind)) => assert_eq!(kind, 3, "every feature is a polygon"),
                            (4, Field::Bytes(b)) => geometry = packed(b),
                            (field, _) => panic!("feature field {field} unknown"),
                        }
                    }
                    Feature { properties, rings: rings(&geometry) }
                })
                .collect();
            layers.push(Layer { name, extent, version, features });
        }
        layers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_specifications_example_polygon_is_its_bytes() {
        // Section 4.3.5.3 of the specification: one ring, (3,6) (8,12) (20,34).
        let mut layer = Layer::new("x", 4096);
        layer.polygon(&[], &[vec![[3, 6], [8, 12], [20, 34]]]);
        let tile = read::tile(&layer.into_tile());
        assert_eq!(tile[0].features[0].rings, [vec![[3, 6], [8, 12], [20, 34]]]);
        let mut geometry = Vec::new();
        let mut cursor = [0, 0];
        command(&mut geometry, MOVE_TO, 1);
        step(&mut geometry, &mut cursor, [3, 6]);
        command(&mut geometry, LINE_TO, 2);
        step(&mut geometry, &mut cursor, [8, 12]);
        step(&mut geometry, &mut cursor, [20, 34]);
        command(&mut geometry, CLOSE_PATH, 1);
        assert_eq!(geometry, [9, 6, 12, 18, 10, 12, 24, 44, 15]);
    }

    #[test]
    fn a_layer_reads_back_as_it_was_written() {
        let mut layer = Layer::new("regions", 4096);
        let outline = vec![[0, 0], [100, 0], [100, 100], [0, 100]];
        let hole = vec![[20, 20], [20, 40], [40, 40], [40, 20]];
        let island = vec![[-64, 4000], [4160, 4000], [4160, 4160], [-64, 4160]];
        layer.polygon(
            &[("level", Value::Text("country".into())), ("id", Value::Text("NL".into())), ("name", Value::Text("Nederland é".into())), ("color", Value::Integer(3))],
            &[outline.clone(), hole.clone(), island.clone()],
        );
        layer.polygon(
            &[("level", Value::Text("country".into())), ("id", Value::Text("BE".into())), ("name", Value::Text("België".into())), ("color", Value::Integer(300))],
            std::slice::from_ref(&outline),
        );
        assert_eq!(layer.feature_count(), 2);
        let bytes = layer.into_tile();
        let layers = read::tile(&bytes);
        assert_eq!(layers.len(), 1);
        let layer = &layers[0];
        assert_eq!((layer.name.as_str(), layer.extent, layer.version), ("regions", 4096, 2));
        assert_eq!(layer.features.len(), 2);
        assert_eq!(layer.features[0].rings, [outline.clone(), hole, island]);
        assert_eq!(layer.features[0].text("id"), "NL");
        assert_eq!(layer.features[0].text("name"), "Nederland é");
        assert_eq!(layer.features[0].integer("color"), 3);
        assert_eq!(layer.features[1].rings, [outline]);
        assert_eq!(layer.features[1].integer("color"), 300);
        // "level" and "country" are stored once and shared: the second
        // feature adds its id, its name and its number, nothing else.
        let count = |needle: &[u8]| bytes.windows(needle.len()).filter(|w| *w == needle).count();
        assert_eq!(count(b"country"), 1);
        assert_eq!(count(b"level"), 1);
    }

    #[test]
    fn an_outline_is_positive_and_a_hole_negative() {
        // Right, down, left with y down: clockwise as drawn.
        assert_eq!(area2(&[[0, 0], [10, 0], [10, 10], [0, 10]]), 200);
        assert_eq!(area2(&[[0, 0], [0, 10], [10, 10], [10, 0]]), -200);
        assert_eq!(area2(&[[0, 0], [5, 5], [10, 10]]), 0);
    }

    #[test]
    fn a_negative_step_and_a_negative_number_survive() {
        let mut layer = Layer::new("x", 4096);
        layer.polygon(&[("n", Value::Integer(-7))], &[vec![[-64, -64], [4160, -64], [-64, 4160]]]);
        let tile = read::tile(&layer.into_tile());
        assert_eq!(tile[0].features[0].rings, [vec![[-64, -64], [4160, -64], [-64, 4160]]]);
        assert_eq!(tile[0].features[0].integer("n"), -7);
    }
}
