//! The single-level look and its selection of a replacement.

use super::{
    AfterState, BTreeMap, Big, DataError, Date, Fraction, LandCounts, LevelRecord, Look, MoveLook,
    MovePlan, Ordering, PlaceLookContext, PlaceState, Rules, SignedFraction, Wanted,
    candidate_for_move, definition, free_capacity, herd_loss, herd_output, look_capacity,
    missing_data, output, own_output, planned_ore_claims, projected_staffing_candidate,
    release_saved_sources, single_sources, switching_heads, target_ground, value, wanted_without,
};

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The look carries the seeded settlement and shared place snapshot."
)]
pub(super) fn look_in_year_with_context(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
    seed: u64,
    shared: Option<&PlaceLookContext>,
) -> Result<Look, DataError> {
    if !(1..=12).contains(&month) || prices.len() != rules.goods.len() {
        return Err(missing_data("look".into(), "invalid month or prices"));
    }
    let when = ck_sim::GameTime::from_date(Date {
        year: year.unwrap_or(1),
        month,
        day: 1,
        hour: 12,
    })
    .map_err(|_| missing_data("look".into(), "invalid settlement date"))?;
    let building = place
        .buildings
        .get(building_index)
        .ok_or_else(|| missing_data("look.building".into(), "unknown index"))?;
    let def = definition(rules, building)?;
    let free = free_capacity(def, building)?;
    if free > 0
        || !building.herds.is_empty()
        || def.methods.iter().any(|method| {
            method.size_units != 5 || !method.recipes.is_empty() || !method.jobs.is_empty()
        })
    {
        return look_capacity(
            rules,
            place,
            land,
            building_index,
            month,
            year,
            prices,
            jobs,
            free,
            when,
            seed,
            true,
            shared,
        );
    }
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
    let mut per_level: BTreeMap<u32, (Wanted, Vec<Fraction>, Fraction)> = BTreeMap::new();
    let mut moves: Vec<MoveLook> = Vec::new();
    let mut after_states = Vec::<AfterState>::new();
    let mut answer: Option<usize> = None;
    let mut ordered_levels: Vec<&LevelRecord> = building
        .level_records
        .iter()
        .filter(|level| {
            context
                .eligibility
                .is_none_or(|date| level.last_switch.is_none_or(|stamp| stamp < date))
        })
        .collect();
    ordered_levels.sort_by_key(|level| level.number);
    let ordered_levels = single_sources(
        rules,
        place,
        building,
        def,
        &ordered_levels,
        month,
        quality,
        prices,
        base,
    )?;
    for (target_index, target) in def.methods.iter().enumerate() {
        if target.dug_by_the_day.is_some() {
            continue;
        }
        for level in &ordered_levels {
            if target_index == level.method as usize {
                continue;
            }
            let Some(ground) = target_ground(
                rules,
                place,
                land,
                quality,
                usage,
                building_index,
                level,
                target_index,
            )?
            else {
                continue;
            };
            if let std::collections::btree_map::Entry::Vacant(slot) = per_level.entry(level.number)
            {
                let own = own_output(rules, place, building, def, level, month, quality)?;
                let want = wanted_without(rules, base, &own);
                let old = if level.paused {
                    vec![Fraction::integer(0); rules.goods.len()]
                } else {
                    output(
                        rules,
                        place,
                        building,
                        def,
                        &def.methods[level.method as usize],
                        level.ground.as_deref(),
                        level.paydays,
                        month,
                        quality,
                        true,
                        None,
                        Some(level.ore_factor_pm),
                    )?
                };
                let old_value = value(rules, &old, &want, prices);
                slot.insert((want, old, old_value));
            }
            let (want, _, old_value) = &per_level[&level.number];
            let ore_claims = if target.id == "bog_ore_digging" && land.ore_reach.is_some() {
                let mut released_usage = usage.clone();
                release_saved_sources(def, &[level], &mut released_usage);
                let Some(claims) = planned_ore_claims(land, &released_usage, &[level], 1) else {
                    continue;
                };
                claims
            } else {
                Vec::new()
            };
            let exact = candidate_for_move(
                rules,
                place,
                building,
                def,
                building_index,
                &[level.number],
                target_index,
                std::slice::from_ref(&ground),
                &ore_claims,
                year.unwrap_or(1).max(1),
                month,
                prices,
                quality,
                when,
                seed,
            )?;
            let new = output(
                rules,
                place,
                building,
                def,
                target,
                ground.as_deref(),
                0,
                month,
                quality,
                true,
                Some(&exact),
                None,
            )?;
            let slow = output(
                rules,
                place,
                building,
                def,
                target,
                ground.as_deref(),
                if target.grows { 0 } else { 13 },
                month,
                quality,
                false,
                Some(&exact),
                None,
            )?;
            let new_value = value(rules, &new, want, prices);
            // The herd calculation derives the candidate levels from the old record;
            // its staffing is the post-transfer staffing.
            let mut herd_candidate = exact.clone();
            herd_candidate
                .method_levels
                .clone_from(&building.method_levels);
            let (heads, gone, founders, dead) =
                switching_heads(rules, &herd_candidate, def, level, target)?;
            let old_herd = value(rules, &old_herd_made, want, prices);
            let (_, _, candidate_factor) =
                projected_staffing_candidate(rules, place, building, def, &exact)?;
            let new_herd = value(
                rules,
                &herd_output(rules, place, building, def, &heads, Some(&candidate_factor))?,
                want,
                prices,
            );
            let staying = old_value.add(&old_herd.saturating_sub(&new_herd));
            let switching = new_value.add(&new_herd.saturating_sub(&old_herd));
            let mut unpaid = Fraction::integer(0);
            for (good, account) in &level.unpaid_work {
                let i = rules
                    .goods
                    .iter()
                    .position(|g| g.id == *good)
                    .ok_or_else(|| missing_data(format!("goods.{good}"), "missing"))?;
                unpaid = unpaid.add(&Fraction::new(
                    account.mul(&Big::new(u128::from(prices[i]))),
                    Big::new(144_000),
                ));
            }
            let slow_start = new_value.saturating_sub(&value(rules, &slow, want, prices));
            let lost = gone
                .iter()
                .zip(&dead)
                .map(|(slaughter, deaths)| slaughter.saturating_add(*deaths))
                .collect::<Vec<_>>();
            let herd_cost = herd_loss(rules, &lost, &founders, prices)?;
            let threshold = staying
                .add(&staying.mul(&Fraction::ratio(
                    u128::from(rules.method_switch_margin_pm),
                    1000,
                )))
                .add(&unpaid)
                .add(&slow_start)
                .add(&herd_cost);
            let surplus = SignedFraction::difference(&switching, &threshold);
            let entry = MoveLook {
                level: level.number,
                method: target_index,
                plan: if ore_claims.is_empty() {
                    None
                } else {
                    Some(MovePlan {
                        ore_claims: ore_claims
                            .iter()
                            .map(crate::ore_claims::OreClaim::saved)
                            .collect::<Option<Vec<_>>>()
                            .ok_or_else(|| {
                                missing_data("switch.ore_claim".into(), "cell index exceeds u32")
                            })?,
                        sources: vec![level.number],
                        grounds: vec![ground.clone()],
                    })
                },
                ground,
                staying,
                switching,
                unpaid,
                slow_start,
                herd_cost,
                surplus,
            };
            if entry.surplus.positive()
                && answer.is_none_or(|i| entry.surplus.cmp(&moves[i].surplus) == Ordering::Greater)
            {
                answer = Some(moves.len());
            }
            if context.collect_after {
                let mut left = exact.clone();
                left.herds.clone_from(&heads);
                after_states.push(AfterState {
                    building: left,
                    heads: heads.clone(),
                });
            }
            moves.push(entry);
        }
    }
    Ok(Look {
        moves,
        answer,
        after: after_states,
    })
}
