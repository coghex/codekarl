//! The last helping of a supper (CK-832): the homes that are still hungry eat what would spoil in the place's buildings before the next
//! noon.
//!
//! The year before the start and play both bring the homes, and what their buildings can give without breaking a hold.

use super::plate::{DietShare, Foods, usual_plate};
use crate::{PlaceState, ReceiptCaps, Rules, spoilage::coming_loss};
use std::collections::BTreeMap;

/// A home that has eaten less than it burns today.
pub(crate) struct Hungry<'a> {
    home: usize,
    eaten: u64,
    burn: u64,
    diet: &'a [DietShare],
}

/// The home on this list, if its plate leaves it hungry. None if its plate cannot be summed.
pub(crate) fn if_hungry<'a>(
    hungry: &mut Vec<Hungry<'a>>,
    home: usize,
    plate: &[u64],
    burn: u64,
    diet: &'a [DietShare],
) -> Option<()> {
    let eaten = plate
        .iter()
        .try_fold(0_u64, |sum, &kcal| sum.checked_add(kcal))?;
    if eaten < burn {
        hungry.push(Hungry {
            home,
            eaten,
            burn,
            diet,
        });
    }
    Some(())
}

/// The units of each fresh food that the buildings can give, by good and then in the place's order.
#[derive(Debug, Default)]
pub(crate) struct Offers(BTreeMap<usize, Vec<(usize, u64)>>);

impl Offers {
    /// Of every building's own fresh food, the units that would spoil until the next noon, as far as they are `free`. A building's
    /// `caps` are those that its next pass of spoilage goes by.
    pub(crate) fn of<C: ReceiptCaps>(
        rules: &Rules,
        place: &PlaceState,
        foods: &Foods,
        caps: impl Fn(usize) -> C,
        mut free: impl FnMut(usize, usize) -> Option<u64>,
    ) -> Option<Self> {
        let mut offers = Self::default();
        for (index, building) in place.buildings.iter().enumerate() {
            let accounts = building.storehouse_accounts.as_ref();
            let own = accounts.map_or(&building.stock, |accounts| &accounts.communal);
            let mut definition = None;
            for good in foods.fresh() {
                if *own.get(good)? == 0 {
                    continue;
                }
                if definition.is_none() {
                    definition = rules.buildings.iter().find(|kind| kind.id == building.kind);
                }
                let loss = coming_loss(rules, building, definition?, good, &caps(index))?;
                if loss > 0 {
                    let units = loss.min(free(index, good)?);
                    if units > 0 {
                        offers.0.entry(good).or_default().push((index, units));
                    }
                }
            }
        }
        Some(offers)
    }

    /// Feeds the homes one after another up to what they burn, the one with the least of its need on its plate first. Of each food the
    /// fewest whole units are opened that hold what they eat of it, out of the buildings in their order.
    pub(crate) fn serve(&self, rules: &Rules, mut hungry: Vec<Hungry<'_>>) -> Option<Helpings> {
        let mut helpings = Helpings::default();
        if self.0.is_empty() {
            return Some(helpings);
        }
        hungry.sort_by(|a, b| {
            let a_part = u128::from(a.eaten) * u128::from(b.burn);
            let b_part = u128::from(b.eaten) * u128::from(a.burn);
            a_part.cmp(&b_part).then(a.home.cmp(&b.home))
        });
        let mut there = vec![0_u64; rules.goods.len()];
        for (&good, offers) in &self.0 {
            let units = offers
                .iter()
                .try_fold(0_u64, |sum, &(_, units)| sum.checked_add(units))?;
            there[good] = units.checked_mul(rules.goods[good].kcal)?;
        }
        let before = there.clone();
        for home in hungry {
            if there.iter().all(|&kcal| kcal == 0) {
                break;
            }
            let gap = home.burn - home.eaten;
            let plate = usual_plate(gap, home.diet, std::slice::from_ref(&there))?;
            for (there, eaten) in there.iter_mut().zip(&plate) {
                *there = there.checked_sub(*eaten)?;
            }
            helpings.plates.insert(home.home, plate);
        }
        for (&good, offers) in &self.0 {
            let eaten = before[good] - there[good];
            let of_unit = rules.goods[good].kcal;
            let units = eaten.div_ceil(of_unit);
            let mut lacks = units;
            for &(building, most) in offers {
                let units = most.min(lacks);
                if units > 0 {
                    helpings.opened.push((building, good, units));
                    lacks -= units;
                }
            }
            if units > 0 {
                let left = units.checked_mul(of_unit)?.checked_sub(eaten)?;
                helpings.foods.insert(good, Shared { eaten, left });
            }
        }
        Some(helpings)
    }
}

/// The calories that the homes ate of one food, and what was left of its last unit, which is thrown away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shared {
    pub(crate) eaten: u64,
    pub(crate) left: u64,
}

/// What the last helping gave.
#[derive(Debug, Default)]
pub(crate) struct Helpings {
    /// By home, the calories of each good.
    pub(crate) plates: BTreeMap<usize, Vec<u64>>,
    /// The units opened, each with its building and good.
    pub(crate) opened: Vec<(usize, usize, u64)>,
    /// By good.
    pub(crate) foods: BTreeMap<usize, Shared>,
}

impl Helpings {
    /// Whether the calories of these units, by good, are what the homes ate here and what was thrown away.
    pub(crate) fn balance(&self, rules: &Rules, opened: &[u64]) -> bool {
        opened.iter().enumerate().all(|(good, &units)| {
            let on_plates = self
                .plates
                .values()
                .try_fold(0_u128, |sum, plate| sum.checked_add(plate[good].into()));
            let left = self.foods.get(&good).map_or(0, |food| food.left);
            on_plates.and_then(|eaten| eaten.checked_add(left.into()))
                == u128::from(units).checked_mul(rules.goods[good].kcal.into())
        })
    }
}
