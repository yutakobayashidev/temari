//! Destinations, Subdivisions, and Structures.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// A place in the Library the user accepted as a home for a described kind of Item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    pub name: String,
    pub description: String,
    /// Places one level down inside this Destination (ADR 0011).
    #[serde(rename = "subdivision", default, skip_serializing_if = "Vec::is_empty")]
    pub subdivisions: Vec<Subdivision>,
}

impl Destination {
    /// A Destination without Subdivisions.
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            subdivisions: Vec::new(),
        }
    }

    pub fn subdivision(&self, name: &str) -> Option<&Subdivision> {
        self.subdivisions.iter().find(|s| s.name == name)
    }
}

/// A place inside a Destination, one level deep (ADR 0011). It has no
/// Subdivisions of its own, so the Library never grows past two levels; a
/// nested `subdivision` table is an unknown field and fails to load.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subdivision {
    pub name: String,
    pub description: String,
}

impl Subdivision {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
        }
    }

    /// The Subdivision as a choice for a classifier.
    pub fn as_choice(&self) -> Destination {
        Destination::new(self.name.clone(), self.description.clone())
    }
}

/// The Destinations a user accepted for a Workspace, or a Structure Proposal
/// awaiting acceptance.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Structure {
    #[serde(rename = "destination", default)]
    pub destinations: Vec<Destination>,
}

/// Upper bound on top-level Destinations (ADR 0007).
pub const MAX_DESTINATIONS: usize = 16;

/// The place of a Subdivision, relative to the Library. Destination and
/// Subdivision names never contain '/', so a place names one of them
/// unambiguously.
pub fn place(destination: &str, subdivision: &str) -> String {
    format!("{destination}/{subdivision}")
}

/// Splits a place into its Destination and, for a Subdivision, its name.
pub fn split_place(place: &str) -> (&str, Option<&str>) {
    match place.split_once('/') {
        Some((d, s)) => (d, Some(s)),
        None => (place, None),
    }
}

/// Rejects names that could escape the Library.
pub fn check_name(kind: &str, name: &str) -> Result<()> {
    let n = name.trim();
    if n.is_empty()
        || n == "."
        || n == ".."
        || n.contains('/')
        || n.contains('\0')
        || n.starts_with('.')
    {
        bail!("invalid {kind} name: {name:?}");
    }
    if n != name {
        bail!("{kind} name has surrounding spaces: {name:?}");
    }
    Ok(())
}

/// Rejects invalid and duplicate Subdivisions of one Destination.
pub fn check_subdivisions(destination: &str, subdivisions: &[Subdivision]) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for s in subdivisions {
        check_name("Subdivision", &s.name)?;
        if !seen.insert(s.name.to_lowercase()) {
            bail!(
                "duplicate Subdivision name in {destination:?}: {:?}",
                s.name
            );
        }
        if s.description.trim().is_empty() {
            bail!(
                "Subdivision {:?} in {destination:?} needs a description",
                s.name
            );
        }
    }
    Ok(())
}

impl Structure {
    pub fn from_toml(text: &str) -> Result<Self> {
        let s: Structure = toml::from_str(text)?;
        s.validate()?;
        Ok(s)
    }

    pub fn to_toml(&self) -> Result<String> {
        Ok(toml::to_string_pretty(self)?)
    }

    /// Rejects names that could escape the Library or collide.
    pub fn validate(&self) -> Result<()> {
        if self.destinations.is_empty() {
            bail!("a Structure needs at least one Destination");
        }
        if self.destinations.len() > MAX_DESTINATIONS {
            bail!(
                "a Structure may have at most {MAX_DESTINATIONS} Destinations, found {}",
                self.destinations.len()
            );
        }
        let mut seen = std::collections::HashSet::new();
        for d in &self.destinations {
            check_name("Destination", &d.name)?;
            if !seen.insert(d.name.to_lowercase()) {
                bail!("duplicate Destination name: {:?}", d.name);
            }
            if d.description.trim().is_empty() {
                bail!("Destination {:?} needs a description", d.name);
            }
            check_subdivisions(&d.name, &d.subdivisions)?;
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&Destination> {
        self.destinations.iter().find(|d| d.name == name)
    }

    /// Whether `place` is a Destination or a Subdivision in this Structure.
    pub fn has_place(&self, place: &str) -> bool {
        match split_place(place) {
            (d, None) => self.get(d).is_some(),
            (d, Some(s)) => self.get(d).and_then(|d| d.subdivision(s)).is_some(),
        }
    }

    /// Every place in Structure order: each Destination, then its Subdivisions.
    pub fn places(&self) -> Vec<String> {
        let mut out = Vec::new();
        for d in &self.destinations {
            out.push(d.name.clone());
            out.extend(d.subdivisions.iter().map(|s| place(&d.name, &s.name)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(names: &[&str]) -> Structure {
        Structure {
            destinations: names.iter().map(|n| Destination::new(*n, "d")).collect(),
        }
    }

    #[test]
    fn rejects_names_that_escape_the_library() {
        for bad in ["..", ".", "a/b", "", ".hidden", " pad"] {
            assert!(s(&[bad]).validate().is_err(), "{bad:?}");
        }
        assert!(s(&["写真", "Code"]).validate().is_ok());
        assert!(s(&["A", "a"]).validate().is_err());
    }

    #[test]
    fn round_trips_toml() {
        let st = s(&["写真"]);
        assert_eq!(Structure::from_toml(&st.to_toml().unwrap()).unwrap(), st);
        let mut st = s(&["お金の書類"]);
        st.destinations[0].subdivisions = vec![Subdivision::new("請求書", "請求書の PDF")];
        let text = st.to_toml().unwrap();
        assert!(text.contains("[[destination.subdivision]]"), "{text}");
        assert_eq!(Structure::from_toml(&text).unwrap(), st);
    }

    #[test]
    fn reads_structures_written_before_subdivisions() {
        let st = Structure::from_toml(
            "[[destination]]\nname = \"写真\"\ndescription = \"写真と画像\"\n",
        )
        .unwrap();
        assert!(st.destinations[0].subdivisions.is_empty());
    }

    #[test]
    fn a_subdivision_cannot_have_subdivisions() {
        let text = r#"
[[destination]]
name = "お金の書類"
description = "領収書や請求書"

[[destination.subdivision]]
name = "請求書"
description = "請求書"

[[destination.subdivision.subdivision]]
name = "2026年"
description = "2026年の請求書"
"#;
        let err = Structure::from_toml(text).unwrap_err().to_string();
        assert!(err.contains("subdivision"), "{err}");
    }

    #[test]
    fn checks_subdivision_names_within_their_destination() {
        let with = |subs: &[&str]| {
            let mut st = s(&["お金の書類", "写真"]);
            st.destinations[0].subdivisions =
                subs.iter().map(|n| Subdivision::new(*n, "d")).collect();
            st
        };
        assert!(with(&["請求書", "領収書"]).validate().is_ok());
        assert!(with(&["請求書", "請求書"]).validate().is_err());
        assert!(with(&["Bills", "bills"]).validate().is_err());
        for bad in ["..", "a/b", "", ".hidden"] {
            assert!(with(&[bad]).validate().is_err(), "{bad:?}");
        }
        // The same name may appear in different Destinations.
        let mut st = with(&["2026"]);
        st.destinations[1].subdivisions = vec![Subdivision::new("2026", "d")];
        assert!(st.validate().is_ok());
        let mut st = with(&["請求書"]);
        st.destinations[0].subdivisions[0].description = " ".into();
        assert!(st.validate().is_err());
    }

    #[test]
    fn lists_places_in_structure_order() {
        let mut st = s(&["A", "B"]);
        st.destinations[0].subdivisions = vec![Subdivision::new("x", "d")];
        assert_eq!(st.places(), ["A", "A/x", "B"]);
        assert!(st.has_place("A/x"));
        assert!(!st.has_place("B/x"));
    }
}
