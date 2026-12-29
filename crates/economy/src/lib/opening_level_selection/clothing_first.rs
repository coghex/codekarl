//! A place makes its clothing before it lays out fields beyond a year and a margin of food (CK-816).
//!
//! The buildings pick as always until the place has a year's food and heat. Then come the margin of food, the salt for the table, and the
//! crafts, wherever in the place they make most wear. What is left goes on as always, each building with the share that it had. Where that
//! plan does not hold, the caller divides the place again without it.

use super::{
    FreeGround, FreeHands, Ground, KeptLevels, LandCounts, Opening, Placing, Short, Site,
    budget_copy, keeps_sheep, land_claims, place_all_kept, salt_pans,
};
use crate::{
    Candidate, DataError, Rules, StartDemand,
    opening_free_ground::{Camps, CampsByNeed},
    opening_level_selection::crafts::{Craft, Crafts, HerdsOf, Supply},
    opening_shearing::settle_shearers,
    start_levels::clothing::Turn,
};

/// What a place wants of its clothing.
pub(crate) struct Clothing<'a> {
    /// A year's wear of its people, in tenths of a person-day.
    pub(crate) wear: u128,
    /// The calories that come before any clothing.
    pub(crate) food: u128,
    pub(crate) herds: &'a HerdsOf<'a>,
}

/// The camps that a place gets when its buildings have picked: whose they are, and those listed for it.
#[derive(Clone, Copy)]
pub(crate) struct LaterCamps<'a> {
    pub(crate) by_need: &'a CampsByNeed<'a>,
    pub(crate) owner: &'a str,
    pub(crate) camps: &'a Camps,
}

/// The ground and the people of a place, as they were before a trial.
struct Before {
    land: LandCounts,
    budget: Option<land_claims::LandBudget>,
    free: Option<FreeGround>,
    hands: Option<FreeHands>,
}

impl Before {
    fn of(ground: &Ground) -> Self {
        Self {
            land: ground.land.clone(),
            budget: budget_copy(ground),
            free: ground.free.clone(),
            hands: ground.hands.clone(),
        }
    }

    fn restore(self, ground: &mut Ground) {
        *ground.land = self.land;
        if let (Some(now), Some(before)) = (ground.budget.as_deref_mut(), self.budget) {
            *now = before;
        }
        ground.free = self.free;
        ground.hands = self.hands;
    }
}

/// Whether the place has so many calories in a year, eaten or held in the first year's stores, and a year's heat. The wood of the camps that
/// stand counts, and that of the camps still to come as far as they could be placed now.
fn covers(
    rules: &Rules,
    later: Option<LaterCamps>,
    ground: &Ground,
    demand: &StartDemand,
    food: u128,
) -> Result<bool, DataError> {
    let mut demand = demand.clone();
    demand.credit_held(rules);
    if demand.year_kcal(rules) < food {
        return Ok(false);
    }
    if demand.fuel_lacking() == 0 {
        return Ok(true);
    }
    let (Some(later), Some(mut free), Some(mut budget)) =
        (later, ground.free.clone(), budget_copy(ground))
    else {
        return Ok(false);
    };
    let camps = later.camps.clone();
    let by_need = later.by_need;
    by_need.place_for(later.owner, camps, &mut free, &mut budget, &mut demand)?;
    Ok(demand.fuel_lacking() == 0)
}

/// What an ordinary step gives the building next.
enum Next {
    Level(usize),
    Sale,
    Nothing,
}

/// A place while its units are divided.
struct Plan<'a> {
    rules: &'a Rules,
    openings: &'a [Opening<'a>],
    sites: &'a [Site<'a>],
    crafts: Vec<Crafts<'a>>,
    clothing: &'a Clothing<'a>,
    later: Option<LaterCamps<'a>>,
    placings: Vec<Placing>,
    /// Where each building's own division stopped, once it has begun.
    turns: Vec<Option<Turn>>,
    supplies: Vec<Option<Supply>>,
}

/// Divide a place's units with its clothing before the extra fields. None where the first year's food and heat or the margin of food cannot
/// be had, or no craft gets a level: then the place is to be divided without clothing, from the state before.
pub(crate) fn divide_clothed(
    rules: &Rules,
    openings: &[Opening],
    kept: Vec<KeptLevels>,
    ground: &mut Ground,
    demand: &mut StartDemand,
    quality_pm: &crate::FarmlandQuality,
    (clothing, later): (&Clothing, Option<LaterCamps>),
) -> Result<Option<Vec<Placing>>, DataError> {
    let sites = openings
        .iter()
        .map(|opening| opening.site(rules, quality_pm));
    let sites = sites.collect::<Vec<_>>();
    let mut plan = Plan {
        rules,
        openings,
        sites: &sites,
        crafts: sites.iter().map(Crafts::of).collect(),
        clothing,
        later,
        placings: place_all_kept(rules, openings, kept, ground, demand, quality_pm)?,
        turns: vec![None; openings.len()],
        supplies: vec![None; openings.len()],
    };
    let year = demand.food_times(1000)?;
    plan.first_year(ground, demand, year)?;
    if !plan.covers(ground, demand, year)? {
        return Ok(None);
    }
    plan.margin(ground, demand)?;
    if !plan.covers(ground, demand, clothing.food)? {
        return Ok(None);
    }
    plan.table_salt(ground, demand)?;
    plan.wear_first(ground, demand)?;
    plan.the_rest(ground, demand)?;
    let mut buildings = plan.crafts.iter().zip(&plan.placings);
    let clothed = buildings.any(|(crafts, placing)| crafts.has_one(placing));
    Ok(clothed.then_some(plan.placings))
}

/// Whether the place still has its food and heat when its last shearers have their levels.
pub(crate) fn stands_settled(
    rules: &Rules,
    openings: &[Opening],
    placings: &[Placing],
    ground: &mut Ground,
    demand: &StartDemand,
    quality_pm: &crate::FarmlandQuality,
    (clothing, later): (&Clothing, Option<LaterCamps>),
) -> Result<bool, DataError> {
    let before = Before::of(ground);
    let mut demand = demand.clone();
    for (index, (opening, placing)) in openings.iter().zip(placings).enumerate() {
        let site = opening.site(rules, quality_pm);
        let mut assignment = placing.clone().finish(&site)?;
        let sheep = keeps_sheep(rules, &(clothing.herds)(opening, &assignment)?);
        settle_shearers(
            &site,
            (index, opening.units, sheep),
            &mut assignment,
            ground,
            &mut demand,
        )?;
    }
    let stands = covers(rules, later, ground, &demand, clothing.food);
    before.restore(ground);
    stands
}

impl Plan<'_> {
    fn covers(&self, ground: &Ground, demand: &StartDemand, food: u128) -> Result<bool, DataError> {
        covers(self.rules, self.later, ground, demand, food)
    }

    fn units_left(&self, index: usize) -> u32 {
        self.openings[index]
            .units
            .saturating_sub(self.placings[index].used_units)
    }

    /// Let the building begin its share of what the place lacks now, or go on with the one it had.
    fn take_turn(&self, index: usize, turn: Option<&Turn>, demand: &mut StartDemand) {
        demand.turn_to(index);
        if let Some(turn) = turn {
            demand.resume(turn);
            return;
        }
        let free = |index: usize| self.placings[index].free_units(&self.openings[index]);
        let left = (index..self.openings.len()).map(free).sum::<u64>();
        demand.begin_building(self.rules, free(index), left);
    }

    /// Place a level, and take it back where the place would then not have `food` calories and its heat. Returns whether it stands.
    fn try_level(
        &mut self,
        index: usize,
        candidate: Candidate,
        ground: &mut Ground,
        demand: &mut StartDemand,
        food: u128,
    ) -> Result<bool, DataError> {
        let before = (
            Before::of(ground),
            demand.clone(),
            self.placings[index].clone(),
        );
        self.placings[index].take(&self.sites[index], candidate, ground, demand)?;
        if self.covers(ground, demand, food)? {
            return Ok(true);
        }
        before.0.restore(ground);
        *demand = before.1;
        self.placings[index] = before.2;
        Ok(false)
    }

    /// Step one: the ordinary picks in the order of the buildings, until the place has a year's food and heat. A building that would have to
    /// raise the year or take any food it can waits.
    fn first_year(
        &mut self,
        ground: &mut Ground,
        demand: &mut StartDemand,
        year: u128,
    ) -> Result<(), DataError> {
        let mut covered = self.covers(ground, demand, year)?;
        for index in 0..self.openings.len() {
            if covered {
                break;
            }
            if self.units_left(index) == 0 {
                continue;
            }
            self.take_turn(index, None, demand);
            let opening = &self.openings[index];
            let (site, herding) = (&self.sites[index], opening.herding());
            while !covered && self.units_left(index) > 0 {
                let placing = &mut self.placings[index];
                let (units, species) = (opening.units, Some(&herding));
                let (mut candidates, shares) =
                    placing.options(site, units, ground, demand, species)?;
                let mut chosen = demand.choose(self.rules, site.building, &candidates, &shares);
                if chosen.is_none() && demand.go_to_whole() {
                    chosen = demand.choose(self.rules, site.building, &candidates, &shares);
                }
                let Some(chosen) = chosen else {
                    break;
                };
                let offers = (&candidates[..], &shares[..]);
                let chosen =
                    placing.or_a_larger(site, units, ground, demand, species, offers, chosen)?;
                placing.take(site, candidates.swap_remove(chosen), ground, demand)?;
                covered = self.covers(ground, demand, year)?;
            }
            self.turns[index] = Some(demand.turn());
        }
        Ok(())
    }

    /// Step two: food beyond the year up to the margin, in the order of the buildings. No year is raised for it and no share begun.
    fn margin(&mut self, ground: &mut Ground, demand: &mut StartDemand) -> Result<(), DataError> {
        let food = self.clothing.food;
        for index in 0..self.openings.len() {
            let mut turn = self.turns[index].clone();
            let opening = &self.openings[index];
            let (site, herding) = (&self.sites[index], opening.herding());
            while self.units_left(index) > 0 {
                if self.covers(ground, demand, food)? {
                    return Ok(());
                }
                demand.turn_to(index);
                let mut aimed = demand.clone();
                self.take_turn(index, turn.as_ref(), &mut aimed);
                turn = Some(aimed.turn());
                aimed.work_to_food(food);
                let (units, species) = (opening.units, Some(&herding));
                let more = {
                    let mut now = demand.clone();
                    now.credit_held(self.rules);
                    now.year_kcal(self.rules).saturating_add(1)
                };
                let (mut candidates, shares) =
                    self.placings[index].options(site, units, ground, &aimed, species)?;
                let mut placed = false;
                while !placed
                    && let Some(chosen) =
                        aimed.best_food(self.rules, site.building, &candidates, &shares, |_| true)
                {
                    let offers = (&candidates[..], &shares[..]);
                    let chosen = self.placings[index]
                        .or_a_larger(site, units, ground, &aimed, species, offers, chosen)?;
                    let candidate = candidates.remove(chosen);
                    placed = self.try_level(index, candidate, ground, demand, more)?;
                }
                if !placed {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Step three: pans for the salt that is still ordered, in the order of the buildings.
    fn table_salt(
        &mut self,
        ground: &mut Ground,
        demand: &mut StartDemand,
    ) -> Result<(), DataError> {
        let food = self.clothing.food;
        for index in 0..self.openings.len() {
            let mut turn = self.turns[index].clone();
            let site = &self.sites[index];
            loop {
                let pans = salt_pans::candidates(
                    self.rules,
                    site.building,
                    ground.land,
                    ground.hands_for(site).as_ref(),
                    self.units_left(index),
                )?;
                if pans.is_empty() {
                    break;
                }
                demand.turn_to(index);
                let mut own = demand.clone();
                self.take_turn(index, turn.as_ref(), &mut own);
                turn = Some(own.turn());
                let mut whole = own.clone();
                whole.go_to_whole();
                let mut placed = false;
                for aimed in [&own, &whole] {
                    let mut pans = pans.clone();
                    while !placed && let Some(chosen) = aimed.next_pan(self.rules, &pans) {
                        let pan = pans.remove(chosen);
                        placed = self.try_level(index, pan, ground, demand, food)?;
                    }
                }
                if !placed {
                    break;
                }
            }
        }
        Ok(())
    }

    /// The crafts a building could have one level more of.
    fn next_crafts(&mut self, index: usize, ground: &Ground) -> Result<Vec<Craft>, DataError> {
        let units_left = self.units_left(index);
        if units_left == 0 {
            return Ok(Vec::new());
        }
        let (crafts, placing) = (&self.crafts[index], &self.placings[index]);
        let supply = crafts.supply(
            &self.openings[index],
            placing,
            self.clothing.herds,
            &mut self.supplies[index],
        )?;
        crafts.next(supply, placing, units_left, ground)
    }

    /// The wear that the place's crafts make now, in tenths of a person-day.
    fn wear(&mut self) -> Result<u128, DataError> {
        let mut wear = 0_u128;
        for (index, crafts) in self.crafts.iter().enumerate() {
            let placing = &self.placings[index];
            let held = &mut self.supplies[index];
            let supply =
                crafts.supply(&self.openings[index], placing, self.clothing.herds, held)?;
            wear = wear.saturating_add(crafts.wear(supply, placing)?);
        }
        Ok(wear)
    }

    /// Step four: while the place lacks wear, a level of the craft that adds most to it, in whichever building that is.
    fn wear_first(
        &mut self,
        ground: &mut Ground,
        demand: &mut StartDemand,
    ) -> Result<(), DataError> {
        while self.wear()? < self.clothing.wear {
            let mut best: Option<(usize, Craft)> = None;
            for index in 0..self.openings.len() {
                for craft in self.next_crafts(index, ground)? {
                    if best.as_ref().is_none_or(|(_, best)| craft.wear > best.wear) {
                        best = Some((index, craft));
                    }
                }
            }
            let Some((index, craft)) = best else {
                break;
            };
            demand.turn_to(index);
            self.placings[index].take(&self.sites[index], craft.candidate, ground, demand)?;
        }
        Ok(())
    }

    /// Step five: every building's other units as always, but a craft whose goods are worth more than the orders that the next level would
    /// fill goes first, for sale. Nothing goes in that would cost the place its food or its heat.
    fn the_rest(&mut self, ground: &mut Ground, demand: &mut StartDemand) -> Result<(), DataError> {
        for index in 0..self.openings.len() {
            self.take_turn(index, self.turns[index].as_ref(), demand);
            while self.units_left(index) > 0 && self.ordinary(index, ground, demand)? {
                self.wear_first(ground, demand)?;
                demand.turn_to(index);
            }
        }
        Ok(())
    }

    /// Give the building its next level. Returns whether one went in.
    fn ordinary(
        &mut self,
        index: usize,
        ground: &mut Ground,
        demand: &mut StartDemand,
    ) -> Result<bool, DataError> {
        let mut sale: Option<Craft> = None;
        for craft in self.next_crafts(index, ground)? {
            if sale.as_ref().is_none_or(|sale| craft.value > sale.value) {
                sale = Some(craft);
            }
        }
        let opening = &self.openings[index];
        let (site, herding) = (&self.sites[index], opening.herding());
        let (units, species) = (opening.units, Some(&herding));
        let (mut candidates, shares) =
            self.placings[index].options(site, units, ground, demand, species)?;
        let mut refused = false;
        loop {
            let mut trial = demand.clone();
            let value = sale.as_ref().map_or(0, |sale| sale.value);
            match next(self.rules, site, &mut trial, (&candidates, &shares), value) {
                Next::Level(chosen) => {
                    let offers = (&candidates[..], &shares[..]);
                    let chosen = self.placings[index]
                        .or_a_larger(site, units, ground, &trial, species, offers, chosen)?;
                    let candidate = candidates.remove(chosen);
                    let food = self.clothing.food;
                    if self.try_level(index, candidate, ground, &mut trial, food)? {
                        *demand = trial;
                        return Ok(true);
                    }
                    refused = true;
                }
                Next::Sale => {
                    *demand = trial;
                    if let Some(sale) = sale {
                        self.placings[index].take(site, sale.candidate, ground, demand)?;
                    }
                    return Ok(true);
                }
                Next::Nothing => {
                    *demand = trial;
                    let placing = &mut self.placings[index];
                    placing.short = Some(if refused {
                        Short::Need
                    } else {
                        placing.why_short(site, units, ground, demand, species)?
                    });
                    return Ok(false);
                }
            }
        }
    }
}

/// The next level of a building by the ordinary order, or a craft where the goods it adds are worth more than the orders that level fills.
fn next(
    rules: &Rules,
    site: &Site,
    demand: &mut StartDemand,
    (candidates, shares): (&[Candidate], &[u32]),
    sale: u128,
) -> Next {
    let compare = |(position, value): (usize, Option<u128>)| match value {
        Some(value) if sale > value => Next::Sale,
        _ => Next::Level(position),
    };
    if demand.is_on_its_own() {
        if let Some(chosen) = demand.choose_with_value(rules, site.building, candidates, shares) {
            return compare(chosen);
        }
        demand.go_to_whole();
    }
    if let Some(chosen) = demand.choose_with_value(rules, site.building, candidates, shares) {
        return compare(chosen);
    }
    if sale > 0 {
        return Next::Sale;
    }
    demand
        .choose_with_a_raise(rules, site.building, candidates, shares)
        .map_or(Next::Nothing, Next::Level)
}

#[cfg(test)]
#[path = "clothing_first_tests.rs"]
mod tests;
