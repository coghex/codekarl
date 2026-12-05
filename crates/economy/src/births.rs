//! Saved anonymous delivery and birth carries.

use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigInt;
use num_rational::BigRational;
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
    pub factors_pm: [BigRational; 7],
}

/// Exact expected deliveries in one day, before conversion to millionths.
/// Returns none if the pop's home counts are inconsistent with the place.
#[must_use]
pub fn daily_expectation(inputs: &DailyInputs) -> Option<BigRational> {
    let zero = BigRational::from_integer(0.into());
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
        let amount = BigRational::new(
            BigInt::from(men) * BigInt::from(inputs.women_per_man_pm),
            BigInt::from(women) * 1000,
        );
        amount.min(BigRational::from_integer(1.into()))
    };
    let partner = ratio(inputs.place_men, inputs.place_women)
        * BigRational::new(7.into(), 10.into())
        + ratio(inputs.pop_men, inputs.pop_women) * BigRational::new(3.into(), 10.into());
    let eligible = BigRational::new(
        BigInt::from(inputs.adult_women) * 2 + BigInt::from(inputs.disabled_women),
        2.into(),
    );
    let mut amount =
        eligible * BigRational::new(inputs.annual_rate_pm.into(), 365_000.into()) * partner;
    for factor in &inputs.factors_pm {
        amount *= factor / BigInt::from(1000);
    }
    Some(amount)
}

/// Birth modifier from sustainability, in exact per-mille; no home burn is neutral.
#[must_use]
pub fn held_factor(sustainability: Option<&BigRational>) -> BigRational {
    let Some(value) = sustainability else {
        return BigRational::from_integer(1000.into());
    };
    let one = BigRational::from_integer(1.into());
    if value <= &BigRational::new(1.into(), 2.into()) {
        BigRational::from_integer(900.into())
    } else if value < &one {
        BigRational::from_integer(900.into())
            + (value - BigRational::new(1.into(), 2.into())) * BigInt::from(200)
    } else if value < &BigRational::from_integer(2.into()) {
        BigRational::from_integer(1000.into()) + (value - one) * BigInt::from(100)
    } else {
        BigRational::from_integer(1100.into())
    }
}

/// Stillbirth hunger multiplier at the mother's weight in per-mille of baseline.
/// Returns none for a negative weight.
#[must_use]
pub fn stillbirth_hunger(weight_pm: &BigRational) -> Option<BigRational> {
    let integer = |n: i32| BigRational::from_integer(n.into());
    if weight_pm < &integer(0) {
        return None;
    }
    if weight_pm >= &integer(1000) {
        Some(integer(1))
    } else if weight_pm >= &integer(850) {
        Some(integer(1) + (integer(1000) - weight_pm) / BigInt::from(300))
    } else if weight_pm >= &integer(700) {
        Some(BigRational::new(3.into(), 2.into()) + (integer(850) - weight_pm) / BigInt::from(100))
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
) -> Option<BigRational> {
    use crate::genetics::{Dominance, Mode, ShowsIn};
    use crate::population::Sex;
    if allele_ppb > 1_000_000_000 || rule.penetrance > 1_000_000_000 {
        return None;
    }
    if matches!(
        (rule.shows_in, sex),
        (ShowsIn::Women, Sex::Man) | (ShowsIn::Men, Sex::Woman)
    ) {
        return Some(BigRational::from_integer(0.into()));
    }
    let q = BigRational::new(allele_ppb.into(), 1_000_000_000.into());
    let two_copies = matches!(
        (rule.mode, sex),
        (Mode::Ordinary, _) | (Mode::X, Sex::Woman)
    );
    let affected = if rule.mode == Mode::Y && sex == Sex::Woman {
        BigRational::from_integer(0.into())
    } else if two_copies && rule.dominance == Dominance::Recessive {
        &q * &q
    } else if two_copies {
        let clear = BigRational::from_integer(1.into()) - &q;
        BigRational::from_integer(1.into()) - &clear * &clear
    } else {
        q
    };
    Some(affected * BigRational::new(rule.penetrance.into(), 1_000_000_000.into()))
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
    pub fn plan_exact(&mut self, expectation: &BigRational) -> bool {
        if expectation < &BigRational::from_integer(0.into()) {
            return false;
        }
        let numerator = expectation.numer() * 1_000_000;
        let denominator = expectation.denom();
        let mut whole: BigInt = &numerator / denominator;
        if (&numerator % denominator) * 2 >= *denominator {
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
    pub fn stillborn(&mut self, babies: u8, hunger: &BigRational) -> Option<bool> {
        if !(1..=3).contains(&babies) || hunger < &BigRational::from_integer(0.into()) {
            return None;
        }
        let probability = (BigRational::new((u32::from(babies) * 40).into(), 1000.into()) * hunger)
            .min(BigRational::from_integer(1.into()));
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
        self.mother_dies_with_factor(babies, &BigRational::from_integer(1.into()))
    }

    /// Decide maternal death with a multiplier from her selected conditions.
    pub fn mother_dies_with_factor(&mut self, babies: u8, factor: &BigRational) -> Option<bool> {
        if !(1..=3).contains(&babies) || factor < &BigRational::from_integer(0.into()) {
            return None;
        }
        let probability = BigRational::new((u32::from(babies) * 12).into(), 1000.into()) * factor;
        if probability > BigRational::from_integer(1.into()) {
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
    pub fn birth_defect(&mut self, hunger: &BigRational) -> Option<bool> {
        let zero = BigRational::from_integer(0.into());
        if hunger < &zero {
            return None;
        }
        let probability = (BigRational::from_integer(1.into()) + hunger)
            * BigRational::new(2.into(), 1000.into());
        if probability > BigRational::from_integer(1.into()) {
            return None;
        }
        self.birth_defect
            .take(&crate::food_energy::saved_millionths(&probability)?, 1)
            .map(|count| count == 1)
    }

    /// Roll the independent iodine-related disability mark for one baby.
    pub fn iodine_defect(&mut self, chance: &BigRational) -> Option<bool> {
        if chance < &BigRational::from_integer(0.into())
            || chance > &BigRational::from_integer(1.into())
        {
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
    let existing = pop.cells.cell_count(sex, Stage::Infant);
    let infant = crate::deaths::DeathPlans::index(sex, Stage::Infant);
    let mother = crate::deaths::DeathPlans::index(crate::population::Sex::Woman, mother_stage);
    let newborn_weight = pop.cell_weights.cells[mother].clone();
    let newborn_nutrients = pop.consumption.nutrients[mother].clone();
    if !pop.cell_weights.cells[infant].add_person(existing, &newborn_weight)
        || !pop.consumption.nutrients[infant].mix(existing, &newborn_nutrients, 1)
    {
        return false;
    }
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
mod tests {
    use super::*;

    #[test]
    fn r8_maternal_largest_remainder_credits_and_reload() {
        let mut plan = DeliveryPlan::default();
        let expected = [
            (false, [-333_333, 333_333]),
            (true, [333_334, -333_334]),
            (false, [1, -1]),
        ];
        for (i, (marked, credits)) in expected.into_iter().enumerate() {
            assert_eq!(plan.maternal_mark(2, 1), Some(marked));
            assert_eq!(plan.maternal_mark_selection, credits);
            if i == 0 {
                let mut bytes = Vec::new();
                plan.encode(&mut bytes).unwrap();
                plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(
            plan.maternal_stage(1, 0),
            Some(crate::population::Stage::Adult)
        );
        assert_eq!(plan.maternal_selection, [0, 0]);
    }

    #[test]
    fn maternal_stage_allocation_is_proportional_and_survives_reload() {
        let mut plan = DeliveryPlan::default();
        let mut counts = [0, 0];
        let mut marked = 0;
        for i in 0..420 {
            marked += usize::from(plan.maternal_mark(3, 1).unwrap());
            let stage = plan.maternal_stage(3, 1).unwrap();
            counts[usize::from(stage == crate::population::Stage::Disabled)] += 1;
            if i == 198 {
                let mut bytes = Vec::new();
                plan.encode(&mut bytes).unwrap();
                plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(counts, [360, 60]);
        assert_eq!(marked, 105);
        assert_eq!(plan.maternal_stage(0, 0), None);
    }

    #[test]
    fn marked_mother_has_triple_death_probability() {
        let mut normal = DeliveryPlan::default();
        let mut marked = DeliveryPlan::default();
        let mut deaths = [0, 0];
        for _ in 0..1000 {
            deaths[0] += usize::from(normal.mother_dies(1).unwrap());
            deaths[1] += usize::from(
                marked
                    .mother_dies_with_factor(1, &BigRational::from_integer(3.into()))
                    .unwrap(),
            );
        }
        assert_eq!(deaths, [12, 36]);
    }

    #[test]
    fn shipped_delivery_rules_name_base_rates_and_partner_limits() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
        let rules = crate::Rules::load(path).unwrap();
        assert_eq!(rules.birth_rules.base_pm_year["peasant"], 133);
        assert_eq!(rules.birth_rules.base_pm_year["labourer"], 133);
        assert_eq!(rules.birth_rules.base_pm_year["noble"], 146);
        assert_eq!(rules.birth_rules.base_pm_year["clergy"], 1);
        assert_eq!(
            rules
                .birth_rules
                .women_per_man("ulaid", "christianity", false),
            Some(1200)
        );
        assert_eq!(
            rules
                .birth_rules
                .women_per_man("ulaid", "christianity", true),
            Some(1000)
        );
        assert_eq!(
            rules.birth_rules.women_per_man("norse", "islam", true),
            Some(1300)
        );
    }

    #[test]
    fn daily_births_use_home_partners_and_half_weight_for_disabled_women() {
        let mut input = DailyInputs {
            adult_women: 100,
            disabled_women: 10,
            place_men: 110,
            place_women: 110,
            pop_men: 110,
            pop_women: 110,
            women_per_man_pm: 1200,
            annual_rate_pm: 133,
            factors_pm: std::array::from_fn(|_| BigRational::from_integer(1000.into())),
        };
        assert_eq!(
            daily_expectation(&input).unwrap(),
            BigRational::new((105 * 133).into(), 365_000.into())
        );
        input.place_men = 22;
        input.pop_men = 22;
        assert_eq!(
            daily_expectation(&input).unwrap(),
            BigRational::new((105 * 133 * 6).into(), (365_000 * 25).into())
        );
        // Named women and men enter the partner ratios, not the eligible-mother count.
        input.place_women = 120;
        input.pop_women = 120;
        input.place_men = 60;
        input.pop_men = 30;
        assert_eq!(
            daily_expectation(&input).unwrap(),
            BigRational::new((105 * 133 * 51).into(), (365_000 * 100).into())
        );
        input.place_men = 0;
        input.pop_men = 0;
        assert_eq!(
            daily_expectation(&input).unwrap(),
            BigRational::from_integer(0.into())
        );
        input.adult_women = 111;
        assert!(daily_expectation(&input).is_none());
    }

    #[test]
    fn held_food_modifier_interpolates_and_clamps() {
        for (n, d, expected) in [
            (0, 1, 900),
            (1, 2, 900),
            (3, 4, 950),
            (1, 1, 1000),
            (3, 2, 1050),
            (2, 1, 1100),
            (3, 1, 1100),
        ] {
            assert_eq!(
                held_factor(Some(&BigRational::new(n.into(), d.into()))),
                BigRational::from_integer(expected.into())
            );
        }
        assert_eq!(held_factor(None), BigRational::from_integer(1000.into()));
    }

    #[test]
    fn multiplicity_has_separate_exact_shares_and_stable_ties() {
        let mut plan = DeliveryPlan::default();
        let mut counts = [0_u64; 3];
        let mut first_twin = 0;
        let mut first_triplet = 0;
        for delivery in 1..=6400 {
            let babies = plan.multiplicity();
            counts[usize::from(babies - 1)] += 1;
            if babies == 2 && first_twin == 0 {
                first_twin = delivery;
            }
            if babies == 3 && first_triplet == 0 {
                first_triplet = delivery;
            }
        }
        assert_eq!(counts, [6319, 80, 1]);
        assert_eq!((first_twin, first_triplet), (40, 2186));
        assert_eq!(plan.multiplicity, [0; 3]);
    }

    #[test]
    fn hourly_credit_waits_for_a_woman_and_noon_discards_only_whole_blocked_deliveries() {
        let mut plan = DeliveryPlan::default();
        plan.plan_day(1_500_000);
        for _ in 0..24 {
            assert!(plan.accrue_hour());
        }
        assert!(!plan.take_delivery(false));
        let mut bytes = Vec::new();
        plan.encode(&mut bytes).unwrap();
        let mut loaded = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
        assert!(loaded.take_delivery(true));
        assert!(!loaded.take_delivery(true));
        plan.plan_day(500_000);
        loaded.plan_day(500_000);
        assert_eq!(plan, loaded);
        for _ in 0..24 {
            assert!(loaded.accrue_hour());
        }
        assert!(loaded.take_delivery(true));
    }

    #[test]
    fn noon_rounds_once_and_spreads_whole_millionths_without_loss() {
        let mut plan = DeliveryPlan::default();
        assert!(plan.plan_exact(&BigRational::new(7.into(), 2_000_000.into())));
        assert_eq!(plan.daily_millionths, 4);
        assert!(plan.plan_exact(&BigRational::new(3.into(), 1_000_000.into())));
        for hour in 1_u8..=24 {
            assert!(plan.accrue_hour());
            assert_eq!(plan.credit, u128::from(hour / 8));
        }
        assert!(!plan.accrue_hour());
        let before = plan.clone();
        assert!(!plan.plan_exact(&BigRational::from_integer((-1).into())));
        assert_eq!(plan, before);
    }

    #[test]
    fn sex_carry_allocates_512_boys_per_thousand_babies() {
        let mut plan = DeliveryPlan::default();
        let boys = (0..1000)
            .filter(|_| plan.baby_sex() == crate::population::Sex::Man)
            .count();
        assert_eq!(boys, 512);
    }

    #[test]
    fn stillbirth_and_maternal_carries_follow_the_delivery_size_and_survive_save() {
        let mut plan = DeliveryPlan::default();
        let hunger = BigRational::from_integer(3.into());
        let mut stillborn = 0;
        let mut maternal = 0;
        for index in 0..1000 {
            stillborn += usize::from(plan.stillborn(3, &hunger).unwrap());
            maternal += usize::from(plan.mother_dies(3).unwrap());
            if index == 420 {
                let mut bytes = Vec::new();
                plan.encode(&mut bytes).unwrap();
                plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!((stillborn, maternal), (360, 36));
        let before = plan.clone();
        assert!(plan.stillborn(4, &hunger).is_none());
        assert!(plan.mother_dies(0).is_none());
        assert_eq!(plan, before);
    }

    #[test]
    fn stillbirth_hunger_interpolates_at_the_specified_weights() {
        for (weight, numerator, denominator) in [
            (1000, 1, 1),
            (925, 5, 4),
            (850, 3, 2),
            (775, 9, 4),
            (700, 3, 1),
            (600, 3, 1),
        ] {
            assert_eq!(
                stillbirth_hunger(&BigRational::from_integer(weight.into())),
                Some(BigRational::new(numerator.into(), denominator.into()))
            );
        }
        assert!(stillbirth_hunger(&BigRational::from_integer((-1).into())).is_none());
    }

    #[test]
    fn inherited_conditions_use_recessive_and_x_linked_rates_with_saved_sex_carries() {
        use crate::genetics::{Dominance, Mendelian, Mode, ShowsIn};
        use crate::population::Sex;
        let mut rule = Mendelian {
            mode: Mode::Ordinary,
            dominance: Dominance::Recessive,
            penetrance: 1_000_000_000,
            allele: 20_000_000,
            shows_in: ShowsIn::Both,
        };
        assert_eq!(
            genetic_probability(&rule, rule.allele, Sex::Man),
            Some(BigRational::new(1.into(), 2500.into()))
        );
        let mut plan = DeliveryPlan::default();
        let mut affected = 0;
        let mut women_affected = 0;
        for index in 0..2500 {
            affected += usize::from(
                plan.genetic_affects("cystic_fibrosis", &rule, rule.allele, Sex::Man)
                    .unwrap(),
            );
            women_affected += usize::from(
                plan.genetic_affects("cystic_fibrosis", &rule, rule.allele, Sex::Woman)
                    .unwrap(),
            );
            if index == 1249 {
                let mut bytes = Vec::new();
                plan.encode(&mut bytes).unwrap();
                plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!((affected, women_affected), (1, 1));
        rule.mode = Mode::X;
        rule.allele = 200_000;
        assert_eq!(
            genetic_probability(&rule, rule.allele, Sex::Man),
            Some(BigRational::new(1.into(), 5000.into()))
        );
        assert_eq!(
            genetic_probability(&rule, rule.allele, Sex::Woman),
            Some(BigRational::new(1.into(), 25_000_000.into()))
        );
        let before = plan.clone();
        assert!(
            plan.genetic_affects("", &rule, rule.allele, Sex::Man)
                .is_none()
        );
        assert!(
            plan.genetic_affects("bleeder", &rule, 1_000_000_001, Sex::Man)
                .is_none()
        );
        assert_eq!(plan, before);
    }

    #[test]
    fn birth_defect_combines_both_sources_and_marks_live_babies_only_once() {
        let mut plan = DeliveryPlan::default();
        let hunger = BigRational::from_integer(3.into());
        let mut defects = 0;
        for index in 0..1000 {
            defects += usize::from(plan.birth_defect(&hunger).unwrap());
            if index == 499 {
                let mut bytes = Vec::new();
                plan.encode(&mut bytes).unwrap();
                plan = DeliveryPlan::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(defects, 8);
        assert!(childhood_mark(true, true, true));
        assert!(childhood_mark(true, true, false));
        assert!(childhood_mark(true, false, true));
        assert!(!childhood_mark(false, true, true));
        assert!(!childhood_mark(true, false, false));
        let before = plan.clone();
        assert!(
            plan.birth_defect(&BigRational::from_integer((-1).into()))
                .is_none()
        );
        assert_eq!(plan, before);
    }
}
