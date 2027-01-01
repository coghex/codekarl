//! Raw stage records, place-level settlement, and stock locks.

use super::{BTreeMap, BuildingState, BuildingType, DataError, Rules, daily_production};
use crate::manure;

/// Frozen inputs for a building's morning raw and upkeep step.
pub struct RawBuildingDay<'a> {
    /// The economy definitions and this building's type.
    pub rules: &'a Rules,
    /// The producing building's definition.
    pub definition: &'a BuildingType,
    /// Local water conditions and deterministic seed.
    pub waters: &'a crate::PlaceWaters,
    /// Date-keyed random seed.
    pub seed: u64,
    /// Stable place identifier.
    pub place: &'a str,
    /// Building slot within the place.
    pub building_index: usize,
    /// Today's date.
    pub date: ck_sim::Date,
    /// Current fertility quality, in per-mille.
    pub quality_pm: &'a crate::FarmlandQuality,
    /// Start-of-day prices used for input ranking.
    pub prices: &'a [u64],
    /// Morning effective days by building, pop and job.
    pub today: &'a BTreeMap<(u32, u32, String), u64>,
    /// Each pool's exact output factor for the morning, in pool order; empty is one for every job (CK-459 §2.4).
    pub scales: &'a [ck_sim::exact_ratio::ExactRatio],
    /// Whole units reserved for recipes, in goods order.
    pub reserved_stock: &'a [u64],
    /// Pantry milliunits reserved for recipes, in goods order.
    pub reserved_pantry_milli: &'a [u64],
    /// Estate-held old and make units, in goods order.
    pub locks: &'a [daily_production::HoldSplit],
}

/// Whole raw output and upkeep debits to be routed and entered in the ledger.
pub struct RawBuildingResult {
    /// Whole ordinary raw and fixed-by-product output in goods order.
    pub output: Vec<u64>,
    /// Whole units opened into the upkeep pantry in goods order.
    pub opened: Vec<u64>,
    /// The daily factor for each level, fixed before raw output.
    pub level_factors_pm: Vec<u16>,
    /// Exact combined tool and other-shortage factors when supplied by CK-499.
    pub exact_level_factors: Option<Vec<crate::switching::Fraction>>,
}

/// Morning non-tool upkeep and the tool schedule, fixed before choosing tools.
pub struct PreparedDailyInputs {
    /// Scheduled tool milliunits in level-record order.
    pub tool_needs_milli: Vec<u64>,
    /// Which levels work with tools today, without the cutters.
    pub uses: crate::upkeep::ToolUse,
    /// Factors from the other upkeep classes in level-record order.
    pub other_factors_pm: Vec<u16>,
    /// Whole goods opened by those other upkeep classes.
    pub opened: Vec<u64>,
}

/// Frozen place-wide inputs for the morning's raw stage.
pub struct RawPlaceDay<'a> {
    /// Economy definitions and the day's estate holds.
    pub rules: &'a Rules,
    /// Saved contract book, including estate locks.
    pub contracts: &'a crate::contracts::ContractBook,
    /// Local water state and deterministic seed.
    pub waters: &'a crate::PlaceWaters,
    /// Date-keyed random seed.
    pub seed: u64,
    /// Today's date and fertility quality.
    pub date: ck_sim::Date,
    /// Current fertility in per-mille.
    pub quality_pm: &'a crate::FarmlandQuality,
    /// Prices at the day's opening.
    pub prices: &'a [u64],
    /// Start-of-day effective attendance.
    pub today: &'a BTreeMap<(u32, u32, String), u64>,
    /// The men and women present at each job this morning (CK-459 §2.4).
    pub crews: &'a daily_production::PresentCrews,
    /// Reserved whole recipe inputs, one vector per building.
    pub reserved_stock: &'a [Vec<u64>],
    /// Reserved recipe pantry milliunits, one vector per building.
    pub reserved_pantry_milli: &'a [Vec<u64>],
}

/// Raw-stage stock ledger and fixed per-level factors for later processing.
pub struct RawPlaceResult {
    /// Ordinary raw output, upkeep debits and routed stock for the place.
    pub ledger: crate::PlaceProductionLedger,
    /// Fixed level factors, one vector per building.
    pub level_factors_pm: Vec<Vec<u16>>,
    /// Exact combined level factors where the caller allocated production tools.
    pub exact_level_factors: Option<Vec<Vec<crate::switching::Fraction>>>,
}

pub(super) fn valid_production_tools(tools: &[crate::building_condition::ProductionTools]) -> bool {
    tools.iter().all(|tool| {
        let need = &tool.iron + &tool.pairs + &tool.missing;
        crate::building_condition::production_tool_factor(&need, &tool.iron, &tool.pairs)
            .is_ok_and(|factor| factor == tool.factor)
    })
}

// A deliberately conservative pure skip: with no present workers, no carry,
// and no herd or shearing work, these staffed methods cannot make raw output
// or accrue upkeep today. Everything uncertain takes the ordinary path.
pub(super) fn raw_unstaffed_and_idle(
    definition: &BuildingType,
    building: &BuildingState,
    index: u32,
    today: &BTreeMap<(u32, u32, String), u64>,
) -> bool {
    let Some(standing) = building
        .method_levels
        .iter()
        .try_fold(0_usize, |sum, &count| {
            sum.checked_add(usize::try_from(count).ok()?)
        })
    else {
        return false;
    };
    if standing != building.level_records.len()
        || building.method_levels.len() != definition.methods.len()
        || building
            .method_levels
            .iter()
            .enumerate()
            .any(|(method, &count)| {
                building
                    .level_records
                    .iter()
                    .filter(|record| record.method as usize == method)
                    .count()
                    != usize::try_from(count).unwrap_or(usize::MAX)
            })
        || today
            .iter()
            .any(|((building, _, _), days)| *building == index && *days != 0)
        || building
            .production_carries
            .iter()
            .flatten()
            .any(|carry| *carry != 0)
        || building
            .level_records
            .iter()
            .any(|record| !record.paused && !record.byproduct_carries.is_empty())
    {
        return false;
    }
    building
        .level_records
        .iter()
        .filter(|record| !record.paused)
        .all(|record| {
            definition
                .methods
                .get(record.method as usize)
                .is_some_and(|method| {
                    !method.jobs.is_empty()
                        && method.herding.is_none()
                        && method.recipes.iter().all(|recipe| {
                            !matches!(
                                recipe.input,
                                crate::RecipeInput::Milk(_)
                                    | crate::RecipeInput::Shear(_)
                                    | crate::RecipeInput::Butcher(_)
                            )
                        })
                })
        })
}

impl RawPlaceDay<'_> {
    /// Count one building's output and openings, put the workers' part of its food by, and route the output. `estate` has the holds on the
    /// building's goods.
    fn book(
        &self,
        place: &mut crate::PlaceState,
        index: usize,
        estate: &[daily_production::HoldSplit],
        output: &[u64],
        opened: &[u64],
        ledger: &mut crate::PlaceProductionLedger,
    ) -> Result<(), DataError> {
        let fail = || crate::missing_data("production.raw".into(), "invalid raw place step");
        let count = self.rules.goods.len();
        for (good, (&produced, &opened)) in output.iter().zip(opened).enumerate() {
            crate::add_counter_units(
                &mut place.counters.current.produced,
                count,
                good,
                produced,
                "counters.produced",
            )?;
            if produced > 0 {
                crate::add_counter_units(
                    &mut place.buildings[index].current_made,
                    count,
                    good,
                    produced,
                    "building.current_made",
                )?;
            }
            ledger.produced[good] = ledger.produced[good]
                .checked_add(produced)
                .ok_or_else(fail)?;
            ledger.recipe_inputs_opened[good] = ledger.recipe_inputs_opened[good]
                .checked_add(opened)
                .ok_or_else(fail)?;
        }
        let growth = crate::workers_part::raw_growth(self.rules, &place.buildings[index], output)?;
        crate::workers_part::PartDay {
            rules: self.rules,
            prices: self.prices,
            date: self.date,
            estate,
        }
        .receive(place, index, output, &growth, |place, output| {
            crate::route_daily_raw(self.rules, place, index, output, self.date, ledger)
        })
    }

    /// Gather today's manure at a building, let what is drying dry another day, and give the bundles that are now dry, by good.
    /// Nothing is given where the rules have no manure.
    fn dry_manure(
        &self,
        place: &mut crate::PlaceState,
        index: usize,
        definition: &BuildingType,
        exact: Option<&[ck_sim::exact_ratio::ExactRatio]>,
    ) -> Result<Vec<u64>, DataError> {
        let Some(good) = manure::good(self.rules) else {
            return Ok(Vec::new());
        };
        let gathered = if manure::may_gather(self.rules, &place.buildings[index]) {
            let yearly = self.yearly_manure(place, index, definition, exact)?;
            let days = if ck_sim::is_leap_year(self.date.year) {
                366
            } else {
                365
            };
            manure::day_parts(yearly, days)?
        } else {
            0
        };
        let bundles = place.buildings[index]
            .recipe_state
            .drying
            .advance(gathered)?;
        if bundles == 0 {
            return Ok(Vec::new());
        }
        let mut output = vec![0; self.rules.goods.len()];
        output[good] = bundles;
        Ok(output)
    }

    /// The year's manure at today's care, from the same worked days as the building's other output.
    fn yearly_manure(
        &self,
        place: &crate::PlaceState,
        index: usize,
        definition: &BuildingType,
        exact: Option<&[ck_sim::exact_ratio::ExactRatio]>,
    ) -> Result<u64, DataError> {
        let fail = || crate::missing_data("production.raw".into(), "invalid herders' work");
        let building = &place.buildings[index];
        let pools = crate::building_job_pools(definition, building)?;
        let nominal = daily_production::pooled_effective_days(
            u32::try_from(index).map_err(|_| fail())?,
            &pools,
            self.today,
        )
        .ok_or_else(fail)?;
        let manager =
            daily_production::effective_manager_factor(definition, building, &pools, &nominal)
                .ok_or_else(fail)?;
        let scales = crate::body::production_factors(self.rules, place, index, &pools, self.crews)
            .ok_or_else(fail)?;
        let worked = daily_production::production_days(
            &pools,
            &nominal,
            &scales,
            self.rules.body.factor_max_pm,
        )
        .ok_or_else(fail)?;
        // Exact days count whole workers' days, the others millionths.
        let (worked, scale) = match exact {
            Some(days) => (
                daily_production::production_days_exact(&nominal, &worked, days)
                    .ok_or_else(fail)?,
                1,
            ),
            None => (worked.into_iter().map(Into::into).collect(), 1_000_000),
        };
        manure::yearly_milli(
            self.rules, definition, building, &pools, &worked, scale, manager,
        )
    }

    /// Freeze the physical recipe reservations alongside estate holds before
    /// raw production. Use this view through noon and discard it after processing;
    /// later receipts must not change which old and made units were reserved.
    /// The workers' part of the food is not in it: that is held when the raw make is in (CK-796).
    ///
    /// # Errors
    /// Returns an error if reservations exceed unlocked physical stock.
    pub fn noon_locks(
        &self,
        place: &crate::PlaceState,
    ) -> Result<crate::contracts::PlaceEstateLocks, DataError> {
        held_for_work(self.rules, place, self.contracts, self.reserved_stock)
    }
    /// Settle and route each building's ordinary raw output in building order.
    /// Herd products and weight-based by-products are added by their own raw paths.
    ///
    /// # Errors
    /// Returns an error for inconsistent place dimensions or a failed building settlement.
    pub fn settle(&self, place: &mut crate::PlaceState) -> Result<RawPlaceResult, DataError> {
        self.settle_with_exact(place, None)
    }

    /// Settle the same raw stage using exact post-repair work where present.
    ///
    /// # Errors
    /// Rejects inconsistent place, crew, inventory or calendar data.
    pub fn settle_with_exact(
        &self,
        place: &mut crate::PlaceState,
        repair_days: Option<&[Option<Vec<ck_sim::exact_ratio::ExactRatio>>]>,
    ) -> Result<RawPlaceResult, DataError> {
        self.settle_with_tools(place, repair_days, None)
    }

    /// Route raw output after the caller allocates each building's production tools.
    ///
    /// # Errors
    /// Rejects inconsistent place, tools, crew, inventory or calendar data.
    pub fn settle_with_tools(
        &self,
        place: &mut crate::PlaceState,
        repair_days: Option<&[Option<Vec<ck_sim::exact_ratio::ExactRatio>>]>,
        tools: Option<&[Vec<crate::building_condition::ProductionTools>]>,
    ) -> Result<RawPlaceResult, DataError> {
        self.settle_after_tool_debits(place, repair_days, tools, None)
    }

    /// Route raw output and include previously committed tool openings in its ledger.
    /// The tool draws must be the only stock change before this stage begins.
    ///
    /// # Errors
    /// Rejects inconsistent inputs or overflowing ledger totals.
    pub fn settle_after_tool_debits(
        &self,
        place: &mut crate::PlaceState,
        repair_days: Option<&[Option<Vec<ck_sim::exact_ratio::ExactRatio>>]>,
        tools: Option<&[Vec<crate::building_condition::ProductionTools>]>,
        tool_opened: Option<&[u64]>,
    ) -> Result<RawPlaceResult, DataError> {
        self.settle_after_prepared(place, repair_days, tools, tool_opened, None)
    }

    /// Route raw output after non-tool upkeep and production tools were committed.
    ///
    /// # Errors
    /// Rejects mismatched factors, openings, staffing or inventories.
    #[expect(
        clippy::too_many_lines,
        reason = "The place stage preserves building order and accounting."
    )]
    pub fn settle_after_prepared(
        &self,
        place: &mut crate::PlaceState,
        repair_days: Option<&[Option<Vec<ck_sim::exact_ratio::ExactRatio>>]>,
        tools: Option<&[Vec<crate::building_condition::ProductionTools>]>,
        tool_opened: Option<&[u64]>,
        prepared_other: Option<&[Vec<u16>]>,
    ) -> Result<RawPlaceResult, DataError> {
        let fail = || crate::missing_data("production.raw".into(), "invalid raw place step");
        let count = self.rules.goods.len();
        if self.reserved_stock.len() != place.buildings.len()
            || self.reserved_pantry_milli.len() != place.buildings.len()
            || repair_days.is_some_and(|days| days.len() != place.buildings.len())
            || tool_opened.is_some_and(|opened| opened.len() != count || tools.is_none())
            || prepared_other.is_some_and(|rows| {
                tools.is_none()
                    || rows.len() != place.buildings.len()
                    || rows
                        .iter()
                        .zip(&place.buildings)
                        .any(|(row, building)| row.len() != building.level_records.len())
            })
            || tools.is_some_and(|tools| {
                tools.len() != place.buildings.len()
                    || tools.iter().zip(&place.buildings).any(|(row, building)| {
                        row.len() != building.level_records.len() || !valid_production_tools(row)
                    })
            })
        {
            return Err(fail());
        }
        let estate = crate::contracts::PlaceEstateLocks::before_parts(place, self.contracts)
            .ok_or_else(fail)?;
        let mut ledger =
            crate::PlaceProductionLedger::new(&place.id, count, self.rules.herd_species.len());
        ledger.stock_before = crate::total_stored_goods(self.rules, place)?;
        if let Some(opened) = tool_opened {
            for (good, &amount) in opened.iter().enumerate() {
                ledger.stock_before[good] = ledger.stock_before[good]
                    .checked_add(amount)
                    .ok_or_else(fail)?;
                ledger.recipe_inputs_opened[good] = amount;
            }
        }
        ledger.herds_before = crate::total_herds(place, self.rules.herd_species.len())?;
        let mut factors = Vec::with_capacity(place.buildings.len());
        let mut exact_factors = tools.map(|_| Vec::with_capacity(place.buildings.len()));
        for index in 0..place.buildings.len() {
            let definition = self
                .rules
                .buildings
                .iter()
                .find(|kind| kind.id == place.buildings[index].kind)
                .ok_or_else(fail)?;
            // A pause or an empty building ends the gathering but not the drying (CK-739).
            let manure = self.dry_manure(
                place,
                index,
                definition,
                repair_days.and_then(|days| days[index].as_deref()),
            )?;
            let no_working_levels = crate::working_method_levels(&place.buildings[index])?
                .iter()
                .all(|count| *count == 0);
            if definition.methods.is_empty()
                || (no_working_levels
                    && place.buildings[index]
                        .level_records
                        .iter()
                        .all(|record| record.paused))
            {
                factors.push(vec![1000; place.buildings[index].level_records.len()]);
                if let Some(exact) = &mut exact_factors {
                    exact.push(vec![
                        crate::switching::Fraction::integer(1);
                        place.buildings[index].level_records.len()
                    ]);
                }
                if manure.iter().any(|&bundles| bundles != 0) {
                    self.book(place, index, &[], &manure, &vec![0; count], &mut ledger)?;
                }
                continue;
            }
            if raw_unstaffed_and_idle(
                definition,
                &place.buildings[index],
                u32::try_from(index).map_err(|_| fail())?,
                self.today,
            ) {
                factors.push(vec![1000; place.buildings[index].level_records.len()]);
                if let Some(exact) = &mut exact_factors {
                    exact.push(vec![
                        crate::switching::Fraction::integer(1);
                        place.buildings[index].level_records.len()
                    ]);
                }
                if manure.iter().any(|&bundles| bundles != 0) {
                    self.book(place, index, &[], &manure, &vec![0; count], &mut ledger)?;
                }
                continue;
            }
            let uses_owner_culture = place.buildings[index].level_records.iter().any(|record| {
                !record.paused
                    && definition
                        .methods
                        .get(record.method as usize)
                        .is_some_and(|method| {
                            method.recipes.iter().any(|recipe| {
                                matches!(
                                    recipe.input,
                                    crate::RecipeInput::Milk(_) | crate::RecipeInput::Butcher(_)
                                )
                            })
                        })
            });
            if uses_owner_culture {
                let _ = crate::resolve_owner_shares_for(&place.pops, &mut place.buildings, index)?;
            }
            let locks = (0..count)
                .map(|good| estate.building_good_split(index, u32::try_from(good).ok()?))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(fail)?;
            let scales = crate::body::production_factors(
                self.rules,
                place,
                index,
                &crate::building_job_pools(definition, &place.buildings[index])?,
                self.crews,
            )
            .ok_or_else(fail)?;
            let mut result = RawBuildingDay {
                rules: self.rules,
                definition,
                waters: self.waters,
                seed: self.seed,
                place: &place.id,
                building_index: index,
                date: self.date,
                quality_pm: self.quality_pm,
                prices: self.prices,
                today: self.today,
                scales: &scales,
                reserved_stock: &self.reserved_stock[index],
                reserved_pantry_milli: &self.reserved_pantry_milli[index],
                locks: &locks,
            }
            .settle_with_prepared(
                &mut place.buildings[index],
                repair_days.and_then(|days| days[index].as_deref()),
                tools.map(|tools| tools[index].as_slice()),
                prepared_other.map(|rows| rows[index].as_slice()),
            )
            .map_err(|mut error| {
                error.problem = format!(
                    "{}; place {} building {} ({})",
                    error.problem, place.id, index, definition.id
                );
                error
            })?;
            for (made, &dried) in result.output.iter_mut().zip(&manure) {
                *made = made.checked_add(dried).ok_or_else(fail)?;
            }
            self.book(
                place,
                index,
                &locks,
                &result.output,
                &result.opened,
                &mut ledger,
            )?;
            factors.push(result.level_factors_pm);
            if let Some(exact) = &mut exact_factors {
                exact.push(result.exact_level_factors.ok_or_else(fail)?);
            }
        }
        ledger.stock_after = crate::total_stored_goods(self.rules, place)?;
        ledger.herds_after = crate::total_herds(place, self.rules.herd_species.len())?;
        ledger
            .production_stock_after
            .clone_from(&ledger.stock_after);
        Ok(RawPlaceResult {
            ledger,
            level_factors_pm: factors,
            exact_level_factors: exact_factors,
        })
    }
}

/// All that estates and repairs hold in a place, and what the recipes of its buildings have `reserved` of their stock.
pub(super) fn held_for_work(
    rules: &Rules,
    place: &crate::PlaceState,
    contracts: &crate::contracts::ContractBook,
    reserved: &[Vec<u64>],
) -> Result<crate::contracts::PlaceEstateLocks, DataError> {
    let fail = || {
        crate::missing_data(
            "production.reservation".into(),
            "invalid recipe reservation",
        )
    };
    if reserved.len() != place.buildings.len() {
        return Err(fail());
    }
    let mut locks =
        crate::contracts::PlaceEstateLocks::before_parts(place, contracts).ok_or_else(fail)?;
    for (index, building) in place.buildings.iter().enumerate() {
        let physical = building
            .storehouse_accounts
            .as_ref()
            .map_or(&building.stock, |accounts| &accounts.communal);
        if physical.len() != rules.goods.len() || reserved[index].len() != physical.len() {
            return Err(fail());
        }
        for (good, (&stock, &reserved)) in physical.iter().zip(&reserved[index]).enumerate() {
            let id = u32::try_from(good).map_err(|_| fail())?;
            let make = building.monthly_make.get(&id).copied().unwrap_or(0);
            locks
                .reserve_building_good(index, id, stock, make, reserved)
                .ok_or_else(fail)?;
        }
    }
    Ok(locks)
}
