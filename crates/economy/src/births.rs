//! Saved anonymous delivery and birth carries.

pub use crate::state_records::births::DeliveryPlan;
pub use crate::state_records::births::genetic_probability;
use ck_sim::exact_ratio::ExactRatio;
#[cfg(test)]
use ck_sim::{Canonical, Reader};
use num_bigint::BigInt;
use std::collections::BTreeMap;

/// Authored annual delivery rates and marriage partner limits.
#[derive(Clone, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct BirthRules {
    /// Deliveries per thousand women per year by pop type.
    pub base_pm_year: BTreeMap<String, u32>,
    /// Default women per man in per-mille.
    pub default_women_per_man_pm: u32,
    /// Culture-specific women per man in per-mille.
    pub culture_women_per_man_pm: BTreeMap<String, u32>,
    /// Caps used only when the religion's marriage law is enforced.
    pub religion_caps_pm: BTreeMap<String, u32>,
    /// Culture fertility factor in per-mille.
    pub culture_pm: u32,
    /// Religion fertility factor in per-mille.
    pub religion_pm: u32,
}

impl Default for BirthRules {
    fn default() -> Self {
        Self {
            base_pm_year: BTreeMap::from([
                ("peasant".into(), 133),
                ("labourer".into(), 133),
                ("noble".into(), 146),
                ("clergy".into(), 1),
            ]),
            default_women_per_man_pm: 1200,
            culture_women_per_man_pm: BTreeMap::from([("norse".into(), 1300)]),
            religion_caps_pm: BTreeMap::from([
                ("christianity".into(), 1000),
                ("islam".into(), 4000),
            ]),
            culture_pm: 1000,
            religion_pm: 1000,
        }
    }
}

impl BirthRules {
    /// Whether all authored rates and partner limits are valid.
    #[must_use]
    pub fn valid(&self) -> bool {
        !self.base_pm_year.is_empty()
            && self
                .base_pm_year
                .iter()
                .all(|(id, &rate)| !id.is_empty() && rate <= 1000)
            && self.default_women_per_man_pm > 0
            && self.default_women_per_man_pm <= 10_000
            && self
                .culture_women_per_man_pm
                .iter()
                .chain(&self.religion_caps_pm)
                .all(|(id, &value)| !id.is_empty() && value > 0 && value <= 10_000)
            && self.culture_pm <= 10_000
            && self.religion_pm <= 10_000
    }
    /// The culture's partner ratio, restricted by an enforced religious law when present.
    #[must_use]
    pub fn women_per_man(&self, culture: &str, religion: &str, law_enforced: bool) -> Option<u32> {
        if !self.valid() {
            return None;
        }
        let ratio = self
            .culture_women_per_man_pm
            .get(culture)
            .copied()
            .unwrap_or(self.default_women_per_man_pm);
        Some(if law_enforced {
            self.religion_caps_pm
                .get(religion)
                .copied()
                .map_or(ratio, |cap| ratio.min(cap))
        } else {
            ratio
        })
    }
}

/// The home populations and per-mille modifiers for one day's delivery expectation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyInputs {
    /// Anonymous adult women at home.
    pub adult_women: u64,
    /// Anonymous disabled women at home, counted at half weight.
    pub disabled_women: u64,
    /// Adult and disabled men at home across the place, including named characters.
    pub place_men: u64,
    /// Adult and disabled women at home across the place, including named characters.
    pub place_women: u64,
    /// Adult and disabled men at home in this pop, including named characters.
    pub pop_men: u64,
    /// Adult and disabled women at home in this pop, including named characters.
    pub pop_women: u64,
    /// Allowed women per man, in per-mille, after any enforced religion cap.
    pub women_per_man_pm: u32,
    /// Deliveries per woman per year, in per-mille.
    pub annual_rate_pm: u32,
    /// Food, holdings, crowding, satisfaction, literacy, culture and religion factors.
    pub factors_pm: [ExactRatio; 7],
}

/// Exact expected deliveries in one day, before conversion to millionths.
/// Returns none if the pop's home counts are inconsistent with the place.
#[must_use]
pub fn daily_expectation(inputs: &DailyInputs) -> Option<ExactRatio> {
    let zero = ExactRatio::ZERO;
    if inputs.pop_men > inputs.place_men
        || inputs.pop_women > inputs.place_women
        || inputs.adult_women.checked_add(inputs.disabled_women)? > inputs.pop_women
        || inputs.factors_pm.iter().any(|factor| factor < &zero)
    {
        return None;
    }
    if inputs.place_men == 0 || inputs.pop_women == 0 {
        return Some(zero);
    }
    let ratio = |men: u64, women: u64| {
        let amount = ExactRatio::new(
            BigInt::from(men) * BigInt::from(inputs.women_per_man_pm),
            BigInt::from(women) * 1000,
        );
        amount.min(ExactRatio::ONE)
    };
    let partner = ratio(inputs.place_men, inputs.place_women) * ExactRatio::from_signed(7, 10)
        + ratio(inputs.pop_men, inputs.pop_women) * ExactRatio::from_signed(3, 10);
    let eligible = ExactRatio::new(
        BigInt::from(inputs.adult_women) * 2 + BigInt::from(inputs.disabled_women),
        2.into(),
    );
    let mut amount =
        eligible * ExactRatio::from_signed(i128::from(inputs.annual_rate_pm), 365_000) * partner;
    for factor in &inputs.factors_pm {
        amount *= factor / BigInt::from(1000);
    }
    Some(amount)
}

/// Birth modifier from sustainability, in exact per-mille; no home burn is neutral.
#[must_use]
pub fn held_factor(sustainability_millionths: Option<u128>) -> ExactRatio {
    let Some(millionths) = sustainability_millionths else {
        return ExactRatio::from(1000);
    };
    let value = &ExactRatio::from_unsigned(millionths, 1_000_000);
    let one = ExactRatio::ONE;
    if value <= &ExactRatio::from_signed(1, 2) {
        ExactRatio::from(900)
    } else if value < &one {
        ExactRatio::from(900) + (value - ExactRatio::from_signed(1, 2)) * BigInt::from(200)
    } else if value < &ExactRatio::from(2) {
        ExactRatio::from(1000) + (value - one) * BigInt::from(100)
    } else {
        ExactRatio::from(1100)
    }
}

/// Stillbirth hunger multiplier at the mother's weight in per-mille of baseline.
/// Returns none for a negative weight.
#[must_use]
pub fn stillbirth_hunger(weight_pm: &ExactRatio) -> Option<ExactRatio> {
    let integer = |n: i32| ExactRatio::from(n);
    if weight_pm < &integer(0) {
        return None;
    }
    if weight_pm >= &integer(1000) {
        Some(integer(1))
    } else if weight_pm >= &integer(850) {
        Some(integer(1) + (integer(1000) - weight_pm) / BigInt::from(300))
    } else if weight_pm >= &integer(700) {
        Some(ExactRatio::from_signed(3, 2) + (integer(850) - weight_pm) / BigInt::from(100))
    } else {
        Some(integer(3))
    }
}

/// Whether a live baby's birth defect or phenylketonuria sets its one childhood mark.
#[must_use]
pub const fn childhood_mark(live: bool, birth_defect: bool, phenylketonuria: bool) -> bool {
    live && (birth_defect || phenylketonuria)
}

/// Commit one live anonymous newborn and its independent condition memberships.
/// The supplied affected set names the inherited conditions selected at delivery.
/// Returns false without changing the place if any count or condition is invalid.
pub fn commit_newborn(
    place: &mut crate::PlaceState,
    pop_index: usize,
    sex: crate::population::Sex,
    birth_defect: bool,
    affected: &std::collections::BTreeSet<String>,
) -> bool {
    commit_newborn_with_mother(
        place,
        pop_index,
        sex,
        birth_defect,
        affected,
        crate::population::Stage::Adult,
    )
}

/// Commit a newborn using the selected mother's cell.
pub fn commit_newborn_with_mother(
    place: &mut crate::PlaceState,
    pop_index: usize,
    sex: crate::population::Sex,
    birth_defect: bool,
    affected: &std::collections::BTreeSet<String>,
    mother_stage: crate::population::Stage,
) -> bool {
    use crate::population::{PersonCell, Stage};
    const INHERITED: [&str; 7] = [
        "bleeder",
        "cystic_fibrosis",
        "g6pd_deficiency",
        "haemochromatosis",
        "phenylketonuria",
        "sickle_cell",
        "thalassaemia",
    ];
    if !matches!(mother_stage, Stage::Adult | Stage::Disabled) {
        return false;
    }
    if affected.iter().any(|id| !INHERITED.contains(&id.as_str())) {
        return false;
    }
    let Some(mut pop) = place.pops.get(pop_index).cloned() else {
        return false;
    };
    let mut place_counters = place.counters.clone();
    let pku = affected.contains("phenylketonuria");
    let mark = childhood_mark(true, birth_defect, pku);
    // A birth changes neither the pop's body nor its stores (CK-538 rule 11).
    if !pop.cells.add_person(PersonCell {
        sex,
        stage: Stage::Infant,
        childhood_mark: mark,
    }) {
        return false;
    }
    let Some(dependents) = pop.dependents.checked_add(1) else {
        return false;
    };
    pop.dependents = dependents;
    if !pop.disease_state.add_newborn(sex) {
        return false;
    }
    let Some(conditions) = &mut pop.condition_states else {
        return false;
    };
    if conditions
        .ids()
        .binary_search_by(|id| id.as_str().cmp("pku_mark"))
        .is_err()
        || affected
            .iter()
            .filter(|id| id.as_str() != "phenylketonuria")
            .any(|id| conditions.ids().binary_search(id).is_err())
    {
        return false;
    }
    let states = conditions
        .ids()
        .iter()
        .map(|id| {
            if id == "pku_mark" {
                if pku { 2 } else { usize::from(mark) }
            } else {
                usize::from(affected.contains(id))
            }
        })
        .collect::<Vec<_>>();
    let cell = crate::deaths::DeathPlans::index(sex, Stage::Infant);
    if !conditions.put(cell, &states) {
        return false;
    }
    let births = match sex {
        crate::population::Sex::Man => &mut pop.demography.current.births.men,
        crate::population::Sex::Woman => &mut pop.demography.current.births.women,
    };
    let Some(count) = births.checked_add(1) else {
        return false;
    };
    *births = count;
    let Some(count) = pop.counters.current.births.checked_add(1) else {
        return false;
    };
    pop.counters.current.births = count;
    let Some(count) = place_counters.current.births.checked_add(1) else {
        return false;
    };
    place_counters.current.births = count;
    place.pops[pop_index] = pop;
    place.counters = place_counters;
    true
}

/// Count one stillborn anonymous baby without adding a person or membership.
pub fn commit_stillbirth(pop: &mut crate::PopState, sex: crate::population::Sex) -> bool {
    let count = match sex {
        crate::population::Sex::Man => &mut pop.demography.current.stillbirths.men,
        crate::population::Sex::Woman => &mut pop.demography.current.stillbirths.women,
    };
    let Some(next) = count.checked_add(1) else {
        return false;
    };
    *count = next;
    true
}

#[cfg(test)]
mod tests;
