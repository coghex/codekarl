//! A class of goods in a household's list of comforts, light among them (CK-729): the store it sets, the one member that is ordered for
//! it, what is held beyond it, and how members come home from the household's own account and buildings.

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use crate::{
    DataError, Good, PlaceState, PopState, Rules, TasteSnapshot, culture_goods,
    meal_energy::class_burning_order, missing_data, pop_market_holding,
};

/// The days of its share of the comforts a household keeps of a class.
const STORE_DAYS: u64 = 240;

/// A tier's name with the worth of a unit of a good in it.
type Tier = (&'static str, fn(&Good) -> u32);

/// The two tiers of comforts with what a unit of a good is worth in each.
pub(crate) const TIERS: [Tier; 2] = [
    ("niceties", |good| good.niceties_centi),
    ("luxuries", |good| good.luxuries_centi),
];

/// The classes in a tier's list: its keys that are no goods.
pub fn classes<'a>(
    rules: &'a Rules,
    profile: &'a BTreeMap<String, u16>,
) -> impl Iterator<Item = (&'a String, u16)> {
    profile
        .iter()
        .filter(|(key, _)| !rules.goods.iter().any(|good| good.id == **key))
        .map(|(key, &share)| (key, share))
}

/// A tier's list for a culture: a row for each good in the rules' order, then one for each class. A class is known when a member is,
/// is never under trial, and has no taste of its own. The class rows stand in the order of [`classes`].
pub(crate) fn comfort_rows(
    rules: &Rules,
    profile: &BTreeMap<String, u16>,
    culture: &[culture_goods::CultureGood],
    present: &[bool],
) -> Option<Vec<culture_goods::ProfileRow>> {
    let goods = profile
        .iter()
        .filter(|(key, _)| rules.goods.iter().any(|good| good.id == **key))
        .map(|(key, &share)| (key.clone(), share))
        .collect();
    let mut rows = culture_goods::profile_rows(rules, &goods, culture, present)?;
    for (class, share_pm) in classes(rules, profile) {
        rows.push(culture_goods::ProfileRow {
            share_pm,
            factor_pm: 1000,
            known: rules
                .goods
                .iter()
                .zip(culture)
                .any(|(good, entry)| entry.known && good.category_supplied(class, 1) > 0),
            present: false,
        });
    }
    Some(rows)
}

/// What a class in a household's list asks of it. Amounts of the class are in thousandths of its unit, as the goods' supplies are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComfortGroup {
    /// What the household keeps.
    pub(crate) store: u128,
    /// Every member with what a unit supplies, in the order they are burned at the day's prices.
    pub members: Vec<(usize, u128)>,
    /// The member that is ordered: the first its culture knows.
    pub chosen: Option<usize>,
}

impl ComfortGroup {
    pub(crate) fn supply(&self, good: usize) -> Option<u128> {
        self.members
            .iter()
            .find_map(|&(member, supply)| (member == good).then_some(supply))
    }

    /// The store in whole units of a member.
    #[must_use]
    #[inline]
    pub fn store_units(&self, good: usize) -> Option<u128> {
        self.supply(good).map(|supply| self.store.div_ceil(supply))
    }

    /// What the household holds of the class: its home and its own storehouse account, locked units included.
    ///
    /// # Errors
    /// Returns an error for an unknown home.
    pub fn held(&self, place: &PlaceState, pop: usize) -> Result<u128, DataError> {
        self.members
            .iter()
            .try_fold(0_u128, |sum, &(good, supply)| {
                pop_market_holding(place, pop, good)?
                    .checked_mul(supply)
                    .and_then(|value| sum.checked_add(value))
                    .ok_or_else(overflow)
            })
    }

    /// The first `near_pm` thousandths of the store.
    ///
    /// # Errors
    /// Returns an error for an unknown home.
    pub fn near(&self, near_pm: u16) -> Result<u128, DataError> {
        Ok(self
            .store
            .checked_mul(u128::from(near_pm))
            .ok_or_else(overflow)?
            .div_ceil(1000))
    }

    /// Whole units of the chosen member that fill the store's first `near_pm` thousandths, and those that fill the whole store.
    ///
    /// # Errors
    /// Returns an error when an amount is too large to count.
    pub fn lack(&self, held: u128, near_pm: u16) -> Result<(u128, u128), DataError> {
        let Some(supply) = self.chosen.and_then(|good| self.supply(good)) else {
            return Ok((0, 0));
        };
        let near = self.near(near_pm)?;
        let units = |target: u128| target.saturating_sub(held).div_ceil(supply);
        Ok((units(near), units(self.store)))
    }

    /// The whole units of each member held beyond the store: the last to burn goes first.
    pub(crate) fn beyond(
        &self,
        place: &PlaceState,
        pop: usize,
    ) -> Result<Vec<(usize, u128)>, DataError> {
        let mut left = self.held(place, pop)?.saturating_sub(self.store);
        let mut rows = Vec::with_capacity(self.members.len());
        for &(good, supply) in self.members.iter().rev() {
            let units = pop_market_holding(place, pop, good)?.min(left / supply);
            left -= units * supply;
            rows.push((good, units));
        }
        Ok(rows)
    }
}

/// The group a good belongs to among a household's.
#[must_use]
#[inline]
pub fn group_of(groups: &[ComfortGroup], good: usize) -> Option<&ComfortGroup> {
    groups.iter().find(|group| group.supply(good).is_some())
}

/// Caps what heat lets a household offer of a fuel that is also a listed comfort at what it holds beyond the store.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn cap_spare(
    groups: &[ComfortGroup],
    place: &PlaceState,
    pop: usize,
    spare: &mut [u64],
) -> Result<(), DataError> {
    for group in groups {
        for (good, units) in group.beyond(place, pop)? {
            spare[good] = spare[good].min(u64::try_from(units).unwrap_or(u64::MAX));
        }
    }
    Ok(())
}

/// The classes in a household's list with a store, at its culture's knowledge and taste and these prices, or with every
/// member known and the rules' prices where there is no culture.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn comfort_groups(
    rules: &Rules,
    pop: &PopState,
    taste: Option<&TasteSnapshot<'_>>,
    prices_milli: &[u64],
) -> Result<Vec<ComfortGroup>, DataError> {
    let prices_milli = if taste.is_some() { prices_milli } else { &[] };
    let fail = || missing_data("market.comfort".into(), "invalid class of comforts");
    let Some(profiles) = rules.comfort_profiles.get(&pop.kind) else {
        return Ok(Vec::new());
    };
    if TIERS.iter().all(|(tier, _)| {
        profiles
            .get(*tier)
            .is_none_or(|profile| classes(rules, profile).next().is_none())
    }) {
        return Ok(Vec::new());
    }
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .ok_or_else(fail)?;
    let culture = taste
        .map(|taste| {
            taste
                .cultures
                .get(&pop.culture)
                .map(|entries| (entries.as_slice(), taste.present))
                .ok_or_else(fail)
        })
        .transpose()?;
    let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
    let wealth = 500_u16
        .checked_add(pop.consumption.luxuries_pm / 2)
        .ok_or_else(fail)?;
    let mut groups = Vec::new();
    for ((tier, value), expectation) in TIERS
        .into_iter()
        .zip([kind.niceties_expectation_pm, kind.luxuries_expectation_pm])
    {
        let Some(profile) = profiles.get(tier) else {
            continue;
        };
        let total = ExactRatio::new(
            BigInt::from(people)
                * BigInt::from(100)
                * BigInt::from(expectation)
                * BigInt::from(STORE_DAYS),
            BigInt::from(1000),
        );
        let targets = if let Some((entries, present)) = culture {
            culture_goods::exact_group_targets(
                &total,
                &comfort_rows(rules, profile, entries, present).ok_or_else(fail)?,
                rules.goods_foundation.trial_pm,
                wealth,
                100,
            )
            .ok_or_else(fail)?
            .split_off(rules.goods.len())
        } else {
            classes(rules, profile)
                .map(|(_, share)| &total * BigInt::from(share) / BigInt::from(1000))
                .collect()
        };
        for ((class, _), target) in classes(rules, profile).zip(targets) {
            let members = class_burning_order(rules, class, prices_milli);
            let &(first, supply) = members.first().ok_or_else(fail)?;
            let worth = value(&rules.goods[first]);
            if worth == 0 {
                return Err(fail());
            }
            let store = (target * BigInt::from(supply) / BigInt::from(worth)).ceil();
            let store = u128::try_from(store.to_integer()).map_err(|_| fail())?;
            if store == 0 {
                continue;
            }
            let chosen = members
                .iter()
                .map(|&(good, _)| good)
                .find(|&good| culture.is_none_or(|(entries, _)| entries[good].known));
            // A class in both tiers keeps the larger store, as a good does.
            if let Some(same) = groups
                .iter_mut()
                .find(|group: &&mut ComfortGroup| group.members == members)
            {
                same.store = same.store.max(store);
                continue;
            }
            groups.push(ComfortGroup {
                store,
                members,
                chosen,
            });
        }
    }
    Ok(groups)
}

/// Sets each member's target so that, against the household's spendable holding, the chosen one is wanted for what the store lacks and
/// each is spare for what is held beyond it.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn set_member_targets(
    groups: &[ComfortGroup],
    place: &PlaceState,
    supply: &PlaceState,
    pop: usize,
    targets: &mut [u128],
) -> Result<(), DataError> {
    for group in groups {
        let (_, lack) = group.lack(group.held(place, pop)?, 1000)?;
        for (good, beyond) in group.beyond(place, pop)? {
            let spendable = pop_market_holding(supply, pop, good)?;
            let wanted = if group.chosen == Some(good) { lack } else { 0 };
            targets[good] = (spendable - beyond.min(spendable))
                .checked_add(wanted)
                .ok_or_else(overflow)?;
        }
    }
    Ok(())
}

/// Brings a household's listed classes home in whole units, in the order they are burned: from its own account while the home's unlocked
/// stock is under the store, then from the buildings it has a share in while what it holds is. The month of light that a church keeps for
/// its services comes last, and only while the home holds less than the near part of its store (CK-801).
#[expect(
    clippy::too_many_arguments,
    reason = "The draw reads the same ownership, allowances and locks as the day's fuel and clothing."
)]
pub(crate) fn draw_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    taste: Option<&TasteSnapshot<'_>>,
    prices: &[u64],
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    locks: &crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
) -> Result<(), DataError> {
    let fail = || {
        missing_data(
            "comfort.draw".into(),
            "invalid stock or arithmetic overflow",
        )
    };
    for group in comfort_groups(rules, &place.pops[pop_index], taste, prices)? {
        draw_account(rules, place, pop_index, &group, locks)?;
        let mut held = group.held(place, pop_index)?;
        if held >= group.store {
            continue;
        }
        let buildings = crate::unlocked_buildings(rules, place, locks).ok_or_else(fail)?;
        let protected = crate::unlocked_supply_protection(rules, place, &buildings, prices)?;
        let services =
            crate::church_light::kept_from_homes(rules, place, prices, locks, &protected)?;
        let near = group.near(rules.comfort_near_pm)?;
        let order = crate::needs_draw_order(&place.buildings);
        let passes = order.iter().map(|&building| (building, false));
        let months = order
            .iter()
            .filter(|building| services.contains_key(building));
        for (building, month) in passes.chain(months.map(|&building| (building, true))) {
            let shares = owners.get(building).ok_or_else(fail)?;
            if shares[pop_index] == 0 {
                continue;
            }
            let store = if month { near } else { group.store };
            for &(good, supply) in &group.members {
                if held >= store {
                    break;
                }
                let accounts = &place.buildings[building].storehouse_accounts;
                let storehouse = accounts.is_some();
                let physical = accounts
                    .as_ref()
                    .map_or(place.buildings[building].stock[good], |accounts| {
                        accounts.communal[good]
                    });
                let key = u32::try_from(good).map_err(|_| fail())?;
                let mut available = locks
                    .building_available(building, crate::contracts::Resource::Good(key), physical)
                    .ok_or_else(fail)?
                    .saturating_sub(protected[building][good]);
                let kept = services.get(&building).map_or(0, |row| row[good]);
                let pool = if month {
                    available = available.min(kept);
                    crate::TurnPool::WorkshopMonth(good)
                } else {
                    available = available.saturating_sub(kept);
                    crate::TurnPool::Free(good)
                };
                if storehouse {
                    available = available.min(allowances[pop_index][good]);
                } else {
                    available = turn.most(shares, building, pool, available);
                }
                let wanted = (store - held).div_ceil(supply).min(available.into());
                let offered = u64::try_from(wanted).map_err(|_| fail())?;
                let moved =
                    offered - crate::receive_pop(rules, &mut place.pops[pop_index], good, offered)?;
                if moved == 0 {
                    continue;
                }
                turn.took(building, pool, moved);
                let before = place.pops[pop_index].stock[good] - moved;
                let source = &mut place.buildings[building];
                let ages = if storehouse {
                    &mut source.recipe_state.communal_spoilage
                } else {
                    &mut source.recipe_state.stock_spoilage
                };
                ages.transfer(
                    &mut place.pops[pop_index].consumption.stock_spoilage,
                    key,
                    physical,
                    moved,
                    before,
                    1,
                )
                .ok_or_else(fail)?;
                let locked = locks.building_good_split(building, key).ok_or_else(fail)?;
                crate::daily_production::debit_building(
                    source,
                    good,
                    moved,
                    locked,
                    crate::daily_production::DrawSource::Ordinary,
                )
                .ok_or_else(fail)?;
                crate::workshop_earnings::taken_home(rules, source, good, moved, prices[good])?;
                if storehouse {
                    allowances[pop_index][good] -= moved;
                }
                held += u128::from(moved) * supply;
            }
        }
    }
    Ok(())
}

fn draw_account(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    group: &ComfortGroup,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    let fail = || missing_data("comfort.account".into(), "invalid account or its age");
    let owner = u32::try_from(pop_index).map_err(|_| fail())?;
    let mut home = 0_u128;
    for &(good, supply) in &group.members {
        let free = locks
            .personal_available(pop_index, good, place.pops[pop_index].stock[good])
            .ok_or_else(fail)?;
        home += u128::from(free) * supply;
    }
    for house in crate::storehouses(&place.buildings) {
        for &(good, supply) in &group.members {
            if home >= group.store {
                break;
            }
            let physical = place.buildings[house]
                .storehouse_accounts
                .as_ref()
                .and_then(|accounts| accounts.pops.get(pop_index)?.get(good).copied())
                .ok_or_else(fail)?;
            let available = locks
                .account_available(house, pop_index, good, physical)
                .ok_or_else(fail)?;
            let wanted = (group.store - home).div_ceil(supply).min(available.into());
            let offered = u64::try_from(wanted).map_err(|_| fail())?;
            let moved =
                offered - crate::receive_pop(rules, &mut place.pops[pop_index], good, offered)?;
            if moved == 0 {
                continue;
            }
            let key = u32::try_from(good).map_err(|_| fail())?;
            let before = place.pops[pop_index].stock[good] - moved;
            let accounts = &mut place.buildings[house].recipe_state.account_spoilage;
            let mut ages = accounts.remove(&owner).unwrap_or_default();
            ages.transfer(
                &mut place.pops[pop_index].consumption.stock_spoilage,
                key,
                physical,
                moved,
                before,
                1,
            )
            .ok_or_else(fail)?;
            if !ages.is_empty() {
                accounts.insert(owner, ages);
            }
            crate::debit_storehouse(&mut place.buildings[house], Some(pop_index), good, moved)?;
            home += u128::from(moved) * supply;
        }
    }
    Ok(())
}

fn overflow() -> DataError {
    missing_data("market.comfort".into(), "arithmetic overflow")
}
