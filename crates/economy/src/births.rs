//! Saved anonymous delivery and birth carries.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};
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

const DELIVERY: u128 = 1_000_000;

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

/// Probability that a baby shows a Mendelian condition from the pop's allele rate.
/// Allele and penetrance are in parts per billion; returns none for invalid rates.
#[must_use]
pub fn genetic_probability(
    rule: &crate::genetics::Mendelian,
    allele_ppb: u32,
    sex: crate::population::Sex,
) -> Option<ExactRatio> {
    use crate::genetics::{Dominance, Mode, ShowsIn};
    use crate::population::Sex;
    if allele_ppb > 1_000_000_000 || rule.penetrance > 1_000_000_000 {
        return None;
    }
    if matches!(
        (rule.shows_in, sex),
        (ShowsIn::Women, Sex::Man) | (ShowsIn::Men, Sex::Woman)
    ) {
        return Some(ExactRatio::ZERO);
    }
    let q = ExactRatio::from_signed(i128::from(allele_ppb), 1_000_000_000);
    let two_copies = matches!(
        (rule.mode, sex),
        (Mode::Ordinary, _) | (Mode::X, Sex::Woman)
    );
    let affected = if rule.mode == Mode::Y && sex == Sex::Woman {
        ExactRatio::ZERO
    } else if two_copies && rule.dominance == Dominance::Recessive {
        &q * &q
    } else if two_copies {
        let clear = ExactRatio::ONE - &q;
        ExactRatio::ONE - &clear * &clear
    } else {
        q
    };
    Some(affected * ExactRatio::from_signed(i128::from(rule.penetrance), 1_000_000_000))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct GeneticCarries {
    men: crate::disease::FlowCarry,
    women: crate::disease::FlowCarry,
}

impl Canonical for GeneticCarries {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.men.encode(out)?;
        self.women.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            men: crate::disease::FlowCarry::decode(input)?,
            women: crate::disease::FlowCarry::decode(input)?,
        })
    }
}

/// One pop's daily delivery expectation and exact per-delivery carries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeliveryPlan {
    /// Expected deliveries per day, in millionths, fixed at noon.
    pub daily_millionths: u64,
    /// Credit in millionths of a delivery.
    credit: u128,
    /// Number of hours already accrued in this noon-to-noon plan.
    hour: u8,
    /// Single, twin and triplet allocation carries in 1/6,400 units.
    multiplicity: [i64; 3],
    /// Boy allocation carry in per-mille.
    sex: u16,
    /// Stillbirth probability accumulated independently for every baby.
    stillbirth: crate::disease::FlowCarry,
    /// Maternal childbirth-death probability accumulated once per delivery.
    maternal_death: crate::disease::FlowCarry,
    /// Selection credit for adult and disabled mothers, updated for every delivery.
    maternal_selection: [i64; 2],
    /// Selection credit for unmarked and marked mothers.
    maternal_mark_selection: [i64; 2],
    /// Combined genetic and environmental birth-defect carry.
    birth_defect: crate::disease::FlowCarry,
    /// Independent iodine-related disability chance per baby.
    iodine_defect: crate::disease::FlowCarry,
    /// Independent inherited-condition allocation carries by condition and sex.
    genetic: BTreeMap<String, GeneticCarries>,
}

impl DeliveryPlan {
    /// Begin a new day: discard blocked whole deliveries but retain the fraction.
    pub fn plan_day(&mut self, daily_millionths: u64) {
        self.credit %= DELIVERY;
        self.daily_millionths = daily_millionths;
        self.hour = 0;
    }

    /// Round an exact daily expectation to millionths, halves up, then start the day.
    /// Returns false without mutation if the value is negative or too large.
    pub fn plan_exact(&mut self, expectation: &ExactRatio) -> bool {
        if expectation < &ExactRatio::ZERO {
            return false;
        }
        let numerator = expectation.numer() * 1_000_000;
        let denominator = expectation.denom();
        let mut whole: BigInt = &numerator / &denominator;
        if (&numerator % &denominator) * 2 >= denominator {
            whole += 1;
        }
        let Ok(value) = u64::try_from(whole) else {
            return false;
        };
        self.plan_day(value);
        true
    }

    /// Accrue one of the 24 hourly cumulative-floor shares; false after hour 24 or on overflow.
    pub fn accrue_hour(&mut self) -> bool {
        if self.hour >= 24 {
            return false;
        }
        let daily = u128::from(self.daily_millionths);
        let index = u128::from(self.hour);
        let share = daily * (index + 1) / 24 - daily * index / 24;
        let Some(next) = self.credit.checked_add(share) else {
            return false;
        };
        self.credit = next;
        self.hour += 1;
        true
    }

    /// Take one due delivery if an eligible woman is still at home.
    pub fn take_delivery(&mut self, eligible: bool) -> bool {
        if eligible && self.credit >= DELIVERY {
            self.credit -= DELIVERY;
            true
        } else {
            false
        }
    }

    /// Allocate the number of babies for one delivery, ties single then twin then triplet.
    #[must_use]
    pub fn multiplicity(&mut self) -> u8 {
        for (carry, share) in self.multiplicity.iter_mut().zip([6319, 80, 1]) {
            *carry += share;
        }
        let mut chosen = 0;
        for index in 1..3 {
            if self.multiplicity[index] > self.multiplicity[chosen] {
                chosen = index;
            }
        }
        self.multiplicity[chosen] -= 6400;
        match chosen {
            0 => 1,
            1 => 2,
            _ => 3,
        }
    }

    /// Allocate one baby's sex, including babies who will be stillborn.
    #[must_use]
    pub fn baby_sex(&mut self) -> crate::population::Sex {
        self.sex += 512;
        if self.sex >= 1000 {
            self.sex -= 1000;
            crate::population::Sex::Man
        } else {
            crate::population::Sex::Woman
        }
    }

    /// Decide one baby's stillbirth from the delivery's size and hunger factor.
    /// Returns none without mutation for an invalid size or probability.
    pub fn stillborn(&mut self, babies: u8, hunger: &ExactRatio) -> Option<bool> {
        if !(1..=3).contains(&babies) || hunger < &ExactRatio::ZERO {
            return None;
        }
        let probability = (ExactRatio::from_signed(i128::from(u32::from(babies) * 40), 1000)
            * hunger)
            .min(ExactRatio::ONE);
        self.stillbirth
            .take(&crate::food_energy::saved_millionths(&probability)?, 1)
            .map(|count| count == 1)
    }

    /// Decide the mother's childbirth death once after a delivery.
    /// Returns none without mutation for an invalid delivery size.
    pub fn mother_dies(&mut self, babies: u8) -> Option<bool> {
        if !(1..=3).contains(&babies) {
            return None;
        }
        self.mother_dies_with_factor(babies, &ExactRatio::ONE)
    }

    /// Decide maternal death with a multiplier from her selected conditions.
    pub fn mother_dies_with_factor(&mut self, babies: u8, factor: &ExactRatio) -> Option<bool> {
        if !(1..=3).contains(&babies) || factor < &ExactRatio::ZERO {
            return None;
        }
        let probability =
            ExactRatio::from_signed(i128::from(u32::from(babies) * 12), 1000) * factor;
        if probability > ExactRatio::ONE {
            return None;
        }
        self.maternal_death
            .take(&crate::food_energy::saved_millionths(&probability)?, 1)
            .map(|count| count == 1)
    }

    /// Credit one delivery in fixed point and select the greatest eligible credit.
    fn select_credit(credit: &mut [i64; 2], weights: [u128; 2]) -> Option<usize> {
        let total = weights[0].checked_add(weights[1])?;
        if total == 0 {
            return None;
        }
        let mut shares = [0_u128; 2];
        let mut remainder = [0_u128; 2];
        for i in 0..2 {
            let scaled = weights[i].checked_mul(1_000_000)?;
            shares[i] = scaled / total;
            remainder[i] = scaled % total;
        }
        let remaining = 1_000_000_u128.checked_sub(shares[0].checked_add(shares[1])?)?;
        if remaining > 0 {
            let winner = usize::from(remainder[1] > remainder[0]);
            shares[winner] = shares[winner].checked_add(remaining)?;
        }
        let mut next = *credit;
        for i in 0..2 {
            next[i] = next[i].checked_add(i64::try_from(shares[i]).ok()?)?;
        }
        let selected = if weights[0] == 0 {
            1
        } else {
            usize::from(weights[1] != 0 && next[0] < next[1])
        };
        next[selected] = next[selected].checked_sub(1_000_000)?;
        *credit = next;
        Some(selected)
    }

    /// Select a mother without removing her; disabled women have half weight.
    pub fn maternal_stage(
        &mut self,
        adults: u64,
        disabled: u64,
    ) -> Option<crate::population::Stage> {
        let selected = Self::select_credit(
            &mut self.maternal_selection,
            [u128::from(adults) * 2, u128::from(disabled)],
        )?;
        Some(if selected == 0 {
            crate::population::Stage::Adult
        } else {
            crate::population::Stage::Disabled
        })
    }

    /// Select a mother's pelvis state without removing her.
    pub fn maternal_mark(&mut self, unmarked: u64, marked: u64) -> Option<bool> {
        Some(
            Self::select_credit(
                &mut self.maternal_mark_selection,
                [u128::from(unmarked), u128::from(marked)],
            )? == 1,
        )
    }

    /// Decide one baby's combined birth defect before stillbirth.
    /// Returns none without mutation for an invalid hunger factor or probability.
    pub fn birth_defect(&mut self, hunger: &ExactRatio) -> Option<bool> {
        let zero = ExactRatio::ZERO;
        if hunger < &zero {
            return None;
        }
        let probability = (ExactRatio::ONE + hunger) * ExactRatio::from_signed(2, 1000);
        if probability > ExactRatio::ONE {
            return None;
        }
        self.birth_defect
            .take(&crate::food_energy::saved_millionths(&probability)?, 1)
            .map(|count| count == 1)
    }

    /// Roll the independent iodine-related disability mark for one baby.
    pub fn iodine_defect(&mut self, chance: &ExactRatio) -> Option<bool> {
        if chance < &ExactRatio::ZERO || chance > &ExactRatio::ONE {
            return None;
        }
        self.iodine_defect
            .take(&crate::food_energy::saved_millionths(chance)?, 1)
            .map(|count| count == 1)
    }

    /// Decide one baby's genetic condition before stillbirth, without adding a live affected count.
    /// Returns none without mutation for an empty id or invalid allele rate.
    pub fn genetic_affects(
        &mut self,
        id: &str,
        rule: &crate::genetics::Mendelian,
        allele_ppb: u32,
        sex: crate::population::Sex,
    ) -> Option<bool> {
        if id.is_empty() {
            return None;
        }
        let probability = genetic_probability(rule, allele_ppb, sex)?;
        let carries = self.genetic.entry(id.to_owned()).or_default();
        let carry = match sex {
            crate::population::Sex::Man => &mut carries.men,
            crate::population::Sex::Woman => &mut carries.women,
        };
        carry.take(&probability, 1).map(|count| count == 1)
    }
}

impl Canonical for DeliveryPlan {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.daily_millionths.encode(out)?;
        self.credit.encode(out)?;
        self.hour.encode(out)?;
        for carry in self.multiplicity {
            carry.encode(out)?;
        }
        self.sex.encode(out)?;
        self.stillbirth.encode(out)?;
        self.maternal_death.encode(out)?;
        for carry in &self.maternal_selection {
            carry.encode(out)?;
        }
        for carry in &self.maternal_mark_selection {
            carry.encode(out)?;
        }
        self.birth_defect.encode(out)?;
        self.iodine_defect.encode(out)?;
        self.genetic.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let daily_millionths = u64::decode(input)?;
        let credit = u128::decode(input)?;
        let hour = u8::decode(input)?;
        let multiplicity = [
            i64::decode(input)?,
            i64::decode(input)?,
            i64::decode(input)?,
        ];
        let sex = u16::decode(input)?;
        let stillbirth = crate::disease::FlowCarry::decode(input)?;
        let maternal_death = crate::disease::FlowCarry::decode(input)?;
        let maternal_selection = [i64::decode(input)?, i64::decode(input)?];
        let maternal_mark_selection = [i64::decode(input)?, i64::decode(input)?];
        let birth_defect = crate::disease::FlowCarry::decode(input)?;
        let iodine_defect = crate::disease::FlowCarry::decode(input)?;
        let genetic = BTreeMap::<String, GeneticCarries>::decode(input)?;
        if genetic.keys().any(String::is_empty)
            || hour > 24
            || sex >= 1000
            || multiplicity
                .iter()
                .any(|carry| !(-6400..=6400).contains(carry))
            || multiplicity.iter().sum::<i64>() != 0
        {
            return Err(CanonicalError::BadTag {
                ty: "delivery carries",
                tag: 0,
            });
        }
        Ok(Self {
            daily_millionths,
            credit,
            hour,
            multiplicity,
            sex,
            stillbirth,
            maternal_death,
            maternal_selection,
            maternal_mark_selection,
            birth_defect,
            iodine_defect,
            genetic,
        })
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
