//! A home's supper in play: its plate in two parts, with the keeper's work between them (CK-793).
//!
//! The food that keeps comes from what the home holds after its ordinary draw, which fetches what its diet calls for (CK-797). Fresh food
//! comes from every store it may draw on, by its right, whatever the home holds.

use super::{
    Eaten, FoodAhead, HouseholdBurn, MealDiet, MealPlaceCache, NoonMeal, Ready, Store,
    fetch::{Errand, Wants},
    from_stores::{self, Room},
    household_burn, household_needs,
    last_helping::{Helpings, Offers, if_hungry},
    last_resort::{self, eat_opened, open_units},
    meal_diet,
    meals_and_nutrients::{OwnTable, open_kcal},
    no_meal,
    plate::{DietShare, Foods, HomePlate, Needs},
    prepare_meal,
    recipe_food::RecipeFood,
    settle_meal, sun_millionths, take, use_household_salt,
};
use crate::{
    DailyConsumptionLedger, FreshRights, OwnerTurn, PlaceState, Rules,
    contracts::{PlaceEstateLocks, Resource},
    culture_goods::CultureGood,
    daily_production::{DrawSource, debit_building},
    spoilage,
    workers_part::{Crew, open_at_work},
};

#[cfg(test)]
#[path = "supper_tests.rs"]
mod tests;

/// What all homes of a place go by at one supper.
pub struct Table<'a> {
    /// The rules.
    pub rules: &'a Rules,
    /// The foods of the rules.
    pub foods: &'a Foods,
    /// The prices at which food is counted, in thousandths.
    pub prices: &'a [u64],
    /// The shares of the owners, by building and home.
    pub owners: &'a [Vec<u64>],
    /// The homes that the pass goes past, since they eat elsewhere this evening.
    pub no_supper: &'a [bool],
    /// The latitude in ten-thousandths of a degree.
    pub latitude: i32,
    /// The date of the supper.
    pub date: ck_sim::Date,
}

/// What the evening's takes change besides the place and its ledger.
pub struct Evening {
    /// What estates still hold in the place.
    pub locks: PlaceEstateLocks,
    /// What each home may still open, by good.
    pub allowances: Vec<Vec<u64>>,
    /// What the meals of the place worked out.
    pub cache: MealPlaceCache,
    pub(crate) rights: FreshRights,
    /// By building, the homes that work where a part of the food is the workers', and their rights in it (CK-796).
    crews: Vec<Option<Crew>>,
    workers: FreshRights,
    /// The food that keeps which the buildings have set aside for their recipes, for homes that are hungry beside it (CK-795).
    recipes: RecipeFood,
    households: Vec<HouseholdBurn>,
}

/// A home's meal between the first pass and the third.
pub(crate) struct OpenMeal {
    ready: Ready,
    plate: HomePlate,
    pantry_before: Vec<u64>,
    opened: Vec<u64>,
    salt: u64,
    /// The shares of its diet, the foods of each in the order in which they fill it.
    diet: Vec<DietShare>,
}

impl OpenMeal {
    /// The calories of a food on the home's plate.
    pub(crate) fn on_plate(&self, good: usize) -> u64 {
        self.plate.kcal.get(good).copied().unwrap_or(0)
    }
}

/// The units of each fresh food that a home may still take from each store, in the order in which it draws on them.
type Reach = Vec<(Store, Vec<u64>)>;

impl Evening {
    /// The units that a home may still open of the workers' part at a building, and what it is still owed there.
    #[cfg(test)]
    pub(crate) fn right_at_work(&self, pop: usize, building: usize, good: usize) -> (u64, u64) {
        let owed = self.crews[building]
            .as_ref()
            .map_or(0, |crew| crew.balances[pop]);
        (self.workers.most(pop, building, good, u64::MAX), owed)
    }
}

impl Table<'_> {
    /// Lays the table: the fresh food that each store holds free is divided among the homes that share it and eat.
    pub(crate) fn lay(
        &self,
        place: &PlaceState,
        locks: PlaceEstateLocks,
        allowances: Vec<Vec<u64>>,
    ) -> Option<Evening> {
        let households = (0..place.pops.len())
            .map(|pop| household_burn(self.rules, place, pop))
            .collect::<Option<Vec<_>>>()?;
        let mut evening = Evening {
            locks,
            allowances,
            cache: MealPlaceCache::at_supper(),
            rights: FreshRights::new(self.foods),
            crews: self.crews(place)?,
            workers: FreshRights::of_workers(self.rules.goods.len()),
            recipes: RecipeFood::new(
                (0..place.pops.len())
                    .map(|pop| !self.no_supper[pop] && households[pop].total > 0)
                    .collect(),
            ),
            households,
        };
        if place.pops.is_empty() {
            return Some(evening);
        }
        for building in 0..place.buildings.len() {
            for good in self.foods.fresh() {
                let units = self.free(place, &mut evening, building, good)?;
                self.divide(&mut evening, building, good, units)?;
            }
            for &good in place.buildings[building].workers_part.foods.keys() {
                let units = evening.locks.part(building, good);
                self.divide_part(&mut evening, building, usize::try_from(good).ok()?, units)?;
            }
        }
        Some(evening)
    }

    /// The homes that work at each building with a workers' part.
    fn crews(&self, place: &PlaceState) -> Option<Vec<Option<Crew>>> {
        place
            .buildings
            .iter()
            .enumerate()
            .map(|(index, building)| {
                let foods = &building.workers_part.foods;
                if foods.values().all(|food| food.counts == 0) {
                    return Some(None);
                }
                Crew::of(place, index, self.date).ok()
            })
            .collect()
    }

    /// The keeper has worked: `received` holds the units it put into each building's store, by good. They are divided as the others were, and
    /// where a store holds less than the rights still open in it, those are cut to what is there. Of a fresh food that it made, the
    /// workers' part is their homes'.
    pub(crate) fn after_keeper(
        &self,
        place: &PlaceState,
        evening: &mut Evening,
        locks: PlaceEstateLocks,
        received: &[Vec<u64>],
    ) -> Option<()> {
        let before = std::mem::replace(&mut evening.locks, locks);
        evening.cache.forget();
        evening.crews = self.crews(place)?;
        for (building, received) in received.iter().enumerate() {
            for (good, &units) in received.iter().enumerate() {
                if units > 0 && evening.rights.hold(good) {
                    let key = u32::try_from(good).ok()?;
                    let part = evening.locks.part(building, key);
                    let theirs = part.saturating_sub(before.part(building, key)).min(units);
                    self.divide_part(evening, building, good, theirs)?;
                    self.divide(evening, building, good, units - theirs)?;
                }
            }
        }
        for (building, good) in evening.workers.stores() {
            let there = evening.locks.part(building, u32::try_from(good).ok()?);
            evening.workers.fit(building, good, there).ok()?;
        }
        for (building, good) in evening.rights.stores() {
            let there = self.free(place, evening, building, good)?;
            evening.rights.fit(building, good, there).ok()?;
        }
        Some(())
    }

    fn divide(
        &self,
        evening: &mut Evening,
        building: usize,
        good: usize,
        units: u64,
    ) -> Option<()> {
        let shares: Vec<_> = self
            .owners
            .get(building)?
            .iter()
            .enumerate()
            .map(|(pop, &share)| {
                let eats = !self.no_supper[pop] && evening.households[pop].total > 0;
                if eats { share } else { 0 }
            })
            .collect();
        evening.rights.divide(building, good, units, &shares).ok()
    }

    /// Divides units of the workers' part among their homes that eat, by what each is owed.
    fn divide_part(
        &self,
        evening: &mut Evening,
        building: usize,
        good: usize,
        units: u64,
    ) -> Option<()> {
        let Some(crew) = evening.crews.get(building)?.as_ref() else {
            return Some(());
        };
        let shares: Vec<_> = crew
            .balances
            .iter()
            .enumerate()
            .map(|(pop, &balance)| {
                let eats = !self.no_supper[pop] && evening.households[pop].total > 0;
                if eats { balance } else { 0 }
            })
            .collect();
        evening.workers.divide(building, good, units, &shares).ok()
    }

    /// The units of a good that a building holds for its owners' homes. A storehouse's are those of the common store.
    fn free(
        &self,
        place: &PlaceState,
        evening: &mut Evening,
        building: usize,
        good: usize,
    ) -> Option<u64> {
        let state = &place.buildings[building];
        let accounts = state.storehouse_accounts.as_ref();
        let physical = *accounts
            .map_or(&state.stock, |accounts| &accounts.communal)
            .get(good)?;
        if physical == 0 {
            return Some(0);
        }
        let Evening { locks, cache, .. } = evening;
        let resource = Resource::Good(u32::try_from(good).ok()?);
        let unlocked = locks.building_available(building, resource, physical)?;
        // What is kept back of a fresh food for other work is a fixed part of the store, or all of it. So it stays right while the homes
        // take from the rest.
        let protected = cache.protected(self.rules, place, self.prices, locks, 0)?;
        let protected = *protected.get(building)?.get(good)?;
        #[cfg(debug_assertions)]
        cache.check_unmoved(self.rules, place, locks, building);
        Some(unlocked.saturating_sub(protected))
    }

    fn reach(&self, place: &PlaceState, evening: &mut Evening, pop: usize) -> Option<Reach> {
        let mut stores = Vec::new();
        stores.extend(crate::storehouses(&place.buildings).map(Store::Account));
        for index in crate::needs_draw_order(&place.buildings) {
            if place.buildings[index].storehouse_accounts.is_none() {
                stores.push(Store::Building(index));
            }
        }
        let common = crate::storehouses(&place.buildings).next();
        stores.extend(common.map(Store::Common));
        let mut reach = Vec::new();
        for store in stores {
            let mut units = vec![0; self.rules.goods.len()];
            for good in self.foods.fresh() {
                units[good] = self.most(place, evening, pop, store, good)?;
            }
            if units.iter().any(|&units| units > 0) {
                reach.push((store, units));
            }
        }
        for index in 0..place.buildings.len() {
            if let Some(units) = self.at_work(evening, pop, index)? {
                reach.push((Store::Workers(index), units));
            }
        }
        Some(reach)
    }

    /// The units of each food that the home may take of the workers' part at a building: within its rights, and of each food by itself no
    /// more than it is owed can pay. `cut_to_pay` sees to the foods together. None inside where that is nothing.
    #[expect(
        clippy::option_option,
        reason = "The outer option is a sum that cannot be reckoned; the inner one is a home without a part here."
    )]
    fn at_work(&self, evening: &Evening, pop: usize, index: usize) -> Option<Option<Vec<u64>>> {
        let Some(crew) = evening.crews.get(index)?.as_ref() else {
            return Some(None);
        };
        let balance = *crew.balances.get(pop)?;
        if balance == 0 {
            return Some(None);
        }
        let mut units = vec![0; self.rules.goods.len()];
        for (good, units) in units.iter_mut().enumerate() {
            let part = evening.locks.part(index, u32::try_from(good).ok()?);
            *units = self.payable(balance, good, evening.workers.most(pop, index, good, part))?;
        }
        Some(units.iter().any(|&units| units > 0).then_some(units))
    }

    /// How many of `units` of a food a home that is owed `balance` can pay for.
    fn payable(&self, balance: u64, good: usize, units: u64) -> Option<u64> {
        let price = *self.prices.get(good)?;
        Some(balance.checked_div(price).map_or(units, |n| n.min(units)))
    }

    /// A home that `eats` this opens of the workers' part at each building no more than it is owed there. Where it would, the dearest food
    /// that it would open gives way first. Returns whether anything did: then the plate has to be filled anew.
    fn cut_to_pay(
        &self,
        place: &PlaceState,
        evening: &Evening,
        pop: usize,
        eats: &[u64],
        reach: &mut Reach,
    ) -> Option<bool> {
        if !reach
            .iter()
            .any(|(store, _)| matches!(store, Store::Workers(_)))
        {
            return Some(false);
        }
        let home = &place.pops[pop];
        let mut bills: Vec<_> = reach.iter().map(|_| Vec::new()).collect();
        for (good, &kcal) in eats.iter().enumerate() {
            let lacks = kcal.saturating_sub(home.consumption.pantry_kcal[good]);
            if lacks == 0 {
                continue;
            }
            let lacks = lacks.div_ceil(self.rules.goods[good].kcal);
            let own = evening
                .locks
                .personal_available(pop, good, home.stock[good])?;
            let mut lacks = lacks.saturating_sub(own);
            for ((_, units), bill) in reach.iter().zip(&mut bills) {
                let taken = lacks.min(units[good]);
                if taken > 0 {
                    bill.push((*self.prices.get(good)?, good, taken));
                    lacks -= taken;
                }
            }
        }
        let mut cut = false;
        for ((store, units), mut bill) in reach.iter_mut().zip(bills) {
            let Store::Workers(index) = *store else {
                continue;
            };
            let balance = *evening.crews.get(index)?.as_ref()?.balances.get(pop)?;
            let worth = bill.iter().try_fold(0_u128, |sum, &(price, _, taken)| {
                sum.checked_add(u128::from(price) * u128::from(taken))
            })?;
            let mut over = worth.saturating_sub(balance.into());
            bill.sort_unstable_by_key(|&(price, good, _)| (std::cmp::Reverse(price), good));
            for (price, good, taken) in bill {
                if over == 0 {
                    break;
                }
                let price = u128::from(price);
                let less = u64::try_from(over.div_ceil(price)).map_or(taken, |n| n.min(taken));
                units[good] = taken - less;
                over = over.saturating_sub(u128::from(less) * price);
                cut = true;
            }
        }
        Some(cut)
    }

    /// Helpings for the plate out of what the home has and may still take, and what they need out of the stores. `more` puts them on the
    /// plate and says whether there are any. Returns whether a store gave any.
    #[expect(
        clippy::too_many_arguments,
        reason = "The helpings share the evening, the home, its plate and the ledger with the rest of the meal."
    )]
    fn help(
        &self,
        place: &mut PlaceState,
        evening: &mut Evening,
        pop: usize,
        meal: &mut OpenMeal,
        reach: &mut Reach,
        ledger: &mut DailyConsumptionLedger,
        more: impl Fn(&mut HomePlate, &[u64]) -> Option<bool>,
    ) -> Option<bool> {
        for (store, units) in reach.iter_mut() {
            if let Store::Workers(index) = *store {
                let balance = *evening.crews.get(index)?.as_ref()?.balances.get(pop)?;
                for (good, units) in units.iter_mut().enumerate().filter(|(_, n)| **n > 0) {
                    *units = self.payable(balance, good, *units)?;
                }
            }
        }
        loop {
            let units = self.together(place, evening, pop, reach)?;
            let there = calories(self.rules, &units, &place.pops[pop].consumption.pantry_kcal)?;
            let mut fuller = meal.plate.clone();
            if !more(&mut fuller, &there)? {
                return Some(false);
            }
            if !self.cut_to_pay(place, evening, pop, &fuller.kcal, reach)? {
                meal.plate = fuller;
                return self.bring(place, evening, pop, meal, reach, ledger);
            }
        }
    }

    /// How many units of a fresh food the home may still take from a store.
    fn most(
        &self,
        place: &PlaceState,
        evening: &mut Evening,
        pop: usize,
        store: Store,
        good: usize,
    ) -> Option<u64> {
        let (index, allowed) = match store {
            Store::Account(index) => {
                let accounts = place.buildings[index].storehouse_accounts.as_ref()?;
                let physical = *accounts.pops.get(pop)?.get(good)?;
                return evening.locks.account_available(index, pop, good, physical);
            }
            Store::Building(index) => (index, u64::MAX),
            Store::Common(index) => (index, *evening.allowances.get(pop)?.get(good)?),
            Store::Workers(_) | Store::Recipes(_) => return None,
        };
        let open = evening.rights.most(pop, index, good, allowed);
        if open == 0 {
            return Some(0);
        }
        Some(open.min(self.free(place, evening, index, good)?))
    }

    /// The first pass: the ordinary draw, the usual plate, and the helpings that a need it falls short of asks for. The plate's food is
    /// opened. None inside for a home with nobody to eat.
    #[expect(
        clippy::option_option,
        reason = "The outer option is a meal that cannot be reckoned; the inner one is a home with nobody in it."
    )]
    pub(crate) fn begin(
        &self,
        place: &mut PlaceState,
        evening: &mut Evening,
        pop: usize,
        culture: Option<&[CultureGood]>,
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<Option<OpenMeal>> {
        if evening.households.get(pop)?.total == 0 {
            return Some(None);
        }
        let ahead = FoodAhead::of(self.rules, place, pop)?;
        self.begin_ahead_of(&ahead, place, evening, pop, culture, ledger)
            .map(Some)
    }

    /// What the home's diet asks for now.
    fn diet(
        &self,
        place: &PlaceState,
        evening: &mut Evening,
        pop: usize,
        culture: Option<&[CultureGood]>,
    ) -> Option<MealDiet> {
        if evening.locks.is_empty() {
            return meal_diet(self.rules, place, pop, self.prices, culture);
        }
        let Evening { locks, cache, .. } = evening;
        cache.locked_meal_diet(self.rules, place, pop, self.prices, culture, locks, true)
    }

    /// The same for a home with somebody to eat, that has this food ahead.
    fn begin_ahead_of(
        &self,
        ahead: &FoodAhead,
        place: &mut PlaceState,
        evening: &mut Evening,
        pop: usize,
        culture: Option<&[CultureGood]>,
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<OpenMeal> {
        let rules = self.rules;
        let burn = evening.households.get(pop)?.total;
        let diet = self.diet(place, evening, pop, culture)?;
        let mut turn = OwnerTurn::of(pop, self.no_supper).with_rights(&mut evening.rights);
        let ready = prepare_meal(
            rules,
            place,
            pop,
            self.owners,
            &mut evening.allowances,
            ahead,
            burn,
            ledger,
            self.prices,
            &evening.locks,
            &mut turn,
            Some(&mut evening.cache),
            Some(OwnTable {
                wants: Wants {
                    foods: self.foods,
                    diet: &diet,
                },
                recipes: &mut evening.recipes,
            }),
        )?;
        let consumption = &mut place.pops[pop].consumption;
        if consumption.pantry_kcal.is_empty() {
            consumption.pantry_kcal = vec![0; rules.goods.len()];
        }
        let pantry_before = consumption.pantry_kcal.clone();
        let pantry: Vec<_> = crate::food_plan::ready_pantry(rules, &pantry_before).collect();
        if !valid(rules, place, pop) {
            return None;
        }

        let needs = Needs {
            amounts: household_needs(&rules.food_energy, &evening.households[pop])?,
            sun: sun_millionths(&rules.food_energy, self.latitude, self.date.month)?,
        };
        let own = self.together(place, evening, pop, &Vec::new())?;
        let at_home = calories(rules, &own, &pantry)?;
        let home = &place.pops[pop];
        // Its free food is eaten before it opens more for a gap.
        let kept = home.stock.iter().zip(&own).zip(&rules.goods);
        let kept = kept
            .map(|((all, own), good)| all.checked_sub(if good.kcal == 0 { 0 } else { *own }))
            .collect::<Option<Vec<_>>>()?;
        let room = Room {
            home: crate::HomeSize::of(rules, home).ok()?,
            kept: &kept,
        };
        let mut reach = self.reach(place, evening, pop)?;
        let entries = diet.plate_order(self.foods);
        let usual = loop {
            let units = self.together(place, evening, pop, &reach)?;
            let there = calories(rules, &units, &pantry)?;
            let held = there
                .iter()
                .try_fold(0_u128, |sum, &kcal| sum.checked_add(kcal.into()))?;
            let intake = u128::from(ready.requested).min(held);
            let usual = diet.supper(
                rules, self.foods, &needs, intake, &units, &pantry, &at_home, &entries, room,
            )?;
            if !self.cut_to_pay(place, evening, pop, &usual, &mut reach)? {
                break usual;
            }
        };
        let mut meal = OpenMeal {
            ready,
            plate: HomePlate::new(usual, needs),
            pantry_before,
            opened: vec![0; rules.goods.len()],
            salt: 0,
            diet: entries
                .into_iter()
                .map(|entry| DietShare {
                    weight: entry.share_ppm,
                    foods: entry.members,
                })
                .collect(),
        };
        let mut moved = self.bring(place, evening, pop, &mut meal, &mut reach, ledger)?;
        let hungry = |plate: &mut HomePlate, there: &[u64]| plate.hungry(self.foods, there);
        moved |= self.help(place, evening, pop, &mut meal, &mut reach, ledger, hungry)?;
        if moved {
            evening.cache.invalidate();
        }
        if self.eat_of_recipes(place, evening, pop, &mut meal, &own, ledger)? {
            evening.cache.invalidate();
        }
        let people = evening.households[pop].people();
        meal.salt = use_household_salt(rules, &mut place.pops[pop], people, ledger)?;
        Some(meal)
    }

    /// Fills what the plate lacks of the calories that the home asked for from its part of the food that its buildings keep for their
    /// recipes, as far as it has room (CK-795). `own` is what it held at home before the meal. Returns whether a building gave any.
    fn eat_of_recipes(
        &self,
        place: &mut PlaceState,
        evening: &mut Evening,
        pop: usize,
        meal: &mut OpenMeal,
        own: &[u64],
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<bool> {
        let rules = self.rules;
        let mut filled: Vec<u128> = meal.plate.kcal.iter().map(|&kcal| kcal.into()).collect();
        let gap = u128::from(meal.ready.requested).saturating_sub(filled.iter().sum());
        if gap == 0 {
            return Some(false);
        }
        let errand = Errand {
            rules,
            pop,
            owners: self.owners,
            prices: self.prices,
            locks: &evening.locks,
        };
        let open = evening.recipes.open(&errand, place, &mut evening.cache)?;
        if open.is_empty() {
            return Some(false);
        }
        let away = open_kcal(rules, &open)?;
        let gap = gap.min(away.iter().sum());
        // What it opened out of other stores for this plate has taken its room.
        let home = &place.pops[pop];
        let mut kept = home.stock.clone();
        for ((kept, &opened), &own) in kept.iter_mut().zip(&meal.opened).zip(own) {
            *kept = kept.checked_add(opened.saturating_sub(own))?;
        }
        let room = Room {
            home: crate::HomeSize::of(rules, home).ok()?,
            kept: &kept,
        };
        let before = meal.plate.kcal.clone();
        from_stores::fill(rules, self.foods, &mut filled, gap, &away, &before, room)?;
        meal.plate.kcal = filled
            .into_iter()
            .map(|kcal| u64::try_from(kcal).ok())
            .collect::<Option<_>>()?;
        let mut reach = open
            .into_iter()
            .map(|(building, units)| (Store::Recipes(building), units))
            .collect();
        self.bring(place, evening, pop, meal, &mut reach, ledger)
    }

    /// The third pass: second helpings of what will not keep, and the home eats its plate.
    pub(crate) fn finish(
        &self,
        place: &mut PlaceState,
        evening: &mut Evening,
        pop: usize,
        meal: &mut OpenMeal,
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<()> {
        let mut reach = self.reach(place, evening, pop)?;
        let second = |plate: &mut HomePlate, there: &[u64]| plate.second(self.foods, there);
        if self.help(place, evening, pop, meal, &mut reach, ledger, second)? {
            evening.cache.invalidate();
        }
        for (good, &kcal) in meal.plate.kcal.iter().enumerate() {
            if kcal > 0 {
                eat_opened(place, pop, good, kcal)?;
            }
        }
        Some(())
    }

    /// When all homes have eaten: what would spoil in the buildings until noon feeds those that are still hungry (CK-832). It goes into no
    /// store, and what is left of the last unit of a food is thrown away.
    pub(crate) fn last_helping(
        &self,
        place: &mut PlaceState,
        evening: &mut Evening,
        meals: &[Option<OpenMeal>],
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<Helpings> {
        let mut hungry = Vec::new();
        for (pop, meal) in meals.iter().enumerate() {
            if let Some(meal) = meal {
                let burn = evening.households.get(pop)?.total;
                if_hungry(&mut hungry, pop, &meal.plate.kcal, burn, &meal.diet)?;
            }
        }
        if hungry.is_empty() {
            return Some(Helpings::default());
        }
        let offers = Offers::of(
            self.rules,
            place,
            self.foods,
            |_| crate::LiveCaps,
            |building, good| {
                // The workers' part is in the locks as far as it counts today. The rest of it is theirs too.
                let key = u32::try_from(good).ok()?;
                let part = place.buildings[building].workers_part.foods.get(&key);
                let part = part.map_or(0, |food| food.units);
                let uncounted = part.saturating_sub(evening.locks.part(building, key));
                let free = self.free(place, evening, building, good)?;
                Some(free.saturating_sub(uncounted))
            },
        )?;
        let helpings = offers.serve(self.rules, hungry)?;
        for &(index, good, units) in &helpings.opened {
            let key = u32::try_from(good).ok()?;
            let building = &mut place.buildings[index];
            let recipe = &mut building.recipe_state;
            let (held, ages) = match &building.storehouse_accounts {
                Some(accounts) => (accounts.communal[good], &mut recipe.communal_spoilage),
                None => (building.stock[good], &mut recipe.stock_spoilage),
            };
            let age = ages.get(key);
            let gone = spoilage::moved_remainder(held, age, units)?;
            ages.set(key, age.checked_sub(gone)?);
            recipe.eaten_early.add(key, units, gone)?;
            let locked = evening.locks.building_good_split(index, key)?;
            debit_building(building, good, units, locked, DrawSource::Ordinary)?;
            // It is no opening of a home's own, so that no home has the good of it but the food.
            let opened = ledger.opened.get_mut(good)?;
            *opened = opened.checked_add(units)?;
        }
        if !helpings.opened.is_empty() {
            evening.cache.invalidate();
        }
        Some(helpings)
    }

    /// When nothing else is left to eat: every home that has had less than half of its burn eats its last resort, and then those that still
    /// have less kill animals for want of food, and eat of them (CK-895). `helpings` is what they had of the last helping. Only where grain
    /// must be milled; elsewhere the animals are killed before the meal.
    pub(crate) fn last_resort<'c>(
        &self,
        place: &mut PlaceState,
        evening: &mut Evening,
        meals: &mut [Option<OpenMeal>],
        helpings: &Helpings,
        culture: impl Fn(&str) -> Option<&'c [CultureGood]>,
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<()> {
        if !crate::food_plan::milling_active(self.rules) {
            return Some(());
        }
        let had = |meal: &OpenMeal, pop: usize| {
            let early = helpings.plates.get(&pop).into_iter().flatten();
            let mut rows = meal.plate.kcal.iter().chain(early);
            rows.try_fold(0_u64, |sum, &kcal| sum.checked_add(kcal))
        };
        for (pop, meal) in meals.iter_mut().enumerate() {
            let Some(meal) = meal else { continue };
            let had = (evening.households.get(pop)?.total, had(meal, pop)?);
            let Evening {
                locks,
                cache,
                allowances,
                ..
            } = evening;
            let raw = cache
                .grain
                .eat(&self.errand(pop, locks), place, allowances, had, ledger)?;
            raw.join(&mut meal.plate.kcal, &mut meal.opened)?;
        }
        evening.cache.invalidate();
        for (pop, meal) in meals.iter_mut().enumerate() {
            let Some(meal) = meal else { continue };
            let had = (evening.households.get(pop)?.total, had(meal, pop)?);
            let mut turn = OwnerTurn::of(pop, self.no_supper).with_rights(&mut evening.rights);
            let errand = self.errand(pop, &evening.locks);
            if !last_resort::slaughter(&errand, place, had, &mut turn, ledger)? {
                continue;
            }
            evening.cache.invalidate();
            let diet = self.diet(place, evening, pop, culture(&place.pops[pop].culture))?;
            let errand = self.errand(pop, &evening.locks);
            let more = meal.ready.requested.saturating_sub(had.1);
            let butchered = last_resort::eat_ready(&errand, place, more, Some(&diet), ledger)?;
            butchered.join(&mut meal.plate.kcal, &mut meal.opened)?;
        }
        Some(())
    }

    fn errand<'a>(&'a self, pop: usize, locks: &'a PlaceEstateLocks) -> Errand<'a> {
        Errand {
            rules: self.rules,
            pop,
            owners: self.owners,
            prices: self.prices,
            locks,
        }
    }

    /// The home's day of food: its plate, and with it what it had of the last helping. None is a home with nobody to eat.
    pub(crate) fn settle(
        &self,
        place: &mut PlaceState,
        evening: &Evening,
        pop: usize,
        meal: Option<OpenMeal>,
        early: Option<Vec<u64>>,
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<NoonMeal> {
        let rules = self.rules;
        let Some(meal) = meal else {
            return no_meal(rules, place, pop);
        };
        let eaten = Eaten {
            kcal: meal.plate.kcal.iter().map(|&kcal| kcal.into()).collect(),
            opened_units: meal.opened,
            pantry_before: meal.pantry_before,
            salt: meal.salt,
            early: early.unwrap_or_default(),
        };
        let household = &evening.households[pop];
        settle_meal(
            rules,
            place,
            pop,
            ledger,
            household,
            &meal.ready,
            eaten,
            (self.latitude, self.date.month),
            false,
        )
    }

    /// The units of each good that the home holds free, and of fresh food also those within its reach.
    fn together(
        &self,
        place: &PlaceState,
        evening: &Evening,
        pop: usize,
        reach: &Reach,
    ) -> Option<Vec<u64>> {
        let mut units = Vec::with_capacity(self.rules.goods.len());
        for (good, &stock) in place.pops[pop].stock.iter().enumerate() {
            let own = evening.locks.personal_available(pop, good, stock)?;
            units.push(
                reach
                    .iter()
                    .try_fold(own, |sum, (_, row)| sum.checked_add(row[good]))?,
            );
        }
        Some(units)
    }

    /// Opens as few whole units as the plate needs beyond the pantry: the home's own first, and then of fresh food those within its reach.
    /// What is opened for the plate needs no room in the home. Returns whether a store gave any.
    fn bring(
        &self,
        place: &mut PlaceState,
        evening: &mut Evening,
        pop: usize,
        meal: &mut OpenMeal,
        reach: &mut Reach,
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<bool> {
        let mut moved = false;
        for (good, &kcal) in meal.plate.kcal.iter().enumerate() {
            let pantry = place.pops[pop].consumption.pantry_kcal[good];
            let Some(lacks) = kcal.checked_sub(pantry).filter(|&lacks| lacks > 0) else {
                continue;
            };
            let mut lacks = lacks.div_ceil(self.rules.goods[good].kcal);
            let stock = place.pops[pop].stock[good];
            let own = lacks.min(evening.locks.personal_available(pop, good, stock)?);
            open_units(self.rules, place, pop, good, own, ledger)?;
            meal.opened[good] = meal.opened[good].checked_add(own)?;
            lacks -= own;
            for (store, units) in reach.iter_mut() {
                let units = &mut units[good];
                let taken = lacks.min(*units);
                if taken == 0 {
                    continue;
                }
                let stock = &mut place.pops[pop].stock[good];
                *stock = stock.checked_add(taken)?;
                if let Store::Workers(index) = *store {
                    let crew = evening.crews.get_mut(index)?.as_mut()?;
                    let food = (good, taken, *self.prices.get(good)?);
                    open_at_work(
                        self.rules,
                        place,
                        (index, pop),
                        crew,
                        food,
                        &mut evening.locks,
                    )?;
                    evening.workers.took(pop, index, good, taken);
                    open_units(self.rules, place, pop, good, taken, ledger)?;
                    meal.opened[good] = meal.opened[good].checked_add(taken)?;
                    *units -= taken;
                    lacks -= taken;
                    moved = true;
                    continue;
                }
                take(
                    self.rules,
                    place,
                    pop,
                    *store,
                    good,
                    taken,
                    self.prices,
                    &evening.locks,
                )?;
                match *store {
                    Store::Account(_) | Store::Workers(_) => {}
                    Store::Building(index) => evening.rights.took(pop, index, good, taken),
                    Store::Recipes(index) => evening.recipes.took(pop, index, good, taken),
                    Store::Common(index) => {
                        evening.rights.took(pop, index, good, taken);
                        let allowance = &mut evening.allowances[pop][good];
                        *allowance = allowance.checked_sub(taken)?;
                    }
                }
                open_units(self.rules, place, pop, good, taken, ledger)?;
                meal.opened[good] = meal.opened[good].checked_add(taken)?;
                *units -= taken;
                lacks -= taken;
                moved = true;
            }
            if lacks > 0 {
                return None;
            }
        }
        Some(moved)
    }
}

/// Whether the home's food and its ages fit the goods.
fn valid(rules: &Rules, place: &PlaceState, pop: usize) -> bool {
    let home = &place.pops[pop];
    let consumption = &home.consumption;
    let pantry = &consumption.pantry_kcal;
    home.stock.len() == rules.goods.len()
        && pantry.len() == rules.goods.len()
        && rules
            .goods
            .iter()
            .zip(pantry)
            .all(|(good, &pantry)| good.food_value() > 0 || pantry == 0)
        && consumption.stock_spoilage.valid_for(&home.stock)
        && consumption.pantry_spoilage.valid_for(pantry)
}

fn calories(rules: &Rules, units: &[u64], pantry: &[u64]) -> Option<Vec<u64>> {
    rules
        .goods
        .iter()
        .zip(units)
        .zip(pantry)
        .map(|((good, units), pantry)| {
            let pantry = good.ready_part(*pantry);
            units.checked_mul(good.kcal)?.checked_add(pantry)
        })
        .collect()
}
