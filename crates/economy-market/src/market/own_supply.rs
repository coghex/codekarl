//! Owners supply their own buildings each noon, before the market opens (CK-658, CK-782).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{
    BuildingParts, DataError, Exchange, PlaceEstateLocks, PlaceState, Rules, TasteSnapshot,
    missing_data,
};
use crate::food_lots::{FoodLots, FoodThen, PlaceFood};
use crate::food_plan::{GrainPlace, Kept};
use crate::supply::StockPlan;
use crate::supply::recipe_month::RecipeMonth;
use crate::supply::reserve::WorkshopMonth;

#[cfg(test)]
mod tests;

/// Moves the goods owners have in one of their buildings, or at home, to what another of their buildings in the place wants.
///
/// Returns each owner's part of the buildings' spare goods, less what it sent and what its workshops keep for one another. The market
/// goes on with the same record, so a part is never divided again that noon and goods that arrived here are in nobody's part. Food is
/// taken off its owner's one of the noon's `lots`, and what the homes keep of what is left is read again at the end (CK-810).
pub(crate) fn supply_own_buildings(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    locks: &PlaceEstateLocks,
    taste: Option<&TasteSnapshot<'_>>,
    lots: Option<FoodLots>,
) -> Result<BuildingParts, DataError> {
    let mut supply = OwnSupply::new(rules, place, prices, locks, taste, lots)?;
    supply.share_materials(place)?;
    supply.walk(place)?;
    supply.read_food_again(place, taste)?;
    supply.keep_for_workshops(place)
}

/// One noon's own supply, with one running count for each receiving building.
struct OwnSupply<'a> {
    rules: &'a Rules,
    prices: &'a [u64],
    locks: &'a PlaceEstateLocks,
    /// Per-building supply view (with locks excluded and repair reserves credited) for buildings that have a plan.
    view_buildings: Vec<Option<crate::BuildingState>>,
    supply_year: u16,
    parts: BuildingParts,
    /// The food that the homes were first read with.
    then: FoodThen,
    workshops: Vec<bool>,
    /// Each building's plan. Its wants are lowered copy-on-write when a transfer arrives.
    plans: Vec<Option<Arc<StockPlan>>>,
    /// What each building's recipes take or are packed in. Dug goods are left to the walk, which brings them by the year.
    materials: Vec<Arc<BTreeSet<usize>>>,
    /// By household, what its home can do without.
    homes: Vec<Home>,
    /// Each building's owners by household, or nothing where it has no plan.
    shares: Vec<Vec<u64>>,
    /// Made when a building is first offered something, before anything arrives, and lowered by what arrives.
    limits: Vec<Option<Limits>>,
    /// Whether any food unit moved during `share_materials` or `walk`.
    food_moved: bool,
}

/// What a home can do without at noon, lowered by what it sends.
#[derive(Default)]
struct Home {
    /// Short of food, so that it sends none.
    hungry: bool,
    /// The kcal in its own store and account above the twenty days it keeps.
    food: u128,
    /// Where grain must be milled, its food plan and the units by good of its food that it has sent: they say what it can spare instead.
    plan: Option<Arc<crate::food_plan::HomePlan>>,
    sent: Vec<(usize, u64)>,
    /// The heat its parts of its buildings hold beyond what the home lacks for its year.
    heat: u128,
    /// Units by good that it would offer at market, and so may give for work. Empty where it has nothing its buildings work with.
    offers: Vec<u64>,
}

impl Home {
    /// Of so many units of a good those that it can spare by its food plan, if it has one and the good is food. Fewer are asked for again.
    fn spare(&self, kcal: u64, good: usize, units: u128) -> Result<u128, DataError> {
        let Some(plan) = self.plan.as_ref().filter(|_| kcal > 0) else {
            return Ok(units);
        };
        let limit = u64::try_from(units).unwrap_or(u64::MAX);
        let most = crate::food_plan::home::most_to_give(
            plan,
            crate::food_plan::FOOD_DAYS_KEPT,
            &self.sent,
            good,
            limit,
        )?;
        Ok(most.into())
    }
}

impl<'a> OwnSupply<'a> {
    fn new(
        rules: &'a Rules,
        place: &PlaceState,
        prices: &'a [u64],
        locks: &'a PlaceEstateLocks,
        taste: Option<&TasteSnapshot<'_>>,
        lots: Option<FoodLots>,
    ) -> Result<Self, DataError> {
        let locked_view = if locks.is_empty() {
            None
        } else {
            Some(
                locks
                    .supply_view(place, rules)
                    .ok_or_else(|| missing_data("supply.own".into(), "invalid estate locks"))?,
            )
        };
        let supply_ref = locked_view.as_ref().unwrap_or(place);
        let lots = match lots {
            Some(lots) => lots,
            None => crate::food_lots::divide_lots(rules, supply_ref, prices)?,
        };
        let food = PlaceFood::of_for_exchange(rules, supply_ref, taste, &lots)?;
        let then = FoodThen::of(rules, supply_ref)?;
        let parts = BuildingParts::whole(rules, place, supply_ref, prices, 0, locks, food)?;
        let plans = (0..place.buildings.len())
            .map(|index| {
                crate::budget::building_plan_readonly(rules, place, supply_ref, index, prices)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut owners_memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        let shares = plans
            .iter()
            .enumerate()
            .map(|(index, plan)| match plan {
                Some(_) => Ok(crate::ownership_shares::owner_shares_readonly_cached(
                    place,
                    index,
                    &mut owners_memo,
                )?
                .to_vec()),
                None => Ok(Vec::new()),
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let materials = (0..place.buildings.len())
            .map(|index| {
                if plans[index].is_none() || supply_ref.buildings[index].level_records.is_empty() {
                    return Ok(Arc::default());
                }
                crate::supply::recipe_supplies(rules, supply_ref, index, prices)
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        // A home's offers follow what its buildings hold, so they are worked out before anything moves.
        let mut view_buildings: Vec<Option<crate::BuildingState>> = supply_ref
            .buildings
            .iter()
            .enumerate()
            .map(|(index, building)| plans[index].is_some().then(|| building.clone()))
            .collect();
        let offers = home_offers(
            rules,
            place,
            supply_ref,
            locks,
            taste,
            &parts.food,
            &shares,
            &materials,
        )?;
        for (index, building) in place.buildings.iter().enumerate() {
            let Some(view_building) = view_buildings[index].as_mut() else {
                continue;
            };
            if let Some(communal) = view_building
                .storehouse_accounts
                .as_ref()
                .map(|accounts| accounts.communal.clone())
            {
                view_building.stock = communal;
            }
            crate::supply::credit_repair_reserve(rules, view_building, building)?;
        }
        let mut supply = Self {
            rules,
            prices,
            locks,
            view_buildings,
            supply_year: supply_ref.supply_year,
            parts,
            then,
            materials,
            homes: Vec::new(),
            workshops: place
                .buildings
                .iter()
                .map(|building| crate::is_craft_workshop(&building.kind))
                .collect(),
            limits: plans.iter().map(|_| None).collect(),
            food_moved: false,
            plans,
            shares,
        };
        supply.homes = offers
            .into_iter()
            .enumerate()
            .map(|(pop, offers)| supply.home(place, supply_ref, pop, offers))
            .collect::<Result<_, _>>()?;
        Ok(supply)
    }

    fn home(
        &self,
        place: &PlaceState,
        supply_ref: &PlaceState,
        pop: usize,
        offers: Vec<u64>,
    ) -> Result<Home, DataError> {
        if !self
            .shares
            .iter()
            .any(|shares| shares.get(pop).is_some_and(|&share| share > 0))
        {
            return Ok(Home::default());
        }
        let overflow = || missing_data("supply.own".into(), "home total overflow");
        let (food, line) = crate::food_plan::food_and_line(
            self.rules,
            place,
            supply_ref,
            pop,
            Some(self.parts.food.left()),
        )?;
        let household = &place.pops[pop];
        let state = &household.consumption;
        let stock = &supply_ref.pops[pop].stock;
        let lacks = crate::fuel::fuel_year_target(self.rules, place, household)?
            .checked_add(u128::from(state.comfort_milli))
            .ok_or_else(overflow)?
            .saturating_sub(crate::fuel::fuel_holding(
                self.rules,
                stock,
                state.hearth_milli,
            )?);
        let mut heat = 0_u128;
        self.rules.for_each_fuel_member(|good, supplied| {
            if self.rules.goods[good].category == "fuel" {
                for building in 0..self.workshops.len() {
                    heat = self
                        .part(place, building, pop, good)
                        .checked_mul(supplied)
                        .and_then(|more| heat.checked_add(more))
                        .ok_or_else(overflow)?;
                }
            }
            Ok(())
        })?;
        Ok(Home {
            hungry: food < line,
            food: food.saturating_sub(line),
            plan: crate::food_plan::home::plan_of(
                self.rules,
                supply_ref,
                pop,
                Some(self.parts.food.left()),
                None,
            )?,
            sent: Vec::new(),
            heat: heat.saturating_sub(lacks),
            offers,
        })
    }

    /// Divides what an owner has of a material among its buildings that work with it, by what each can take (CK-687, CK-782).
    ///
    /// The materials come from its workshops first, then from its other buildings, then from its own store.
    fn share_materials(&mut self, place: &mut PlaceState) -> Result<(), DataError> {
        let mut receivers = BTreeMap::<usize, Vec<usize>>::new();
        for (building, materials) in self.materials.iter().enumerate() {
            for &good in materials.iter() {
                if !self.dug(good) {
                    receivers.entry(good).or_default().push(building);
                }
            }
        }
        if receivers.is_empty() {
            return Ok(());
        }
        let mut supplied = BTreeSet::new();
        for source in building_sources(&self.workshops).collect::<Vec<_>>() {
            let (Source::Workshop(building) | Source::Building(building)) = source else {
                continue;
            };
            for (&good, receivers) in &receivers {
                for pop in 0..self.parts.spare[building].len() {
                    if self.parts.spare[building][pop][good] > 0 {
                        self.share_part(place, source, pop, good, receivers, &mut supplied)?;
                    }
                }
            }
        }
        for pop in 0..self.homes.len() {
            for (&good, receivers) in &receivers {
                if self.homes[pop]
                    .offers
                    .get(good)
                    .is_some_and(|&units| units > 0)
                {
                    self.share_part(place, Source::Store, pop, good, receivers, &mut supplied)?;
                }
            }
        }
        // One good may have come for another that a plan asked for, so the plans are made again from what the buildings hold.
        for building in supplied {
            let view_building = self.view_buildings[building]
                .as_ref()
                .unwrap_or(&place.buildings[building]);
            let plan = crate::supply::plan_order_view_with_reserve(
                self.rules,
                view_building,
                &place.buildings[building],
                self.supply_year,
                self.prices,
            )?;
            self.plans[building] = Some(Arc::new(plan));
        }
        Ok(())
    }

    fn share_part(
        &mut self,
        place: &mut PlaceState,
        source: Source,
        pop: usize,
        good: usize,
        receivers: &[usize],
        supplied: &mut BTreeSet<usize>,
    ) -> Result<(), DataError> {
        let receivers = receivers
            .iter()
            .copied()
            .filter(|&receiver| {
                !source.is(receiver)
                    && self.shares[receiver]
                        .get(pop)
                        .is_some_and(|&share| share > 0)
            })
            .collect::<Vec<_>>();
        while !receivers.is_empty() {
            let mut free = self.free(place, source, pop, good)?;
            if matches!(source, Source::Store) {
                free = free.min(u128::from(self.homes[pop].offers[good]));
            }
            if free == 0 {
                break;
            }
            let mut rooms = Vec::with_capacity(receivers.len());
            for &receiver in &receivers {
                let room = self.limits(place, receiver)?.room(good)?;
                rooms.push(store_room(
                    self.rules,
                    &place.buildings[receiver],
                    good,
                    room,
                )?);
            }
            let all = rooms.iter().map(|&room| u128::from(room)).sum::<u128>();
            if all == 0 {
                break;
            }
            let dealt = match u64::try_from(free) {
                Ok(free) if u128::from(free) < all => crate::largest_remainder(free, &rooms)
                    .map_err(|problem| missing_data("supply.own".into(), problem))?,
                _ => rooms,
            };
            let mut moved = 0;
            for (&receiver, units) in receivers.iter().zip(dealt) {
                if units > 0 {
                    let took = self.send(place, source, pop, receiver, good, units)?;
                    if took > 0 {
                        supplied.insert(receiver);
                        if let Some(view_building) = self.view_buildings[receiver].as_mut() {
                            view_building.stock[good] += took;
                        }
                    }
                    if matches!(source, Source::Store) {
                        self.homes[pop].offers[good] -= took;
                    }
                    moved += took;
                }
            }
            if moved == 0 {
                break;
            }
        }
        Ok(())
    }

    /// Fills each building in the order of the list, from the owner with the largest share on.
    fn walk(&mut self, place: &mut PlaceState) -> Result<(), DataError> {
        for receiver in 0..self.plans.len() {
            let Some(plan) = self.plans[receiver].as_ref() else {
                continue;
            };
            if !plan.wants.iter().any(|&w| w > 0) {
                continue;
            }
            let shares = &self.shares[receiver];
            let mut owners = (0..shares.len())
                .filter(|&pop| shares[pop] > 0)
                .collect::<Vec<_>>();
            if owners.is_empty() {
                continue;
            }
            owners.sort_by_key(|&pop| (Reverse(shares[pop]), pop));
            let sources = building_sources(&self.workshops)
                .filter(|source| !source.is(receiver))
                .chain(std::iter::once(Source::Store))
                .collect::<Vec<_>>();
            for good in 0..self.rules.goods.len() {
                if self.left(receiver, good) == 0 {
                    continue;
                }
                // What a recipe takes has been shared out already, unless it is dug.
                if self.materials[receiver].contains(&good) && !self.dug(good) {
                    continue;
                }
                for &pop in &owners {
                    if self.left(receiver, good) == 0 {
                        break;
                    }
                    for source in &sources {
                        let source = *source;
                        if self.left(receiver, good) == 0 {
                            break;
                        }
                        let free = self.free(place, source, pop, good)?;
                        if free == 0 {
                            continue;
                        }
                        let most = self.most(place, source, receiver, good)?;
                        let offered = u64::try_from(free).unwrap_or(u64::MAX).min(most);
                        let moved = self.send(place, source, pop, receiver, good, offered)?;
                        if moved > 0
                            && let Some(plan) = &mut self.plans[receiver]
                        {
                            Arc::make_mut(plan).wants[good] -= moved;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Reads the homes' food against the lots and the stores as the deliveries left them, for the market (CK-810).
    fn read_food_again(
        &mut self,
        place: &PlaceState,
        taste: Option<&TasteSnapshot<'_>>,
    ) -> Result<(), DataError> {
        if !self.food_moved {
            return Ok(());
        }
        let view = if self.locks.is_empty() {
            None
        } else {
            Some(
                self.locks
                    .supply_view(place, self.rules)
                    .ok_or_else(|| missing_data("supply.own".into(), "invalid estate locks"))?,
            )
        };
        let supply = view.as_ref().unwrap_or(place);
        let read = &self.parts.food;
        let food = read.again_for_exchange(self.rules, supply, taste, read.left(), &self.then)?;
        self.parts.read_food(self.rules, food);
        Ok(())
    }

    /// Holds back what the workshops still want of one another, from the parts and the counts as the deliveries left them (CK-712).
    fn keep_for_workshops(self, place: &PlaceState) -> Result<BuildingParts, DataError> {
        let mut parts = self.parts;
        let claims = crate::market::own_workshops::Claims::new(
            self.rules,
            place,
            self.prices,
            |building, good| parts.has(building, good),
            |receiver| Ok(self.plans[receiver].as_ref().map(|plan| plan.wants.clone())),
        )?;
        parts.keep_for(self.rules, &claims);
        Ok(parts)
    }

    /// The most a building may take of a good that no recipe of it takes, or that is dug, from one source.
    ///
    /// Dug goods are kept by the year, so an owner's part does not pile up where it was dug (CK-680).
    fn most(
        &mut self,
        place: &PlaceState,
        source: Source,
        receiver: usize,
        good: usize,
    ) -> Result<u64, DataError> {
        let left = self.left(receiver, good);
        if self.dug(good) || matches!(source, Source::Workshop(_)) {
            return Ok(left);
        }
        Ok(left.min(self.limits(place, receiver)?.room(good)?))
    }

    fn dug(&self, good: usize) -> bool {
        self.rules.dug_goods.iter().any(|dug| dug.good == good)
    }

    fn left(&self, receiver: usize, good: usize) -> u64 {
        self.plans[receiver]
            .as_ref()
            .map_or(0, |plan| plan.wants[good])
    }

    fn limits(&mut self, place: &PlaceState, receiver: usize) -> Result<&mut Limits, DataError> {
        let wants = self.plans[receiver]
            .as_ref()
            .map_or(&[][..], |plan| &plan.wants);
        match &mut self.limits[receiver] {
            Some(limits) => Ok(limits),
            empty => {
                let view_building = self.view_buildings[receiver]
                    .as_ref()
                    .unwrap_or(&place.buildings[receiver]);
                Ok(empty.insert(Limits::for_own_supply_building(
                    self.rules,
                    &place.buildings[receiver],
                    view_building,
                    self.supply_year,
                    self.prices,
                    wants,
                    !self.materials[receiver].is_empty(),
                )?))
            }
        }
    }

    /// What a household can send of a good from one source, once its home has what it needs.
    fn free(
        &self,
        place: &PlaceState,
        source: Source,
        pop: usize,
        good: usize,
    ) -> Result<u128, DataError> {
        let item = &self.rules.goods[good];
        let home = &self.homes[pop];
        if item.kcal > 0 && home.hungry {
            return Ok(0);
        }
        let free = match source {
            Source::Store => {
                let mut free = store_free(self.rules, place, self.locks, pop, good)?;
                if item.is_unmilled() {
                    // Its own store alone sends, so what is free in an account does not help.
                    let kept = &self.parts.food.home(pop)?.grain;
                    free = free.saturating_sub(kept.at(GrainPlace::Store, good).into());
                }
                if home.plan.is_some() {
                    return home.spare(item.kcal, good, free);
                }
                let food = home.food.checked_div(u128::from(item.kcal));
                free.min(food.unwrap_or(u128::MAX))
            }
            Source::Workshop(building) | Source::Building(building) => {
                let part = self.part(place, building, pop, good);
                if part > 0 && self.rules.is_home_fuel(good) {
                    part.min(home.heat / self.rules.fuel_supply(good))
                } else {
                    part
                }
            }
        };
        home.spare(item.kcal, good, free)
    }

    /// A household's part of what a building can spare of a good.
    fn part(&self, place: &PlaceState, building: usize, pop: usize, good: usize) -> u128 {
        let part = self.parts.spare[building][pop][good];
        match &self.plans[building] {
            Some(own) if part > 0 && sells_its_upkeep(place, building) => {
                let all = self.parts.spare[building].iter().map(|row| row[good]);
                let kept = u128::from(own.protected[good]);
                part.min(all.sum::<u128>().saturating_sub(kept))
            }
            _ => part,
        }
    }

    /// Delivers up to `offered` units, books them, and lowers the part and the counts by what the receiver took.
    fn send(
        &mut self,
        place: &mut PlaceState,
        source: Source,
        pop: usize,
        receiver: usize,
        good: usize,
        offered: u64,
    ) -> Result<u64, DataError> {
        self.limits(place, receiver)?;
        let item = &self.rules.goods[good];
        let offered = if item.kcal > 0 && self.homes[pop].plan.is_some() {
            // Its food plan is asked for just what would move now, beside all that has moved before.
            let takes = store_room(self.rules, &place.buildings[receiver], good, offered)?;
            let spare = self.homes[pop].spare(item.kcal, good, takes.into())?;
            u64::try_from(spare).unwrap_or(takes)
        } else if item.is_unmilled() {
            // What it keeps may have grown since the good was shared out.
            let free = self.free(place, source, pop, good)?;
            u64::try_from(free).map_or(offered, |free| free.min(offered))
        } else {
            offered
        };
        let kept = if item.is_unmilled() {
            self.parts.food.home(pop)?.grain.clone()
        } else {
            Kept::default()
        };
        let moved = deliver(
            self.rules, place, self.locks, source, pop, receiver, good, offered, kept,
        )?;
        let home = &mut self.homes[pop];
        if let Source::Workshop(building) | Source::Building(building) = source {
            if self.rules.is_home_fuel(good) {
                home.heat -= u128::from(moved).saturating_mul(self.rules.fuel_supply(good));
            }
            // Only a workshop's own products count, as if its owner had bought them at the day's price.
            crate::workshop_earnings::income(
                self.rules,
                &mut place.buildings[building],
                good,
                moved,
                self.prices[good],
            )?;
            self.parts.spare[building][pop][good] -= u128::from(moved);
        } else if home.plan.is_none() {
            home.food -= u128::from(moved) * u128::from(item.kcal);
        }
        if home.plan.is_some() && moved > 0 && item.kcal > 0 {
            home.sent.push((good, moved));
        }
        // Grain that must be milled is no meal, but the homes' plans and the lots count it too.
        if moved > 0 && item.food_value() > 0 {
            self.food_moved = true;
            let out = match source {
                Source::Workshop(building) | Source::Building(building) => {
                    vec![(building, pop, good, moved)]
                }
                Source::Store => Vec::new(),
            };
            self.parts
                .food_moved(self.rules, place, self.locks, &[pop], &out)?;
        }
        self.limits(place, receiver)?.count(good, moved)?;
        Ok(moved)
    }
}

/// Whether the market counts even a building's own upkeep goods as spare, as it does where there are no work levels.
///
/// Such a building sends none of them here, or two stores of one owner would pass the same goods back and forth every noon.
fn sells_its_upkeep(place: &PlaceState, building: usize) -> bool {
    place.buildings[building].level_records.is_empty()
}

#[derive(Clone, Copy)]
enum Source {
    Workshop(usize),
    Building(usize),
    Store,
}

impl Source {
    fn is(self, building: usize) -> bool {
        matches!(self, Self::Workshop(source) | Self::Building(source) if source == building)
    }
}

/// Workshops first, then the other buildings. The owner's own store comes after them, and a building never supplies itself.
fn building_sources(workshops: &[bool]) -> impl Iterator<Item = Source> + '_ {
    let of = move |workshop: bool| {
        (0..workshops.len()).filter(move |&building| workshops[building] == workshop)
    };
    of(true)
        .map(Source::Workshop)
        .chain(of(false).map(Source::Building))
}

/// How many of `units` a building's store takes now.
fn store_room(
    rules: &Rules,
    building: &crate::BuildingState,
    good: usize,
    units: u64,
) -> Result<u64, DataError> {
    if units == 0 {
        return Ok(0);
    }
    if building.storehouse_accounts.is_some() {
        let mut preview = building.clone();
        return Ok(units - crate::receive_building(rules, &mut preview, good, units)?);
    }
    Ok(units.min(crate::stock_receipts::receipt_room(rules, building, good)?))
}

#[expect(
    clippy::too_many_arguments,
    reason = "A home's offers follow its place, holds, taste, food and buildings."
)]
/// By household, what its own store may give for the work of its buildings: no more than it would offer at market this noon, and
/// never its year of table salt, though a hungry home may still sell that (CK-782).
fn home_offers(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    locks: &PlaceEstateLocks,
    taste: Option<&TasteSnapshot<'_>>,
    food: &PlaceFood,
    shares: &[Vec<u64>],
    materials: &[Arc<BTreeSet<usize>>],
) -> Result<Vec<Vec<u64>>, DataError> {
    let mut homes = Vec::with_capacity(place.pops.len());
    for (pop, household) in place.pops.iter().enumerate() {
        let owned = shares
            .iter()
            .zip(materials)
            .filter(|(shares, _)| shares.get(pop).is_some_and(|&share| share > 0));
        let mut useful = BTreeSet::new();
        for (_, materials) in owned {
            for &good in materials.iter() {
                if store_free(rules, place, locks, pop, good)? > 0 {
                    useful.insert(good);
                }
            }
        }
        if useful.is_empty() {
            homes.push(Vec::new());
            continue;
        }
        let (offers, _) =
            crate::market_orders::household_offers(rules, place, supply, pop, taste, food)?;
        let people = household
            .workers
            .checked_add(household.dependents)
            .ok_or_else(|| missing_data("supply.own".into(), "population overflow"))?;
        let mut home = vec![0; rules.goods.len()];
        for good in useful {
            let year = crate::food_energy::table_salt_for_a_year(&rules.goods[good], people);
            let held = crate::pop_market_holding(supply, pop, good)?;
            let units = offers[good]
                .min(held.saturating_sub(year))
                .min(store_free(rules, place, locks, pop, good)?);
            home[good] = u64::try_from(units)
                .map_err(|_| missing_data("supply.own".into(), "offer overflow"))?;
        }
        homes.push(home);
    }
    Ok(homes)
}

/// What an owner's own store can give: nothing a hearth could burn, or firewood would leave home and be fetched back.
fn store_free(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    pop: usize,
    good: usize,
) -> Result<u128, DataError> {
    if rules.fuel_supply(good) > 0 {
        return Ok(0);
    }
    locks
        .personal_available(pop, good, place.pops[pop].stock[good])
        .map(u128::from)
        .ok_or_else(|| missing_data("supply.own".into(), "invalid personal lock"))
}

/// How far goods from elsewhere may fill one building: its repairs, and its month of materials.
pub(super) struct Limits {
    repair: Vec<u64>,
    month: Month,
}

enum Month {
    None,
    /// A workshop's, as its paid orders count it.
    Workshop(WorkshopMonth),
    /// Any building's, as its owners fill it.
    Recipes(RecipeMonth),
}

impl Limits {
    /// The limits of a building's paid orders: only a workshop has a month of materials.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        view: &PlaceState,
        receiver: usize,
        prices: &[u64],
        wants: &[u64],
    ) -> Result<Self, DataError> {
        Self::new_for_building(
            rules,
            &place.buildings[receiver],
            &view.buildings[receiver],
            view.supply_year,
            prices,
            wants,
        )
    }

    pub(super) fn new_for_building(
        rules: &Rules,
        place_building: &crate::BuildingState,
        building: &crate::BuildingState,
        supply_year: u16,
        prices: &[u64],
        wants: &[u64],
    ) -> Result<Self, DataError> {
        let (repair, for_work) =
            repairs_for_building(rules, place_building, building, supply_year, prices, wants)?;
        let month = if crate::is_craft_workshop(&building.kind) {
            Month::Workshop(crate::supply::reserve::workshop_month(
                rules,
                building,
                supply_year,
                prices,
                &for_work,
            )?)
        } else {
            Month::None
        };
        Ok(Self { repair, month })
    }

    /// The limits of what its owners bring a building, which has a month of materials wherever its recipes take any.
    #[cfg(test)]
    fn for_own_supply(
        rules: &Rules,
        place: &PlaceState,
        view: &PlaceState,
        receiver: usize,
        prices: &[u64],
        wants: &[u64],
        works: bool,
    ) -> Result<Self, DataError> {
        Self::for_own_supply_building(
            rules,
            &place.buildings[receiver],
            &view.buildings[receiver],
            view.supply_year,
            prices,
            wants,
            works,
        )
    }

    fn for_own_supply_building(
        rules: &Rules,
        place_building: &crate::BuildingState,
        building: &crate::BuildingState,
        supply_year: u16,
        prices: &[u64],
        wants: &[u64],
        works: bool,
    ) -> Result<Self, DataError> {
        let (repair, for_work) =
            repairs_for_building(rules, place_building, building, supply_year, prices, wants)?;
        let month = if works {
            Month::Recipes(RecipeMonth::new(
                rules,
                building,
                supply_year,
                prices,
                &for_work,
            )?)
        } else {
            Month::None
        };
        Ok(Self { repair, month })
    }

    /// Leaves out what a hearth could burn where it is for repairs: the evening would only take it home (CK-659).
    pub(super) fn leave_out_fuel_for_repairs(&mut self, rules: &Rules) {
        let _ = rules.for_each_fuel_member::<()>(|good, _| {
            if let Some(units) = self.repair.get_mut(good) {
                *units = 0;
            }
            Ok(())
        });
    }

    pub(super) fn room(&self, good: usize) -> Result<u64, DataError> {
        let month = match &self.month {
            Month::None => 0,
            Month::Workshop(month) => month.room(good)?,
            Month::Recipes(month) => month.room(good)?,
        };
        Ok(self.repair[good].saturating_add(month))
    }

    /// Repairs are filled before work.
    pub(super) fn count(&mut self, good: usize, units: u64) -> Result<(), DataError> {
        let repaired = units.min(self.repair[good]);
        self.repair[good] -= repaired;
        match &mut self.month {
            Month::None => {}
            Month::Workshop(month) => month.fill(good, units - repaired),
            Month::Recipes(month) => month.fill(good, units - repaired)?,
        }
        Ok(())
    }
}

/// Test-fixture wrapper for `Limits` so integration tests can inspect repair and monthly room.
#[cfg(any(test, feature = "test-fixtures"))]
pub struct TestLimits(Limits);

#[cfg(any(test, feature = "test-fixtures"))]
impl TestLimits {
    /// Forwards `Limits::new` for integration tests.
    ///
    /// # Errors
    /// Returns an error if building limits cannot be computed.
    pub fn new(
        rules: &Rules,
        place: &PlaceState,
        view: &PlaceState,
        building: usize,
        prices: &[u64],
        wants: &[u64],
    ) -> Result<Self, DataError> {
        Limits::new(rules, place, view, building, prices, wants).map(Self)
    }

    /// Forwards `Limits::room` for integration tests.
    ///
    /// # Errors
    /// Returns an error if room computation overflows.
    pub fn room(&self, good: usize) -> Result<u64, DataError> {
        self.0.room(good)
    }
}

/// What a building's repairs still lack of its wants, and the stock they leave for its work.
///
/// Stock that serves repairs cannot serve the month as well. The month counts no opened material, so only whole units are shared.
fn repairs_for_building(
    rules: &Rules,
    place_building: &crate::BuildingState,
    building: &crate::BuildingState,
    supply_year: u16,
    prices: &[u64],
    wants: &[u64],
) -> Result<(Vec<u64>, Vec<u64>), DataError> {
    let repairs =
        crate::supply::repairs_first(rules, building, place_building, supply_year, prices)?;
    let lacks = repairs.wants.iter().zip(wants);
    let kept = building.stock.iter().zip(&repairs.protected);
    Ok((
        lacks.map(|(&lacks, &want)| lacks.min(want)).collect(),
        kept.map(|(held, repairs)| held - repairs).collect(),
    ))
}

/// Moves up to `offered` units with their age, as far as the receiver has room, and returns how many moved.
#[expect(
    clippy::too_many_arguments,
    reason = "A delivery names its place, holds, owner, source, receiver and goods."
)]
fn deliver(
    rules: &Rules,
    place: &mut PlaceState,
    locks: &PlaceEstateLocks,
    source: Source,
    pop: usize,
    receiver: usize,
    good: usize,
    offered: u64,
    kept: Kept,
) -> Result<u64, DataError> {
    let key = u32::try_from(good)
        .map_err(|_| missing_data("supply.own".into(), "good index overflow"))?;
    let building = &mut place.buildings[receiver];
    let held = building
        .storehouse_accounts
        .as_ref()
        .map_or(building.stock[good], |accounts| accounts.communal[good]);
    let moved = offered - crate::receive_building(rules, building, good, offered)?;
    if moved == 0 {
        return Ok(0);
    }
    let from = match source {
        Source::Workshop(building) | Source::Building(building) => building + 1,
        Source::Store => 0,
    };
    let exchange = Exchange {
        rules,
        estate_locks: Some(locks),
        // A home supplies its workshops out of its own store only.
        accounts: false,
        kept,
    };
    let mut age = exchange.pay_source(place, from, pop, good, moved)?;
    let building = &mut place.buildings[receiver];
    let ages = if building.storehouse_accounts.is_some() {
        &mut building.recipe_state.communal_spoilage
    } else {
        &mut building.recipe_state.stock_spoilage
    };
    age.transfer(ages, key, moved, moved, held, 1)
        .ok_or_else(|| missing_data("supply.own".into(), "invalid delivery age"))?;
    Ok(moved)
}
