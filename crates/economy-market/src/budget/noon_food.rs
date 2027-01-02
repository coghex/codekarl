//! A household's food at noon by its uses: what each can count on of the goods on offer, what its classes order instead where a good
//! runs short, and what that leaves for the rest of its list (CK-874).

use super::{BUILDING_TIER, Destination, Fewer, Want, overflow};
use crate::diet_classes::{FoodOrder, FoodUseKind, OnOffer, share_out};
use crate::{DataError, Rules, food_lots::HomeFood, missing_data};
use std::collections::BTreeMap;

/// Units that a home wants of a food for one use, and how many of them are on offer after the uses before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Portion {
    pub(crate) good: usize,
    pub(crate) units: u128,
    pub(crate) offered: u128,
}

/// What a home's food comes to at noon.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct NoonFood {
    /// The use that is served first at the front: what mends a body, the goods that the diet names, those on trial, and the classes.
    pub(crate) portions: Vec<Portion>,
    /// The home's targets, if its classes order anything else than before.
    pub(crate) targets: Option<Vec<u128>>,
}

/// Counts every unit on offer for one use of a home's food, and orders again for its classes if one of them is left short.
///
/// The orders for all other uses stand. A class asks for its goods in the order to buy them, each as far as it is on offer. One that
/// finds no food which the home may still take keeps its first wish, of which nothing is on offer.
pub(crate) fn noon_food(
    rules: &Rules,
    home: &HomeFood,
    offered: &[u128],
) -> Result<NoonFood, DataError> {
    let mut left = offered.to_vec();
    let mut portions = Vec::with_capacity(home.mends.len() + home.orders.len());
    let mut count = |left: &mut [u128], good: usize, units: u128| {
        let offered = units.min(left[good]);
        left[good] -= offered;
        portions.push(Portion {
            good,
            units,
            offered,
        });
        offered == units
    };
    for mend in &home.mends {
        count(&mut left, mend.good, mend.units);
    }
    let of_class = |order: &&FoodOrder| matches!(order.kind, FoodUseKind::Class(_));
    for order in home.orders.iter().filter(|order| !of_class(order)) {
        count(&mut left, order.good, order.units);
    }
    let first: Vec<FoodOrder> = home.orders.iter().filter(of_class).copied().collect();
    let mut rest = left.clone();
    let mut goods = first.iter();
    let enough = goods.all(|order| {
        let units = &mut rest[order.good];
        let enough = *units >= order.units;
        *units = units.saturating_sub(order.units);
        enough
    });
    let Some(known) = home.known.as_ref().filter(|_| !enough) else {
        for order in &first {
            count(&mut left, order.good, order.units);
        }
        return Ok(NoonFood {
            portions,
            targets: None,
        });
    };
    let kcal: Vec<u64> = rules.goods.iter().map(|good| good.kcal).collect();
    let rates: Vec<u32> = rules.goods.iter().map(|good| good.spoil_ppm).collect();
    let fail = || missing_data("market.food".into(), "invalid class order or overflow");
    let offers = OnOffer {
        units: &mut left,
        first: &home.orders,
    };
    let again = (known.orders_again(&kcal, &rates, offers)).ok_or_else(fail)?;
    let wishes = again.unfilled.into_iter().map(|order| (order, false));
    let mut classes: Vec<(FoodOrder, bool)> = (again.orders.iter().filter(of_class))
        .map(|&order| (order, true))
        .chain(wishes)
        .collect();
    classes.sort_by_key(|(order, _)| order.kind);
    let mut targets = home.targets.clone();
    for order in &first {
        targets[order.good] = targets[order.good].saturating_sub(order.units);
    }
    for (order, on_offer) in classes {
        let sum = targets[order.good].checked_add(order.units);
        targets[order.good] = sum.ok_or_else(overflow)?;
        portions.push(Portion {
            good: order.good,
            units: order.units,
            offered: if on_offer { order.units } else { 0 },
        });
    }
    Ok(NoonFood {
        portions,
        targets: (targets != home.targets).then_some(targets),
    })
}

/// What a home's rows for food leave to the rest of its list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FoodRows {
    /// The units on offer that a row takes from later uses, by its place in the list: those that it is funded for.
    pub(crate) taken: BTreeMap<usize, u128>,
    /// The rows with units for a use that comes too late for a good on offer.
    pub(crate) fewer: Fewer,
}

/// Lays the portions of a home's food over the rows that its first sharing funded. Of each good they fill the near need first, then
/// what mends a body and then the rest. A row's whole funded units go to its portions in that order, and its money by their units.
///
/// A portion of which nothing is left on offer does not bid, and its money is free for what makes the good. One of which a part is on
/// offer bids for all of it, as it does where the good has one use. A row without a portion counts as on offer.
pub(crate) fn food_rows(
    rows: &[Want],
    portions: &[Portion],
    offered: &[u128],
) -> Result<FoodRows, DataError> {
    let mut found = FoodRows::default();
    let mut queues = BTreeMap::<usize, Vec<Open>>::new();
    for portion in portions.iter().filter(|portion| portion.units > 0) {
        queues.entry(portion.good).or_default().push(Open {
            units: portion.units,
            offered: portion.offered,
            on_offer: portion.offered > 0,
        });
    }
    let place = |row: &Want| match row.destination {
        Destination::Household(good) if row.tier < BUILDING_TIER => Some((good, 2 * row.tier)),
        Destination::Mend { good, .. } => Some((good, 1)),
        _ => None,
    };
    let mut food: Vec<(usize, usize, usize)> = (rows.iter().enumerate())
        .filter_map(|(at, row)| place(row).map(|(good, step)| (good, step, at)))
        .filter(|(good, ..)| offered[*good] > 0 && queues.contains_key(good))
        .collect();
    food.sort_unstable();
    for (good, _, at) in food {
        let row = &rows[at];
        let queue = queues.get_mut(&good).ok_or_else(overflow)?;
        let (mut open, mut funded) = (row.units, row.funded);
        let (mut taken, mut late) = (0_u128, 0_u128);
        // The units of the row's parts, and whether each is on offer.
        let mut parts = Vec::new();
        for portion in queue.iter_mut() {
            let units = open.min(portion.units);
            if units == 0 {
                continue;
            }
            let on_offer = units.min(portion.offered);
            let paid = units.min(funded);
            taken += paid.min(on_offer);
            portion.units -= units;
            portion.offered -= on_offer;
            open -= units;
            funded -= paid;
            if !portion.on_offer {
                late += units;
            }
            parts.push((units, portion.on_offer));
        }
        // What no portion explains stands as it did.
        taken += open.min(funded);
        found.taken.insert(at, taken);
        if late == 0 {
            continue;
        }
        parts.push((open, true));
        let units: Vec<u128> = parts.iter().map(|&(units, _)| units).collect();
        let money = share_out(row.funded_value, &units).ok_or_else(overflow)?;
        let unsold = found.fewer.unsold.entry(good).or_default();
        for ((_, on_offer), money) in parts.into_iter().zip(money) {
            if !on_offer {
                *unsold = unsold.checked_add(money).ok_or_else(overflow)?;
            }
        }
        found.fewer.units.insert(at, row.units - late);
    }
    Ok(found)
}

/// What the rows have not yet used of a portion.
struct Open {
    units: u128,
    offered: u128,
    on_offer: bool,
}
