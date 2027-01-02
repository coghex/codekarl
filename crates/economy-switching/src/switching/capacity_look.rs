//! Joined-capacity candidates, parallel evaluation and ordered replay.

use super::{
    AfterState, BTreeMap, BuildingState, BuildingType, CandidateKey, CandidateParts, Chains,
    DataError, FoodBefore, Fraction, GivenUp, IntoParallelRefIterator, LandCounts, LevelGroup,
    LevelRecord, Look, LookUpkeep, MoveLook, MovePlan, NewOutput, Ordering, ParallelIterator,
    PlaceLookContext, PlaceState, Rc, ReplayInput, Rules, SourceEvaluation, Standing, WantedBase,
    WorkSet, candidate_for_move, candidate_key, candidate_parts, capacity_grounds, claims_after,
    current_joint_projection, definition, earned, gain, herd_loss, herd_output,
    joint_projection_with_upkeep, joint_value, keep_heads, less, lost_by, makes_more, margin,
    missing_data, output, own_output, positive_difference, single_sources, source_evaluation,
    to_spare, unpaid_value, vacant_year, value, wanted_without, with_lots,
};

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
    /// The new levels by method: those that feed the target first, the target's own last.
    pub(super) groups: Vec<LevelGroup>,
}

impl SettlementInput {
    /// Whether a new level holds a claim, which no candidate key tells apart.
    fn claims(&self) -> bool {
        self.groups.iter().any(|group| !group.ore_claims.is_empty())
    }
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
    /// Where the look prices the levels given up, unless there are none.
    given_up: Option<usize>,
    evaluation: Rc<SourceEvaluation>,
    levels: Vec<u32>,
}

/// A candidate move prepared up to its projection (CK-543). The caller finishes preparation in order and keeps
/// the caches; this holds what scoring needs once the projection is back.
struct PreparedCandidate {
    /// The record numbers of the sources, in record order.
    sources: Vec<u32>,
    groups: Vec<LevelGroup>,
    given_up: Option<usize>,
    evaluation: Rc<SourceEvaluation>,
    exact: Rc<BuildingState>,
    parts: Rc<CandidateParts>,
    /// The yearly output of the herds after the move.
    herd_made: Vec<Fraction>,
}

/// The levels of one method that may be given up, the lowest-valued first.
#[expect(
    clippy::too_many_arguments,
    reason = "Source ranking needs the same frozen inputs as the look."
)]
fn lowest_valued<'a>(
    rules: &Rules,
    place: &PlaceState,
    building_index: usize,
    def: &BuildingType,
    eligible: &[&'a LevelRecord],
    source_index: usize,
    month: u8,
    quality: &crate::FarmlandQuality,
    prices: &[u64],
    base: &WantedBase,
) -> Result<Vec<&'a LevelRecord>, DataError> {
    let building = &place.buildings[building_index];
    let mut ranked = Vec::new();
    for record in eligible
        .iter()
        .copied()
        .filter(|record| record.method as usize == source_index)
    {
        let own = own_output(rules, place, building, def, record, month, quality)?;
        let want = wanted_without(rules, base, building_index, &own);
        let old = if record.paused {
            vec![Fraction::integer(0); rules.goods.len()]
        } else {
            output(
                rules,
                place,
                building,
                def,
                &def.methods[source_index],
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
            value(rules, &old, &want, prices).add(&unpaid_value(rules, record, prices)?),
        ));
    }
    ranked.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.number.cmp(&b.0.number)));
    Ok(ranked.into_iter().map(|(record, _)| record).collect())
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
    // A move is tried by the real rules, for its workers are real, and judged by those for forecasts (CK-877).
    let real = (rules, definition(rules, building)?);
    let rules = crate::to_order::judging(rules);
    let def = definition(rules, building)?;
    let owned;
    let context = if let Some(shared) = shared {
        shared
    } else {
        owned = PlaceLookContext::new(rules, place, land, jobs, month, year, prices, None)?;
        &owned
    };
    let quality = &context.quality;
    let base = &context.base;
    let usage = &context.usage;
    let old_herd_made = herd_output(rules, place, building, def, &building.herds, None)?;
    let spare = with_lots(to_spare(rules, base, building_index)?, building);
    // What stands and every proposal have the same room for salted meat, each for itself (CK-835).
    let salting = base.salting_room(building_index);
    let look_upkeep = LookUpkeep {
        place,
        quality,
        reserved: &base.survival_reserves[building_index],
        spare: &spare,
        salting: salting.as_ref(),
    };
    let joint_before = if def.methods.is_empty() {
        None
    } else {
        Some(
            // The standing forecast that the wants rest on received nothing to spare.
            if let Some(cached) = &base.joint_by_building[building_index]
                && spare.iter().all(|units| !units.positive())
                && salting
                    .as_ref()
                    .is_none_or(|room| cached.salting.fits(room))
            {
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
        .filter(|record| crate::to_order::judges(def, record))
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
    let mut given_up = GivenUp::default();
    let mut lowest = BTreeMap::new();
    let mut enumerate = || -> Result<(), DataError> {
        let mut chains = if def.methods.iter().all(|method| method.recipes.is_empty()) {
            None
        } else {
            Some(Chains::new(
                rules,
                place,
                land,
                building_index,
                def,
                quality,
                usage,
                year.unwrap_or(1).max(1),
                month,
                free,
                &base.survival_reserves[building_index],
                &spare,
                joint_before.as_ref(),
            )?)
        };
        let mut fewest = |source_index: usize, units: u64| {
            let ranked = match lowest.entry(source_index) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => entry.insert(lowest_valued(
                    rules,
                    place,
                    building_index,
                    def,
                    &eligible,
                    source_index,
                    month,
                    quality,
                    prices,
                    base,
                )?),
            };
            let size = u64::from(def.methods[source_index].size_units);
            let needed = usize::try_from(units.saturating_sub(free).div_ceil(size)).ok();
            Ok::<_, DataError>(
                needed
                    .and_then(|needed| ranked.get(..needed))
                    .map(|chosen| {
                        let mut chosen = chosen.to_vec();
                        chosen.sort_by_key(|record| record.number);
                        chosen
                    }),
            )
        };
        for (target_index, target) in def.methods.iter().enumerate() {
            if target.dug_by_the_day.is_some() || !crate::to_order::judged(target) {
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
                    .filter(|record| record.method as usize == source_index)
                    .count() as u64;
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
                if needed > 1 && needed <= members {
                    sets.extend(fewest(source_index, target_size)?);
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
            // Two starts that grow to the same levels given up make the same set, which is tried once.
            let mut tried = Vec::<WorkSet>::new();
            for (sources, grounds) in counted {
                let set = if target.recipes.is_empty() {
                    claims_after(rules, def, land, usage, &sources, target, grounds.len()).map(
                        |ore_claims| WorkSet {
                            sources,
                            groups: vec![LevelGroup {
                                method: target_index,
                                grounds,
                                ore_claims,
                            }],
                        },
                    )
                } else if let Some(chains) = &mut chains {
                    chains
                        .complete(
                            &sources,
                            target_index,
                            grounds.len() as u64,
                            |method, units| fewest(method as usize, units),
                        )?
                        .filter(|set| !tried.contains(set))
                } else {
                    None
                };
                let Some(set) = set else { continue };
                if !target.recipes.is_empty() {
                    tried.push(set.clone());
                }
                let WorkSet { sources, groups } = set;
                let mut levels = building.method_levels.clone();
                for source in &sources {
                    levels[source.method as usize] -= 1;
                }
                for group in &groups {
                    levels[group.method] = u32::try_from(group.grounds.len())
                        .ok()
                        .and_then(|count| levels[group.method].checked_add(count))
                        .ok_or_else(|| missing_data("switch.capacity".into(), "too many levels"))?;
                }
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
                let vacancy = given_up.plan(&source_numbers, !reuse_candidates);
                let key = candidate_key(building, &source_numbers, &groups);
                let input = SettlementInput {
                    sources: source_numbers,
                    groups,
                };
                let slot =
                    settlements.plan(key, !reuse_candidates || input.claims(), || input.clone());
                planned.push((
                    slot,
                    PlannedCandidate {
                        input,
                        given_up: vacancy,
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
            real.0,
            place,
            building,
            real.1,
            building_index,
            &input.sources,
            &input.groups,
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
            given_up,
            evaluation,
            levels,
        } = plan;
        if !reuse_candidates || input.claims() {
            parts_cache.clear();
        }
        let SettlementInput {
            sources: source_numbers,
            groups,
        } = input;
        let parts = match parts_cache.entry(slot) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(Rc::new(candidate_parts(
                    rules, place, building, def, &exact, &groups, &levels, month, quality,
                )?))
            }
        };
        let parts = Rc::clone(parts);
        let CandidateParts {
            herds: (heads, ..),
            pools: forecast_pools,
            staffed: forecast_staffed,
            nominal_staffed: forecast_nominal,
            factor,
            ..
        } = &*parts;
        let herd_made = herd_output(rules, place, building, def, heads, Some(factor))?;
        // The building after the move, its staffing and its manager are the projection's inputs.
        let replay = if evaluation.before_value.is_some() {
            let mut after = (*exact).clone();
            keep_heads(rules, &mut after, heads)?;
            Some(ReplayInput::new(
                after,
                forecast_pools,
                forecast_staffed,
                forecast_nominal,
                factor,
            )?)
        } else {
            None
        };
        replays.push(replay);
        prepared.push(PreparedCandidate {
            sources: source_numbers,
            groups,
            given_up,
            evaluation,
            exact,
            parts,
            herd_made,
        });
        Ok(())
    });
    let year_of = |input: &ReplayInput| {
        joint_projection_with_upkeep(
            rules,
            &input.building,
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
    };
    // The year without each set of levels given up. Its error is one of scoring the first move that asks for it.
    let vacant = given_up
        .sets
        .par_iter()
        .map(|sources| {
            let left = candidate_for_move(
                real.0,
                place,
                building,
                real.1,
                building_index,
                sources,
                &[],
                year.unwrap_or(1).max(1),
                month,
                prices,
                quality,
                when,
                seed,
            )?;
            year_of(&vacant_year(rules, place, building, def, left)?)
        })
        .collect::<Vec<_>>();
    let mut earnings = vec![None::<Fraction>; vacant.len()];
    // Each projection is its own task and reads only the rules, the place, the look's shared context
    // and its own building; nothing shared is written. The results come back in the candidates' order.
    let projections = replays
        .par_iter()
        .map(|replay| replay.as_ref().map(year_of))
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
    let scored =
        gather_in_candidate_order(staged, |candidate, projection| {
            let PreparedCandidate {
                sources: numbers,
                groups,
                given_up,
                evaluation,
                exact,
                parts,
                herd_made,
            } = candidate;
            let SourceEvaluation {
                open,
                kept,
                own: own_made,
                want: standing_want,
                old_made,
                old_value,
                unpaid,
                old_herd,
                before_value,
                food,
            } = &*evaluation;
            // The year without the levels given up. A move that gives nothing up leaves the forecast as it stands.
            let vacant = given_up
                .map(|slot| vacant[slot].as_ref().map_err(Clone::clone))
                .transpose()?;
            let food = if let Some(food) = food.get() {
                food
            } else {
                let counted = FoodBefore::new(
                    rules,
                    base,
                    Standing {
                        building,
                        index: building_index,
                        sources: &numbers,
                        kept,
                        given_up: old_made,
                        herd: &old_herd_made,
                        own: own_made,
                        recipes: joint_before.as_ref(),
                        rest: vacant.or(joint_before.as_ref()),
                        want: standing_want,
                        prices,
                    },
                )?;
                food.get_or_init(|| counted)
            };
            let old_value = &old_value.add(&food.worth_given_up);
            let CandidateParts {
                mature,
                ramped,
                herds: (heads, gone, founders, dead),
                ..
            } = &*parts;
            let mut saved = groups
                .iter()
                .map(LevelGroup::saved)
                .collect::<Result<Vec<_>, _>>()?;
            let founded = groups
                .iter()
                .map(|group| group.grounds.len())
                .sum::<usize>();
            let (Some(own), Some(aim)) = (saved.pop(), groups.last()) else {
                return Err(missing_data(
                    "look.target".into(),
                    "a move without new levels",
                ));
            };
            let target_index = aim.method;
            // What the building uses is a want only as far as its own forecast after this move takes it (CK-776 slice 1).
            let (want, served) = open.after_own_use(rules, kept, projection.as_ref(), prices);
            let want = &want;
            let new_value = value(rules, mature, want, prices);
            let insertion = building
                .level_records
                .iter()
                .position(|record| numbers.contains(&record.number))
                .unwrap_or(building.level_records.len());
            let is_new = |level: usize| (insertion..insertion + founded).contains(&level);
            let none = vec![Fraction::integer(0); rules.goods.len()];
            let (mature_after, lost_by_new) = projection.as_ref().map_or_else(
                || (mature.clone(), none.clone()),
                |after| {
                    let lost = lost_by(rules, &after.lost_mature_by_level, is_new);
                    let ramped = lost_by(rules, &after.lost_ramped_by_level, is_new);
                    (less(mature, &lost), ramped)
                },
            );
            let mut made_before = vec![old_made.as_slice()];
            let mut made_after = vec![mature.as_slice()];
            if let (Some(before), Some(after)) = (&joint_before, &projection) {
                made_before.push(&before.output);
                made_after.push(&after.output);
            }
            let makes_more =
                makes_more(rules, &def.methods[target_index], &made_before, &made_after)?;
            let (staying, switching, slow_start) =
                if let Some(before_value) = before_value {
                    let after = projection
                        .as_ref()
                        .expect("a candidate with a before value is projected");
                    let after_value = joint_value(rules, after, want, &served, prices);
                    let ramped_after = less(ramped, &lost_by_new);
                    let slow_start = value(rules, &mature_after, want, prices)
                        .saturating_sub(&value(rules, &ramped_after, want, prices));
                    (
                        old_value.add(&positive_difference(before_value, &after_value)),
                        new_value.add(&positive_difference(&after_value, before_value)),
                        slow_start,
                    )
                } else {
                    let new_herd = value(rules, &herd_made, want, prices);
                    (
                        old_value.add(&old_herd.saturating_sub(&new_herd)),
                        new_value.add(&new_herd.saturating_sub(old_herd)),
                        new_value.saturating_sub(&value(rules, ramped, want, prices)),
                    )
                };
            let kept_loses = projection.as_ref().map_or_else(
                || none.clone(),
                |after| lost_by(rules, &after.lost_ramped_by_level, |level| !is_new(level)),
            );
            let new = NewOutput {
                by_levels: &mature_after,
                herd: &herd_made,
                recipes: projection.as_ref(),
                kept_loses: &kept_loses,
            };
            let more_food = food.worth_of_new(rules, &base.eaters, &new, want, prices)?;
            let switching = switching.add(&more_food);
            let lost = gone
                .iter()
                .zip(dead)
                .map(|(gone, dead)| gone.saturating_add(*dead))
                .collect::<Vec<_>>();
            let herd_cost = if joint_before.is_some() {
                let mut cost = herd_loss(
                    rules,
                    &building.recipe_state.conditions,
                    gone,
                    founders,
                    prices,
                )?;
                for (index, count) in dead.iter().enumerate() {
                    let good = rules
                        .goods
                        .iter()
                        .position(|good| good.id == rules.herd_species[index].animal)
                        .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
                    let points = building.recipe_state.conditions.points(index);
                    let price = crate::herd_condition::worth(prices[good], points);
                    cost = cost.add(&Fraction::integer(u128::from(*count) * u128::from(price)));
                }
                cost
            } else {
                herd_loss(
                    rules,
                    &building.recipe_state.conditions,
                    &lost,
                    founders,
                    prices,
                )?
            };
            let margin = match (given_up, vacant, before_value) {
                (Some(slot), Some(vacant), Some(before)) => {
                    if earnings[slot].is_none() {
                        // The wants of the year without the levels, as a proposed year has its own.
                        let (want, served) = open.after_own_use(rules, kept, Some(vacant), prices);
                        let vacant = joint_value(rules, vacant, &want, &served, prices);
                        earnings[slot] = Some(earned(old_value, before, &vacant));
                    }
                    let earned = earnings[slot].as_ref().expect("the set was just priced");
                    margin(rules, earned)
                }
                _ => Fraction::integer(0),
            };
            let losses = [unpaid, &slow_start, &herd_cost];
            let surplus = gain(&switching, &staying, losses, &margin);
            // The answer is the best of the moves that gain, so only these are asked for the place's food.
            let keeps_food = !surplus.positive() || food.keeps(&base.eaters, &new)?;
            let entry = MoveLook {
                level: numbers.first().copied().unwrap_or(0),
                method: target_index,
                ground: own.grounds.first().cloned().flatten(),
                plan: Some(MovePlan {
                    ore_claims: own.ore_claims,
                    sources: numbers,
                    grounds: own.grounds,
                    feeders: saved,
                }),
                staying,
                switching,
                unpaid: unpaid.clone(),
                slow_start,
                herd_cost,
                surplus,
                makes_more,
                keeps_food,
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
        if entry.passes()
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
