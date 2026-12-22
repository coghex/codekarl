//! Morning recipe reservations, effective work, and herd processing plans.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, Rules, daily_production,
    finish_recipe_output, valid_tool_factors,
};

/// Frozen recipe plan and physical splits for one building's day.
pub struct BuildingMorning {
    /// Stock-backed recipes reserved before upkeep.
    pub recipes: crate::daily_recipe::MorningPlan,
    /// Effective producer work by method and level.
    pub level_work: Vec<Vec<(u32, crate::switching::Fraction)>>,
    /// Each reservation's old and make parts, fixed before raw output.
    pub reservation_splits: Vec<daily_production::HoldSplit>,
    /// Saved estate holds for the same building and goods.
    pub estate: Vec<daily_production::HoldSplit>,
    pub(crate) stock_nominal: BTreeMap<u32, BTreeMap<String, crate::switching::Fraction>>,
    pub(crate) herd_nominal: BTreeMap<u32, BTreeMap<String, crate::switching::Fraction>>,
    pub(crate) milk_nominal: Vec<BTreeMap<u32, BTreeMap<String, crate::switching::Fraction>>>,
    pub(crate) herd_preview: Option<BuildingState>,
    pub(crate) slaughtered: Vec<u64>,
    pub(crate) has_herd: bool,
}

/// A pure processing-visit test over active recipes and their held inputs.
pub(crate) fn has_process_input(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    work: &[Vec<(u32, crate::switching::Fraction)>],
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
                                                    credit != crate::switching::Fraction::integer(0)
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
        let definition = rules
            .buildings
            .iter()
            .find(|kind| kind.id == building.kind)
            .ok_or_else(fail)?;
        let working = crate::working_method_levels(building)?;
        let pools = crate::building_job_pools(definition, &working)?;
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
        let shared = if has_herd {
            let resolved = if building.kind == "storehouse" {
                let mut buildings = place.buildings.clone();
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
                        .fold(crate::switching::Fraction::integer(0), |sum, (_, value)| {
                            sum.add(value)
                        })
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
        let physical = building
            .storehouse_accounts
            .as_ref()
            .map_or(&building.stock, |accounts| &accounts.communal);
        let mut reservation_splits = Vec::with_capacity(rules.goods.len());
        for (good, &stock) in physical.iter().enumerate() {
            let id = u32::try_from(good).map_err(|_| fail())?;
            let make = building.monthly_make.get(&id).copied().unwrap_or(0);
            reservation_splits.push(
                daily_production::split_hold(
                    stock,
                    make,
                    locks[good].old,
                    locks[good].made,
                    recipes.reservation.stock[good],
                )
                .ok_or_else(fail)?,
            );
        }
        result.push(BuildingMorning {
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
        });
    }
    Ok(result)
}

pub(super) fn exact_recipe_work(
    days: &[ck_sim::exact_ratio::ExactRatio],
) -> Result<Vec<crate::switching::Fraction>, DataError> {
    let fail = || crate::missing_data("production.attendance".into(), "negative exact work");
    days.iter()
        .map(|day| {
            if day < &ck_sim::exact_ratio::ExactRatio::ZERO {
                return Err(fail());
            }
            Ok(crate::switching::Fraction::new(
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
        tools: &[crate::switching::Fraction],
        rates: &[Option<crate::switching::Fraction>],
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
        exact_tools: Option<&[crate::switching::Fraction]>,
        rates: &[Option<crate::switching::Fraction>],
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
        rates: &[Option<crate::switching::Fraction>],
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
        tools: &[crate::switching::Fraction],
        rates: &[Option<crate::switching::Fraction>],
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
        exact_tools: Option<&[crate::switching::Fraction]>,
        rates: &[Option<crate::switching::Fraction>],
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
        let remaining_work = level_work
            .iter()
            .map(|levels| {
                levels
                    .iter()
                    .fold(crate::switching::Fraction::integer(0), |sum, (_, work)| {
                        sum.add(work)
                    })
            })
            .collect::<Vec<_>>();
        let additional = crate::daily_recipe::plan_morning(
            rules,
            definition,
            building,
            prices,
            month,
            &self.estate,
            &remaining_work,
        )?;
        let physical = building
            .storehouse_accounts
            .as_ref()
            .map_or(&building.stock, |accounts| &accounts.communal);
        let mut additional_splits = Vec::with_capacity(rules.goods.len());
        for (good, &stock) in physical.iter().enumerate() {
            let id = u32::try_from(good).map_err(|_| fail())?;
            let make = building.monthly_make.get(&id).copied().unwrap_or(0);
            additional_splits.push(
                daily_production::split_hold(
                    stock,
                    make,
                    self.estate[good].old,
                    self.estate[good].made,
                    additional.reservation.stock[good],
                )
                .ok_or_else(fail)?,
            );
        }
        let additional_output = additional
            .attribute(definition, &mut level_work)
            .ok_or_else(fail)?;
        let opened = additional.consume(rules, building, &additional_splits, &self.estate)?;
        for (total, more) in inputs.iter_mut().zip(opened) {
            *total = total.checked_add(more).ok_or_else(fail)?;
        }
        for (level, goods) in additional_output {
            let target = nominal.entry(level).or_default();
            for (id, amount) in goods {
                let prior = target
                    .remove(&id)
                    .unwrap_or_else(|| crate::switching::Fraction::integer(0));
                target.insert(id, prior.add(&amount));
            }
        }
        let no_reservations = vec![0; rules.goods.len()];
        let ledger = finish_recipe_output(
            rules,
            place,
            index,
            prices,
            daily_factors_pm,
            exact_tools,
            rates,
            &self.estate,
            &no_reservations,
            &no_reservations,
            &nominal,
            &[],
            &inputs,
            ledger,
        )?;
        self.level_work = level_work;
        Ok(ledger)
    }
}
