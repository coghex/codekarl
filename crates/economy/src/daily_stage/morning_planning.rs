//! Morning recipe reservations, effective work, and herd processing plans.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, Rules, daily_production,
    finish_recipe_output, valid_tool_factors,
};
use crate::{daily_recipe::keeping::Hour, fuel::LookFuel, switching::Fraction};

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
    pub(crate) herd_preview: Option<BuildingState>,
    pub(crate) slaughtered: Vec<u64>,
    pub(crate) has_herd: bool,
    /// What a craft workshop's plan is worked out from again once its tools are known (CK-657).
    pub(crate) workshop: Option<WorkshopMorning>,
}

/// A craft workshop as the morning found it.
pub(crate) struct WorkshopMorning {
    /// The building before upkeep and tools drew on it.
    before: BuildingState,
    /// The day's whole work by method and level.
    work: Vec<Vec<(u32, Fraction)>>,
}

/// The old and made parts of each reservation, from the building it was made in.
fn split_reservation(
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
pub(crate) fn has_process_input(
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

/// Construct all buildings' morning recipe commitments from one attendance
/// snapshot. The caller can pass their reservations into `RawPlaceDay` and
/// retain their fixed splits through the noon exchange.
///
/// # Errors
/// Returns an error for inconsistent attendance, holds or recipe data.
pub(crate) fn plan_place_morning_at(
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

/// Plan the same morning with exact post-repair producer days where present.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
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
    let fail = || crate::missing_data("production.morning".into(), "invalid place recipe snapshot");
    if repair_days.is_some_and(|days| days.len() != place.buildings.len()) {
        return Err(fail());
    }
    let estate = crate::contracts::PlaceEstateLocks::snapshot(place, book).ok_or_else(fail)?;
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
    for (index, building) in place.buildings.iter().enumerate() {
        // The homes are asked once, before any work of the day, and the answer holds for all of it (CK-809).
        let boiling = if crate::fuel::after_homes::works_on_spare(rules, building) {
            let mut asked = building.clone();
            let (spare_fuel, spare_tallow) = match &building.recipe_state.look_fuel {
                LookFuel::Spare(spare) => (Some(spare.fuels.clone()), spare.tallow),
                LookFuel::Refused => (None, None),
                LookFuel::NotAsked => {
                    let locks = &estate;
                    match crate::fuel::after_homes::answer(
                        rules, place, index, locks, date.year, prices,
                    )? {
                        Some(spare) => (Some(spare.fuels), spare.tallow),
                        None => (None, None),
                    }
                }
            };
            asked.recipe_state.spare_fuel = spare_fuel;
            asked.recipe_state.spare_tallow = spare_tallow;
            Some(asked)
        } else {
            None
        };
        let building = boiling.as_ref().unwrap_or(building);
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
        let scales =
            crate::body::production_factors(rules, place, index, &pools, crews).ok_or_else(fail)?;
        let produced =
            daily_production::production_days(&pools, &staffed, &scales, rules.body.factor_max_pm)
                .ok_or_else(fail)?;
        let produced_exact = exact
            .map(|days| {
                daily_production::production_days_exact(&staffed, &produced, days).ok_or_else(fail)
            })
            .transpose()?;
        let level_work = if let Some(days) = &produced_exact {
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
                        method
                            .recipes
                            .iter()
                            .any(|recipe| matches!(recipe.input, crate::RecipeInput::Butcher(_)))
                    })
        }) || !building.recipe_state.work_in_hand.is_empty();
        let herd_limits = if has_herd && has_butcher {
            if let Some(days) = &produced_exact {
                crate::herding_soft_maximums_exact(rules, definition, building, &pools, days)?
            } else {
                daily_production::herd_soft_limits(rules, definition, building, &pools, &produced)?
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
        let shared = if has_herd {
            let resolved = if building.kind == "storehouse" {
                let mut buildings = place.buildings.clone();
                buildings[index].clone_from(building);
                let _ = crate::resolve_owner_shares_for(&place.pops, &mut buildings, index)?;
                buildings.swap_remove(index)
            } else {
                let mut one = [building.clone()];
                let _ = crate::resolve_owner_shares_for(&place.pops, &mut one, 0)?;
                one.into_iter().next().ok_or_else(fail)?
            };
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
                remaining,
                preview: None,
                slaughtered: vec![0; rules.herd_species.len()],
            }
        };
        if let (Some(projected), Some(preview)) = (&mut status_place, &shared.preview) {
            projected.buildings[index].herds.clone_from(&preview.herds);
        }
        let recipes = shared.stock;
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
            herd_preview: shared.preview,
            slaughtered: shared.slaughtered,
            has_herd,
            workshop,
        });
    }
    Ok(result)
}

pub(super) fn exact_recipe_work(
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

#[cfg(test)]
pub(crate) fn plan_place_morning(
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
    /// Slow a craft workshop to the tools its levels got (CK-657): each level works the smaller of its plan and its day's
    /// work times its tool factor, and the reservation is worked out again as if that had been the plan. The work left for
    /// the pass after noon is slowed too. The room for the goods of the final plan is held in `building`.
    ///
    /// # Errors
    /// Rejects invalid factors or a plan that no longer matches the morning's inventory.
    pub(crate) fn slow_to_tools(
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
        building.herds.clone_from(&preview.herds);
        building
            .recipe_state
            .fleece
            .clone_from(&preview.recipe_state.fleece);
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
        ledger.herd_slaughter.clone_from(&self.slaughtered);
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
            &self.herd_nominal,
            &self.milk_nominal,
            &inputs,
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
        let building = &mut place.buildings[index];
        let mut level_work = self.level_work.clone();
        let mut nominal = self.stock_nominal.clone();
        let mut inputs =
            self.recipes
                .consume(rules, building, &self.reservation_splits, &self.estate)?;
        let FreeWork {
            planned_milli,
            nominal: additional_output,
            opened,
        } = {
            building
                .recipe_state
                .spare_fuel
                .clone_from(&self.recipes.spare_fuel);
            building.recipe_state.spare_tallow = self.recipes.spare_tallow;
            work_free_stock(
                rules,
                definition,
                building,
                prices,
                month,
                &self.estate,
                &mut level_work,
                &self.recipes.planned_milli,
                Hour::Noon,
            )?
        };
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
            &[],
            &inputs,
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
}

/// Plan the recipes of `hour` on what a building holds free now, open their inputs, and take their work from `level_work`.
#[expect(
    clippy::too_many_arguments,
    reason = "The plan reads the building, its work, prices, holds and the goods already planned."
)]
fn work_free_stock(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    prices: &[u64],
    month: u8,
    estate: &[daily_production::HoldSplit],
    level_work: &mut [Vec<(u32, Fraction)>],
    planned: &BTreeMap<u32, u64>,
    hour: Hour,
) -> Result<FreeWork, DataError> {
    let fail = || crate::missing_data("production.processing".into(), "invalid daily processing");
    let work = level_work
        .iter()
        .map(|levels| {
            levels
                .iter()
                .fold(Fraction::integer(0), |sum, (_, work)| sum.add(work))
        })
        .collect::<Vec<_>>();
    let plan = crate::daily_recipe::plan_after(
        rules, definition, building, prices, month, estate, &work, planned, hour,
    )?;
    let splits = split_reservation(building, estate, &plan.reservation.stock).ok_or_else(fail)?;
    let nominal = plan.attribute(definition, level_work).ok_or_else(fail)?;
    let opened = plan.consume(rules, building, &splits, estate)?;
    Ok(FreeWork {
        planned_milli: plan.planned_milli,
        nominal,
        opened,
    })
}

/// One building's keeping recipes after supper, on what it holds free then (CK-792).
///
/// `level_work` is what noon left of the day's work, by method and level; the factors are noon's, in the order of the level records.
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
) -> Result<crate::PlaceProductionLedger, DataError> {
    let fail = || crate::missing_data("production.evening".into(), "invalid evening work");
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    ledger.stock_before = crate::total_stored_goods(rules, place)?;
    ledger.herds_before = crate::total_herds(place, rules.herd_species.len())?;
    let building = place.buildings.get_mut(index).ok_or_else(fail)?;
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
    let FreeWork {
        nominal, opened, ..
    } = work_free_stock(
        rules,
        definition,
        building,
        prices,
        date.month,
        estate,
        level_work,
        &BTreeMap::new(),
        Hour::Evening,
    )?;
    let none = vec![0; rules.goods.len()];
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
        &[],
        &opened,
        date,
        ledger,
    )
}
