//! What the rules say of the standing that a home wants.

use serde::Deserialize;
use std::collections::BTreeMap;

/// A complete profile at one level of culture inheritance.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Component kinds and their shares of full status.
    pub components: Vec<ProfileComponent>,
    /// Full amounts per person, stored as exact numerator/denominator pairs.
    pub full: BTreeMap<String, BTreeMap<String, [i64; 2]>>,
    #[serde(default)]
    /// Sources describing the profile.
    pub sources: Vec<String>,
}

/// The weight of one kind in a culture's status profile.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProfileComponent {
    /// Holding or luxury component key.
    pub kind: String,
    /// Share of full status in per-mille.
    pub share: u16,
}

/// Resolve a complete inherited profile and the wanted level for one population type.
///
/// Culture overrides replace a profile; wanted levels inherit per population type.
#[must_use]
pub fn resolve<'a>(
    profiles: &'a BTreeMap<String, Profile>,
    wanted: &BTreeMap<String, BTreeMap<String, i64>>,
    superculture: &str,
    subgroup: &str,
    culture: &str,
    pop_kind: &str,
) -> Option<(&'a Profile, u16)> {
    let profile = [culture, subgroup, superculture]
        .into_iter()
        .find_map(|key| profiles.get(key))?;
    if profile.full.get(pop_kind).is_none_or(BTreeMap::is_empty) {
        return Some((profile, 0));
    }
    let default = match pop_kind {
        "noble" => 900,
        "peasant" => 50,
        _ => 0,
    };
    let level = [culture, subgroup, superculture]
        .into_iter()
        .find_map(|key| {
            wanted
                .get(key)
                .and_then(|levels| levels.get(pop_kind))
                .copied()
        })
        .unwrap_or(default);
    let level = u16::try_from(level).ok()?;
    (level <= 1000).then_some((profile, level))
}

impl Profile {
    /// Validate an inherited profile with enough context to identify a bad rule.
    pub(crate) fn validate(&self, culture: &str) -> Result<(), String> {
        let mut kinds = std::collections::BTreeSet::new();
        let mut sum = 0_u32;
        for component in &self.components {
            if !matches!(
                component.kind.as_str(),
                "cattle" | "horses" | "land" | "luxuries"
            ) || !kinds.insert(component.kind.as_str())
            {
                return Err(format!(
                    "status_profile.{culture}.{}: unknown or duplicate kind",
                    component.kind
                ));
            }
            sum += u32::from(component.share);
        }
        if sum != 1000 {
            return Err(format!("status_profile.{culture}: shares must sum to 1000"));
        }
        for (kind, amounts) in &self.full {
            for (component, ratio) in amounts {
                if !kinds.contains(component.as_str())
                    || component == "luxuries"
                    || ratio[0] < 0
                    || ratio[1] <= 0
                {
                    return Err(format!(
                        "status_profile.{culture}.{kind}.{component}: invalid full amount"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Check the required amounts on the profile a culture actually inherits.
    pub(crate) fn validate_full(&self, culture: &str) -> Result<(), String> {
        for kind in ["noble", "peasant"] {
            for component in self
                .components
                .iter()
                .map(|part| part.kind.as_str())
                .filter(|part| *part != "luxuries")
            {
                if !self
                    .full
                    .get(kind)
                    .is_some_and(|amounts| amounts.contains_key(component))
                {
                    return Err(format!(
                        "status_profile.{culture}.{kind}.{component}: missing full amount"
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "status_rules_tests.rs"]
mod tests;
