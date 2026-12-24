//! Natural Earth's two files read into what the tiles need: per region a
//! level, an id, a name and its polygons. The GeoJSON is parsed straight
//! into these structs, so the hundred properties a feature carries that
//! nobody here reads are skipped as they stream past and never kept.

use std::collections::BTreeMap;

use basable_maps::RegionLevel;
use serde::Deserialize;

use crate::BoxError;

/// A longitude and a latitude, in degrees.
pub type Position = [f64; 2];
/// A closed line; whether the file repeats its first position at the end
/// does not matter here.
pub type Ring = Vec<Position>;
/// The outline first, then the holes.
pub type Polygon = Vec<Ring>;

#[derive(Deserialize)]
struct Collection<P> {
    features: Vec<Feature<P>>,
}

#[derive(Deserialize)]
struct Feature<P> {
    properties: P,
    geometry: Option<Geometry>,
}

// A point or a line in these files would be a file we do not know: the
// parse fails on it instead of dropping it.
#[derive(Deserialize)]
#[serde(tag = "type", content = "coordinates")]
enum Geometry {
    Polygon(Polygon),
    MultiPolygon(Vec<Polygon>),
}

impl Geometry {
    fn polygons(self) -> Vec<Polygon> {
        match self {
            Geometry::Polygon(polygon) => vec![polygon],
            Geometry::MultiPolygon(polygons) => polygons,
        }
    }
}

#[derive(Deserialize)]
struct CountryProperties {
    #[serde(rename = "ADM0_A3")]
    adm0_a3: String,
    #[serde(rename = "ISO_A2_EH")]
    iso_a2_eh: Option<String>,
    #[serde(rename = "NAME")]
    name: Option<String>,
}

#[derive(Deserialize)]
struct ProvinceProperties {
    adm1_code: String,
    iso_3166_2: Option<String>,
    adm0_a3: String,
    name: Option<String>,
    name_en: Option<String>,
    admin: Option<String>,
}

/// One feature of either file.
pub struct Region {
    pub level: RegionLevel,
    /// What a look picks a region by. Not unique: Natural Earth draws a
    /// country's far-off dependencies, and some provinces' parts, as
    /// features of their own under the one ISO code, and a pick of that
    /// code means all of them.
    pub id: String,
    pub name: String,
    /// A province's country, by the country's `id`.
    pub country: Option<String>,
    pub polygons: Vec<Polygon>,
}

/// The countries: `ne_10m_admin_0_countries.geojson`. Beside them, the
/// id each country got by its `ADM0_A3`, which is how the provinces file
/// names a country.
pub fn countries(json: &[u8]) -> Result<(Vec<Region>, BTreeMap<String, String>), BoxError> {
    let collection: Collection<CountryProperties> = serde_json::from_slice(json)?;
    let mut regions = Vec::with_capacity(collection.features.len());
    let mut ids = BTreeMap::new();
    for feature in collection.features {
        let p = feature.properties;
        // ISO_A2_EH is Natural Earth's ISO code with its own gaps filled
        // (France and Norway have none in ISO_A2); where there is no code
        // at all (Somaliland, N. Cyprus, a glacier) it says -99 and the
        // three letters Natural Earth itself uses stand in.
        let id = match p.iso_a2_eh {
            Some(code) if is_country_code(&code) => code,
            _ => p.adm0_a3.clone(),
        };
        ids.insert(p.adm0_a3.clone(), id.clone());
        let Some(geometry) = feature.geometry else { continue };
        regions.push(Region {
            level: RegionLevel::Country,
            name: p.name.unwrap_or_else(|| p.adm0_a3.clone()),
            id,
            country: None,
            polygons: geometry.polygons(),
        });
    }
    if regions.is_empty() {
        return Err("the countries file holds no country".into());
    }
    Ok((regions, ids))
}

/// The provinces: `ne_10m_admin_1_states_provinces.geojson`, each with
/// its country's id from `country_ids`.
pub fn provinces(json: &[u8], country_ids: &BTreeMap<String, String>) -> Result<Vec<Region>, BoxError> {
    let collection: Collection<ProvinceProperties> = serde_json::from_slice(json)?;
    let mut regions = Vec::with_capacity(collection.features.len());
    for feature in collection.features {
        let p = feature.properties;
        let Some(geometry) = feature.geometry else { continue };
        // Where ISO 3166-2 has no code Natural Earth makes one up and
        // marks it (`XK-X01~`, `-99-X16~`); its own `adm1_code` is the
        // honest name for those.
        let id = match p.iso_3166_2 {
            Some(code) if is_subdivision_code(&code) => code,
            _ => p.adm1_code,
        };
        // A handful of leftovers have no name of their own: the country's.
        let name = [p.name, p.name_en, p.admin].into_iter().flatten().find(|n| !n.is_empty()).unwrap_or_default();
        let country = country_ids.get(&p.adm0_a3).cloned().unwrap_or(p.adm0_a3);
        regions.push(Region { level: RegionLevel::Region, id, name, country: Some(country), polygons: geometry.polygons() });
    }
    if regions.is_empty() {
        return Err("the provinces file holds no province".into());
    }
    Ok(regions)
}

/// Two capital letters: an ISO 3166-1 alpha-2 code, or shaped like one.
fn is_country_code(code: &str) -> bool {
    code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())
}

/// `NL-NH`, `US-CA`, `GB-ENG`: a country code, a hyphen, one to three
/// letters or digits.
fn is_subdivision_code(code: &str) -> bool {
    match code.split_once('-') {
        Some((country, part)) => {
            is_country_code(country) && (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTRIES: &str = r#"{"type":"FeatureCollection","name":"x","features":[
      {"type":"Feature","properties":{"ADM0_A3":"NLD","ISO_A2":"NL","ISO_A2_EH":"NL","NAME":"Netherlands","POP_EST":17332850.0,"NOTE":null},
       "geometry":{"type":"MultiPolygon","coordinates":[[[[4,52],[5,52],[5,53],[4,52]]],[[[6,53],[7,53],[7,54],[6,53]],[[6.5,53.2],[6.6,53.2],[6.6,53.3],[6.5,53.2]]]]}},
      {"type":"Feature","properties":{"ADM0_A3":"SOL","ISO_A2":"-99","ISO_A2_EH":"-99","NAME":"Somaliland"},
       "geometry":{"type":"Polygon","coordinates":[[[44,9],[45,9],[45,10],[44,9]]]}},
      {"type":"Feature","properties":{"ADM0_A3":"ATC","ISO_A2_EH":"AU","NAME":"Ashmore and Cartier Is."},"geometry":null}
    ]}"#;

    const PROVINCES: &str = r#"{"type":"FeatureCollection","features":[
      {"type":"Feature","properties":{"adm1_code":"NLD-3486","iso_3166_2":"NL-NH","adm0_a3":"NLD","name":"Noord-Holland","name_en":"North Holland","admin":"Netherlands"},
       "geometry":{"type":"Polygon","coordinates":[[[4,52],[5,52],[5,53],[4,52]]]}},
      {"type":"Feature","properties":{"adm1_code":"SOL+00?","iso_3166_2":"-99-X11~","adm0_a3":"SOL","name":null,"name_en":null,"admin":"Somaliland"},
       "geometry":{"type":"Polygon","coordinates":[[[44,9],[45,9],[45,10],[44,9]]]}},
      {"type":"Feature","properties":{"adm1_code":"KOS-5889","iso_3166_2":"XK-X02~","adm0_a3":"KOS","name":"Dečani","name_en":null,"admin":"Kosovo"},
       "geometry":{"type":"Polygon","coordinates":[[[20,42],[21,42],[21,43],[20,42]]]}}
    ]}"#;

    #[test]
    fn a_country_is_named_by_its_iso_code_or_natural_earths_own() {
        let (countries, ids) = countries(COUNTRIES.as_bytes()).unwrap();
        // The one without a geometry is no region, but its code is known.
        assert_eq!(countries.len(), 2);
        assert_eq!((countries[0].id.as_str(), countries[0].name.as_str()), ("NL", "Netherlands"));
        assert_eq!(countries[0].polygons.len(), 2);
        assert_eq!(countries[0].polygons[1].len(), 2, "the second polygon has a hole");
        assert_eq!(countries[1].id, "SOL");
        assert_eq!(ids["NLD"], "NL");
        assert_eq!(ids["ATC"], "AU");
    }

    #[test]
    fn a_province_is_named_by_its_iso_code_or_natural_earths_own() {
        let (_, ids) = countries(COUNTRIES.as_bytes()).unwrap();
        let provinces = provinces(PROVINCES.as_bytes(), &ids).unwrap();
        assert_eq!((provinces[0].id.as_str(), provinces[0].name.as_str()), ("NL-NH", "Noord-Holland"));
        assert_eq!(provinces[0].country.as_deref(), Some("NL"));
        // A made-up code is not used, and a missing name is the country's.
        assert_eq!((provinces[1].id.as_str(), provinces[1].name.as_str()), ("SOL+00?", "Somaliland"));
        assert_eq!(provinces[1].country.as_deref(), Some("SOL"));
        // A country the countries file does not have keeps its three letters.
        assert_eq!((provinces[2].id.as_str(), provinces[2].country.as_deref()), ("KOS-5889", Some("KOS")));
    }

    #[test]
    fn the_codes_are_told_from_the_placeholders() {
        assert!(is_country_code("NL"));
        assert!(!is_country_code("-99"));
        assert!(!is_country_code("nl"));
        assert!(is_subdivision_code("NL-NH"));
        assert!(is_subdivision_code("GB-ENG"));
        assert!(is_subdivision_code("FR-75"));
        assert!(!is_subdivision_code("XK-X02~"));
        assert!(!is_subdivision_code("-99-X16~"));
        assert!(!is_subdivision_code("NL-"));
        assert!(!is_subdivision_code("NLNH"));
    }

    #[test]
    fn a_file_of_lines_is_refused() {
        let lines = r#"{"features":[{"properties":{"ADM0_A3":"NLD"},"geometry":{"type":"LineString","coordinates":[[4,52],[5,52]]}}]}"#;
        assert!(countries(lines.as_bytes()).is_err());
    }
}
