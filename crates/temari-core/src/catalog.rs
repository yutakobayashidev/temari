//! The built-in catalog of coarse Destinations (ADR 0007).

use crate::structure::Destination;

const JA: &str = include_str!("../../../catalog/ja.json");

/// Catalog entries as Destinations. The text before the first ": " is the
/// name shown in the Library; the whole text is the description.
pub fn japanese() -> Vec<Destination> {
    let map: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(JA).expect("catalog/ja.json is valid JSON");
    map.values()
        .map(|v| {
            let text = v.as_str().expect("catalog values are strings").trim();
            let name = text.split_once(": ").map_or(text, |(n, _)| n);
            Destination {
                name: name.to_string(),
                description: text.to_string(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::structure::Structure;

    #[test]
    fn catalog_is_coarse_and_valid() {
        let destinations = super::japanese();
        assert!((10..=16).contains(&destinations.len()));
        Structure { destinations }.validate().unwrap();
    }
}
