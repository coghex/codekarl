//! Building-level raw output, exact tool factors, and upkeep.

use super::{
    BTreeMap, BuildingMorning, BuildingState, DataError, PreparedDailyInputs, RawBuildingDay,
    RawBuildingResult, daily_production, exact_recipe_work, upkeep, valid_production_tools,
};

impl RawBuildingDay<'_> {
    /// Schedule the day's tools and settle other upkeep before the tool choice.
    ///
    /// # Errors
    /// Leaves the building unchanged for invalid staffing, inventory or upkeep.
    pub fn prepare_daily_inputs(
        &self,
        building: &mut BuildingState,
        exact: Option<&[ck_sim::exact_ratio::ExactRatio]>,
    ) -> Result<PreparedDailyInputs, DataError> {
        let fail = || crate::missing_data("production.upkeep".into(), "invalid morning upkeep");
        if building.level_records.is_empty() {
            return Ok(PreparedDailyInputs {
                tool_needs_milli: Vec::new(),
                uses: upkeep::ToolUse::default(),
                other_factors_pm: Vec::new(),
                opened: vec![0; self.rules.goods.len()],
            });
        }
        let mut staged = building.clone();
        let pools = crate::building_job_pools(self.definition, &staged)?;
        let staffed = daily_production::pooled_effective_days(
            u32::try_from(self.building_index).map_err(|_| fail())?,
            &pools,
            self.today,
        )
        .ok_or_else(fail)?;
        let year_days = if ck_sim::days_in_month(self.date.year, 2).map_err(|_| fail())? == 29 {
            366
        } else {
            365
        };
        let needs = if let Some(days) = exact {
            upkeep::schedule_daily_exact(self.definition, &mut staged, &pools, days, year_days)?
        } else {
            upkeep::schedule_daily(self.definition, &mut staged, &pools, &staffed, year_days)?
        };
        let mut tool_needs_milli = vec![0_u64; staged.level_records.len()];
        let mut other = Vec::new();
        for need in needs {
            if need.class == "tools" {
                let slot = tool_needs_milli.get_mut(need.level).ok_or_else(fail)?;
                *slot = slot.checked_add(need.milli).ok_or_else(fail)?;
            } else {
                other.push(need);
            }
        }
        let (allocations, opened) = upkeep::allocate_building_daily(
            self.rules,
            self.prices,
            &mut staged,
            self.reserved_stock,
            self.reserved_pantry_milli,
            self.locks,
            &other,
        )?;
        let other_factors_pm =
            upkeep::finish_daily(self.definition, &mut staged, &other, &allocations)?;
        let days = exact.map_or_else(
            || {
                let whole = staffed.iter().map(|&days| {
                    ck_sim::exact_ratio::ExactRatio::from_unsigned(days.into(), 1_000_000)
                });
                std::borrow::Cow::Owned(whole.collect::<Vec<_>>())
            },
            std::borrow::Cow::Borrowed,
        );
        let uses = upkeep::ToolUse::of(self.rules, self.definition, &staged, &pools, &days);
        *building = staged;
        Ok(PreparedDailyInputs {
            tool_needs_milli,
            uses,
            other_factors_pm,
            opened,
        })
    }

    /// Value the frozen morning's raw, herd and reserved stock-recipe output.
    /// Containers are treated as met for this comparison; no live state is changed.
    ///
    /// # Errors
    /// Rejects inconsistent factors, output data, prices or saved state.
    pub fn chooser_output_value(
        &self,
        building: &BuildingState,
        exact: Option<&[ck_sim::exact_ratio::ExactRatio]>,
        other_factors_pm: &[u16],
        morning: &BuildingMorning,
    ) -> Result<ck_sim::exact_ratio::ExactRatio, DataError> {
        let fail = || crate::missing_data("production.tools".into(), "invalid chooser output");
        let mut preview = building.clone();
        let before = preview.condition.production_value.current_milli.clone();
        let unit = crate::building_condition::ProductionTools {
            iron: ck_sim::exact_ratio::ExactRatio::default(),
            pairs: ck_sim::exact_ratio::ExactRatio::default(),
            missing: ck_sim::exact_ratio::ExactRatio::default(),
            factor: ck_sim::exact_ratio::ExactRatio::ONE,
        };
        let tools = vec![unit; preview.level_records.len()];
        let raw =
            self.settle_with_prepared(&mut preview, exact, Some(&tools), Some(other_factors_pm))?;
        let factors = preview
            .level_records
            .iter()
            .zip(raw.exact_level_factors.ok_or_else(fail)?)
            .map(|(record, factor)| (record.number, factor))
            .collect::<BTreeMap<_, _>>();
        for output in std::iter::once(&morning.stock_nominal)
            .chain(std::iter::once(&morning.herd_nominal))
            .chain(&morning.milk_nominal)
        {
            crate::daily_recipe::record_full_condition_value_exact(
                self.rules,
                self.prices,
                &mut preview,
                output,
                &factors,
            )
            .ok_or_else(fail)?;
        }
        let value = preview.condition.production_value.current_milli - before;
        if value < ck_sim::exact_ratio::ExactRatio::default() {
            return Err(fail());
        }
        Ok(value
            * ck_sim::exact_ratio::ExactRatio::new(
                building.condition.value.min(60_000).into(),
                60_000.into(),
            ))
    }

    /// Settle tools and ordinary raw output, retaining the fixed-tick carries in the building.
    /// Daily milk is included; other herd products and weight-based by-products
    /// remain separate. The caller routes output and records receipts and ledger entries.
    ///
    /// # Errors
    /// Returns an error for invalid dimensions, definitions, inventories or overflowing values.
    pub fn settle(&self, building: &mut BuildingState) -> Result<RawBuildingResult, DataError> {
        self.settle_with_exact(building, None)
    }

    /// Settle a building with exact remaining producer days after repair.
    ///
    /// # Errors
    /// Rejects inconsistent crew, inventory, saved state or calendar data.
    pub fn settle_with_exact(
        &self,
        building: &mut BuildingState,
        exact: Option<&[ck_sim::exact_ratio::ExactRatio]>,
    ) -> Result<RawBuildingResult, DataError> {
        self.settle_with_tools(building, exact, None)
    }

    /// Settle raw production after the caller has allocated exact production tools.
    ///
    /// # Errors
    /// Rejects inconsistent shares, crew, inventory, saved state or calendar data.
    pub fn settle_with_tools(
        &self,
        building: &mut BuildingState,
        exact: Option<&[ck_sim::exact_ratio::ExactRatio]>,
        tools: Option<&[crate::building_condition::ProductionTools]>,
    ) -> Result<RawBuildingResult, DataError> {
        self.settle_with_prepared(building, exact, tools, None)
    }

    /// Settle raw output with an already committed non-tool upkeep snapshot.
    ///
    /// # Errors
    /// Rejects inconsistent factors, staffing or saved production state.
    #[expect(
        clippy::too_many_lines,
        reason = "The frozen factors feed raw, catch, wool and byproduct accounting."
    )]
    pub fn settle_with_prepared(
        &self,
        building: &mut BuildingState,
        exact: Option<&[ck_sim::exact_ratio::ExactRatio]>,
        tools: Option<&[crate::building_condition::ProductionTools]>,
        prepared_other: Option<&[u16]>,
    ) -> Result<RawBuildingResult, DataError> {
        let fail = || crate::missing_data("production.raw".into(), "invalid raw building step");
        let count = self.rules.goods.len();
        if let Some(tools) = tools
            && (tools.len() != building.level_records.len() || !valid_production_tools(tools))
        {
            return Err(fail());
        }
        let pools = crate::building_job_pools(self.definition, building)?;
        let staffed = daily_production::pooled_effective_days(
            u32::try_from(self.building_index).map_err(|_| fail())?,
            &pools,
            self.today,
        )
        .ok_or_else(fail)?;
        let manager =
            daily_production::effective_manager_factor(self.definition, building, &pools, &staffed)
                .ok_or_else(fail)?;
        // Production reads one number per job and day, the production days; wages, offers, absence, the worker and crew
        // upkeep schedule and the manager factor keep the nominal days (CK-459 §2.4). Post-repair exact days are scaled by the
        // same factors.
        let produced = daily_production::production_days(
            &pools,
            &staffed,
            self.scales,
            self.rules.body.factor_max_pm,
        )
        .ok_or_else(fail)?;
        let produced_exact = exact
            .map(|days| {
                daily_production::production_days_exact(&staffed, &produced, days).ok_or_else(fail)
            })
            .transpose()?;
        let (factors, opened, own_wood) = if let Some(factors) = prepared_other {
            if tools.is_none()
                || factors.len() != building.level_records.len()
                || factors.iter().any(|factor| !(800..=1000).contains(factor))
            {
                return Err(fail());
            }
            (
                factors.to_vec(),
                vec![0; count],
                vec![vec![0; count]; building.level_records.len()],
            )
        } else {
            let year_days = if ck_sim::days_in_month(self.date.year, 2).map_err(|_| fail())? == 29 {
                366
            } else {
                365
            };
            let mut needs = if let Some(days) = exact {
                upkeep::schedule_daily_exact(self.definition, building, &pools, days, year_days)?
            } else {
                upkeep::schedule_daily(self.definition, building, &pools, &staffed, year_days)?
            };
            let own_wood = if tools.is_some() {
                needs.retain(|need| need.class != "tools");
                vec![vec![0; count]; building.level_records.len()]
            } else {
                let nominal_wood = self.nominal_wood(building, &pools, &staffed, manager, exact)?;
                upkeep::forestry_own_wood_daily(
                    self.rules,
                    self.definition,
                    building,
                    &nominal_wood,
                    &mut needs,
                )?
            };
            let (allocations, opened) = upkeep::allocate_building_daily(
                self.rules,
                self.prices,
                building,
                self.reserved_stock,
                self.reserved_pantry_milli,
                self.locks,
                &needs,
            )?;
            let factors = upkeep::finish_daily(self.definition, building, &needs, &allocations)?;
            (factors, opened, own_wood)
        };
        let exact_factors = tools
            .map(|tools| {
                factors
                    .iter()
                    .zip(tools)
                    .map(|(&other, tool)| {
                        let combined = crate::building_condition::combine_production_factors(
                            other,
                            &tool.factor,
                        )
                        .map_err(|_| fail())?;
                        crate::switching::Fraction::from_nonnegative_rational(&combined)
                            .ok_or_else(fail)
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;
        self.accrue_unpaid(
            building,
            &pools,
            &produced,
            manager,
            &factors,
            exact_factors.as_deref(),
            produced_exact.as_deref(),
        )?;
        let has_shearing = building.level_records.iter().any(|record| {
            !record.paused
                && self
                    .definition
                    .methods
                    .get(record.method as usize)
                    .is_some_and(|method| {
                        method
                            .recipes
                            .iter()
                            .any(|recipe| matches!(recipe.input, crate::RecipeInput::Shear(_)))
                    })
        });
        if has_shearing {
            if let Some(tools) = tools {
                for (record, tool) in building.level_records.iter_mut().zip(tools) {
                    let method = self
                        .definition
                        .methods
                        .get(record.method as usize)
                        .ok_or_else(fail)?;
                    if !record.paused
                        && method
                            .recipes
                            .iter()
                            .any(|recipe| matches!(recipe.input, crate::RecipeInput::Shear(_)))
                    {
                        let need = &tool.iron + &tool.pairs + &tool.missing;
                        record
                            .shear_month
                            .exact_tools
                            .add_day(&need, &tool.iron, &tool.pairs)?;
                    }
                }
            }
            let work = if let Some(days) = &produced_exact {
                let fractional = exact_recipe_work(days)?;
                crate::daily_recipe::level_work_exact(
                    self.definition,
                    building,
                    &pools,
                    &fractional,
                    manager,
                    u64::try_from(self.rules.body.factor_max_pm).map_err(|_| fail())?,
                )?
            } else {
                crate::daily_recipe::level_work(
                    self.definition,
                    building,
                    &pools,
                    &produced,
                    manager,
                )?
            };
            daily_production::save_shearing_work(self.definition, building, &work)?;
        }
        let mut output = vec![0_u64; count];
        for (method_index, method) in self.definition.methods.iter().enumerate() {
            if !building
                .level_records
                .iter()
                .any(|record| !record.paused && record.method as usize == method_index)
            {
                continue;
            }
            for (id, &annual, fixed) in method
                .annual_output
                .iter()
                .map(|(id, annual)| (id, annual, false))
                .chain(
                    method
                        .byproducts
                        .iter()
                        .map(|(id, annual)| (id, annual, true)),
                )
            {
                if crate::herd_supplies(self.rules, self.definition, id) {
                    continue;
                }
                let good = self
                    .rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(fail)?;
                let units = if crate::water::spread(&method.id).is_some() {
                    let share = if let Some(days) = exact {
                        let job = method.jobs.first().ok_or_else(fail)?;
                        let pool = pools
                            .iter()
                            .position(|pool| pool.job.id == job.id)
                            .ok_or_else(fail)?;
                        let prior = *staffed.get(pool).ok_or_else(fail)?;
                        let remaining = days.get(pool).ok_or_else(fail)?;
                        let full = ck_sim::exact_ratio::ExactRatio::from_signed(
                            i128::from(prior),
                            1_000_000,
                        );
                        if remaining < &ck_sim::exact_ratio::ExactRatio::ZERO || remaining > &full {
                            return Err(fail());
                        }
                        Some(if prior == 0 {
                            ck_sim::exact_ratio::ExactRatio::ONE
                        } else {
                            remaining / full
                        })
                    } else {
                        None
                    };
                    let catch = daily_production::CatchDay {
                        rules: self.rules,
                        definition: self.definition,
                        waters: self.waters,
                        seed: self.seed,
                        place: self.place,
                        building_index: self.building_index,
                        method_index,
                        good_index: good,
                        annual,
                        date: self.date,
                        today: self.today,
                        scales: self.scales,
                        upkeep_pm: &factors,
                        opening_price: *self.prices.get(good).ok_or_else(fail)?,
                    };
                    if let Some(factors) = exact_factors.as_deref() {
                        catch.accrue_with_exact_factors(building, share.as_ref(), factors)?
                    } else {
                        catch.accrue_with_work(building, share.as_ref())?
                    }
                } else {
                    let share = exact
                        .map(|days| {
                            daily_production::remaining_raw_work_share(
                                method, id, &pools, &staffed, days,
                            )
                        })
                        .transpose()?;
                    let withheld = if !fixed
                        && self.rules.goods[good].category_supplied("tools", 1) > 0
                    {
                        building
                            .level_records
                            .iter()
                            .enumerate()
                            .filter(|(_, record)| record.method as usize == method_index)
                            .try_fold(0_u128, |sum, (index, _)| {
                                sum.checked_add(
                                    u128::from(own_wood[index][good]) * u128::from(factors[index]),
                                )
                            })
                            .ok_or_else(fail)?
                    } else {
                        0
                    };
                    if let Some(factors) = exact_factors.as_deref() {
                        daily_production::accrue_raw_pooled_exact(
                            self.rules,
                            self.definition,
                            building,
                            method_index,
                            good,
                            annual,
                            fixed,
                            self.quality_pm,
                            self.date,
                            (&pools, &produced, manager),
                            factors,
                            &ck_sim::exact_ratio::ExactRatio::ZERO,
                            *self.prices.get(good).ok_or_else(fail)?,
                            share.as_ref(),
                        )?
                    } else {
                        daily_production::accrue_raw_pooled(
                            self.rules,
                            self.definition,
                            building,
                            method_index,
                            good,
                            annual,
                            fixed,
                            self.quality_pm,
                            self.date,
                            (&pools, &produced, manager),
                            &factors,
                            withheld,
                            *self.prices.get(good).ok_or_else(fail)?,
                            share.as_ref(),
                        )?
                    }
                };
                output[good] = output[good].checked_add(units).ok_or_else(fail)?;
            }
        }
        let tool_factors = tools.map(|tools| {
            tools
                .iter()
                .map(|tool| tool.factor.clone())
                .collect::<Vec<_>>()
        });
        self.accrue_weight_byproducts_with_tools(
            building,
            &pools,
            &produced,
            manager,
            &factors,
            &mut output,
            produced_exact.as_deref(),
            tool_factors.as_deref(),
        )?;
        Ok(RawBuildingResult {
            output,
            opened,
            level_factors_pm: factors,
            exact_level_factors: exact_factors,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "Byproducts use the frozen crew and the exact level tool factors."
    )]
    pub(super) fn accrue_weight_byproducts_with_tools(
        &self,
        building: &mut BuildingState,
        pools: &[crate::JobPool],
        staffed: &[u64],
        manager: u64,
        factors: &[u16],
        output: &mut [u64],
        exact_staffed: Option<&[ck_sim::exact_ratio::ExactRatio]>,
        tools: Option<&[ck_sim::exact_ratio::ExactRatio]>,
    ) -> Result<(), DataError> {
        use crate::{bigint::Big, switching::Fraction};
        let fail = || {
            crate::missing_data(
                "production.byproduct".into(),
                "invalid daily weight byproduct",
            )
        };
        let days = ck_sim::days_in_month(self.date.year, self.date.month).map_err(|_| fail())?;
        if factors.len() != building.level_records.len() {
            return Err(fail());
        }
        if let Some(tools) = tools
            && (tools.len() != factors.len()
                || tools.iter().any(|factor| {
                    factor < &ck_sim::exact_ratio::ExactRatio::ZERO
                        || factor > &ck_sim::exact_ratio::ExactRatio::ONE
                }))
        {
            return Err(fail());
        }
        for (method_index, method) in self.definition.methods.iter().enumerate() {
            for product in &method.weight_byproducts {
                let product_index = self
                    .rules
                    .goods
                    .iter()
                    .position(|good| good.id == product.good)
                    .ok_or_else(fail)?;
                let product_weight = u128::from(self.rules.goods[product_index].weight_g);
                if product_weight == 0 {
                    continue;
                }
                for (index, record) in building.level_records.iter_mut().enumerate() {
                    if record.paused || record.method as usize != method_index {
                        continue;
                    }
                    let mut amount = Fraction::integer(0);
                    for grain_id in &product.from {
                        let grain = self
                            .rules
                            .goods
                            .iter()
                            .find(|good| good.id == *grain_id)
                            .ok_or_else(fail)?;
                        let Some(&annual) = method.annual_output.get(grain_id) else {
                            continue;
                        };
                        let (filled, places) = crate::good_staffing(
                            method,
                            grain_id,
                            pools,
                            staffed,
                            1_000_000,
                            self.rules.body.ceiling_pm(),
                        )?;
                        if places == 0 || filled == 0 || annual == 0 {
                            continue;
                        }
                        let key = crate::production_season(method, grain_id);
                        let season = *self
                            .rules
                            .seasons
                            .get(key)
                            .and_then(|months| {
                                months.get(usize::from(self.date.month.checked_sub(1)?))
                            })
                            .ok_or_else(fail)?;
                        if season == 0 || record.paydays <= 1 || factors[index] == 0 {
                            continue;
                        }
                        let suitability = crate::method_suitability_pm(
                            self.rules,
                            self.definition,
                            method,
                            grain_id,
                            record.ground.as_deref(),
                        );
                        let carry = daily_production::CarryScale::for_level(record);
                        let weighted = u128::from(suitability)
                            * u128::from(record.paydays.saturating_sub(1))
                            * u128::from(factors[index])
                            * u128::from(carry.of(record));
                        let (quality, reference) = if method.resource == "usable_land" {
                            (
                                u64::from(self.quality_pm.on(record.ground.as_deref())),
                                u64::from(self.rules.fertility_reference_pm),
                            )
                        } else {
                            (1, 1)
                        };
                        let yield_day = daily_production::RawYield {
                            annual,
                            season_pm: season,
                            weighted_suitability: weighted,
                            weighted_scale: carry.scale(),
                            filled,
                            places,
                            manager_pm: u16::try_from(manager).map_err(|_| fail())?,
                            quality,
                            quality_reference: reference,
                            month_days: days,
                        };
                        let (numerators, denominator) = yield_day.ratio().ok_or_else(fail)?;
                        let numerator = numerators
                            .into_iter()
                            .chain([u128::from(grain.weight_g), u128::from(product.ratio_pm)])
                            .fold(Big::new(1), |value, factor| value.mul(&Big::new(factor)));
                        let denominator =
                            Big::new(denominator).mul(&Big::new(1000 * product_weight));
                        let mut contribution = Fraction::new(numerator, denominator);
                        if let Some(tools) = tools {
                            contribution = contribution.mul(
                                &Fraction::from_nonnegative_rational(&tools[index])
                                    .ok_or_else(fail)?,
                            );
                        }
                        if let Some(exact) = exact_staffed {
                            let share = daily_production::remaining_raw_work_share(
                                method, grain_id, pools, staffed, exact,
                            )?;
                            contribution = contribution.mul(&Fraction::new(
                                Big::from_le_bytes(&share.numer().magnitude().to_bytes_le()),
                                Big::from_le_bytes(&share.denom().magnitude().to_bytes_le()),
                            ));
                        }
                        amount = amount.add(&contribution);
                    }
                    if amount.numerator == Big::default() {
                        continue;
                    }
                    let numerator = num_bigint::BigInt::from_bytes_le(
                        num_bigint::Sign::Plus,
                        &amount.numerator.to_le_bytes(),
                    );
                    let denominator = num_bigint::BigInt::from_bytes_le(
                        num_bigint::Sign::Plus,
                        &amount.denominator.to_le_bytes(),
                    );
                    let price = *self.prices.get(product_index).ok_or_else(fail)?;
                    let value =
                        ck_sim::exact_ratio::ExactRatio::new(numerator * price, denominator);
                    building
                        .condition
                        .production_value
                        .accrue(&value)
                        .map_err(|_| fail())?;
                    amount = amount.mul(&Fraction::new(
                        Big::new(u128::from(building.condition.value.min(60_000))),
                        Big::new(60_000),
                    ));
                    if let Some(saved) = record.byproduct_carries.get(&product.good) {
                        let numerator = Big::from_le_bytes(&saved.numerator);
                        let denominator = Big::from_le_bytes(&saved.denominator);
                        if saved.numerator.last() == Some(&0)
                            || saved.denominator.last() == Some(&0)
                            || numerator == Big::default()
                            || numerator.cmp(&denominator) != std::cmp::Ordering::Less
                        {
                            return Err(fail());
                        }
                        let prior = Fraction::new(numerator.clone(), denominator.clone());
                        if prior.numerator != numerator || prior.denominator != denominator {
                            return Err(fail());
                        }
                        amount = amount.add(&prior);
                    }
                    let (whole, remainder) =
                        match (amount.numerator.to_u128(), amount.denominator.to_u128()) {
                            (Some(numerator), Some(denominator)) => (
                                Big::new(numerator / denominator),
                                Big::new(numerator % denominator),
                            ),
                            _ => amount.numerator.divmod(&amount.denominator),
                        };
                    let units =
                        u64::try_from(whole.to_u128().ok_or_else(fail)?).map_err(|_| fail())?;
                    output[product_index] =
                        output[product_index].checked_add(units).ok_or_else(fail)?;
                    if remainder == Big::default() {
                        record.byproduct_carries.remove(&product.good);
                    } else {
                        let mut numerator = remainder.to_le_bytes();
                        let mut denominator = amount.denominator.to_le_bytes();
                        while numerator.last() == Some(&0) {
                            numerator.pop();
                        }
                        while denominator.last() == Some(&0) {
                            denominator.pop();
                        }
                        record.byproduct_carries.insert(
                            product.good.clone(),
                            crate::RecipeFraction {
                                numerator,
                                denominator,
                            },
                        );
                    }
                }
            }
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "Unpaid work uses the same frozen crew and production factors."
    )]
    fn accrue_unpaid(
        &self,
        building: &mut BuildingState,
        pools: &[crate::JobPool],
        staffed: &[u64],
        manager: u64,
        factors: &[u16],
        exact_factors: Option<&[crate::switching::Fraction]>,
        exact_staffed: Option<&[ck_sim::exact_ratio::ExactRatio]>,
    ) -> Result<(), DataError> {
        let fail = || crate::missing_data("production.unpaid".into(), "invalid daily unpaid work");
        let days = ck_sim::days_in_month(self.date.year, self.date.month).map_err(|_| fail())?;
        for (method_index, method) in self.definition.methods.iter().enumerate() {
            if !method.grows {
                continue;
            }
            for (good, &annual) in &method.annual_output {
                if crate::herd_supplies(self.rules, self.definition, good) {
                    continue;
                }
                let (filled, places) = crate::good_staffing(
                    method,
                    good,
                    pools,
                    staffed,
                    1_000_000,
                    self.rules.body.ceiling_pm(),
                )?;
                if places == 0 || filled == 0 {
                    continue;
                }
                let season_key = crate::production_season(method, good);
                let share = *self
                    .rules
                    .seasons
                    .get(season_key)
                    .and_then(|months| {
                        self.date
                            .month
                            .checked_sub(1)
                            .and_then(|month| months.get(usize::from(month)))
                    })
                    .ok_or_else(fail)?;
                let balance = 1000_i64 - i64::from(share) * 12;
                if balance == 0 {
                    continue;
                }
                let farmed = method.resource == "usable_land";
                let reference = if farmed {
                    self.rules.fertility_reference_pm
                } else {
                    1
                };
                let denominator = u128::from(places)
                    .checked_mul(1_000_000_000)
                    .and_then(|value| value.checked_mul(u128::from(reference)))
                    .and_then(|value| value.checked_mul(u128::from(days)))
                    .ok_or_else(fail)?;
                for (index, record) in building.level_records.iter_mut().enumerate() {
                    if record.paused || record.method as usize != method_index {
                        continue;
                    }
                    let suitability = crate::method_suitability_pm(
                        self.rules,
                        self.definition,
                        method,
                        good,
                        record.ground.as_deref(),
                    );
                    let quality = if farmed {
                        self.quality_pm.on(record.ground.as_deref())
                    } else {
                        1
                    };
                    let share = match (exact_factors, exact_staffed) {
                        (Some(_), Some(days)) => Some(daily_production::remaining_raw_work_share(
                            method, good, pools, staffed, days,
                        )?),
                        _ => None,
                    };
                    let (filled, share) =
                        daily_production::within_the_boat(record, (filled, places), share);
                    let daily = [
                        u128::from(annual),
                        u128::from(suitability),
                        u128::from(record.paydays.saturating_sub(1)),
                        u128::from(balance.unsigned_abs()),
                        u128::from(filled),
                        u128::from(manager),
                        u128::from(quality),
                        u128::from(*factors.get(index).ok_or_else(fail)?),
                    ];
                    if daily.contains(&0) {
                        continue;
                    }
                    let account = record.unpaid_work.get_mut(good).ok_or_else(fail)?;
                    let basis = record.unpaid_month.entry(good.clone()).or_default();
                    if let Some(exact_factors) = exact_factors {
                        let factor = exact_factors.get(index).ok_or_else(fail)?;
                        // The daily array includes the old per-mille factor; replace it with 1000
                        // before applying the exact combined factor.
                        let mut exact_daily = daily;
                        *exact_daily.last_mut().ok_or_else(fail)? = 1000;
                        let mut factor = factor.clone();
                        if let Some(share) = share {
                            factor = factor.mul(
                                &crate::switching::Fraction::from_nonnegative_rational(&share)
                                    .ok_or_else(fail)?,
                            );
                        }
                        daily_production::accrue_unpaid_daily_exact(
                            account,
                            basis,
                            &exact_daily,
                            denominator,
                            &factor,
                            balance < 0,
                        )
                        .ok_or_else(fail)?;
                    } else {
                        daily_production::accrue_unpaid_daily(
                            account,
                            basis,
                            &daily,
                            denominator,
                            balance < 0,
                        )
                        .ok_or_else(fail)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn nominal_wood(
        &self,
        building: &BuildingState,
        pools: &[crate::JobPool],
        staffed: &[u64],
        manager: u64,
        exact: Option<&[ck_sim::exact_ratio::ExactRatio]>,
    ) -> Result<Vec<Vec<u64>>, DataError> {
        let fail =
            || crate::missing_data("production.forestry".into(), "invalid daily nominal output");
        let mut amounts = vec![vec![0; self.rules.goods.len()]; building.level_records.len()];
        for (index, record) in building.level_records.iter().enumerate() {
            let method = self
                .definition
                .methods
                .get(record.method as usize)
                .ok_or_else(fail)?;
            if record.paused {
                continue;
            }
            for good in crate::tools_goods(self.rules, method) {
                let id = &self.rules.goods[good].id;
                if crate::herd_supplies(self.rules, self.definition, id) {
                    continue;
                }
                let annual = method.annual_output[id];
                let (filled, places) = crate::good_staffing(
                    method,
                    id,
                    pools,
                    staffed,
                    1_000_000,
                    self.rules.body.ceiling_pm(),
                )?;
                if places == 0 {
                    continue;
                }
                let season = *self
                    .rules
                    .seasons
                    .get(crate::production_season(method, id))
                    .and_then(|months| {
                        self.date
                            .month
                            .checked_sub(1)
                            .and_then(|m| months.get(usize::from(m)))
                    })
                    .ok_or_else(fail)?;
                let suitability = crate::method_suitability_pm(
                    self.rules,
                    self.definition,
                    method,
                    id,
                    record.ground.as_deref(),
                );
                let share = exact
                    .map(|days| {
                        daily_production::remaining_raw_work_share(method, id, pools, staffed, days)
                    })
                    .transpose()?;
                let (filled, share) =
                    daily_production::within_the_boat(record, (filled, places), share);
                let carry = daily_production::CarryScale::for_level(record);
                let weighted = u128::from(suitability)
                    * u128::from(record.paydays.saturating_sub(1))
                    * 1000
                    * u128::from(carry.of(record));
                let (quality, reference) = if method.resource == "usable_land" {
                    (
                        u64::from(self.quality_pm.on(record.ground.as_deref())),
                        u64::from(self.rules.fertility_reference_pm),
                    )
                } else {
                    (1, 1)
                };
                let yield_today = daily_production::RawYield {
                    annual,
                    season_pm: season,
                    weighted_suitability: weighted,
                    weighted_scale: carry.scale(),
                    filled,
                    places,
                    manager_pm: u16::try_from(manager).map_err(|_| fail())?,
                    quality,
                    quality_reference: reference,
                    month_days: ck_sim::days_in_month(self.date.year, self.date.month)
                        .map_err(|_| fail())?,
                };
                amounts[index][good] = if let Some(share) = share {
                    let nominal = yield_today.full_at_work(&share, 0).ok_or_else(fail)?;
                    u64::try_from((nominal * num_bigint::BigInt::from(1000)).to_integer())
                        .map_err(|_| fail())?
                } else {
                    yield_today.nominal_milli().ok_or_else(fail)?
                };
            }
        }
        Ok(amounts)
    }
}
