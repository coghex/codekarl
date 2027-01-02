//! Step R2 of the protection ledger (design §5.3): thirty days of the households' food, fuel and clothing.

use std::cmp::Ordering;

use super::super::{DataError, PlaceState, Rules, error};
use super::{Holding, Rows};

/// The reserve date's household values, which the caller supplies so that the ledger does not depend on steps not built yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Household {
    /// The place's daily food need in kcal: the sum of its pops' daily baselines.
    pub daily_kcal: u128,
    /// The place's daily survival heat in milliheat at the reserve date's degree-hours.
    pub daily_heat_milli: u128,
    /// The place's daily clothing wear in tenths of a person-day.
    pub daily_wear_tenths: u128,
    /// The pops' hearth balances in milliheat, which offset the fuel reserve (zero until fuel is burned).
    pub hearth_milli: u128,
    /// The pops' clothing balances in tenths, which offset the clothing reserve (zero until clothing is worn).
    pub clothing_tenths: u128,
}

const DAYS: u128 = 30;

/// A price per unit of supply, compared exactly.
#[derive(Clone, Copy, Debug)]
struct Ratio {
    num: u128,
    den: u128,
}

impl Ord for Ratio {
    fn cmp(&self, other: &Self) -> Ordering {
        self.num
            .saturating_mul(other.den)
            .cmp(&other.num.saturating_mul(self.den))
    }
}

impl PartialOrd for Ratio {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Ratio {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Ratio {}

/// One family's rule: what a unit contributes, how the units rank, and whether personal storehouse accounts count.
struct Family {
    need: u128,
    contribution: Vec<u128>,
    rank: Vec<Ratio>,
    accounts: bool,
}

/// The tier of a holding in this family, with its place in a tier's scan: source, pop and building index.
fn placing(place: &PlaceState, holding: Holding, accounts: bool) -> Option<(usize, [usize; 3])> {
    match holding {
        Holding::Pop(pop) => Some((1, [0, pop, 0])),
        Holding::PopAccount { building, pop } => accounts.then_some((1, [1, pop, building])),
        Holding::Communal(building) => Some((2, [0, 0, building])),
        Holding::Building(building) => {
            let tier = if place.buildings[building].storage.is_some() {
                4
            } else {
                3
            };
            Some((tier, [0, 0, building]))
        }
    }
}

/// Reserve the three families in turn from `free`, each from what the last left.
pub(super) fn reserve(
    rules: &Rules,
    place: &PlaceState,
    free: &mut Rows,
    reserved: &mut Rows,
    household: &Household,
) -> Result<(), DataError> {
    let overflow = || error("household need overflow");
    let goods = rules.goods.iter();
    let food = Family {
        need: household
            .daily_kcal
            .checked_mul(DAYS)
            .ok_or_else(overflow)?,
        contribution: goods.clone().map(|good| u128::from(good.kcal)).collect(),
        rank: goods
            .clone()
            .map(|good| Ratio {
                num: u128::from(good.spoil_ppm),
                den: 1,
            })
            .collect(),
        accounts: true,
    };
    let fuel_supply: Vec<u128> = goods
        .clone()
        .map(|good| good.category_supplied("fuel", 1))
        .collect();
    let fuel = Family {
        need: household
            .daily_heat_milli
            .checked_mul(DAYS)
            .ok_or_else(overflow)?
            .saturating_sub(household.hearth_milli),
        rank: price_per(rules, &fuel_supply),
        contribution: fuel_supply,
        accounts: false,
    };
    let wear: Vec<u128> = goods
        .clone()
        .map(|good| u128::from(good.clothing_person_days) * 10)
        .collect();
    let clothing = Family {
        need: household
            .daily_wear_tenths
            .checked_mul(DAYS)
            .ok_or_else(overflow)?
            .saturating_sub(household.clothing_tenths),
        rank: price_per(rules, &wear),
        contribution: wear,
        accounts: true,
    };
    for family in [&food, &fuel, &clothing] {
        take(place, family, free, reserved)?;
    }
    Ok(())
}

/// Each good's base price per unit of its supply; goods that supply nothing rank first and are never taken.
fn price_per(rules: &Rules, supply: &[u128]) -> Vec<Ratio> {
    rules
        .goods
        .iter()
        .zip(supply)
        .map(|(good, &supply)| Ratio {
            num: u128::from(good.base_price),
            den: supply.max(1),
        })
        .collect()
}

/// Take whole units tier by tier in scan order until the need is met, each as few as the rest of the need allows.
fn take(
    place: &PlaceState,
    family: &Family,
    free: &mut Rows,
    reserved: &mut Rows,
) -> Result<(), DataError> {
    let mut need = family.need;
    for tier in 1..=4 {
        if need == 0 {
            break;
        }
        let mut scan = Vec::new();
        for (&holding, row) in free.iter() {
            let Some((found, source)) = placing(place, holding, family.accounts) else {
                continue;
            };
            if found != tier {
                continue;
            }
            for (good, &units) in row.iter().enumerate() {
                if units > 0 && family.contribution[good] > 0 {
                    scan.push(((family.rank[good], source, good), holding));
                }
            }
        }
        scan.sort_by(|a, b| a.0.cmp(&b.0));
        for ((_, _, good), holding) in scan {
            if need == 0 {
                break;
            }
            let value = family.contribution[good];
            let row = free.get_mut(&holding).ok_or_else(|| error("missing row"))?;
            let units = row[good].min(u64::try_from(need.div_ceil(value)).unwrap_or(u64::MAX));
            row[good] -= units;
            let held = reserved
                .get_mut(&holding)
                .ok_or_else(|| error("missing row"))?;
            held[good] = held[good]
                .checked_add(units)
                .ok_or_else(|| error("reserve overflow"))?;
            need = need.saturating_sub(u128::from(units).saturating_mul(value));
        }
    }
    Ok(())
}
