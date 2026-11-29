//! Destinations and Structures.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// A place in the Library the user accepted as a home for a described kind of Item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    pub name: String,
    pub description: String,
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
            let n = d.name.trim();
            if n.is_empty()
                || n == "."
                || n == ".."
                || n.contains('/')
                || n.contains('\0')
                || n.starts_with('.')
            {
                bail!("invalid Destination name: {:?}", d.name);
            }
            if n != d.name {
                bail!("Destination name has surrounding spaces: {:?}", d.name);
            }
            if !seen.insert(n.to_lowercase()) {
                bail!("duplicate Destination name: {:?}", d.name);
            }
            if d.description.trim().is_empty() {
                bail!("Destination {:?} needs a description", d.name);
            }
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&Destination> {
        self.destinations.iter().find(|d| d.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(names: &[&str]) -> Structure {
        Structure {
            destinations: names
                .iter()
                .map(|n| Destination {
                    name: n.to_string(),
                    description: "d".into(),
                })
                .collect(),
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
    }
}
