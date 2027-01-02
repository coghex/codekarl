//! The money that a home has for the food it needs and for nothing else: what its last-resort grain is worth (CK-895).

use super::{Destination, Fewer, NEED_TIERS, Want, fund, overflow, up_to};
use crate::{DataError, Rules};

/// Whether a wish is for ready food that the home needs in its own store, and not for a comfort.
pub(crate) fn needs_food(rules: &Rules, row: &Want) -> Option<usize> {
    let (Destination::Household(good) | Destination::Mend { good, .. }) = row.destination else {
        return None;
    };
    (row.tier < NEED_TIERS && rules.goods[good].kcal > 0).then_some(good)
}

/// The units of a food that the home's money pays for as a need.
pub(crate) fn food_need(rules: &Rules, rows: &[Want], good: usize) -> u128 {
    let rows = rows
        .iter()
        .filter(|row| needs_food(rules, row) == Some(good));
    rows.fold(0, |sum, row| sum.saturating_add(row.funded))
}

/// Shares out such `money` among the needs for food that the budget has left, in their order, as far as others have them to sell.
pub(crate) fn fund_food(
    rules: &Rules,
    rows: &mut [Want],
    offered: &[u128],
    fewer: &Fewer,
    money: u128,
) -> Result<(), DataError> {
    let mut left = offered.to_vec();
    for row in rows.iter() {
        if let Some(good) = needs_food(rules, row) {
            left[good] = left[good].saturating_sub(row.funded);
        }
    }
    let mut chosen = Vec::new();
    let mut wishes = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let Some(good) = needs_food(rules, row) else {
            continue;
        };
        let most = fewer.units.get(&at).map_or(row.units, |&units| units);
        let units = most.min(row.units).saturating_sub(row.funded);
        let units = units.min(left[good]);
        if units == 0 {
            continue;
        }
        left[good] -= units;
        let wish = up_to(row, units)?;
        chosen.push(at);
        wishes.push(Want {
            funded: 0,
            funded_value: 0,
            ..wish
        });
    }
    fund(&mut wishes, money)?;
    for (at, wish) in chosen.into_iter().zip(wishes) {
        let row = &mut rows[at];
        row.funded = row.funded.checked_add(wish.funded).ok_or_else(overflow)?;
        let value = row.funded_value.checked_add(wish.funded_value);
        row.funded_value = value.ok_or_else(overflow)?.min(row.value);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ck895_this_money_pays_for_food_that_is_needed_and_on_offer() {
        let rules = crate::fixtures::rules();
        let good = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
        let [fish, honey, wool] = ["white_fish", "honey", "wool"].map(good);
        let row = |tier, units, funded, destination| Want {
            tier,
            units,
            value: units * 10,
            funded,
            funded_value: funded * 10,
            destination,
        };
        let first = Destination::Mend {
            good: honey,
            rank: 0,
        };
        let rows = [
            row(0, 8, 2, first),
            row(0, 30, 5, Destination::Household(fish)),
            row(0, 30, 0, Destination::Fuel),
            row(1, 50, 0, Destination::Household(fish)),
            row(1, 9, 0, Destination::Household(wool)),
            row(4, 7, 0, Destination::Household(honey)),
        ];
        let paid = |money, fish_on_offer, most: &[(usize, u128)]| {
            let mut rows = rows;
            let mut offered = vec![1_000; rules.goods.len()];
            offered[fish] = fish_on_offer;
            let fewer = Fewer {
                units: most.iter().copied().collect(),
                ..Fewer::default()
            };
            fund_food(&rules, &mut rows, &offered, &fewer, money).unwrap();
            assert!(rows.iter().all(|row| row.funded_value == row.funded * 10));
            assert_eq!(
                food_need(&rules, &rows, fish),
                rows[1].funded + rows[3].funded
            );
            rows.map(|row| row.funded)
        };
        assert_eq!(paid(0, 1_000, &[]), rows.map(|row| row.funded));
        // The mending food first, then the near days, then the rest.
        assert_eq!(paid(50, 1_000, &[]), [7, 5, 0, 0, 0, 0]);
        assert_eq!(paid(160, 1_000, &[]), [8, 15, 0, 0, 0, 0]);
        assert_eq!(paid(400, 1_000, &[]), [8, 30, 0, 9, 0, 0]);
        assert_eq!(paid(9_000, 1_000, &[]), [8, 30, 0, 50, 0, 0]);
        // No more than others sell, what the budget pays for included, and no more than the home may count on.
        assert_eq!(paid(9_000, 40, &[]), [8, 30, 0, 10, 0, 0]);
        assert_eq!(paid(9_000, 1_000, &[(1, 12), (3, 1)]), [8, 12, 0, 1, 0, 0]);
    }
}
