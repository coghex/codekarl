//! The saved plan of deliveries of a pop.

use crate::state_records::disease::FlowCarry;
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigInt;
use std::collections::BTreeMap;

pub(crate) const DELIVERY: u128 = 1_000_000;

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
pub(crate) struct GeneticCarries {
    men: FlowCarry,
    women: FlowCarry,
}

impl Canonical for GeneticCarries {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.men.encode(out)?;
        self.women.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            men: FlowCarry::decode(input)?,
            women: FlowCarry::decode(input)?,
        })
    }
}

/// One pop's daily delivery expectation and exact per-delivery carries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeliveryPlan {
    /// Expected deliveries per day, in millionths, fixed at noon.
    pub daily_millionths: u64,
    /// Credit in millionths of a delivery.
    pub(crate) credit: u128,
    /// Number of hours already accrued in this noon-to-noon plan.
    hour: u8,
    /// Single, twin and triplet allocation carries in 1/6,400 units.
    pub(crate) multiplicity: [i64; 3],
    /// Boy allocation carry in per-mille.
    sex: u16,
    /// Stillbirth probability accumulated independently for every baby.
    stillbirth: FlowCarry,
    /// Maternal childbirth-death probability accumulated once per delivery.
    maternal_death: FlowCarry,
    /// Selection credit for adult and disabled mothers, updated for every delivery.
    pub(crate) maternal_selection: [i64; 2],
    /// Selection credit for unmarked and marked mothers.
    pub(crate) maternal_mark_selection: [i64; 2],
    /// Combined genetic and environmental birth-defect carry.
    birth_defect: FlowCarry,
    /// Independent iodine-related disability chance per baby.
    iodine_defect: FlowCarry,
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
    #[inline]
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
    #[inline]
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
        let stillbirth = FlowCarry::decode(input)?;
        let maternal_death = FlowCarry::decode(input)?;
        let maternal_selection = [i64::decode(input)?, i64::decode(input)?];
        let maternal_mark_selection = [i64::decode(input)?, i64::decode(input)?];
        let birth_defect = FlowCarry::decode(input)?;
        let iodine_defect = FlowCarry::decode(input)?;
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
