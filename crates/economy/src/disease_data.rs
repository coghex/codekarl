//! Authored infectious-disease starting values.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// Ordered disease rules and named seasonal profiles.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Diseases {
    /// Annual clinical onset among two-copy adults, in millionths, men then women.
    #[serde(default = "default_haemochromatosis_onset")]
    pub haemochromatosis_onset_ppm_year: [u32; 2],
    /// Work penalty for clinical haemochromatosis, per thousand.
    #[serde(default = "default_haemochromatosis_work_penalty")]
    pub haemochromatosis_work_penalty_pm: u16,
    /// Seasonal multipliers by month.
    pub seasons: BTreeMap<String, Season>,
    /// Diseases in stable table order.
    pub disease: Vec<Disease>,
    /// Environmental conditions, in stable table order.
    #[serde(default)]
    pub environmental: Vec<Environmental>,
}

const fn default_haemochromatosis_onset() -> [u32; 2] {
    [6000, 600]
}

const fn default_haemochromatosis_work_penalty() -> u16 {
    300
}

/// One environmental condition's annual rates and its exposure rule.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Environmental {
    /// Shared cause key.
    pub id: String,
    /// Onset per million people a year, infant through elder.
    pub onset_ppm_year: [u32; 4],
    /// Deaths per thousand affected people a year.
    pub death_pm_year: u16,
    /// Disability per thousand affected adults a year.
    pub disability_pm_year: u16,
    /// Work penalty per thousand.
    pub work_penalty_pm: u16,
    /// Exposure rule: hearth cancer, hearth smoke, heavy work, or one of the diet diseases (CK-459 §4).
    pub exposure: String,
}

/// One seasonal profile, January through December, in permille.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Season {
    /// Monthly factors.
    pub months: [u16; 12],
}

/// One disease's start values, with disabled people using adult entries.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Disease {
    /// Shared death-cause key.
    pub id: String,
    /// Initial infected shares per million, infant through elder.
    pub start_infected_ppm: [u32; 4],
    /// Initial immune shares in permille, infant through elder.
    pub start_immune_pm: [u16; 4],
    /// The 768 Ireland regional introduction in permille, before local noise.
    pub ireland_introduction_pm: u16,
    /// Reproduction number in thousandths.
    pub r0_milli: u32,
    /// Mean duration in thousandths of a day.
    pub duration_days_milli: u32,
    /// Fatal share of exits, infant, child, adult and elder, in permille.
    pub fatal_pm: [u16; 4],
    /// Female fatal share multiplier in permille.
    pub women_factor_pm: u16,
    /// Immune-state kind: lifelong, none, waning or plague.
    pub immunity: String,
    /// Waning duration, zero for non-waning immunity.
    pub wane_days: u32,
    /// Named seasonal profile.
    pub season: String,
    /// Crowding sensitivity in permille.
    pub crowding_level_pm: u16,
    /// Hunger sensitivity in permille.
    pub hunger_level_pm: u16,
    /// Cold sensitivity in permille.
    pub cold_level_pm: u16,
    /// Travel and introduction class.
    pub travel: String,
    /// Mean years between reintroductions; zero disables the event.
    #[serde(default)]
    pub reintroduction_years: u32,
    /// Whether reintroduction requires sea access.
    #[serde(default)]
    pub reintroduction_sea_only: bool,
    /// Survivors disabled, per thousand.
    pub disability_pm: u16,
    /// Work penalty for infected people, per thousand.
    pub work_penalty_pm: u16,
    /// Maximum protective introduction factor, per thousand.
    pub introduction_max_pm: u16,
    /// Susceptibility multipliers by stage in permille.
    pub susceptibility_pm: [u16; 4],
    /// Disease to which some survivors turn.
    #[serde(default)]
    pub turns_into: Option<String>,
    /// Share of survivors who turn, per thousand.
    #[serde(default)]
    pub turn_pm: u16,
}

impl Diseases {
    /// Parse and validate the ordered disease table and its references.
    ///
    /// # Errors
    /// Rejects malformed data, duplicate ids, invalid ranges or missing references.
    pub fn parse(source: &str) -> Result<Self, String> {
        let result: Self = toml::from_str(source).map_err(|e| format!("{e}"))?;
        if result
            .haemochromatosis_onset_ppm_year
            .iter()
            .any(|&rate| rate > 1_000_000)
        {
            return Err("invalid haemochromatosis onset".into());
        }
        if result.haemochromatosis_work_penalty_pm > 1000 {
            return Err("invalid haemochromatosis work penalty".into());
        }
        let mut ids = BTreeSet::new();
        if result.disease.is_empty() {
            return Err("disease table is empty".into());
        }
        for row in &result.environmental {
            if row.id.is_empty()
                || !ids.insert(&row.id)
                || row.onset_ppm_year.iter().any(|&value| value > 1_000_000)
                || row.death_pm_year >= 1000
                || row.disability_pm_year > 1000
                || row.work_penalty_pm > 1000
                || !matches!(
                    row.exposure.as_str(),
                    "hearth_cancer"
                        | "hearth_smoke"
                        | "heavy_work"
                        | "heart_disease"
                        | "gout"
                        | "bladder_stones"
                )
            {
                return Err(format!("invalid environmental condition {}", row.id));
            }
        }
        for row in &result.disease {
            if row.id.is_empty()
                || !ids.insert(&row.id)
                || row.r0_milli == 0
                || row.duration_days_milli == 0
                || row.ireland_introduction_pm > 1000
                || row.start_infected_ppm.iter().zip(row.start_immune_pm).any(
                    |(&infected, immune)| {
                        infected > 1_000_000 || infected + u32::from(immune) * 1000 > 1_000_000
                    },
                )
                || row.fatal_pm.iter().any(|n| *n > 1000)
                || row.disability_pm > 1000
                || row.work_penalty_pm > 1000
                || row.introduction_max_pm > 1000
                || row.turn_pm > 1000
                || !result.seasons.contains_key(&row.season)
                || !matches!(
                    row.immunity.as_str(),
                    "lifelong" | "none" | "waning" | "plague"
                )
                || (matches!(row.immunity.as_str(), "waning" | "plague") != (row.wane_days > 0))
                || (row.turns_into.is_some() != (row.turn_pm > 0))
            {
                return Err(format!("invalid disease {}", row.id));
            }
        }
        for row in &result.disease {
            if row
                .turns_into
                .as_ref()
                .is_some_and(|id| !result.disease.iter().any(|target| &target.id == id))
            {
                return Err(format!("unknown disease transition from {}", row.id));
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_table_preserves_durations_seasons_and_plague_transition() {
        let data = Diseases::parse(include_str!("../../../assets/game/diseases.toml")).unwrap();
        assert_eq!(data.disease.len(), 9);
        let bubonic = data
            .disease
            .iter()
            .find(|d| d.id == "plague_bubonic")
            .unwrap();
        assert_eq!(
            (
                bubonic.duration_days_milli,
                bubonic.turn_pm,
                bubonic.turns_into.as_deref()
            ),
            (7500, 100, Some("plague_pneumonic"))
        );
        let influenza = data.disease.iter().find(|d| d.id == "influenza").unwrap();
        assert_eq!(influenza.fatal_pm, [10, 1, 2, 30]);
        assert_eq!(data.seasons[&influenza.season].months[0], 1800);
        assert_eq!(data.environmental.len(), 6);
        assert_eq!(data.environmental[0].onset_ppm_year, [150, 150, 1000, 8000]);
        assert_eq!(data.environmental[1].disability_pm_year, 50);
        assert_eq!(data.environmental[2].death_pm_year, 0);
    }

    #[test]
    fn invalid_references_and_duplicate_ids_are_rejected() {
        let source = include_str!("../../../assets/game/diseases.toml");
        assert!(
            Diseases::parse(&source.replacen("id = \"measles\"", "id = \"smallpox\"", 1)).is_err()
        );
        assert!(
            Diseases::parse(&source.replacen(
                "exposure = \"heavy_work\"",
                "exposure = \"missing\"",
                1
            ))
            .is_err()
        );
        assert!(
            Diseases::parse(&source.replacen(
                "turns_into = \"plague_pneumonic\"",
                "turns_into = \"cancer\"",
                1
            ))
            .is_err()
        );
        assert!(
            Diseases::parse(&source.replacen("id = \"cancer\"", "id = \"smallpox\"", 1)).is_err()
        );
        assert!(
            Diseases::parse(&source.replacen(
                "turns_into = \"plague_pneumonic\"",
                "turns_into = \"missing\"",
                1
            ))
            .is_err()
        );
    }
}
