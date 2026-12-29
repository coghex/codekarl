//! Joined-capacity candidates, parallel evaluation and ordered replay.

use super::{
    AfterState, BTreeMap, BuildingState, CandidateKey, CandidateParts, DataError, ExactRatio,
    Fraction, IntoParallelRefIterator, LandCounts, LevelRecord, Look, LookUpkeep, MoveLook,
    MovePlan, Ordering, ParallelIterator, PlaceLookContext, PlaceState, Rc, Rules, SignedFraction,
    Wanted, as_rational, candidate_for_move, candidate_key, candidate_parts, capacity_grounds,
    claims_after, current_joint_projection, definition, herd_loss, herd_output,
    joint_projection_with_upkeep, missing_data, output, own_output, positive_difference,
    single_sources, source_evaluation, unpaid_value, value, wanted_without,
};

type SourceEvaluation = (Wanted, Fraction, Fraction, Fraction, Option<SignedFraction>);

/// One candidate's results at the stages of a look, as they stand once the projections are back (CK-543). A failure of
/// preparation ends the candidates, so it is the last of them and has no projection.
pub(super) struct CandidateResults<C, P> {
    pub(super) prepared: Result<C, DataError>,
    /// `None` where the candidate needed no projection.
    pub(super) projected: Result<Option<P>, DataError>,
}

/// Takes the candidates' results in their order and scores each, returning the scores in that order, or the error of the
/// earliest candidate to fail at any stage, and of that candidate its earliest stage: preparation, then projection, then
/// scoring. A candidate after the first failure is never scored, however soon its own failure was found, so the error is
/// the one that working the candidates one after another returns.
pub(super) fn gather_in_candidate_order<C, P, M>(
    results: Vec<CandidateResults<C, P>>,
    mut score: impl FnMut(C, Option<P>) -> Result<M, DataError>,
) -> Result<Vec<M>, DataError> {
    let mut scored = Vec::with_capacity(results.len());
    for result in results {
        let candidate = result.prepared?;
        let projection = result.projected?;
        scored.push(score(candidate, projection)?);
    }
    Ok(scored)
}

/// Only the move-specific inputs are dispatched; the caller captures the
/// common frozen settlement context for the look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SettlementInput {
    pub(super) sources: Vec<u32>,
    pub(super) target_index: usize,
    pub(super) grounds: Vec<Option<String>>,
    pub(super) ore_claims: Vec<crate::ore_claims::OreClaim>,
}

#[derive(Default)]
pub(super) struct SettlementJobs {
    slots: BTreeMap<CandidateKey, usize>,
    inputs: Vec<SettlementInput>,
}

impl SettlementJobs {
    /// A reset affects later lookups only. Earlier candidates retain their slots.
    pub(super) fn plan(
        &mut self,
        key: CandidateKey,
        reset: bool,
        first_input: impl FnOnce() -> SettlementInput,
    ) -> usize {
        if reset {
            self.slots.clear();
        }
        *self.slots.entry(key).or_insert_with(|| {
            let slot = self.inputs.len();
            self.inputs.push(first_input());
            slot
        })
    }

    pub(super) fn settle(
        self,
        settle: impl Fn(&SettlementInput) -> Result<BuildingState, DataError> + Send + Sync,
    ) -> Vec<Result<BuildingState, DataError>> {
        let Self { slots, inputs } = self;
        drop(slots);
        // The indexed collection holds every result in miss order, even when
        // individual jobs fail. Neither Rc nor the caller's caches enter Rayon.
        inputs.par_iter().map(settle).collect()
    }
}

/// Finish only the successfully prepared prefix. Each result is moved into an
/// Rc on first use, while a later hit shares that same building. The retained
/// failure is appended after projections of the prefix by the caller.
pub(super) fn finish_settlements<C>(
    planned: Vec<(usize, C)>,
    settled: Vec<Result<BuildingState, DataError>>,
    enumeration_error: Option<DataError>,
    mut finish: impl FnMut(usize, C, Rc<BuildingState>) -> Result<(), DataError>,
) -> Option<DataError> {
    let mut shared = vec![None; settled.len()];
    let mut settled = settled.into_iter().map(Some).collect::<Vec<_>>();
    for (slot, candidate) in planned {
        let exact = if let Some(exact) = &shared[slot] {
            Rc::clone(exact)
        } else {
            let result = settled[slot].take().expect("first use of settlement slot");
            let exact = match result {
                Ok(building) => Rc::new(building),
                Err(error) => return Some(error),
            };
            shared[slot] = Some(Rc::clone(&exact));
            exact
        };
        if let Err(error) = finish(slot, candidate, exact) {
            return Some(error);
        }
    }
    enumeration_error
}

struct PlannedCandidate {
    input: SettlementInput,
    evaluation: Rc<SourceEvaluation>,
    levels: Vec<u32>,
}

/// A candidate move prepared up to its projection (CK-543). The caller finishes preparation in order and keeps
/// the caches; this holds what scoring needs once the projection is back.
struct PreparedCandidate {
    target_index: usize,
    /// The record numbers of the sources, in record order.
    sources: Vec<u32>,
    grounds: Vec<Option<String>>,
    ore_claims: Vec<crate::ore_claims::OreClaim>,
    evaluation: Rc<SourceEvaluation>,
    exact: Rc<BuildingState>,
    parts: Rc<CandidateParts>,
    new_value: Fraction,
    new_herd: Fraction,
}

/// What one candidate's twelve-month projection reads: its own building after the move, its crew and its manager.
struct ReplayInput {
    after_building: BuildingState,
    pools: Vec<crate::JobPool>,
    staff: Vec<ExactRatio>,
    nominal_staff: Vec<ExactRatio>,
    manager: u64,
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "A capacity look evaluates the complete move against one demand and settlement."
)]
pub(super) fn look_capacity(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
    free: u64,
    when: ck_sim::GameTime,
    seed: u64,
    reuse_candidates: bool,
    shared: Option<&PlaceLookContext>,
) -> Result<Look, DataError> {
    // The homes are asked for their spare fuel once, as the look begins, for every alternative (CK-809).
    let asked = crate::fuel::after_homes::asked(
        rules,
        place,
        building_index,
        year.unwrap_or(1).max(1),
        prices,
    )?;
    let building = asked.as_ref().unwrap_or(&place.buildings[building_index]);
    let def = definition(rules, building)?;
    let owned;
    let context = if let Some(shared) = shared {
        shared
    } else {
        owned = PlaceLookContext::new(rules, place, land, jobs, month, year, prices)?;
        &owned
    };
    let quality = &context.quality;
    let base = &context.base;
    let usage = &context.usage;
    let old_herd_made = herd_output(rules, place, building, def, &building.herds, None)?;
    let look_upkeep = LookUpkeep {
        place,
        quality,
        reserved: &base.survival_reserves[building_index],
    };
    let joint_before = if def.methods.is_empty() {
        None
    } else {
        Some(
            if let Some(cached) = &base.joint_by_building[building_index] {
                cached.clone()
            } else {
                current_joint_projection(
                    rules,
                    building,
                    def,
                    year.unwrap_or(1).max(1),
                    month,
                    prices,
                    &look_upkeep,
                )?
            },
        )
    };
    let mut eligible = building
        .level_records
        .iter()
        .filter(|record| {
            context
                .eligibility
                .is_none_or(|date| record.last_switch.is_none_or(|stamp| stamp < date))
        })
        .collect::<Vec<_>>();
    eligible.sort_by_key(|record| record.number);
    let singles = single_sources(
        rules,
        place,
        building_index,
        building,
        def,
        &eligible,
        month,
        quality,
        prices,
        base,
    )?;
    // Enumerate candidates and their settlement misses in the original order.
    // Once the misses have settled side by side, finish preparation in that
    // same order before the existing parallel projections and ordered scoring.
    let mut planned = Vec::<(usize, PlannedCandidate)>::new();
    let mut settlements = SettlementJobs::default();
    let mut source_cache = BTreeMap::new();
    let mut enumerate = || -> Result<(), DataError> {
        for (target_index, target) in def.methods.iter().enumerate() {
            if target.dug_by_the_day.is_some() {
                continue;
            }
            // No first boiler either, when a home was short or no fuel is spare (CK-809).
            if target.fuel_after_homes && building.recipe_state.spare_fuel.is_none() {
                continue;
            }
            let target_size = u64::from(target.size_units);
            if target_size == 0 {
                return Err(missing_data("switch.capacity".into(), "zero target size"));
            }
            let mut sets = Vec::<Vec<&LevelRecord>>::new();
            if free >= target_size {
                sets.push(Vec::new());
            }
            for (source_index, source) in def.methods.iter().enumerate() {
                if source_index == target_index || source.size_units == 0 {
                    continue;
                }
                let members = eligible
                    .iter()
                    .copied()
                    .filter(|record| record.method as usize == source_index)
                    .collect::<Vec<_>>();
                let size = u64::from(source.size_units);
                if free.saturating_add(size) >= target_size {
                    sets.extend(
                        singles
                            .iter()
                            .filter(|record| record.method as usize == source_index)
                            .map(|record| vec![*record]),
                    );
                }
                let needed = target_size.saturating_sub(free).div_ceil(size);
                if needed > 1 && needed <= members.len() as u64 {
                    let mut ranked = Vec::new();
                    for record in members {
                        let own = own_output(rules, place, building, def, record, month, quality)?;
                        let want = wanted_without(rules, base, &own)
                            .burning(&base.burnt_elsewhere(building_index));
                        let old = if record.paused {
                            vec![Fraction::integer(0); rules.goods.len()]
                        } else {
                            output(
                                rules,
                                place,
                                building,
                                def,
                                source,
                                record.ground.as_deref(),
                                record.paydays,
                                month,
                                quality,
                                true,
                                None,
                                Some(record),
                            )?
                        };
                        ranked.push((
                            record,
                            value(rules, &old, &want, prices)
                                .add(&unpaid_value(rules, record, prices)?),
                        ));
                    }
                    ranked.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.number.cmp(&b.0.number)));
                    let mut selected = ranked
                        .into_iter()
                        .take(usize::try_from(needed).expect("bounded by member count"))
                        .map(|(record, _)| record)
                        .collect::<Vec<_>>();
                    selected.sort_by_key(|record| record.number);
                    sets.push(selected);
                }
            }
            sets.sort_by_key(|set| (set.len(), set.first().map_or(0, |record| record.number)));
            // CK-541 §1.1: every count from one up to the most that fit is its own candidate, built in
            // ascending order within its source set so the look's keep-the-first comparison leaves the
            // smaller count the winner of a tie. The grounds are taken one after another, so a smaller
            // count takes the first of them.
            let mut counted = Vec::<(Vec<&LevelRecord>, Vec<Option<String>>)>::new();
            for sources in sets {
                let released = sources.iter().fold(free, |sum, record| {
                    sum.saturating_add(u64::from(def.methods[record.method as usize].size_units))
                });
                let most = capacity_grounds(
                    rules,
                    def,
                    land,
                    quality,
                    usage,
                    &sources,
                    target,
                    released / target_size,
                );
                for count in 1..=most.len() {
                    counted.push((sources.clone(), most[..count].to_vec()));
                }
            }
            for (sources, grounds) in counted {
                let Some(ore_claims) =
                    claims_after(rules, def, land, usage, &sources, target, grounds.len())
                else {
                    continue;
                };
                let mut levels = building.method_levels.clone();
                for source in &sources {
                    levels[source.method as usize] -= 1;
                }
                levels[target_index] =
                    levels[target_index]
                        .checked_add(u32::try_from(grounds.len()).map_err(|_| {
                            missing_data("switch.capacity".into(), "too many levels")
                        })?)
                        .ok_or_else(|| {
                            missing_data("switch.capacity".into(), "level count overflow")
                        })?;
                let source_numbers = sources
                    .iter()
                    .map(|record| record.number)
                    .collect::<Vec<_>>();
                if !reuse_candidates {
                    source_cache.clear();
                }
                let evaluation = match source_cache.entry(source_numbers.clone()) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(Rc::new(source_evaluation(
                            rules,
                            place,
                            building_index,
                            building,
                            def,
                            &sources,
                            month,
                            quality,
                            prices,
                            base,
                            &old_herd_made,
                            joint_before.as_ref(),
                        )?))
                    }
                };
                let evaluation = Rc::clone(evaluation);
                let key = candidate_key(
                    building,
                    def.methods.len(),
                    &source_numbers,
                    target_index,
                    &grounds,
                );
                let input = SettlementInput {
                    sources: source_numbers,
                    target_index,
                    grounds,
                    ore_claims,
                };
                let slot = settlements.plan(
                    key,
                    !reuse_candidates || !input.ore_claims.is_empty(),
                    || input.clone(),
                );
                planned.push((
                    slot,
                    PlannedCandidate {
                        input,
                        evaluation,
                        levels,
                    },
                ));
            }
        }
        Ok(())
    };
    let enumeration_error = enumerate().err();
    let settled = settlements.settle(|input| {
        candidate_for_move(
            rules,
            place,
            building,
            def,
            building_index,
            &input.sources,
            input.target_index,
            &input.grounds,
            &input.ore_claims,
            year.unwrap_or(1).max(1),
            month,
            prices,
            quality,
            when,
            seed,
        )
    });
    let mut prepared = Vec::<PreparedCandidate>::new();
    let mut replays = Vec::<Option<ReplayInput>>::new();
    // Settlement slots encode exactly the candidate-key cache's generation:
    // a reset assigns a fresh slot even for the same key. Parts have the same
    // reset and first-use semantics, so the slot is their equivalent key.
    let mut parts_cache: BTreeMap<usize, Rc<CandidateParts>> = BTreeMap::new();
    let retained = finish_settlements(planned, settled, enumeration_error, |slot, plan, exact| {
        let PlannedCandidate {
            input,
            evaluation,
            levels,
        } = plan;
        let SettlementInput {
            sources: source_numbers,
            target_index,
            grounds,
            ore_claims,
        } = input;
        let target = &def.methods[target_index];
        let (want, _, _, _, before_value) = &*evaluation;
        if !reuse_candidates || !ore_claims.is_empty() {
            parts_cache.clear();
        }
        let parts = match parts_cache.entry(slot) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Rc::new(candidate_parts(
                    rules, place, building, def, &exact, target, &grounds, &levels, month, quality,
                )?))
            }
        };
        let parts = Rc::clone(parts);
        let CandidateParts {
            mature,
            herds: (heads, ..),
            pools: forecast_pools,
            staffed: forecast_staffed,
            nominal_staffed: forecast_nominal,
            factor,
            ..
        } = &*parts;
        let new_value = value(rules, mature, want, prices);
        let new_herd = value(
            rules,
            &herd_output(rules, place, building, def, heads, Some(factor))?,
            want,
            prices,
        );
        // The building after the move, its staffing and its manager are the projection's inputs.
        let replay = if before_value.is_some() {
            let mut after_building = (*exact).clone();
            for (index, species) in rules.herd_species.iter().enumerate() {
                let old = after_building.herds.get(index).copied().unwrap_or(0);
                let new = heads.get(index).copied().unwrap_or(0);
                if old > new
                    && let Some(total) = after_building.recipe_state.fleece.get_mut(&species.animal)
                {
                    *total -= crate::herd::fleece_share(*total, old, old - new)?;
                }
            }
            after_building.herds.clone_from(heads);
            let staff = forecast_staffed.iter().map(as_rational).collect::<Vec<_>>();
            let nominal_staff = forecast_nominal.iter().map(as_rational).collect::<Vec<_>>();
            let manager = u64::try_from(
                factor
                    .numerator
                    .divmod(&factor.denominator)
                    .0
                    .to_u128()
                    .ok_or_else(|| missing_data("look.manager".into(), "factor overflow"))?,
            )
            .map_err(|_| missing_data("look.manager".into(), "factor overflow"))?;
            Some(ReplayInput {
                after_building,
                pools: forecast_pools.clone(),
                staff,
                nominal_staff,
                manager,
            })
        } else {
            None
        };
        replays.push(replay);
        prepared.push(PreparedCandidate {
            target_index,
            sources: source_numbers,
            grounds,
            ore_claims,
            evaluation,
            exact,
            parts,
            new_value,
            new_herd,
        });
        Ok(())
    });
    // Each projection is its own task and reads only the rules, the place, the look's shared context
    // and its own building; nothing shared is written. The results come back in the candidates' order.
    let projections = replays
        .par_iter()
        .map(|replay| {
            replay.as_ref().map(|input| {
                joint_projection_with_upkeep(
                    rules,
                    &input.after_building,
                    def,
                    &input.pools,
                    &input.staff,
                    input.manager,
                    year.unwrap_or(1).max(1),
                    month,
                    prices,
                    Some(&look_upkeep),
                    Some(&input.nominal_staff),
                )
            })
        })
        .collect::<Vec<_>>();
    // Each candidate's results at its stages, in the candidates' order. A failed preparation ended the
    // candidates, so it stands last, with no projection.
    let mut staged = prepared
        .into_iter()
        .zip(projections)
        .map(|(candidate, projection)| CandidateResults {
            prepared: Ok(candidate),
            projected: projection.transpose(),
        })
        .collect::<Vec<_>>();
    if let Some(error) = retained {
        staged.push(CandidateResults {
            prepared: Err(error),
            projected: Ok(None),
        });
    }
    let scored = gather_in_candidate_order(staged, |candidate, projection| {
        let PreparedCandidate {
            target_index,
            sources: numbers,
            grounds,
            ore_claims,
            evaluation,
            exact,
            parts,
            new_value,
            new_herd,
        } = candidate;
        let (want, old_value, unpaid, old_herd, before_value) = &*evaluation;
        let CandidateParts {
            mature,
            ramped,
            herds: (heads, gone, founders, dead),
            ..
        } = &*parts;
        let (staying, switching, slow_start) = if let Some(before_value) = before_value {
            let after = projection.expect("a candidate with a before value is projected");
            // What a boiler burns, the place wants in heat besides (CK-809).
            let want = &want.burning(&after.burnt_heat);
            let debit = after
                .debit
                .add(&value(rules, &after.lost_mature, want, prices));
            let after_value =
                SignedFraction::difference(&value(rules, &after.output, want, prices), &debit)
                    .add(&after.growth);
            let insertion = building
                .level_records
                .iter()
                .position(|record| numbers.contains(&record.number))
                .unwrap_or(building.level_records.len());
            let mut mature_after = mature.clone();
            let mut ramped_after = ramped.clone();
            for level in insertion..insertion + grounds.len() {
                for (amount, loss) in mature_after
                    .iter_mut()
                    .zip(&after.lost_mature_by_level[level])
                {
                    *amount = amount.saturating_sub(loss);
                }
                for (amount, loss) in ramped_after
                    .iter_mut()
                    .zip(&after.lost_ramped_by_level[level])
                {
                    *amount = amount.saturating_sub(loss);
                }
            }
            let slow_start = value(rules, &mature_after, want, prices).saturating_sub(&value(
                rules,
                &ramped_after,
                want,
                prices,
            ));
            (
                old_value.add(&positive_difference(before_value, &after_value)),
                new_value.add(&positive_difference(&after_value, before_value)),
                slow_start,
            )
        } else {
            (
                old_value.add(&old_herd.saturating_sub(&new_herd)),
                new_value.add(&new_herd.saturating_sub(old_herd)),
                new_value.saturating_sub(&value(rules, ramped, want, prices)),
            )
        };
        let lost = gone
            .iter()
            .zip(dead)
            .map(|(gone, dead)| gone.saturating_add(*dead))
            .collect::<Vec<_>>();
        let herd_cost = if joint_before.is_some() {
            let mut cost = herd_loss(rules, gone, founders, prices)?;
            for (index, count) in dead.iter().enumerate() {
                let good = rules
                    .goods
                    .iter()
                    .position(|good| good.id == rules.herd_species[index].animal)
                    .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
                cost = cost.add(&Fraction::integer(
                    u128::from(*count) * u128::from(prices[good]),
                ));
            }
            cost
        } else {
            herd_loss(rules, &lost, founders, prices)?
        };
        let threshold = staying
            .add(&staying.mul(&Fraction::ratio(
                u128::from(rules.method_switch_margin_pm),
                1000,
            )))
            .add(unpaid)
            .add(&slow_start)
            .add(&herd_cost);
        let surplus = SignedFraction::difference(&switching, &threshold);
        let entry = MoveLook {
            level: numbers.first().copied().unwrap_or(0),
            method: target_index,
            ground: grounds[0].clone(),
            plan: Some(MovePlan {
                ore_claims: ore_claims
                    .iter()
                    .map(crate::ore_claims::OreClaim::saved)
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| {
                        missing_data("switch.ore_claim".into(), "cell index exceeds u32")
                    })?,
                sources: numbers,
                grounds,
            }),
            staying,
            switching,
            unpaid: unpaid.clone(),
            slow_start,
            herd_cost,
            surplus,
        };
        let after = context.collect_after.then(|| {
            let mut left = (*exact).clone();
            left.herds.clone_from(heads);
            AfterState {
                building: left,
                heads: heads.clone(),
            }
        });
        Ok((entry, after))
    })?;
    let mut moves = Vec::<MoveLook>::with_capacity(scored.len());
    let mut after_states = Vec::<AfterState>::new();
    let mut answer: Option<usize> = None;
    for (entry, after) in scored {
        // Only a strictly greater positive surplus displaces the answer, so a tie keeps the earlier candidate.
        if entry.surplus.positive()
            && answer.is_none_or(|i| entry.surplus.cmp(&moves[i].surplus) == Ordering::Greater)
        {
            answer = Some(moves.len());
        }
        after_states.extend(after);
        moves.push(entry);
    }
    Ok(Look {
        moves,
        answer,
        after: after_states,
    })
}
