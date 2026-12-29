//! What a hungry home takes at supper of the food that its buildings have set aside for their recipes (CK-795): the barley, before the brewer.
//!
//! Only food that keeps is here: fresh food goes by its own rights. The workers' part and what estates and repairs hold are not in it.

use super::{
    draws_intake_and_targets::{MealPlaceCache, Store, take},
    fetch::Errand,
    plate::Foods,
};
use crate::{FreshRights, PlaceState, contracts::Resource, supply};

/// That food of a place on one evening. It is divided once, when a home first asks for it, among all the owners' homes that eat. A home takes
/// no more than its own part, and what it leaves goes to nobody else.
#[derive(Debug)]
pub(crate) struct RecipeFood {
    /// The homes that eat this evening.
    eats: Vec<bool>,
    rights: Option<FreshRights>,
}

/// The units of each food that a home may take, by building in the order in which it draws on them.
pub(super) type Open = Vec<(usize, Vec<u64>)>;

impl RecipeFood {
    pub(super) fn new(eats: Vec<bool>) -> Self {
        Self { eats, rights: None }
    }

    /// What the home may still take. Buildings that have nothing for it are left out.
    pub(super) fn open(
        &mut self,
        errand: &Errand<'_>,
        place: &PlaceState,
        cache: &mut MealPlaceCache,
    ) -> Option<Open> {
        if self.rights.is_none() {
            self.rights = Some(self.divide(errand, place, cache)?);
        }
        let rights = self.rights.as_ref()?;
        let mut rows = std::collections::BTreeMap::<usize, Vec<u64>>::new();
        for (building, good) in rights.stores() {
            if rights.most(errand.pop, building, good, 1) == 0 {
                continue;
            }
            let there = kept_back(errand, place, cache, building, good)?;
            let units = rights.most(errand.pop, building, good, there);
            if units > 0 {
                let empty = || vec![0; errand.rules.goods.len()];
                rows.entry(building).or_insert_with(empty)[good] = units;
            }
        }
        if rows.is_empty() {
            return Some(Vec::new());
        }
        let order = crate::needs_draw_order(&place.buildings);
        let rows = order
            .into_iter()
            .filter_map(|building| Some((building, rows.remove(&building)?)));
        Some(rows.collect())
    }

    fn divide(
        &self,
        errand: &Errand<'_>,
        place: &PlaceState,
        cache: &mut MealPlaceCache,
    ) -> Option<FreshRights> {
        let rules = errand.rules;
        let mut rights = FreshRights::of_recipes(rules.goods.len());
        for (building, state) in place.buildings.iter().enumerate() {
            if state.storehouse_accounts.is_some() || state.level_records.is_empty() {
                continue;
            }
            let kept = cache.protected(rules, place, errand.prices, errand.locks, errand.pop)?;
            let kept = kept.get(building)?;
            if !supply::holds_lasting_food(rules, kept) {
                continue;
            }
            let view = errand
                .locks
                .building_supply_view_unchecked(place, building, rules)?;
            let shares = errand.owners.get(building)?.iter().zip(&self.eats);
            let shares: Vec<_> = shares
                .map(|(&share, &eats)| if eats { share } else { 0 })
                .collect();
            let row = supply::recipe_food(rules, place, &view, building, errand.prices).ok()?;
            for (good, units) in row.into_iter().enumerate() {
                rights.divide(building, good, units, &shares).ok()?;
            }
        }
        Some(rights)
    }

    pub(super) fn took(&mut self, pop: usize, building: usize, good: usize, units: u64) {
        if let Some(rights) = &mut self.rights {
            rights.took(pop, building, good, units);
        }
    }

    /// Brings whole units home until the home has `lacking` calories more, or finds no more or no room: what spoils soonest first. Returns
    /// the calories brought.
    pub(super) fn fetch(
        &mut self,
        errand: &Errand<'_>,
        next: &mut PlaceState,
        cache: &mut MealPlaceCache,
        foods: &Foods,
        lacking: u128,
    ) -> Option<u128> {
        let open = self.open(errand, next, cache)?;
        let mut goods = (0..errand.rules.goods.len())
            .filter(|&good| open.iter().any(|(_, units)| units[good] > 0))
            .collect::<Vec<_>>();
        foods.order(&mut goods);
        let mut fetched = 0_u128;
        for good in goods {
            let kcal = u128::from(errand.rules.goods[good].kcal);
            for &(building, ref units) in &open {
                let asked = lacking.saturating_sub(fetched).div_ceil(kcal);
                let asked = u64::try_from(asked).map_or(units[good], |n| n.min(units[good]));
                if asked == 0 {
                    continue;
                }
                let home = &mut next.pops[errand.pop];
                let left = crate::receive_pop(errand.rules, home, good, asked).ok()?;
                let moved = asked.checked_sub(left)?;
                take(
                    errand.rules,
                    next,
                    errand.pop,
                    Store::Recipes(building),
                    good,
                    moved,
                    errand.prices,
                    errand.locks,
                )?;
                self.took(errand.pop, building, good, moved);
                fetched = fetched.checked_add(kcal * u128::from(moved))?;
            }
        }
        if fetched > 0 {
            cache.invalidate();
        }
        Some(fetched)
    }
}

/// The units of a food that a building keeps back for its work now, out of what nothing holds.
fn kept_back(
    errand: &Errand<'_>,
    place: &PlaceState,
    cache: &mut MealPlaceCache,
    building: usize,
    good: usize,
) -> Option<u64> {
    let physical = *place.buildings[building].stock.get(good)?;
    let resource = Resource::Good(u32::try_from(good).ok()?);
    let free = errand
        .locks
        .building_available(building, resource, physical)?;
    let kept = cache.protected(errand.rules, place, errand.prices, errand.locks, errand.pop)?;
    Some(free.min(*kept.get(building)?.get(good)?))
}
