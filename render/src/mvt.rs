//! Mapbox Vector Tiles, read by hand: the format is five small messages,
//! and a reader of its own keeps a protobuf code generator out of the
//! build. A tile is decoded once into its layers; a feature keeps its
//! geometry as the tile's own command integers and replays them when it is
//! drawn, so nothing is copied that is not shown.
//!
//! [`Builder`] writes the same format. The tests build their tiles with
//! it, and so may anyone who needs a tile that is not on a server.

use std::collections::HashMap;

/// What a feature's geometry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Point,
    Line,
    Polygon,
}

impl Kind {
    /// The name the style's `geometry-type` expression gives it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Point => "Point",
            Kind::Line => "LineString",
            Kind::Polygon => "Polygon",
        }
    }
}

/// A property's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(f64),
    Bool(bool),
}

/// One feature: its kind, its properties as indices into the layer's keys
/// and values, and its geometry as the tile's command integers.
#[derive(Clone, Debug)]
pub struct Feature {
    pub kind: Kind,
    tags: Vec<u32>,
    geometry: Vec<u32>,
}

/// One layer of a tile.
#[derive(Clone, Debug)]
pub struct Layer {
    pub name: String,
    /// The side of the tile in the layer's own units, 4096 as a rule.
    pub extent: u32,
    keys: Vec<String>,
    values: Vec<Value>,
    pub features: Vec<Feature>,
}

/// A decoded tile: the layers somebody asked for.
#[derive(Clone, Debug, Default)]
pub struct Tile {
    pub layers: Vec<Layer>,
}

impl Tile {
    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.name == name)
    }
}

impl Layer {
    /// A feature's property by name.
    pub fn property<'a>(&'a self, feature: &Feature, name: &str) -> Option<&'a Value> {
        feature.tags.as_chunks::<2>().0.iter().find_map(|pair| {
            let key = self.keys.get(pair[0] as usize)?;
            if key == name { self.values.get(pair[1] as usize) } else { None }
        })
    }

    /// Every property of a feature, for a person looking at a tile.
    pub fn properties<'a>(&'a self, feature: &Feature) -> Vec<(&'a str, &'a Value)> {
        feature
            .tags
            .as_chunks::<2>()
            .0
            .iter()
            .filter_map(|pair| Some((self.keys.get(pair[0] as usize)?.as_str(), self.values.get(pair[1] as usize)?)))
            .collect()
    }
}

impl Feature {
    /// The geometry as parts: a point feature's parts are single points, a
    /// line's are its lines, a polygon's are its rings (the first point is
    /// not repeated at the end). Coordinates are in the layer's units, and
    /// may lie outside 0 to the extent, in the tile's buffer.
    pub fn parts(&self, mut part: impl FnMut(&[(i32, i32)])) {
        let mut points: Vec<(i32, i32)> = Vec::new();
        let (mut x, mut y) = (0i32, 0i32);
        let mut i = 0;
        while i < self.geometry.len() {
            let command = self.geometry[i] & 7;
            let count = (self.geometry[i] >> 3) as usize;
            i += 1;
            match command {
                // MoveTo: a new part, or for points one part each.
                1 => {
                    for _ in 0..count {
                        if i + 1 >= self.geometry.len() {
                            return;
                        }
                        if !points.is_empty() {
                            part(&points);
                            points.clear();
                        }
                        x = x.wrapping_add(unzigzag(self.geometry[i]));
                        y = y.wrapping_add(unzigzag(self.geometry[i + 1]));
                        i += 2;
                        points.push((x, y));
                    }
                }
                // LineTo.
                2 => {
                    for _ in 0..count {
                        if i + 1 >= self.geometry.len() {
                            return;
                        }
                        x = x.wrapping_add(unzigzag(self.geometry[i]));
                        y = y.wrapping_add(unzigzag(self.geometry[i + 1]));
                        i += 2;
                        points.push((x, y));
                    }
                }
                // ClosePath: the ring is done; the pen stays where it is.
                7 => {
                    if !points.is_empty() {
                        part(&points);
                        points.clear();
                    }
                }
                _ => return,
            }
        }
        if !points.is_empty() {
            part(&points);
        }
    }
}

fn unzigzag(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

fn zigzag(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

/// Decodes a tile (decompressed), keeping the layers `wanted` says yes to.
pub fn decode(bytes: &[u8], wanted: impl Fn(&str) -> bool) -> Result<Tile, String> {
    let mut tile = Tile::default();
    let mut r = Reader::new(bytes);
    while let Some((field, wire)) = r.tag()? {
        if field == 3 && wire == 2 {
            let body = r.bytes()?;
            if let Some(layer) = decode_layer(body, &wanted)? {
                tile.layers.push(layer);
            }
        } else {
            r.skip(wire)?;
        }
    }
    Ok(tile)
}

fn decode_layer(bytes: &[u8], wanted: &impl Fn(&str) -> bool) -> Result<Option<Layer>, String> {
    // The name comes first in every writer, but the format does not say it
    // must: find it before deciding whether the rest is worth reading.
    let mut name = None;
    let mut r = Reader::new(bytes);
    while let Some((field, wire)) = r.tag()? {
        if field == 1 && wire == 2 {
            name = Some(r.text()?);
            break;
        }
        r.skip(wire)?;
    }
    let name = name.ok_or("a layer without a name")?;
    if !wanted(&name) {
        return Ok(None);
    }
    let mut layer = Layer { name, extent: 4096, keys: Vec::new(), values: Vec::new(), features: Vec::new() };
    let mut r = Reader::new(bytes);
    while let Some((field, wire)) = r.tag()? {
        match (field, wire) {
            (2, 2) => layer.features.extend(decode_feature(r.bytes()?)?),
            (3, 2) => layer.keys.push(r.text()?),
            (4, 2) => layer.values.push(decode_value(r.bytes()?)?),
            (5, 0) => layer.extent = r.varint()? as u32,
            _ => r.skip(wire)?,
        }
    }
    if layer.extent == 0 {
        return Err(format!("layer {} has no extent", layer.name));
    }
    Ok(Some(layer))
}

fn decode_feature(bytes: &[u8]) -> Result<Option<Feature>, String> {
    let mut kind = None;
    let mut tags = Vec::new();
    let mut geometry = Vec::new();
    let mut r = Reader::new(bytes);
    while let Some((field, wire)) = r.tag()? {
        match (field, wire) {
            (2, 2) => tags = r.packed()?,
            (2, 0) => tags.push(r.varint()? as u32),
            (3, 0) => {
                kind = match r.varint()? {
                    1 => Some(Kind::Point),
                    2 => Some(Kind::Line),
                    3 => Some(Kind::Polygon),
                    _ => None,
                }
            }
            (4, 2) => geometry = r.packed()?,
            (4, 0) => geometry.push(r.varint()? as u32),
            _ => r.skip(wire)?,
        }
    }
    // A feature of unknown geometry is skipped, as the specification asks.
    Ok(kind.map(|kind| Feature { kind, tags, geometry }))
}

fn decode_value(bytes: &[u8]) -> Result<Value, String> {
    let mut value = Value::Text(String::new());
    let mut r = Reader::new(bytes);
    while let Some((field, wire)) = r.tag()? {
        match (field, wire) {
            (1, 2) => value = Value::Text(r.text()?),
            (2, 5) => value = Value::Number(f32::from_le_bytes(r.fixed::<4>()?) as f64),
            (3, 1) => value = Value::Number(f64::from_le_bytes(r.fixed::<8>()?)),
            (4, 0) => value = Value::Number(r.varint()? as i64 as f64),
            (5, 0) => value = Value::Number(r.varint()? as f64),
            (6, 0) => {
                let v = r.varint()?;
                value = Value::Number(((v >> 1) as i64 ^ -((v & 1) as i64)) as f64);
            }
            (7, 0) => value = Value::Bool(r.varint()? != 0),
            _ => r.skip(wire)?,
        }
    }
    Ok(value)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0 }
    }

    fn tag(&mut self) -> Result<Option<(u32, u8)>, String> {
        if self.at >= self.bytes.len() {
            return Ok(None);
        }
        let v = self.varint()?;
        Ok(Some(((v >> 3) as u32, (v & 7) as u8)))
    }

    fn varint(&mut self) -> Result<u64, String> {
        let mut out = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *self.bytes.get(self.at).ok_or("cut short inside a number")?;
            self.at += 1;
            out |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Ok(out);
            }
        }
        Err("a number longer than ten bytes".into())
    }

    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let len = self.varint()? as usize;
        let end = self.at.checked_add(len).filter(|end| *end <= self.bytes.len()).ok_or("cut short inside a field")?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn text(&mut self) -> Result<String, String> {
        Ok(String::from_utf8_lossy(self.bytes()?).into_owned())
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let end = self.at + N;
        let slice = self.bytes.get(self.at..end).ok_or("cut short inside a fixed number")?;
        self.at = end;
        Ok(slice.try_into().expect("the slice is N long"))
    }

    fn packed(&mut self) -> Result<Vec<u32>, String> {
        let mut inner = Reader::new(self.bytes()?);
        let mut out = Vec::with_capacity(inner.bytes.len());
        while inner.at < inner.bytes.len() {
            out.push(inner.varint()? as u32);
        }
        Ok(out)
    }

    fn skip(&mut self, wire: u8) -> Result<(), String> {
        match wire {
            0 => {
                self.varint()?;
            }
            1 => {
                self.fixed::<8>()?;
            }
            2 => {
                self.bytes()?;
            }
            5 => {
                self.fixed::<4>()?;
            }
            other => return Err(format!("wire type {other}")),
        }
        Ok(())
    }
}

/// Writes a tile: layers, each with features given as parts in the layer's
/// units. For fixtures and for whoever makes tiles of their own.
#[derive(Default)]
pub struct Builder {
    layers: Vec<LayerBuilder>,
}

struct LayerBuilder {
    name: String,
    extent: u32,
    keys: Vec<String>,
    key_index: HashMap<String, u32>,
    values: Vec<Value>,
    features: Vec<Vec<u8>>,
}

impl Builder {
    pub fn new() -> Builder {
        Builder::default()
    }

    /// Adds a feature to a layer (made on first use, extent 4096). A
    /// polygon's rings are given without the closing point; the exterior
    /// runs clockwise on the screen (y down) and a hole the other way.
    pub fn feature(&mut self, layer: &str, kind: Kind, properties: &[(&str, Value)], parts: &[Vec<(i32, i32)>]) -> &mut Builder {
        let index = match self.layers.iter().position(|l| l.name == layer) {
            Some(i) => i,
            None => {
                self.layers.push(LayerBuilder {
                    name: layer.to_owned(),
                    extent: 4096,
                    keys: Vec::new(),
                    key_index: HashMap::new(),
                    values: Vec::new(),
                    features: Vec::new(),
                });
                self.layers.len() - 1
            }
        };
        let l = &mut self.layers[index];
        let mut tags = Vec::new();
        for (key, value) in properties {
            let k = match l.key_index.get(*key) {
                Some(k) => *k,
                None => {
                    l.keys.push((*key).to_owned());
                    l.key_index.insert((*key).to_owned(), l.keys.len() as u32 - 1);
                    l.keys.len() as u32 - 1
                }
            };
            let v = match l.values.iter().position(|v| v == value) {
                Some(v) => v as u32,
                None => {
                    l.values.push(value.clone());
                    l.values.len() as u32 - 1
                }
            };
            tags.push(k);
            tags.push(v);
        }
        let mut geometry = Vec::new();
        let (mut x, mut y) = (0i32, 0i32);
        for part in parts {
            let Some(first) = part.first() else { continue };
            geometry.push(1 | (1 << 3));
            geometry.push(zigzag(first.0 - x));
            geometry.push(zigzag(first.1 - y));
            (x, y) = *first;
            if part.len() > 1 {
                geometry.push(2 | ((part.len() as u32 - 1) << 3));
                for p in &part[1..] {
                    geometry.push(zigzag(p.0 - x));
                    geometry.push(zigzag(p.1 - y));
                    (x, y) = *p;
                }
            }
            if kind == Kind::Polygon {
                geometry.push(7 | (1 << 3));
            }
        }
        let mut f = Vec::new();
        put_packed(&mut f, 2, &tags);
        put_varint_field(&mut f, 3, match kind {
            Kind::Point => 1,
            Kind::Line => 2,
            Kind::Polygon => 3,
        });
        put_packed(&mut f, 4, &geometry);
        l.features.push(f);
        self
    }

    /// The tile's bytes, not compressed.
    pub fn build(&self) -> Vec<u8> {
        let mut tile = Vec::new();
        for l in &self.layers {
            let mut body = Vec::new();
            put_varint_field(&mut body, 15, 2);
            put_bytes(&mut body, 1, l.name.as_bytes());
            for f in &l.features {
                put_bytes(&mut body, 2, f);
            }
            for k in &l.keys {
                put_bytes(&mut body, 3, k.as_bytes());
            }
            for v in &l.values {
                let mut value = Vec::new();
                match v {
                    Value::Text(s) => put_bytes(&mut value, 1, s.as_bytes()),
                    Value::Number(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => {
                        // A whole number travels as a signed integer.
                        let i = *n as i64;
                        put_varint_field(&mut value, 6, ((i << 1) ^ (i >> 63)) as u64);
                    }
                    Value::Number(n) => {
                        put_tag(&mut value, 3, 1);
                        value.extend_from_slice(&n.to_le_bytes());
                    }
                    Value::Bool(b) => put_varint_field(&mut value, 7, *b as u64),
                }
                put_bytes(&mut body, 4, &value);
            }
            put_varint_field(&mut body, 5, l.extent as u64);
            put_bytes(&mut tile, 3, &body);
        }
        tile
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_tag(out: &mut Vec<u8>, field: u32, wire: u8) {
    put_varint(out, ((field as u64) << 3) | wire as u64);
}

fn put_varint_field(out: &mut Vec<u8>, field: u32, v: u64) {
    put_tag(out, field, 0);
    put_varint(out, v);
}

fn put_bytes(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    put_tag(out, field, 2);
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn put_packed(out: &mut Vec<u8>, field: u32, values: &[u32]) {
    let mut body = Vec::with_capacity(values.len() * 2);
    for v in values {
        put_varint(&mut body, *v as u64);
    }
    put_bytes(out, field, &body);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(feature: &Feature) -> Vec<Vec<(i32, i32)>> {
        let mut out = Vec::new();
        feature.parts(|p| out.push(p.to_vec()));
        out
    }

    #[test]
    fn a_tile_written_is_the_tile_read() {
        let mut b = Builder::new();
        b.feature(
            "water",
            Kind::Polygon,
            &[("kind", Value::Text("lake".into())), ("area", Value::Number(12.5))],
            &[vec![(0, 0), (100, 0), (100, 100), (0, 100)], vec![(20, 20), (20, 40), (40, 40), (40, 20)]],
        );
        b.feature("roads", Kind::Line, &[("kind", Value::Text("highway".into())), ("is_tunnel", Value::Bool(true))], &[vec![(-64, 5), (10, 5), (4200, 900)]]);
        b.feature("places", Kind::Point, &[("name", Value::Text("Zürich".into())), ("population_rank", Value::Number(11.0))], &[vec![(2048, 2048)]]);
        b.feature("places", Kind::Point, &[("name", Value::Text("Two".into())), ("n", Value::Number(-3.0))], &[vec![(1, 2)], vec![(3, 4)]]);
        let tile = decode(&b.build(), |_| true).unwrap();
        assert_eq!(tile.layers.len(), 3);

        let water = tile.layer("water").unwrap();
        assert_eq!(water.extent, 4096);
        let lake = &water.features[0];
        assert_eq!(lake.kind, Kind::Polygon);
        assert_eq!(water.property(lake, "kind"), Some(&Value::Text("lake".into())));
        assert_eq!(water.property(lake, "area"), Some(&Value::Number(12.5)));
        assert_eq!(water.property(lake, "nothing"), None);
        assert_eq!(parts(lake), [vec![(0, 0), (100, 0), (100, 100), (0, 100)], vec![(20, 20), (20, 40), (40, 40), (40, 20)]]);

        let roads = tile.layer("roads").unwrap();
        assert_eq!(roads.property(&roads.features[0], "is_tunnel"), Some(&Value::Bool(true)));
        assert_eq!(parts(&roads.features[0]), [vec![(-64, 5), (10, 5), (4200, 900)]]);

        let places = tile.layer("places").unwrap();
        assert_eq!(places.property(&places.features[0], "population_rank"), Some(&Value::Number(11.0)));
        assert_eq!(places.property(&places.features[1], "n"), Some(&Value::Number(-3.0)));
        assert_eq!(parts(&places.features[1]), [vec![(1, 2)], vec![(3, 4)]]);
        assert_eq!(places.properties(&places.features[0]).len(), 2);
    }

    #[test]
    fn only_the_layers_asked_for_are_kept() {
        let mut b = Builder::new();
        b.feature("water", Kind::Point, &[], &[vec![(1, 1)]]);
        b.feature("roads", Kind::Point, &[], &[vec![(1, 1)]]);
        let tile = decode(&b.build(), |name| name == "roads").unwrap();
        assert_eq!(tile.layers.len(), 1);
        assert!(tile.layer("water").is_none());
    }

    #[test]
    fn bytes_that_are_not_a_tile_are_refused() {
        assert!(decode(b"tile 3/1/2", |_| true).is_err());
        assert!(decode(&[0x1a, 0x05, 0x0a], |_| true).is_err());
        // Nothing at all is a tile with no layers.
        assert!(decode(&[], |_| true).unwrap().layers.is_empty());
    }
}
