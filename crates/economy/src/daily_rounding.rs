//! Exact cumulative month-to-date rounding for daily recipe quantities.

use ck_sim::{Canonical, CanonicalError, Reader};
use num_bigint::BigUint;

/// Whether this cumulative quantity is posted upward or downward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Input and container debits round up.
    Up,
    /// Recipe output rounds down.
    Down,
}

/// A non-negative cumulative quantity, saved as a whole part and a reduced fraction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonthlyRound {
    whole: u64,
    numerator: Vec<u8>,
    denominator: Vec<u8>,
}

impl Canonical for MonthlyRound {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.whole.encode(out)?;
        self.numerator.encode(out)?;
        self.denominator.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            whole: u64::decode(input)?,
            numerator: Vec::decode(input)?,
            denominator: Vec::decode(input)?,
        })
    }
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn as_small(bytes: &[u8]) -> Option<u128> {
    if bytes.len() > 16 {
        return None;
    }
    let mut buf = [0; 16];
    buf[..bytes.len()].copy_from_slice(bytes);
    Some(u128::from_le_bytes(buf))
}

fn small_bytes(value: u128) -> Vec<u8> {
    if value == 0 {
        return Vec::new();
    }
    let bytes = value.to_le_bytes();
    let length = bytes.iter().rposition(|&byte| byte != 0).unwrap_or(0) + 1;
    bytes[..length].to_vec()
}

impl MonthlyRound {
    /// Whether the saved fraction is a canonical, reduced proper fraction.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if self.numerator.is_empty() || self.denominator.is_empty() {
            return self.numerator.is_empty() && self.denominator.is_empty();
        }
        if self.numerator.last() == Some(&0) || self.denominator.last() == Some(&0) {
            return false;
        }
        let mut left = BigUint::from_bytes_le(&self.numerator);
        let mut right = BigUint::from_bytes_le(&self.denominator);
        if left == BigUint::from(0_u8) || left >= right {
            return false;
        }
        while right != BigUint::from(0_u8) {
            let remainder = &left % &right;
            left = right;
            right = remainder;
        }
        left == BigUint::from(1_u8)
    }

    /// Read the exact cumulative amount without applying its posting direction.
    #[must_use]
    pub(crate) fn as_fraction(&self) -> Option<crate::fractions::Fraction> {
        if !self.is_valid() {
            return None;
        }
        let whole = crate::fractions::Fraction::integer(u128::from(self.whole));
        if self.numerator.is_empty() {
            return Some(whole);
        }
        Some(whole.add(&crate::fractions::Fraction::new(
            crate::bigint::Big::from_le_bytes(&self.numerator),
            crate::bigint::Big::from_le_bytes(&self.denominator),
        )))
    }

    /// The part of a milliunit left over, which an amount rounded down has not posted yet.
    pub(crate) fn unposted(&self) -> Option<crate::fractions::Fraction> {
        self.as_fraction()?
            .sub(&crate::fractions::Fraction::integer(u128::from(self.whole)))
    }

    /// The exact milliunits already debited beyond this month's exact use.
    pub(crate) fn prepaid(&self) -> Option<crate::fractions::Fraction> {
        let exact = self.as_fraction()?;
        if self.numerator.is_empty() {
            return Some(crate::fractions::Fraction::integer(0));
        }
        let fractional = exact.sub(&crate::fractions::Fraction::integer(u128::from(self.whole)))?;
        crate::fractions::Fraction::integer(1).sub(&fractional)
    }

    /// The amount with nothing left of it but what is debited beyond its use, or none where nothing is. The next uses take that first.
    pub(crate) fn only_prepaid(self) -> Option<Self> {
        (!self.numerator.is_empty()).then_some(Self { whole: 0, ..self })
    }

    /// Add an exact non-negative quantity and return today's incremental debit or output.
    /// Returns `None` without changing the state for invalid fractions or overflow.
    #[must_use]
    pub fn add(&mut self, amount: u128, divisor: u128, direction: Direction) -> Option<u64> {
        if divisor == 0
            || self.numerator.last() == Some(&0)
            || self.denominator.last() == Some(&0)
            || self.numerator.is_empty() != self.denominator.is_empty()
        {
            return None;
        }
        let old_posted = self.whole.checked_add(u64::from(
            direction == Direction::Up && !self.numerator.is_empty(),
        ))?;
        let integral = u64::try_from(amount / divisor).ok()?;
        let mut whole = self.whole.checked_add(integral)?;
        let part = amount % divisor;
        let (numerator, denominator, extra) = if self.numerator.is_empty() {
            let common = gcd(part, divisor);
            (
                small_bytes(part / common),
                small_bytes(divisor / common),
                0_u64,
            )
        } else if let (Some(old_num), Some(old_den)) =
            (as_small(&self.numerator), as_small(&self.denominator))
        {
            if old_den == 0 || old_num == 0 || old_num >= old_den || gcd(old_num, old_den) != 1 {
                return None;
            }
            let common = gcd(old_den, divisor);
            let left = divisor / common;
            let right = old_den / common;
            let fast = old_num
                .checked_mul(left)
                .and_then(|a| part.checked_mul(right).and_then(|b| a.checked_add(b)))
                .zip(old_den.checked_mul(left));
            if let Some((mut n, d)) = fast {
                let extra = u64::try_from(n / d).ok()?;
                n %= d;
                let reduced = gcd(n, d);
                (small_bytes(n / reduced), small_bytes(d / reduced), extra)
            } else {
                Self::add_wide(&self.numerator, &self.denominator, part, divisor)?
            }
        } else {
            Self::add_wide(&self.numerator, &self.denominator, part, divisor)?
        };
        whole = whole.checked_add(extra)?;
        let denominator = if numerator.is_empty() {
            Vec::new()
        } else {
            denominator
        };
        let posted = whole.checked_add(u64::from(
            direction == Direction::Up && !numerator.is_empty(),
        ))?;
        let delta = posted.checked_sub(old_posted)?;
        self.whole = whole;
        self.numerator = numerator;
        self.denominator = denominator;
        Some(delta)
    }

    /// Add an exact integer fraction, including values wider than 128 bits.
    #[must_use]
    pub(crate) fn add_fraction(
        &mut self,
        amount: &crate::fractions::Fraction,
        direction: Direction,
    ) -> Option<u64> {
        if let (Some(numerator), Some(denominator)) =
            (amount.numerator.to_u128(), amount.denominator.to_u128())
        {
            return self.add(numerator, denominator, direction);
        }
        if !self.is_valid() {
            return None;
        }
        let numerator = BigUint::from_bytes_le(&amount.numerator.to_le_bytes());
        let denominator = BigUint::from_bytes_le(&amount.denominator.to_le_bytes());
        if denominator == BigUint::from(0_u8) {
            return None;
        }
        let old_posted = self.whole.checked_add(u64::from(
            direction == Direction::Up && !self.numerator.is_empty(),
        ))?;
        let prior_n = BigUint::from_bytes_le(&self.numerator);
        let prior_d = if self.denominator.is_empty() {
            BigUint::from(1_u8)
        } else {
            BigUint::from_bytes_le(&self.denominator)
        };
        let combined_n = prior_n * &denominator + numerator * &prior_d;
        let combined_d = prior_d * denominator;
        let added = u64::try_from(&combined_n / &combined_d).ok()?;
        let mut fraction_n = combined_n % &combined_d;
        let mut fraction_d = combined_d;
        if fraction_n != BigUint::from(0_u8) {
            let (mut a, mut b) = (fraction_n.clone(), fraction_d.clone());
            while b != BigUint::from(0_u8) {
                let r = &a % &b;
                a = b;
                b = r;
            }
            fraction_n /= &a;
            fraction_d /= a;
        }
        let whole = self.whole.checked_add(added)?;
        let has_fraction = fraction_n != BigUint::from(0_u8);
        let posted = whole.checked_add(u64::from(direction == Direction::Up && has_fraction))?;
        let delta = posted.checked_sub(old_posted)?;
        self.whole = whole;
        self.numerator = if has_fraction {
            fraction_n.to_bytes_le()
        } else {
            Vec::new()
        };
        self.denominator = if has_fraction {
            fraction_d.to_bytes_le()
        } else {
            Vec::new()
        };
        Some(delta)
    }

    fn add_wide(
        old_num: &[u8],
        old_den: &[u8],
        part: u128,
        divisor: u128,
    ) -> Option<(Vec<u8>, Vec<u8>, u64)> {
        let old_numerator = BigUint::from_bytes_le(old_num);
        let old_denominator = BigUint::from_bytes_le(old_den);
        if old_numerator == BigUint::from(0_u8)
            || old_denominator == BigUint::from(0_u8)
            || old_numerator >= old_denominator
        {
            return None;
        }
        let (mut prior, mut next) = (old_numerator.clone(), old_denominator.clone());
        while next != BigUint::from(0_u8) {
            let remainder = &prior % &next;
            prior = next;
            next = remainder;
        }
        if prior != BigUint::from(1_u8) {
            return None;
        }
        let mut numerator = &old_numerator * divisor + BigUint::from(part) * &old_denominator;
        let denominator = old_denominator * divisor;
        let extra = u64::try_from(&numerator / &denominator).ok()?;
        numerator %= &denominator;
        let (mut left, mut right) = (numerator.clone(), denominator.clone());
        while right != BigUint::from(0_u8) {
            let remainder = &left % &right;
            left = right;
            right = remainder;
        }
        let numerator = numerator / &left;
        let numerator = if numerator == BigUint::from(0_u8) {
            Vec::new()
        } else {
            numerator.to_bytes_le()
        };
        Some((numerator, (denominator / left).to_bytes_le(), extra))
    }
}

fn post(
    rows: &mut std::collections::BTreeMap<u32, std::collections::BTreeMap<u32, MonthlyRound>>,
    owner: u32,
    good: u32,
    numerator: u128,
    denominator: u128,
    direction: Direction,
) -> Option<u64> {
    if denominator == 0 {
        return None;
    }
    if numerator == 0 {
        return Some(0);
    }
    let mut next = rows
        .get(&owner)
        .and_then(|goods| goods.get(&good))
        .cloned()
        .unwrap_or_default();
    let posted = next.add(numerator, denominator, direction)?;
    rows.entry(owner).or_default().insert(good, next);
    Some(posted)
}

impl crate::RecipeState {
    /// Preview a pooled input's next month-to-date debit without posting it.
    /// Morning reservations use the same rounding basis as processing.
    #[must_use]
    pub fn preview_daily_input(
        &self,
        method: u32,
        good: u32,
        numerator: u128,
        denominator: u128,
    ) -> Option<u64> {
        if denominator == 0 {
            return None;
        }
        if numerator == 0 {
            return Some(0);
        }
        self.monthly_inputs
            .get(&method)
            .and_then(|goods| goods.get(&good))
            .cloned()
            .unwrap_or_default()
            .add(numerator, denominator, Direction::Up)
    }

    /// Preview a pooled exact input amount of arbitrary integer width.
    #[must_use]
    pub(crate) fn preview_daily_fraction(
        &self,
        method: u32,
        good: u32,
        amount: &crate::fractions::Fraction,
    ) -> Option<u64> {
        self.monthly_inputs
            .get(&method)
            .and_then(|goods| goods.get(&good))
            .cloned()
            .unwrap_or_default()
            .add_fraction(amount, Direction::Up)
    }

    /// Post the exact pooled input amount selected by daily processing.
    #[must_use]
    pub(crate) fn post_daily_fraction(
        &mut self,
        method: u32,
        good: u32,
        amount: &crate::fractions::Fraction,
    ) -> Option<u64> {
        let mut next = self
            .monthly_inputs
            .get(&method)
            .and_then(|goods| goods.get(&good))
            .cloned()
            .unwrap_or_default();
        let posted = next.add_fraction(amount, Direction::Up)?;
        if amount.numerator != crate::bigint::Big::default() {
            self.monthly_inputs
                .entry(method)
                .or_default()
                .insert(good, next);
        }
        Some(posted)
    }

    /// Post one level's exact output milliunits, rounding down over the month.
    #[must_use]
    pub(crate) fn post_daily_output_fraction(
        &mut self,
        level: u32,
        good: u32,
        amount: &crate::fractions::Fraction,
    ) -> Option<u64> {
        let mut next = self
            .monthly_outputs
            .get(&level)
            .and_then(|goods| goods.get(&good))
            .cloned()
            .unwrap_or_default();
        let posted = next.add_fraction(amount, Direction::Down)?;
        if amount.numerator != crate::bigint::Big::default() {
            self.monthly_outputs
                .entry(level)
                .or_default()
                .insert(good, next);
        }
        Some(posted)
    }

    /// Post one level and output good's container milliunits, rounding up.
    #[must_use]
    pub(crate) fn post_daily_container_fraction(
        &mut self,
        level: u32,
        good: u32,
        amount: &crate::fractions::Fraction,
    ) -> Option<u64> {
        let mut next = self
            .monthly_containers
            .get(&level)
            .and_then(|goods| goods.get(&good))
            .cloned()
            .unwrap_or_default();
        let posted = next.add_fraction(amount, Direction::Up)?;
        if amount.numerator != crate::bigint::Big::default() {
            self.monthly_containers
                .entry(level)
                .or_default()
                .insert(good, next);
        }
        Some(posted)
    }

    /// Post a pooled method's exact cumulative physical-good input, rounding up.
    #[must_use]
    pub fn post_daily_input(
        &mut self,
        method: u32,
        good: u32,
        numerator: u128,
        denominator: u128,
    ) -> Option<u64> {
        post(
            &mut self.monthly_inputs,
            method,
            good,
            numerator,
            denominator,
            Direction::Up,
        )
    }

    /// Post one level's exact cumulative output, rounding down.
    #[must_use]
    pub fn post_daily_output(
        &mut self,
        level: u32,
        good: u32,
        numerator: u128,
        denominator: u128,
    ) -> Option<u64> {
        post(
            &mut self.monthly_outputs,
            level,
            good,
            numerator,
            denominator,
            Direction::Down,
        )
    }

    /// Post one level's cumulative container need for an output good, rounding up.
    #[must_use]
    pub fn post_daily_container(
        &mut self,
        level: u32,
        good: u32,
        numerator: u128,
        denominator: u128,
    ) -> Option<u64> {
        post(
            &mut self.monthly_containers,
            level,
            good,
            numerator,
            denominator,
            Direction::Up,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ck519_month_rounding_posts_only_the_change_in_the_cumulative_total() {
        let mut containers = MonthlyRound::default();
        let mut sum = 0;
        for day in 1..=30 {
            let debit = containers.add(1, 2, Direction::Up).unwrap();
            assert_eq!(debit, u64::from(day % 2 == 1));
            sum += debit;
            if day == 15 {
                let mut bytes = Vec::new();
                containers.encode(&mut bytes).unwrap();
                containers = MonthlyRound::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(sum, 15);
        let mut pooled_inputs = MonthlyRound::default();
        assert_eq!(pooled_inputs.add(125, 1, Direction::Up), Some(125));
        let mut output = MonthlyRound::default();
        assert_eq!(output.add(2, 5, Direction::Down), Some(0));
        assert_eq!(output.add(2, 5, Direction::Down), Some(0));
        assert_eq!(output.add(2, 5, Direction::Down), Some(1));
        let mut mixed = MonthlyRound::default();
        assert_eq!(mixed.add(1, 3, Direction::Down), Some(0));
        assert_eq!(mixed.add(1, 6, Direction::Down), Some(0));
        assert_eq!(mixed.add(1, 2, Direction::Down), Some(1));
        let mut wide = MonthlyRound::default();
        assert_eq!(wide.add(1, u128::MAX, Direction::Down), Some(0));
        assert_eq!(wide.add(1, u128::MAX - 1, Direction::Down), Some(0));
        assert!(wide.is_valid());
        let mut invalid = MonthlyRound {
            whole: 0,
            numerator: vec![2],
            denominator: vec![4],
        };
        let before = invalid.clone();
        assert!(!invalid.is_valid());
        assert_eq!(invalid.add(1, 2, Direction::Up), None);
        assert_eq!(invalid, before);
    }

    #[test]
    fn ck519_recipe_rounding_accepts_wide_integer_fractions() {
        let a = crate::fractions::Fraction::ratio(u128::MAX - 1, u128::MAX);
        let value = a.mul(&a);
        assert!(value.denominator.to_u128().is_none());
        let mut carry = MonthlyRound::default();
        assert_eq!(carry.add_fraction(&value, Direction::Up), Some(1));
        assert_eq!(carry.add_fraction(&value, Direction::Up), Some(1));
        assert!(carry.is_valid());
    }

    #[test]
    fn ck519_recipe_rounding_maps_survive_a_reload() {
        let mut recipe = crate::RecipeState::default();
        let before = recipe.clone();
        assert_eq!(recipe.preview_daily_input(2, 7, 1, 2), Some(1));
        assert_eq!(recipe, before);
        assert_eq!(recipe.post_daily_input(2, 7, 1, 2), Some(1));
        assert_eq!(recipe.preview_daily_input(2, 7, 1, 2), Some(0));
        assert_eq!(recipe.post_daily_output(4, 9, 2, 5), Some(0));
        let mut bytes = Vec::new();
        recipe.encode(&mut bytes).unwrap();
        let mut loaded = crate::RecipeState::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(loaded, recipe);
        assert_eq!(loaded.post_daily_input(2, 7, 1, 2), Some(0));
        assert_eq!(loaded.post_daily_output(4, 9, 3, 5), Some(1));
        let before = loaded.clone();
        assert_eq!(loaded.post_daily_container(4, 9, 1, 0), None);
        assert_eq!(loaded, before);
    }

    #[test]
    fn ck519_payday_resets_monthly_rounding_and_shearing_basis() {
        let mut rules = crate::fixtures::shipped();
        crate::tests::flatten_pasture(&mut rules);
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let (building_index, level_index, good) = state.places[0]
            .buildings
            .iter()
            .enumerate()
            .find_map(|(building_index, building)| {
                building
                    .level_records
                    .iter()
                    .enumerate()
                    .find_map(|(level_index, level)| {
                        level
                            .unpaid_work
                            .keys()
                            .next()
                            .map(|good| (building_index, level_index, good.clone()))
                    })
            })
            .unwrap();
        let building = &mut state.places[0].buildings[building_index];
        let level_number = building.level_records[level_index].number;
        let good_index =
            u32::try_from(rules.goods.iter().position(|item| item.id == good).unwrap()).unwrap();
        assert_eq!(
            building.level_records[level_index]
                .unpaid_month
                .entry(good)
                .or_default()
                .add(1, 2, Direction::Down),
            Some(0)
        );
        building.level_records[level_index]
            .shear_month
            .add_day(10, 8000)
            .unwrap();
        assert_eq!(
            building
                .recipe_state
                .post_daily_output(level_number, good_index, 1, 2),
            Some(0)
        );
        crate::run_closing_payday(
            &rules,
            &mut state,
            ck_sim::Date {
                year: 768,
                month: 2,
                day: 1,
                hour: 0,
            },
        )
        .unwrap();
        let building = &state.places[0].buildings[building_index];
        assert!(building.recipe_state.monthly_outputs.is_empty());
        assert!(building.level_records[level_index].unpaid_month.is_empty());
        assert_eq!(
            building.level_records[level_index].shear_month.factor_pm(),
            Some(1000)
        );
    }
}
