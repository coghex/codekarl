//! Morning recipe reservations, effective work, and herd processing plans.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, Rules, daily_production,
    finish_recipe_output, upkeep, valid_tool_factors,
};
use crate::{
    daily_recipe::{
        CuttingSpeeds, cutting_capacity,
        keeping::{EveningSalting, Hour, Keeper},
    },
    fractions::Fraction,
    fuel::{LookFuel, SpareFuel, SpareTallow},
    workers_part::Theirs,
};

/// Frozen recipe plan and physical splits for one building's day.
pub struct BuildingMorning {
    /// The day it was planned for.
    pub date: ck_sim::Date,
    /// Stock-backed recipes reserved before upkeep.
    pub recipes: crate::daily_recipe::MorningPlan,
    /// Effective producer work by method and level.
    pub level_work: Vec<Vec<(u32, Fraction)>>,
    /// Each reservation's old and make parts, fixed before raw output.
    pub reservation_splits: Vec<daily_production::HoldSplit>,
    /// Saved estate holds for the same building and goods.
    pub estate: Vec<daily_production::HoldSplit>,
    pub(crate) stock_nominal: BTreeMap<u32, BTreeMap<String, Fraction>>,
    pub(crate) herd_nominal: BTreeMap<u32, BTreeMap<String, Fraction>>,
    pub(crate) milk_nominal: Vec<BTreeMap<u32, BTreeMap<String, Fraction>>>,
    /// The milkings that `milk_nominal` adds up, to be fitted to the animals that are fed.
    pub(crate) milk_lots: Vec<crate::daily_recipe::MilkLot>,
    pub(crate) herd_preview: Option<BuildingState>,
    /// The herds have been left as `herd_preview` has them, and fed since.
    pub(crate) herds_settled: bool,
    pub(crate) slaughtered: Vec<u64>,
    /// Whether the building keeps animals.
    pub has_herd: bool,
    /// What a craft workshop's plan is worked out from again once its tools are known (CK-657).
    pub workshop: Option<WorkshopMorning>,
    /// What the work of a building with butchers is shared out from again once their tools are known (CK-783).
    pub butchers: Option<ButcherMorning>,
}

/// A building with butchers as the morning found it.
pub struct ButcherMorning {
    /// The day's whole work by method and level.
    work: Vec<Vec<(u32, Fraction)>>,
    /// The most of each species that its herders can look after.
    limits: Vec<Option<u64>>,
    /// The homes' answer of the morning for work on spare fuel, less what the day's upkeep has used (CK-809).
    pub spare_fuel: Option<SpareFuel>,
    /// The tallow that soap may take today (CK-820).
    spare_tallow: Option<SpareTallow>,
    /// The stores of the homes that have ordered from the building, as they stood for its first plan (CK-877).
    homes: crate::to_order::Homes,
}

/// Every building's plan for a morning, and the place with the herds that they leave, by which its households' standing is
/// guarded. It is only kept where some household has such a target.
pub struct PlaceMorning {
    /// The plan of each building, in the order of the place.
    pub plans: Vec<BuildingMorning>,
    guarded: Option<crate::PlaceState>,
}

/// A building with its owners' shares resolved, on a copy.
fn with_owners(place: &crate::PlaceState, index: usize) -> Result<BuildingState, DataError> {
    if place.buildings[index].kind == "storehouse" {
        let mut buildings = place.buildings.clone();
        let _ = crate::resolve_owner_shares_for(&place.pops, &mut buildings, index)?;
        return Ok(buildings.swap_remove(index));
    }
    let mut one = [place.buildings[index].clone()];
    let _ = crate::resolve_owner_shares_for(&place.pops, &mut one, 0)?;
    let [building] = one;
    Ok(building)
}

/// A craft workshop as the morning found it.
pub struct WorkshopMorning {
    /// The building before upkeep and tools drew on it.
    before: BuildingState,
    /// The day's whole work by method and level.
    work: Vec<Vec<(u32, Fraction)>>,
}

/// The old and made parts of each reservation, from the building it was made in.
pub(crate) fn split_reservation(
    building: &BuildingState,
    estate: &[daily_production::HoldSplit],
    reserved: &[u64],
) -> Option<Vec<daily_production::HoldSplit>> {
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal);
    physical
        .iter()
        .enumerate()
        .map(|(good, &stock)| {
            let id = u32::try_from(good).ok()?;
            let make = building.monthly_make.get(&id).copied().unwrap_or(0);
            daily_production::split_hold(
                stock,
                make,
                estate.get(good)?.old,
                estate.get(good)?.made,
                *reserved.get(good)?,
            )
        })
        .collect()
}

/// A pure processing-visit test over noon's active recipes and their held inputs.
#[must_use]
pub fn has_process_input(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    work: &[Vec<(u32, Fraction)>],
) -> bool {
    let physical = building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal);
    definition
        .methods
        .iter()
        .zip(work)
        .enumerate()
        .any(|(method_index, (method, levels))| {
            !levels.is_empty()
                // Work to order is planned in the morning only.
                && method.made_to_order.is_none()
                && method.recipes.iter().any(|recipe| {
                    std::iter::once(&recipe.input)
                        .chain(recipe.extra_inputs.iter().map(|item| &item.input))
                        .any(|input| match input {
                            crate::RecipeInput::Good(id) | crate::RecipeInput::Class(id) => {
                                rules.goods.iter().enumerate().any(|(index, good)| {
                                    let matches = match input {
                                        crate::RecipeInput::Good(_) => &good.id == id,
                                        crate::RecipeInput::Class(_) => {
                                            good.category_supplied(id, 1) > 0
                                        }
                                        _ => false,
                                    };
                                    matches
                                        && (physical.get(index).copied().unwrap_or(0) > 0
                                            || building
                                                .recipe_state
                                                .pantry_milli
                                                .get(&good.id)
                                                .copied()
                                                .unwrap_or(0)
                                                > 0
                                            || u32::try_from(method_index)
                                                .ok()
                                                .and_then(|method| {
                                                    u32::try_from(index).ok().and_then(|good| {
                                                        building
                                                            .recipe_state
                                                            .monthly_inputs
                                                            .get(&method)
                                                            .and_then(|goods| goods.get(&good))
                                                    })
                                                })
                                                .and_then(
                                                    crate::daily_rounding::MonthlyRound::prepaid,
                                                )
                                                .is_some_and(|credit| {
                                                    credit != Fraction::integer(0)
                                                }))
                                })
                            }
                            crate::RecipeInput::Butcher(id) => rules
                                .herd_species
                                .iter()
                                .position(|species| &species.animal == id)
                                .and_then(|index| building.herds.get(index))
                                .is_some_and(|heads| *heads > 0),
                            crate::RecipeInput::Milk(_) | crate::RecipeInput::Shear(_) => false,
                        })
                        && Hour::Noon.works(rules, recipe)
                })
        })
}

#[cfg(any(test, feature = "test-fixtures"))]
/// Construct all buildings' morning recipe commitments from one attendance
/// snapshot. The caller can pass their reservations into `RawPlaceDay` and
/// retain their fixed splits through the noon exchange.
///
/// # Errors
/// Returns an error for inconsistent attendance, holds or recipe data.
pub fn plan_place_morning_at(
    rules: &Rules,
    place: &crate::PlaceState,
    book: &crate::contracts::ContractBook,
    prices: &[u64],
    date: ck_sim::Date,
    today: &BTreeMap<(u32, u32, String), u64>,
    crews: &daily_production::PresentCrews,
) -> Result<Vec<BuildingMorning>, DataError> {
    plan_place_morning_with_exact(rules, place, book, prices, date, today, crews, None)
}

#[cfg(any(test, feature = "test-fixtures"))]
/// Plan the same morning with exact post-repair producer days where present.
#[expect(
    clippy::too_many_arguments,
    reason = "The plans read one frozen morning of the place."
)]
pub(crate) fn plan_place_morning_with_exact(
    rules: &Rules,
    place: &crate::PlaceState,
    book: &crate::contracts::ContractBook,
    prices: &[u64],
    date: ck_sim::Date,
    today: &BTreeMap<(u32, u32, String), u64>,
    crews: &daily_production::PresentCrews,
    repair_days: Option<&[Option<Vec<ck_sim::exact_ratio::ExactRatio>>]>,
) -> Result<Vec<BuildingMorning>, DataError> {
    PlaceMorning::plan(rules, place, book, prices, date, today, crews, repair_days)
        .map(|morning| morning.plans)
}

impl PlaceMorning {
    /// Plan a morning with every level at its full work, and with exact post-repair producer days where present.
    ///
    /// # Errors
    /// Returns an error for inconsistent buildings, stock or staffing.
    #[expect(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "The full operation is kept together to preserve its ordered accounting."
    )]
    pub fn plan(
        rules: &Rules,
        place: &crate::PlaceState,
        book: &crate::contracts::ContractBook,
        prices: &[u64],
        date: ck_sim::Date,
        today: &BTreeMap<(u32, u32, String), u64>,
        crews: &daily_production::PresentCrews,
        repair_days: Option<&[Option<Vec<ck_sim::exact_ratio::ExactRatio>>]>,
    ) -> Result<Self, DataError> {
        let fail =
            || crate::missing_data("production.morning".into(), "invalid place recipe snapshot");
        if repair_days.is_some_and(|days| days.len() != place.buildings.len()) {
            return Err(fail());
        }
        let estate =
            crate::contracts::PlaceEstateLocks::before_parts(place, book).ok_or_else(fail)?;
        let mut status_place = place
            .pops
            .iter()
            .any(|pop| {
                pop.consumption
                    .status
                    .as_ref()
                    .is_some_and(|status| status.targets.iter().any(Option::is_some))
            })
            .then(|| place.clone());
        let mut result = Vec::with_capacity(place.buildings.len());
        // What the buildings planned so far will bring to the homes that ordered it (CK-877).
        let mut promised = crate::to_order::Promised::new();
        for (index, building) in place.buildings.iter().enumerate() {
            // The homes are asked once, before any work of the day, and the answer holds for all of it (CK-809).
            let boiling = if crate::fuel::after_homes::works_on_spare(rules, building) {
                let mut asked = building.clone();
                let spare = match &building.recipe_state.look_fuel {
                    LookFuel::Spare(spare) => Some(spare.clone()),
                    LookFuel::Refused => None,
                    LookFuel::NotAsked => {
                        let locks = &estate;
                        crate::fuel::after_homes::answer(
                            rules, place, index, locks, date.year, prices,
                        )?
                    }
                };
                crate::fuel::after_homes::set_weighed(&mut asked, spare);
                Some(asked)
            } else {
                None
            };
            let building = boiling.as_ref().unwrap_or(building);
            let has_orders = !building.recipe_state.to_order.orders.is_empty();
            let ordering;
            let building = if has_orders {
                let mut noted = building.clone();
                let order = &mut noted.recipe_state.to_order;
                crate::to_order::note_homes(&place.pops, &promised, order)?;
                ordering = noted;
                &ordering
            } else {
                building
            };
            let definition = rules
                .buildings
                .iter()
                .find(|kind| kind.id == building.kind)
                .ok_or_else(fail)?;
            let pools = crate::building_job_pools(definition, building)?;
            let staffed = daily_production::pooled_effective_days(
                u32::try_from(index).map_err(|_| fail())?,
                &pools,
                today,
            )
            .ok_or_else(fail)?;
            let manager =
                daily_production::effective_manager_factor(definition, building, &pools, &staffed)
                    .ok_or_else(fail)?;
            let exact = repair_days.and_then(|days| days[index].as_ref());
            // The morning's recipe reservations and herd commitments read the production days; the manager factor, the
            // nominal ones (CK-459 §2.4). Post-repair exact days are scaled by the same factors.
            let scales = crate::body::production_factors(rules, place, index, &pools, crews)
                .ok_or_else(fail)?;
            let produced = daily_production::production_days(
                &pools,
                &staffed,
                &scales,
                rules.body.factor_max_pm,
            )
            .ok_or_else(fail)?;
            let produced_exact = exact
                .map(|days| {
                    daily_production::production_days_exact(&staffed, &produced, days)
                        .ok_or_else(fail)
                })
                .transpose()?;
            let mut level_work = if let Some(days) = &produced_exact {
                let fractional = exact_recipe_work(days)?;
                crate::daily_recipe::level_work_exact(
                    definition,
                    building,
                    &pools,
                    &fractional,
                    manager,
                    u64::try_from(rules.body.factor_max_pm).map_err(|_| fail())?,
                )?
            } else {
                crate::daily_recipe::level_work(definition, building, &pools, &produced, manager)?
            };
            crate::to_order::slow_by_condition(definition, building, &mut level_work);
            let locks = (0..rules.goods.len())
                .map(|good| estate.building_good_split(index, u32::try_from(good).ok()?))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(fail)?;
            let has_herd = building.level_records.iter().any(|record| {
                !record.paused
                    && definition
                        .methods
                        .get(record.method as usize)
                        .is_some_and(|method| {
                            method.recipes.iter().any(|recipe| match &recipe.input {
                                crate::RecipeInput::Butcher(animal)
                                | crate::RecipeInput::Milk(animal) => rules
                                    .herd_species
                                    .iter()
                                    .position(|species| &species.animal == animal)
                                    .and_then(|species| building.herds.get(species))
                                    .is_some_and(|&heads| heads > 0),
                                _ => false,
                            })
                        })
            }) || !building.recipe_state.work_in_hand.is_empty();
            let has_butcher = building.level_records.iter().any(|record| {
                !record.paused
                    && definition
                        .methods
                        .get(record.method as usize)
                        .is_some_and(|method| {
                            method.recipes.iter().any(|recipe| {
                                matches!(recipe.input, crate::RecipeInput::Butcher(_))
                            })
                        })
            }) || !building.recipe_state.work_in_hand.is_empty();
            let herd_limits = if has_herd && has_butcher {
                if let Some(days) = &produced_exact {
                    crate::herding_soft_maximums_exact(rules, definition, building, &pools, days)?
                } else {
                    daily_production::herd_soft_limits(
                        rules, definition, building, &pools, &produced,
                    )?
                }
            } else {
                vec![None; rules.herd_species.len()]
            };
            let workshop = (crate::is_craft_workshop(&building.kind)
                && level_work.iter().any(|levels| !levels.is_empty()))
            .then(|| WorkshopMorning {
                before: building.clone(),
                work: level_work.clone(),
            });
            let butchers = (has_herd && has_butcher).then(|| ButcherMorning {
                work: level_work.clone(),
                limits: herd_limits.clone(),
                spare_fuel: building.recipe_state.spare_fuel.clone(),
                spare_tallow: building.recipe_state.spare_tallow,
                homes: building.recipe_state.to_order.homes.clone(),
            });
            let shared = if has_herd {
                let mut resolved = with_owners(place, index)?;
                let spare = &building.recipe_state.spare_fuel;
                resolved.recipe_state.spare_fuel.clone_from(spare);
                resolved.recipe_state.spare_tallow = building.recipe_state.spare_tallow;
                let homes = &building.recipe_state.to_order.homes;
                resolved.recipe_state.to_order.homes.clone_from(homes);
                crate::daily_recipe::allocate_shared_morning(
                    rules,
                    definition,
                    &resolved,
                    index,
                    prices,
                    date,
                    &locks,
                    &estate,
                    &herd_limits,
                    &level_work,
                    status_place.as_mut(),
                    &CuttingSpeeds::new(),
                )?
            } else {
                let work = level_work
                    .iter()
                    .map(|levels| {
                        levels
                            .iter()
                            .fold(Fraction::integer(0), |sum, (_, value)| sum.add(value))
                    })
                    .collect::<Vec<_>>();
                let stock = crate::daily_recipe::plan_morning(
                    rules, definition, building, prices, date.month, &locks, &work,
                )?;
                let mut remaining = level_work;
                let stock_nominal = stock
                    .attribute(definition, &mut remaining)
                    .ok_or_else(fail)?;
                crate::daily_recipe::SharedMorning {
                    stock,
                    stock_nominal,
                    herd_nominal: BTreeMap::new(),
                    milk_nominal: Vec::new(),
                    milk_lots: Vec::new(),
                    remaining,
                    preview: None,
                    slaughtered: vec![0; rules.herd_species.len()],
                }
            };
            if let (Some(projected), Some(preview)) = (&mut status_place, &shared.preview) {
                projected.buildings[index].herds.clone_from(&preview.herds);
            }
            let recipes = shared.stock;
            if has_orders {
                crate::to_order::promise(rules, definition, building, &recipes, &mut promised)?;
            }
            let reservation_splits =
                split_reservation(building, &locks, &recipes.reservation.stock).ok_or_else(fail)?;
            result.push(BuildingMorning {
                date,
                recipes,
                level_work: shared.remaining,
                reservation_splits,
                estate: locks,
                stock_nominal: shared.stock_nominal,
                herd_nominal: shared.herd_nominal,
                milk_nominal: shared.milk_nominal,
                milk_lots: shared.milk_lots,
                herd_preview: shared.preview,
                herds_settled: false,
                slaughtered: shared.slaughtered,
                has_herd,
                workshop,
                butchers,
            });
        }
        Ok(Self {
            plans: result,
            guarded: status_place,
        })
    }

    /// Share the work out again where butchers are short of tools: they cut more slowly, so they take fewer animals (CK-783).
    /// `speeds` holds how fast each level of each building cuts. The buildings are settled in the place's order from the herds of
    /// the morning, so that each sees what the ones before it leave. The answer is whether each plan was made anew.
    ///
    /// # Errors
    /// Rejects speeds that do not fit the place or an invalid plan.
    pub fn slow_butchers(
        &mut self,
        rules: &Rules,
        place: &crate::PlaceState,
        herd_locks: &crate::contracts::PlaceEstateLocks,
        prices: &[u64],
        speeds: &[Vec<Fraction>],
    ) -> Result<Vec<bool>, DataError> {
        let fail = || crate::missing_data("production.tools".into(), "invalid butchers' plan");
        let mut again = vec![false; self.plans.len()];
        if speeds.len() != self.plans.len() || place.buildings.len() != self.plans.len() {
            return Err(fail());
        }
        let one = Fraction::integer(1);
        let slowed = |index: usize| {
            !self.plans[index].herd_nominal.is_empty()
                && speeds[index].iter().any(|speed| *speed != one)
        };
        let Some(first) = (0..self.plans.len()).find(|&index| slowed(index)) else {
            return Ok(again);
        };
        if let Some(guarded) = &mut self.guarded {
            let herds = place.buildings.iter().map(|building| &building.herds);
            for (building, herds) in guarded.buildings.iter_mut().zip(herds).skip(first) {
                building.herds.clone_from(herds);
            }
        }
        for index in first..self.plans.len() {
            let plan = &mut self.plans[index];
            let building = &place.buildings[index];
            let Some(butchers) = &plan.butchers else {
                continue;
            };
            if speeds[index].len() != building.level_records.len()
                || !valid_tool_factors(&speeds[index], building.level_records.len())
            {
                return Err(fail());
            }
            let named = building
                .level_records
                .iter()
                .zip(&speeds[index])
                .filter(|(_, speed)| **speed != one)
                .map(|(record, speed)| (record.number, speed.clone()))
                .collect::<CuttingSpeeds>();
            // Without a household's target on the herds the other buildings' animals do not matter here.
            if self.guarded.is_none() && (named.is_empty() || plan.herd_nominal.is_empty()) {
                continue;
            }
            let definition = rules
                .buildings
                .iter()
                .find(|kind| kind.id == building.kind)
                .ok_or_else(fail)?;
            let mut resolved = with_owners(place, index)?;
            let spare = &butchers.spare_fuel;
            resolved.recipe_state.spare_fuel.clone_from(spare);
            resolved.recipe_state.spare_tallow = butchers.spare_tallow;
            let homes = &butchers.homes;
            resolved.recipe_state.to_order.homes.clone_from(homes);
            // The day's upkeep and tools drew only on what no plan had reserved, so what the slower work needs is still here.
            let shared = crate::daily_recipe::allocate_shared_morning(
                rules,
                definition,
                &resolved,
                index,
                prices,
                plan.date,
                &plan.estate,
                herd_locks,
                &butchers.limits,
                &butchers.work,
                self.guarded.as_mut(),
                &named,
            )?;
            if let (Some(guarded), Some(preview)) = (&mut self.guarded, &shared.preview) {
                guarded.buildings[index].herds.clone_from(&preview.herds);
            }
            plan.reservation_splits =
                split_reservation(building, &plan.estate, &shared.stock.reservation.stock)
                    .ok_or_else(fail)?;
            plan.recipes = shared.stock;
            plan.level_work = shared.remaining;
            plan.stock_nominal = shared.stock_nominal;
            plan.herd_nominal = shared.herd_nominal;
            plan.milk_nominal = shared.milk_nominal;
            plan.milk_lots = shared.milk_lots;
            plan.herd_preview = shared.preview;
            plan.slaughtered = shared.slaughtered;
            again[index] = true;
        }
        Ok(again)
    }
}

pub(crate) fn exact_recipe_work(
    days: &[ck_sim::exact_ratio::ExactRatio],
) -> Result<Vec<Fraction>, DataError> {
    let fail = || crate::missing_data("production.attendance".into(), "negative exact work");
    days.iter()
        .map(|day| {
            if day < &ck_sim::exact_ratio::ExactRatio::ZERO {
                return Err(fail());
            }
            Ok(Fraction::new(
                crate::bigint::Big::from_le_bytes(&day.numer().magnitude().to_bytes_le()),
                crate::bigint::Big::from_le_bytes(&day.denom().magnitude().to_bytes_le()),
            ))
        })
        .collect()
}

/// Plans a place's morning on the first of a month, with everyone at work.
///
/// # Errors
/// Returns an error for inconsistent attendance, holds or recipe data.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn plan_place_morning(
    rules: &Rules,
    place: &crate::PlaceState,
    book: &crate::contracts::ContractBook,
    prices: &[u64],
    month: u8,
    today: &BTreeMap<(u32, u32, String), u64>,
) -> Result<Vec<BuildingMorning>, DataError> {
    plan_place_morning_at(
        rules,
        place,
        book,
        prices,
        ck_sim::Date {
            year: 768,
            month,
            day: 1,
            hour: 12,
        },
        today,
        &daily_production::PresentCrews::new(),
    )
}

impl BuildingMorning {
    /// The levels of this building that have work today, cut carcasses and wear tools, in record order. Empty if there are none.
    #[must_use]
    pub fn cutters(&self, definition: &BuildingType, building: &BuildingState) -> Vec<bool> {
        let Some(butchers) = &self.butchers else {
            return Vec::new();
        };
        let mut cutters = vec![false; building.level_records.len()];
        for (method, levels) in definition.methods.iter().zip(&butchers.work) {
            if !crate::recipe::cuts_carcasses(method) {
                continue;
            }
            for (number, work) in levels {
                let records = building.level_records.iter().zip(&mut cutters);
                for (record, cuts) in records.filter(|(record, _)| record.number == *number) {
                    *cuts = work.positive() && upkeep::wears_tools(method, record);
                }
            }
        }
        cutters
    }

    /// Slow a craft workshop to the tools its levels got (CK-657): each level works the smaller of its plan and its day's
    /// work times its tool factor, and the reservation is worked out again as if that had been the plan. The work left for
    /// the pass after noon is slowed too. The room for the goods of the final plan is held in `building`.
    ///
    /// # Errors
    /// Rejects invalid factors or a plan that no longer matches the morning's inventory.
    pub fn slow_to_tools(
        &mut self,
        rules: &Rules,
        building: &mut BuildingState,
        prices: &[u64],
        month: u8,
        tools: &[Fraction],
    ) -> Result<(), DataError> {
        let Some(workshop) = &self.workshop else {
            return Ok(());
        };
        let fail = || crate::missing_data("production.tools".into(), "invalid workshop plan");
        if !valid_tool_factors(tools, building.level_records.len()) {
            return Err(fail());
        }
        if tools.iter().any(|factor| *factor != Fraction::integer(1)) {
            let definition = rules
                .buildings
                .iter()
                .find(|kind| kind.id == building.kind)
                .ok_or_else(fail)?;
            let mut chosen = Vec::with_capacity(workshop.work.len());
            let mut spare = Vec::with_capacity(workshop.work.len());
            for (levels, unplanned) in workshop.work.iter().zip(&self.level_work) {
                let mut row = Vec::with_capacity(levels.len());
                let mut left = Vec::with_capacity(levels.len());
                for ((level, work), (_, free)) in levels.iter().zip(unplanned) {
                    let position = building
                        .level_records
                        .iter()
                        .position(|record| record.number == *level)
                        .ok_or_else(fail)?;
                    let able = work.mul(&tools[position]);
                    let batches = work.sub(free).ok_or_else(fail)?.min(&able);
                    left.push((*level, able.sub(&batches).ok_or_else(fail)?));
                    row.push((*level, batches));
                }
                chosen.push(row);
                spare.push(left);
            }
            let totals = chosen
                .iter()
                .map(|levels| {
                    levels
                        .iter()
                        .fold(Fraction::integer(0), |sum, (_, work)| sum.add(work))
                })
                .collect::<Vec<_>>();
            let recipes = crate::daily_recipe::plan_morning(
                rules,
                definition,
                &workshop.before,
                prices,
                month,
                &self.estate,
                &totals,
            )?;
            // The smaller batches fit the materials and the room of the larger ones, so nothing is left over here.
            if recipes
                .remaining_work
                .iter()
                .any(|left| *left != Fraction::integer(0))
            {
                return Err(fail());
            }
            self.stock_nominal = recipes
                .attribute(definition, &mut chosen)
                .ok_or_else(fail)?;
            self.reservation_splits =
                split_reservation(&workshop.before, &self.estate, &recipes.reservation.stock)
                    .ok_or_else(fail)?;
            self.level_work = spare;
            self.recipes = recipes;
        }
        crate::workshop_store::hold_room(
            rules,
            building,
            &self.recipes.planned_milli,
            &self.stock_nominal,
        )
    }

    /// Settle the morning herd using exact tool factors and non-tool shortages.
    ///
    /// # Errors
    /// Rejects invalid factors, herd state or frozen reservations.
    #[expect(
        clippy::too_many_arguments,
        reason = "The herd stage takes its frozen factors and reservations."
    )]
    pub fn process_morning_herd_with_exact_tools(
        &mut self,
        rules: &Rules,
        place: &mut crate::PlaceState,
        index: usize,
        prices: &[u64],
        month: u8,
        factors: &[u16],
        tools: &[Fraction],
        rates: &[Option<Fraction>],
    ) -> Result<Option<crate::PlaceProductionLedger>, DataError> {
        self.process_morning_herd_inner(
            rules,
            place,
            index,
            prices,
            month,
            factors,
            Some(tools),
            rates,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The herd stage takes its frozen factors and reservations."
    )]
    fn process_morning_herd_inner(
        &mut self,
        rules: &Rules,
        place: &mut crate::PlaceState,
        index: usize,
        prices: &[u64],
        _month: u8,
        factors: &[u16],
        exact_tools: Option<&[Fraction]>,
        rates: &[Option<Fraction>],
    ) -> Result<Option<crate::PlaceProductionLedger>, DataError> {
        if !self.has_herd {
            return Ok(None);
        }
        let fail = || crate::missing_data("production.herd".into(), "invalid morning herd pass");
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        ledger.stock_before = crate::total_stored_goods(rules, place)?;
        ledger.herds_before = crate::total_herds(place, rules.herd_species.len())?;
        let building = place.buildings.get_mut(index).ok_or_else(fail)?;
        if factors.len() != building.level_records.len()
            || exact_tools
                .is_some_and(|tools| !valid_tool_factors(tools, building.level_records.len()))
        {
            return Err(fail());
        }
        let preview = self.herd_preview.as_ref().ok_or_else(fail)?;
        if !self.herds_settled {
            super::feeding::settle_herds(building, preview);
            ledger.herd_slaughter.clone_from(&self.slaughtered);
        }
        building
            .recipe_state
            .work_in_hand
            .clone_from(&preview.recipe_state.work_in_hand);
        building
            .recipe_state
            .spoiled_milli
            .clone_from(&preview.recipe_state.spoiled_milli);
        building
            .recipe_state
            .spoiled_fractions
            .clone_from(&preview.recipe_state.spoiled_fractions);
        let inputs = vec![0; rules.goods.len()];
        let ledger = finish_recipe_output(
            rules,
            place,
            index,
            prices,
            factors,
            exact_tools,
            rates,
            &self.estate,
            &self.recipes.reservation.stock,
            &self.recipes.reservation.pantry_milli,
            &BTreeMap::new(),
            &self.herd_nominal,
            &self.milk_nominal,
            &inputs,
            &Theirs::default(),
            self.date,
            ledger,
        )?;
        Ok(Some(ledger))
    }

    /// Process reserved recipes first, then use any remaining work on stock
    /// present after noon. Containers follow both input passes; output is then
    /// rounded per level, routed and credited.
    ///
    /// # Errors
    /// Returns an error for invalid inventory, rates, attendance or ledger totals.
    #[expect(
        clippy::too_many_arguments,
        reason = "Processing uses the frozen building, prices, date, factors and credit rates together."
    )]
    pub fn process_reserved(
        &mut self,
        rules: &Rules,
        place: &mut crate::PlaceState,
        index: usize,
        prices: &[u64],
        month: u8,
        daily_factors_pm: &[u16],
        rates: &[Option<Fraction>],
    ) -> Result<crate::PlaceProductionLedger, DataError> {
        self.process_reserved_inner(
            rules,
            place,
            index,
            prices,
            month,
            daily_factors_pm,
            None,
            rates,
        )
    }

    /// Process with exact tool factors, multiplied by the lowest non-tool shortage.
    ///
    /// # Errors
    /// Rejects invalid factors, inventory, rates or attendance.
    #[expect(
        clippy::too_many_arguments,
        reason = "The processing pass takes its frozen factors and ledger inputs."
    )]
    pub fn process_reserved_with_exact_tools(
        &mut self,
        rules: &Rules,
        place: &mut crate::PlaceState,
        index: usize,
        prices: &[u64],
        month: u8,
        daily_factors_pm: &[u16],
        tools: &[Fraction],
        rates: &[Option<Fraction>],
    ) -> Result<crate::PlaceProductionLedger, DataError> {
        self.process_reserved_inner(
            rules,
            place,
            index,
            prices,
            month,
            daily_factors_pm,
            Some(tools),
            rates,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "One pass consumes the frozen reservations and any remaining work."
    )]
    fn process_reserved_inner(
        &mut self,
        rules: &Rules,
        place: &mut crate::PlaceState,
        index: usize,
        prices: &[u64],
        month: u8,
        daily_factors_pm: &[u16],
        exact_tools: Option<&[Fraction]>,
        rates: &[Option<Fraction>],
    ) -> Result<crate::PlaceProductionLedger, DataError> {
        let fail =
            || crate::missing_data("production.processing".into(), "invalid daily processing");
        let building = place.buildings.get_mut(index).ok_or_else(fail)?;
        let definition = rules
            .buildings
            .iter()
            .find(|kind| kind.id == building.kind)
            .ok_or_else(fail)?;
        if daily_factors_pm.len() != building.level_records.len()
            || exact_tools
                .is_some_and(|tools| !valid_tool_factors(tools, building.level_records.len()))
        {
            return Err(fail());
        }
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        ledger.stock_before = crate::total_stored_goods(rules, place)?;
        ledger.herds_before = crate::total_herds(place, rules.herd_species.len())?;
        let mut level_work = self.level_work.clone();
        let mut nominal = self.stock_nominal.clone();
        let (mut inputs, mut theirs) = self.recipes.consume_shared(
            rules,
            definition,
            &mut place.buildings[index],
            &self.reservation_splits,
            &self.estate,
        )?;
        let FreeWork {
            planned_milli,
            nominal: additional_output,
            opened,
            theirs: more,
        } = {
            let state = &mut place.buildings[index].recipe_state;
            state.spare_fuel.clone_from(&self.recipes.spare_fuel);
            state.spare_tallow = self.recipes.spare_tallow;
            work_free_stock(
                rules,
                definition,
                (&mut *place, index),
                prices,
                month,
                &self.estate,
                &mut level_work,
                &self.recipes.planned_milli,
                None,
            )?
        };
        theirs.join(more);
        for (total, more) in inputs.iter_mut().zip(opened) {
            *total = total.checked_add(more).ok_or_else(fail)?;
        }
        for (level, goods) in additional_output {
            let target = nominal.entry(level).or_default();
            for (id, amount) in goods {
                let prior = target.remove(&id).unwrap_or_else(|| Fraction::integer(0));
                target.insert(id, prior.add(&amount));
            }
        }
        if self.workshop.is_some() {
            let building = &mut place.buildings[index];
            crate::workshop_store::hold_room(rules, building, &planned_milli, &nominal)?;
        }
        let no_reservations = vec![0; rules.goods.len()];
        // A workshop's tools have already slowed its work, so they do not reduce its goods again.
        let worked_tools = (self.workshop.is_some() && exact_tools.is_some())
            .then(|| vec![Fraction::integer(1); daily_factors_pm.len()]);
        let ledger = finish_recipe_output(
            rules,
            place,
            index,
            prices,
            daily_factors_pm,
            worked_tools.as_deref().or(exact_tools),
            rates,
            &self.estate,
            &no_reservations,
            &no_reservations,
            &nominal,
            &BTreeMap::new(),
            &[],
            &inputs,
            &theirs,
            self.date,
            ledger,
        )?;
        self.level_work = level_work;
        place.buildings[index].recipe_state.held_room.clear();
        // The looks of the day may count on what the day's work has left.
        let state = &mut place.buildings[index].recipe_state;
        let left_tallow = state.spare_tallow.take();
        if let (LookFuel::Spare(look), Some(left)) = (&mut state.look_fuel, state.spare_fuel.take())
        {
            look.fuels = left;
            look.tallow = left_tallow;
        }
        Ok(ledger)
    }
}

/// What the recipes took and will make in one pass over a building's free stock.
struct FreeWork {
    /// The goods a craft workshop has planned, in thousandths.
    planned_milli: BTreeMap<u32, u64>,
    /// What each level would make at full factors.
    nominal: BTreeMap<u32, BTreeMap<String, Fraction>>,
    /// The whole units opened, by good.
    opened: Vec<u64>,
    /// The workers' share of what they will make (CK-796).
    theirs: Theirs,
}

/// Plan a building's recipes on what it holds free now, open their inputs, and take their work from `level_work`. In the `evening` these are
/// the keeping recipes, and at noon the others.
#[expect(
    clippy::too_many_arguments,
    reason = "The plan reads the building, its work, prices, holds and the goods already planned."
)]
fn work_free_stock(
    rules: &Rules,
    definition: &BuildingType,
    (place, index): (&mut crate::PlaceState, usize),
    prices: &[u64],
    month: u8,
    estate: &[daily_production::HoldSplit],
    level_work: &mut [Vec<(u32, Fraction)>],
    planned: &BTreeMap<u32, u64>,
    evening: Option<EveningSalting<'_>>,
) -> Result<FreeWork, DataError> {
    let fail = || crate::missing_data("production.processing".into(), "invalid daily processing");
    let full_speed = CuttingSpeeds::new();
    let speeds = evening
        .as_ref()
        .map_or(&full_speed, |salting| salting.speeds);
    // Work to order is planned in the morning only, so that nothing is made for a room that the noon market has taken (CK-877).
    let work = level_work
        .iter()
        .zip(&definition.methods)
        .map(|(levels, method)| match method.made_to_order {
            Some(_) => Fraction::integer(0),
            None => cutting_capacity(levels, speeds),
        })
        .collect::<Vec<_>>();
    let keeper = evening.map(|salting| {
        Keeper::new(rules, place, index, crate::dated_alms::room_past_store)
            .salting_within(salting.room)
    });
    let plan = crate::daily_recipe::plan_after(
        rules,
        definition,
        &place.buildings[index],
        prices,
        month,
        estate,
        &work,
        planned,
        keeper,
    )?;
    let building = &mut place.buildings[index];
    let splits = split_reservation(building, estate, &plan.reservation.stock).ok_or_else(fail)?;
    let nominal = plan
        .attribute_at(definition, level_work, speeds)
        .ok_or_else(fail)?;
    let (opened, theirs) = plan.consume_shared(rules, definition, building, &splits, estate)?;
    Ok(FreeWork {
        planned_milli: plan.planned_milli,
        nominal,
        opened,
        theirs,
    })
}

/// One building's keeping recipes after supper, on what it holds free then (CK-792).
///
/// `level_work` is what noon left of the day's work, by method and level; the factors are noon's, in the order of the level records. `salting`
/// is what the place still wants of salted meat, in pounds. What the building salts comes off it (CK-835).
///
/// # Errors
/// Returns an error for invalid work, factors, inventory, rates or ledger totals.
#[expect(
    clippy::too_many_arguments,
    reason = "The evening takes noon's work and factors with the place's own stock, prices and holds."
)]
pub(crate) fn work_evening(
    rules: &Rules,
    place: &mut crate::PlaceState,
    index: usize,
    prices: &[u64],
    date: ck_sim::Date,
    estate: &[daily_production::HoldSplit],
    level_work: &mut [Vec<(u32, Fraction)>],
    factors_pm: &[u16],
    tools: &[Fraction],
    salting: Option<&mut ck_sim::exact_ratio::ExactRatio>,
) -> Result<crate::PlaceProductionLedger, DataError> {
    let fail = || crate::missing_data("production.evening".into(), "invalid evening work");
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    ledger.stock_before = crate::total_stored_goods(rules, place)?;
    ledger.herds_before = crate::total_herds(place, rules.herd_species.len())?;
    let building = place.buildings.get(index).ok_or_else(fail)?;
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)
        .ok_or_else(fail)?;
    if factors_pm.len() != building.level_records.len()
        || !valid_tool_factors(tools, building.level_records.len())
    {
        return Err(fail());
    }
    let rates = crate::daily_recipe::recipe_credit_rates(rules, definition)?;
    // A want of tools slows the salting, as it does the cutting of carcasses. It takes nothing from what is salted.
    let records = building.level_records.iter().zip(tools);
    let speeds = records
        .filter(|(record, _)| {
            let method = definition.methods.get(record.method as usize);
            method.is_some_and(crate::salting::salts)
        })
        .map(|(record, tools)| (record.number, tools.clone()))
        .collect::<CuttingSpeeds>();
    let FreeWork {
        mut nominal,
        opened,
        theirs,
        ..
    } = work_free_stock(
        rules,
        definition,
        (&mut *place, index),
        prices,
        date.month,
        estate,
        level_work,
        &BTreeMap::new(),
        Some(EveningSalting {
            speeds: &speeds,
            room: salting,
        }),
    )?;
    let none = vec![0; rules.goods.len()];
    let salted = speeds
        .keys()
        .filter_map(|level| nominal.remove_entry(level))
        .collect::<BTreeMap<_, _>>();
    finish_recipe_output(
        rules,
        place,
        index,
        prices,
        factors_pm,
        Some(tools),
        &rates,
        estate,
        &none,
        &none,
        &nominal,
        &salted,
        &[],
        &opened,
        &theirs,
        date,
        ledger,
    )
}
