//! Daily goods/class recipe production (design §4.2, step 4).

use super::{
    DataError, Date, Household, Households, PlaceLedger, PlaceState, Protection, Receipts, Rules,
    add,
    allocation::{Assignment, Inputs, Problem, contribution},
    compute_protection,
    credit::Credit,
    error,
    pantry::{Pantries, Withdrawal},
    production::Production,
    stock_rows,
    workers_part::Worked,
};
use crate::{
    Method, Recipe, RecipeInput,
    contracts::{ContractBook, PlaceEstateLocks},
    daily_recipe::{
        self,
        keeping::{Hour, has_keeping, is_keeping, keeping_main_good, plan_to_fit},
    },
    fractions::Fraction,
    fuel::Origin,
    salting::{self, salts},
};
use ck_sim::exact_ratio::ExactRatio as Q;

pub(super) fn protection(
    rules: &Rules,
    place: &PlaceState,
    day: Date,
    degree_hours: u64,
    history: &Households,
) -> Result<Protection, DataError> {
    let household = household_need(rules, place, degree_hours, |index| {
        (history.pops[index].hearth, history.pops[index].clothing)
    })?;
    compute_protection(
        rules,
        place,
        &stock_rows(place)?,
        day.year,
        Some(&household),
    )
}

/// What the homes of a place need in the year, of food, fuel and clothes.
///
/// # Errors
/// Returns an error for a pop that does not fit the rules.
pub fn household_need(
    rules: &Rules,
    place: &PlaceState,
    degree_hours: u64,
    offsets: impl Fn(usize) -> (u128, u128),
) -> Result<Household, DataError> {
    let mut household = Household::default();
    for (index, pop) in place.pops.iter().enumerate() {
        let kcal = u128::from(super::consumption::daily_kcal(rules, place, index)?);
        let heat = crate::fuel::fuel_daily_need_at(rules, pop, degree_hours)?;
        let wear = u128::from(
            crate::clothing::daily_need(&pop.cells)
                .ok_or_else(|| error("invalid historical clothing need"))?,
        );
        let (hearth, clothing) = offsets(index);
        let overflow = || error("historical household need overflow");
        household.daily_kcal = household
            .daily_kcal
            .checked_add(kcal)
            .ok_or_else(overflow)?;
        household.daily_heat_milli = household
            .daily_heat_milli
            .checked_add(heat)
            .ok_or_else(overflow)?;
        household.hearth_milli = household
            .hearth_milli
            .checked_add(hearth)
            .ok_or_else(overflow)?;
        household.clothing_tenths = household
            .clothing_tenths
            .checked_add(clothing)
            .ok_or_else(overflow)?;
        household.daily_wear_tenths = household
            .daily_wear_tenths
            .checked_add(wear)
            .ok_or_else(overflow)?;
    }
    Ok(household)
}

/// Whether a building of the place has work left today for a keeping recipe.
pub(super) fn evening_due(
    rules: &Rules,
    place: &PlaceState,
    production: &Production,
) -> Result<bool, DataError> {
    for (building, work) in place.buildings.iter().zip(&production.work) {
        if building.abandoned || work.iter().all(Q::is_zero) {
            continue;
        }
        let definition = rules
            .buildings
            .iter()
            .find(|definition| definition.id == building.kind)
            .ok_or_else(|| error("unknown recipe building"))?;
        let mut methods = definition.methods.iter().zip(work);
        if methods.any(|(method, work)| !work.is_zero() && has_keeping(rules, method)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What the place still wants of salted meat this evening, in pounds, beside what it has in its stores, on its way there and open at home. Of
/// that `on_plates` calories are on plates already (CK-835). None where nobody has salting left to do.
pub(super) fn salting_room(
    rules: &Rules,
    place: &PlaceState,
    production: &Production,
    receipts: &Receipts,
    households: &Households,
    on_plates: u128,
) -> Result<Option<Q>, DataError> {
    let salting = place
        .buildings
        .iter()
        .zip(&production.work)
        .any(|(building, work)| {
            let definition = rules.buildings.iter().find(|def| def.id == building.kind);
            let methods = definition
                .into_iter()
                .flat_map(|def| &def.methods)
                .zip(work);
            !building.abandoned
                && methods
                    .filter(|(_, work)| !work.is_zero())
                    .any(|(method, _)| salts(method))
        });
    let Some(good) = salting::good(rules).filter(|_| salting) else {
        return Ok(None);
    };
    let locks = PlaceEstateLocks::before_parts(place, &ContractBook::default())
        .ok_or_else(|| error("invalid historical holds"))?;
    let stored = salting::stored(place, good, &locks)? + receipts.pending(good)?;
    let open = households
        .pops
        .iter()
        .map(|pop| u128::from(pop.food[good].kcal));
    let open = open
        .sum::<u128>()
        .checked_sub(on_plates)
        .ok_or_else(|| error("historical plates exceed the pantries"))?;
    let carries = production.carry.iter().flatten();
    let there = carries.fold(
        Q::from(stored) + salting::pounds_open(rules, good, open),
        |sum, carry| sum + &carry[good],
    );
    Ok(Some(salting::left_of(place.salted_meat_orders, &there)))
}

/// All recipes share the day's receipt buffers and reservation ledger.
pub(super) struct RecipeDay<'a> {
    pub(super) rules: &'a Rules,
    pub(super) production: &'a mut Production,
    pub(super) pantries: &'a mut Pantries,
    pub(super) receipts: &'a mut Receipts,
    pub(super) credit: &'a mut Credit,
    pub(super) withdrawal: Withdrawal<'a>,
    /// The pounds of salted meat that the place still wants (CK-835). `None` where nothing is salted.
    pub(super) salting: Option<Q>,
}

impl RecipeDay<'_> {
    /// Work the recipes of `hour` in every building.
    pub(super) fn run(&mut self, day: Date, hour: Hour) -> Result<(), DataError> {
        let rules = self.rules;
        let prices = rules
            .goods
            .iter()
            .map(|good| good.base_price)
            .collect::<Vec<_>>();
        for b in 0..self.withdrawal.place.buildings.len() {
            let building = &self.withdrawal.place.buildings[b];
            if building.abandoned {
                continue;
            }
            let def = rules
                .buildings
                .iter()
                .find(|def| def.id == building.kind)
                .ok_or_else(|| error("unknown recipe building"))?;
            for (mi, method) in def.methods.iter().enumerate() {
                // The year before the start has no orders to work on (CK-877).
                if self.production.work[b][mi].is_zero()
                    || method.recipes.is_empty()
                    || !crate::to_order::judged(method)
                {
                    continue;
                }
                for index in daily_recipe::recipe_order(self.rules, &prices, method)? {
                    let recipe = &method.recipes[index];
                    if !matches!(recipe.input, RecipeInput::Good(_) | RecipeInput::Class(_))
                        || !hour.works(rules, recipe)
                    {
                        continue;
                    }
                    if let Some(season) = &recipe.season {
                        let share = self
                            .rules
                            .seasons
                            .get(season)
                            .and_then(|months| months.get(usize::from(day.month - 1)))
                            .ok_or_else(|| error("unknown historical recipe season"))?;
                        if *share == 0 {
                            continue;
                        }
                    }
                    if self.production.work[b][mi].is_zero() {
                        break;
                    }
                    self.execute(b, mi, method, recipe)?;
                }
            }
        }
        Ok(())
    }

    /// So many batches, but no more salted meat than the place still wants (CK-835).
    fn wanted_batches(&self, method: &Method, recipe: &Recipe, batches: Q) -> Q {
        let room = self.salting.as_ref().filter(|_| salts(method));
        match room.and_then(|room| salting::batches_for(recipe, room)) {
            Some(most) => batches.min(most),
            None => batches,
        }
    }

    /// Takes the salted meat of settled batches off what the place still wants.
    fn spend_room(&mut self, method: &Method, recipe: &Recipe, batches: &Q) {
        if let Some(room) = self.salting.as_mut().filter(|_| salts(method)) {
            *room = salting::less_batches(recipe, room, batches);
        }
    }

    /// The complete T1/T2/T3 transaction at the work- and stock-limited batch count.
    pub(super) fn execute(
        &mut self,
        b: usize,
        mi: usize,
        method: &Method,
        recipe: &Recipe,
    ) -> Result<Assignment, DataError> {
        if recipe.work_milli == 0 {
            return Err(error("zero historical recipe work"));
        }
        let inputs = Inputs::new(self.rules, method, recipe)?;
        let keeps = is_keeping(self.rules, recipe);
        let (free, reserved) = self.open_to((b, mi), method, keeps, inputs.boils)?;
        let work_per_batch = Q::from_unsigned(recipe.work_milli.into(), 1000);
        let mut batches = &self.production.work[b][mi] / &work_per_batch;
        let main = (!keeps && crate::is_craft_workshop(&self.withdrawal.place.buildings[b].kind))
            .then(|| crate::workshop_store::main_good(self.rules, recipe))
            .flatten();
        if let Some((good, milli)) = main {
            batches = self.workshop_batches((b, mi), good, milli, batches)?;
        }
        let batches = self.wanted_batches(method, recipe, batches);
        let problem = if batches.is_zero() {
            None
        } else {
            Problem::new(self.rules, &inputs, &free, &reserved)?
        };
        let Some(problem) = problem else {
            return Ok(Assignment::zero(
                self.rules.goods.len(),
                inputs.requirements.len(),
            ));
        };
        // Keeping work makes no more than finds room (CK-822).
        let kept = keeps.then(|| keeping_main_good(self.rules, recipe));
        let kept = kept.flatten();
        let mut assignment = problem.at(&batches)?;
        if let Some(kept) = kept {
            assignment = self.fit_room((b, mi), kept, &inputs, &problem, assignment)?;
        }
        if assignment.batches.is_zero() {
            return Ok(assignment);
        }
        let main_input = self
            .withdrawal
            .commit(self.pantries, b, mi, &inputs, &assignment)?;
        self.spend_room(method, recipe, &assignment.batches);
        if inputs.boils {
            self.receipts.see(&self.withdrawal.monthly_make.firewood);
        }
        let mut worked = Worked::default();
        for (good, input) in &main_input {
            let measure = contribution(&inputs.requirements[0].input, self.rules, *good)?;
            worked.add(input, &measure);
        }
        let output = outputs(self.rules, recipe, &inputs, &assignment)?;
        // The main good goes in first, so no other output takes the room that its batches were counted for.
        let mut made = output
            .into_iter()
            .enumerate()
            .filter(|(_, q)| !q.is_zero())
            .collect::<Vec<_>>();
        made.sort_by_key(|(g, _)| main.or(kept).is_none_or(|(good, _)| good != *g));
        for (g, accrued) in made {
            let ledger = &mut *self.withdrawal.ledger;
            let part = &mut self.withdrawal.monthly_make.part;
            part.grow_worked(b, g, &accrued, &worked)?;
            let units = accrue_output(&mut self.production.carry[b][mi][g], ledger, g, accrued)?;
            let place = &*self.withdrawal.place;
            // The homes that the building owes for its materials come before every store (CK-816).
            let units = self
                .credit
                .pay_new(self.rules, place, self.receipts, (b, g), units)?;
            if units > 0 {
                let dropped = if main.is_some_and(|(good, _)| good == g) {
                    self.receipts
                        .route_main_good(self.rules, place, b, g, units)?
                } else {
                    self.receipts.route_output(
                        self.rules,
                        place,
                        part,
                        b,
                        Origin::Recipe,
                        (g, units),
                    )?
                };
                add(&mut ledger.overflow_loss[g], dropped)?;
            }
        }
        self.production.work[b][mi] -= &assignment.batches * work_per_batch;
        Ok(assignment)
    }

    /// What of each good is free to a method's recipe, and what is reserved for it. A pan has the wood for its fires as well.
    fn open_to(
        &mut self,
        (b, mi): (usize, usize),
        method: &Method,
        keeps: bool,
        boils: bool,
    ) -> Result<(Vec<Q>, Vec<Q>), DataError> {
        let kind = &self.withdrawal.place.buildings[b].kind;
        let pan = !self.withdrawal.protection.floors.is_empty()
            && super::pans::is_pan(self.rules, kind, method)?;
        self.withdrawal.protection.for_pan = pan.then(|| {
            super::pans::open_to_pan(
                self.rules,
                self.withdrawal.place,
                self.withdrawal.protection,
                &self.withdrawal.monthly_make.firewood,
            )
        });
        let (mut free, mut reserved) = self.pantries.availability(
            self.withdrawal.place,
            self.withdrawal.protection,
            self.withdrawal.monthly_make,
            (b, mi),
            self.rules,
            keeps,
        );
        if pan {
            super::pans::only_home_fuels(self.rules, &mut free);
            super::pans::only_home_fuels(self.rules, &mut reserved);
        }
        if boils {
            self.add_firewood(b, &mut free);
        }
        Ok((free, reserved))
    }

    /// The wood for the fires of a building's pans comes on top of what else is free to them, once for all that a load can be: fuel, a
    /// container or some of both (CK-836).
    fn add_firewood(&self, b: usize, free: &mut [Q]) {
        if let Some((wood, loads)) = self.withdrawal.monthly_make.firewood.lying(b) {
            free[wood] += Q::from(loads);
        }
    }

    /// A workshop stops when its own store is full of its main good, as it does in the game (CK-657), and the workshops beside it have their
    /// month of it (CK-681).
    fn workshop_batches(
        &self,
        (b, mi): (usize, usize),
        good: usize,
        milli: u64,
        batches: Q,
    ) -> Result<Q, DataError> {
        let place = &*self.withdrawal.place;
        let room = self.receipts.source_room(self.rules, place, b, good)?;
        let per_batch = Q::from_unsigned(milli.into(), 1000);
        let mut left = Q::from(room) - &self.production.carry[b][mi][good];
        if &batches * &per_batch > left {
            for (_, room) in self.receipts.month_rooms(self.rules, place, b, good)? {
                left += Q::from(room);
            }
        }
        Ok(batches.min(left.max(Q::ZERO) / per_batch))
    }

    /// Cuts the batches of a keeping recipe to those whose main good finds room with today's receipts.
    fn fit_room(
        &self,
        at: (usize, usize),
        kept: (usize, u64),
        inputs: &Inputs,
        problem: &Problem,
        assignment: Assignment,
    ) -> Result<Assignment, DataError> {
        let mut past = None;
        plan_to_fit(
            assignment,
            |assignment, freed| {
                self.batches_for_room(at, kept, inputs, assignment, freed, &mut past)
            },
            |batches| problem.at(batches),
        )
    }

    /// The batches of a keeping recipe whose main good finds room, if those are fewer than an `assignment` has. Where `freed` says so, the
    /// fresh food that it takes out of the building's store gives its room there to what it makes. The room `past` the store is reckoned
    /// once.
    fn batches_for_room(
        &self,
        (b, mi): (usize, usize),
        (good, milli): (usize, u64),
        inputs: &Inputs,
        assignment: &Assignment,
        freed: bool,
        past: &mut Option<u64>,
    ) -> Result<Option<Q>, DataError> {
        if assignment.batches.is_zero() {
            return Ok(None);
        }
        let place = &*self.withdrawal.place;
        let carry = &self.production.carry[b][mi][good];
        let per_batch = Q::from_unsigned(milli.into(), 1000);
        let all = carry + &assignment.batches * &per_batch;
        let mut room = self.receipts.source_room(self.rules, place, b, good)?;
        if all <= Q::from(room) {
            return Ok(None);
        }
        if freed {
            let opened = self.withdrawal.fresh_to_open(
                self.rules,
                self.pantries,
                (b, mi),
                inputs,
                assignment,
            )?;
            room = self
                .receipts
                .source_room_without(self.rules, place, b, good, &opened)?;
            if all <= Q::from(room) {
                return Ok(None);
            }
        }
        let past = if let Some(past) = *past {
            past
        } else {
            let whole = u64::try_from(all.ceil().to_integer())
                .map_err(|_| error("historical keeping output exceeds u64"))?;
            *past.insert(
                self.receipts
                    .room_past_store(self.rules, place, b, good, whole - room)?,
            )
        };
        add(&mut room, past)?;
        let room = Q::from(room);
        Ok((all > room).then(|| (room - carry).max(Q::ZERO) / &per_batch))
    }
}

/// Emit a whole amount from the shared historical carry and count it once.
fn accrue_output(
    carry: &mut Q,
    ledger: &mut PlaceLedger,
    good: usize,
    accrued: Q,
) -> Result<u64, DataError> {
    *carry += accrued;
    let units = u64::try_from(carry.floor().to_integer())
        .map_err(|_| error("historical recipe output exceeds u64"))?;
    *carry -= Q::from(units);
    add(&mut ledger.gross_produced[good], units)?;
    add(&mut ledger.gross_recipe[good], units)?;
    Ok(units)
}

fn outputs(
    rules: &Rules,
    recipe: &Recipe,
    inputs: &Inputs,
    assignment: &Assignment,
) -> Result<Vec<Q>, DataError> {
    // Convert without narrowing either integer of the canonical rational allocation.
    // The live output rule counts only primary and extra ingredients for physical byproducts.
    let fraction = |value: &Q| {
        Fraction::from_nonnegative_rational(value)
            .ok_or_else(|| error("negative historical recipe quantity"))
    };
    let requirements = inputs.requirements[..inputs.non_container]
        .iter()
        .map(|requirement| {
            Ok(daily_recipe::Requirement {
                input: requirement.input.clone(),
                per_batch: fraction(&requirement.per_batch)?,
            })
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    let physical = assignment.physical[..inputs.non_container]
        .iter()
        .map(|row| row.iter().map(fraction).collect::<Result<Vec<_>, _>>())
        .collect::<Result<Vec<_>, _>>()?;
    let plan = daily_recipe::Plan {
        batches: fraction(&assignment.batches)?,
        physical,
    };
    let amounts = plan
        .output_milli(&requirements, recipe)
        .ok_or_else(|| error("invalid historical recipe output"))?;
    let mut output = vec![Q::ZERO; rules.goods.len()];
    for (id, amount) in amounts {
        let g = rules
            .goods
            .iter()
            .position(|good| good.id == id)
            .ok_or_else(|| error("unknown historical recipe output"))?;
        output[g] = amount.to_exact_ratio() / Q::from(1000_u64);
    }
    Ok(output)
}
