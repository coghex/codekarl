//! What still lacks on the usual plate when the food at home is eaten, out of the home's stores (CK-797, rule 8f).

use super::plate::Foods;
use crate::{HomeSize, Rules, apportion_food, pop_store_accepts};

/// The room that a home has once the food at home is on its plate.
#[derive(Clone, Copy)]
pub(super) struct Room<'a> {
    pub(super) home: HomeSize,
    /// The stock that is still in its store then.
    pub(super) kept: &'a [u64],
}

impl Room<'_> {
    /// How many of these units fit beside what `stock` holds. They take their room there.
    fn receive(self, rules: &Rules, stock: &mut [u64], good: usize, units: u64) -> Option<u64> {
        if units == 0 {
            return Some(0);
        }
        let fits = pop_store_accepts(rules, self.home, stock, good, units).ok()?;
        stock[good] = stock[good].checked_add(fits)?;
        Some(fits)
    }
}

/// Fills `left` calories of the plate `eaten` from the calories `away` that the home may still take of each food. `at_home` is what it
/// had at home, all of it eaten by now.
///
/// In proportion to `away`, if the units that are opened for it have room in the home together. If not, no more units count than have:
/// food by food, what keeps fewest days first, as many as what still lacks calls for. What finds no room stays off the plate.
pub(super) fn fill(
    rules: &Rules,
    foods: &Foods,
    eaten: &mut [u128],
    left: u128,
    away: &[u128],
    at_home: &[u64],
    room: Room<'_>,
) -> Option<()> {
    if left == 0 {
        return Some(());
    }
    let kcal = |good: usize| u128::from(rules.goods[good].kcal);
    // Of a unit that is opened already the rest needs no room.
    let opened = |good: usize| -> Option<u128> {
        let taken = eaten[good].saturating_sub(at_home[good].into());
        let rest = match taken.checked_rem(kcal(good)) {
            None | Some(0) => 0,
            Some(part) => kcal(good) - part,
        };
        Some(rest.min(away[good]))
    };
    let open = (0..away.len()).map(opened).collect::<Option<Vec<_>>>()?;
    let units = |good: usize, take: u128| -> Option<u64> {
        let closed = take.saturating_sub(open[good]);
        if closed == 0 {
            return Some(0);
        }
        u64::try_from(closed.div_ceil(kcal(good))).ok()
    };

    let mut portions = apportion_food(left, away).ok()?;
    let mut stock = room.kept.to_vec();
    let mut fits = true;
    for (good, &portion) in portions.iter().enumerate() {
        let units = units(good, portion)?;
        fits &= room.receive(rules, &mut stock, good, units)? == units;
    }
    if !fits {
        let mut stock = room.kept.to_vec();
        let mut counted = open.clone();
        let mut lacks = left.saturating_sub(counted.iter().sum());
        let mut order = (0..away.len())
            .filter(|&good| away[good] > open[good])
            .collect::<Vec<_>>();
        foods.order(&mut order);
        for good in order {
            let most = away[good].min(open[good].checked_add(lacks)?);
            let units = room.receive(rules, &mut stock, good, units(good, most)?)?;
            let more = (away[good] - open[good]).min(kcal(good) * u128::from(units));
            counted[good] += more;
            lacks = lacks.saturating_sub(more);
        }
        let there = counted.iter().sum::<u128>();
        portions = apportion_food(left.min(there), &counted).ok()?;
    }
    for (total, portion) in eaten.iter_mut().zip(portions) {
        *total = total.checked_add(portion)?;
    }
    Some(())
}
