//! The built-in catalogs of coarse Destinations (ADR 0007) and of their
//! Subdivisions (ADR 0011).

use crate::structure::{Destination, Subdivision};

const JA: &str = include_str!("../../../catalog/ja.json");
const JA_SUBDIVISIONS: &str = include_str!("../../../catalog/ja-subdivisions.json");

/// Splits catalog text into a name and a description. The text before the
/// first ": " is the name shown in the Library; the whole text is the description.
fn entry(text: &str) -> (String, String) {
    let text = text.trim();
    let name = text.split_once(": ").map_or(text, |(n, _)| n);
    (name.to_string(), text.to_string())
}

fn entries() -> Vec<(String, Destination)> {
    let map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(JA).expect("catalog/ja.json is valid JSON");
    map.into_iter()
        .map(|(key, v)| {
            let (name, description) = entry(v.as_str().expect("catalog values are strings"));
            (key, Destination::new(name, description))
        })
        .collect()
}

/// Catalog entries as Destinations.
pub fn japanese() -> Vec<Destination> {
    entries().into_iter().map(|(_, d)| d).collect()
}

/// Second-level catalog entries for the built-in Destination named
/// `destination`. Empty if no catalog entry has that name, as after the user
/// renamed it or wrote it by hand.
pub fn japanese_subdivisions(destination: &str) -> Vec<Subdivision> {
    let Some((key, _)) = entries().into_iter().find(|(_, d)| d.name == destination) else {
        return Vec::new();
    };
    let map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(JA_SUBDIVISIONS).expect("catalog/ja-subdivisions.json is valid JSON");
    map.get(&key)
        .and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .map(|v| {
                    let (name, description) =
                        entry(v.as_str().expect("subdivision entries are strings"));
                    Subdivision::new(name, description)
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use crate::structure::{Structure, check_subdivisions};

    #[test]
    fn catalog_is_coarse_and_valid() {
        let destinations = super::japanese();
        assert!((10..=16).contains(&destinations.len()));
        Structure { destinations }.validate().unwrap();
    }

    #[test]
    fn every_destination_has_valid_subdivision_candidates() {
        let map: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(super::JA_SUBDIVISIONS).unwrap();
        let keys: Vec<String> = super::entries().into_iter().map(|(k, _)| k).collect();
        assert_eq!(map.len(), keys.len());
        assert!(keys.iter().all(|k| map.contains_key(k)));
        for d in super::japanese() {
            let subs = super::japanese_subdivisions(&d.name);
            assert!(subs.len() >= 2, "{}", d.name);
            check_subdivisions(&d.name, &subs).unwrap();
        }
        assert!(super::japanese_subdivisions("自作の分類先").is_empty());
    }
}
