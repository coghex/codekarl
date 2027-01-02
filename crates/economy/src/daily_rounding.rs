//! Exact cumulative month-to-date rounding for daily recipe quantities.

pub use crate::state_records::work::Direction;
pub use crate::state_records::work::MonthlyRound;
#[cfg(test)]
use ck_sim::{Canonical, Reader};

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

/// Preview a pooled input's next month-to-date debit without posting it.
/// Morning reservations use the same rounding basis as processing.
#[must_use]
pub fn preview_daily_input(
    state: &crate::RecipeState,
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
    state
        .monthly_inputs
        .get(&method)
        .and_then(|goods| goods.get(&good))
        .cloned()
        .unwrap_or_default()
        .add(numerator, denominator, Direction::Up)
}

/// Preview a pooled exact input amount of arbitrary integer width.
#[must_use]
pub(crate) fn preview_daily_fraction(
    state: &crate::RecipeState,
    method: u32,
    good: u32,
    amount: &crate::fractions::Fraction,
) -> Option<u64> {
    state
        .monthly_inputs
        .get(&method)
        .and_then(|goods| goods.get(&good))
        .cloned()
        .unwrap_or_default()
        .add_fraction(amount, Direction::Up)
}

/// Post the exact pooled input amount selected by daily processing.
#[must_use]
pub(crate) fn post_daily_fraction(
    state: &mut crate::RecipeState,
    method: u32,
    good: u32,
    amount: &crate::fractions::Fraction,
) -> Option<u64> {
    let mut next = state
        .monthly_inputs
        .get(&method)
        .and_then(|goods| goods.get(&good))
        .cloned()
        .unwrap_or_default();
    let posted = next.add_fraction(amount, Direction::Up)?;
    if amount.numerator != crate::bigint::Big::default() {
        state
            .monthly_inputs
            .entry(method)
            .or_default()
            .insert(good, next);
    }
    Some(posted)
}

/// Post one level's exact output milliunits, rounding down over the month.
#[must_use]
pub(crate) fn post_daily_output_fraction(
    state: &mut crate::RecipeState,
    level: u32,
    good: u32,
    amount: &crate::fractions::Fraction,
) -> Option<u64> {
    let mut next = state
        .monthly_outputs
        .get(&level)
        .and_then(|goods| goods.get(&good))
        .cloned()
        .unwrap_or_default();
    let posted = next.add_fraction(amount, Direction::Down)?;
    if amount.numerator != crate::bigint::Big::default() {
        state
            .monthly_outputs
            .entry(level)
            .or_default()
            .insert(good, next);
    }
    Some(posted)
}

/// Post one level and output good's container milliunits, rounding up.
#[must_use]
pub(crate) fn post_daily_container_fraction(
    state: &mut crate::RecipeState,
    level: u32,
    good: u32,
    amount: &crate::fractions::Fraction,
) -> Option<u64> {
    let mut next = state
        .monthly_containers
        .get(&level)
        .and_then(|goods| goods.get(&good))
        .cloned()
        .unwrap_or_default();
    let posted = next.add_fraction(amount, Direction::Up)?;
    if amount.numerator != crate::bigint::Big::default() {
        state
            .monthly_containers
            .entry(level)
            .or_default()
            .insert(good, next);
    }
    Some(posted)
}

/// Post a pooled method's exact cumulative physical-good input, rounding up.
#[must_use]
pub fn post_daily_input(
    state: &mut crate::RecipeState,
    method: u32,
    good: u32,
    numerator: u128,
    denominator: u128,
) -> Option<u64> {
    post(
        &mut state.monthly_inputs,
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
    state: &mut crate::RecipeState,
    level: u32,
    good: u32,
    numerator: u128,
    denominator: u128,
) -> Option<u64> {
    post(
        &mut state.monthly_outputs,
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
    state: &mut crate::RecipeState,
    level: u32,
    good: u32,
    numerator: u128,
    denominator: u128,
) -> Option<u64> {
    post(
        &mut state.monthly_containers,
        level,
        good,
        numerator,
        denominator,
        Direction::Up,
    )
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
        assert_eq!(preview_daily_input(&recipe, 2, 7, 1, 2), Some(1));
        assert_eq!(recipe, before);
        assert_eq!(post_daily_input(&mut recipe, 2, 7, 1, 2), Some(1));
        assert_eq!(preview_daily_input(&recipe, 2, 7, 1, 2), Some(0));
        assert_eq!(post_daily_output(&mut recipe, 4, 9, 2, 5), Some(0));
        let mut bytes = Vec::new();
        recipe.encode(&mut bytes).unwrap();
        let mut loaded = crate::RecipeState::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(loaded, recipe);
        assert_eq!(post_daily_input(&mut loaded, 2, 7, 1, 2), Some(0));
        assert_eq!(post_daily_output(&mut loaded, 4, 9, 3, 5), Some(1));
        let before = loaded.clone();
        assert_eq!(post_daily_container(&mut loaded, 4, 9, 1, 0), None);
        assert_eq!(loaded, before);
    }
}
