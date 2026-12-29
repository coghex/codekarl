//! Opening employment.

use super::{
    BuildingState, DataError, Employment, OpeningTurn, PlaceState, PopState, Rules, SexCounts,
    building_job_pools, is_craft_workshop, is_workshop_or_camp, missing_data,
    place_hiring::{Idle, most_idle},
    population, resolve_owner_shares_for, trade,
};

/// A peasant without work whom the start keeps for a place of a workshop or camp (CK-821). In the opening's last turn of hiring, once the
/// named people are known, the peasant becomes a labourer and takes it.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldPeasant {
    pub(crate) building: usize,
    pub(crate) job: String,
    pub(crate) giver_slot: usize,
    pub(crate) sex: population::Sex,
}

/// Whom a job asks in a stage of the opening's hiring.
#[derive(Clone, Copy)]
enum Asked {
    /// The kinds it lists, but labourers alone where peasants without work become labourers before the later kinds are asked (CK-818).
    Listed,
    First,
    Later,
}

fn opening_eligible(
    pops: &[PopState],
    buildings: &mut [BuildingState],
    turn: &OpeningTurn,
    asked: Asked,
    held: &[HeldPeasant],
) -> Vec<usize> {
    if buildings[turn.building].storage.is_some() {
        return resolve_owner_shares_for(pops, buildings, turn.building)
            .expect("valid storage ownership")
            .into_iter()
            .enumerate()
            .filter_map(|(index, share)| (share > 0).then_some(index))
            .collect();
    }
    if buildings[turn.building].kind == "storehouse" {
        let mut eligible = vec![false; pops.len()];
        for prior in 0..turn.building {
            let shares =
                resolve_owner_shares_for(pops, buildings, prior).expect("valid opening ownership");
            for (item, share) in eligible.iter_mut().zip(shares) {
                *item |= share > 0;
            }
        }
        // Who is kept for a workshop will own it, so the household counts among its owners already (CK-821).
        for kept in held.iter().filter(|kept| kept.building < turn.building) {
            eligible[kept.giver_slot] |= is_craft_workshop(&buildings[kept.building].kind);
        }
        return eligible
            .into_iter()
            .enumerate()
            .filter_map(|(i, yes)| yes.then_some(i))
            .collect();
    }
    let kinds = match asked {
        Asked::Listed if !turn.job.asks_peasants_second() => &turn.job.pop_types[..],
        Asked::Listed | Asked::First => turn.job.pop_types.get(..1).unwrap_or_default(),
        Asked::Later => turn.job.later_kinds(),
    };
    kinds
        .iter()
        .flat_map(|kind| {
            pops.iter()
                .enumerate()
                .filter_map(move |(i, pop)| (pop.kind == *kind).then_some(i))
        })
        .collect()
}

fn opening_occupied(building: &BuildingState, job: &str, sex: population::Sex) -> u64 {
    building
        .employment
        .iter()
        .map(|entry| {
            entry.sex_jobs.get(job).map_or(0, |s| match sex {
                population::Sex::Woman => s.women,
                population::Sex::Man => s.men,
            })
        })
        .sum()
}

pub(super) fn opening_space(
    building: &BuildingState,
    turn: &OpeningTurn,
    sex: population::Sex,
) -> u64 {
    let max = turn.job.sex_max.as_ref().map_or(1000, |shares| match sex {
        population::Sex::Woman => shares.women,
        population::Sex::Man => shares.men,
    });
    population::sex_capacity(turn.places, max)
        .expect("validated sex maximum")
        .saturating_sub(opening_occupied(building, &turn.job.id, sex))
}

/// Take somebody of a sex from the household with the most of its people idle (CK-745).
fn take_idle(
    pops: &[PopState],
    available: &mut [SexCounts],
    eligible: &[usize],
    sex: population::Sex,
) -> usize {
    let index = most_idle(eligible.iter().map(|&pop| Idle {
        pop,
        kind: &pops[pop].kind,
        free: available[pop].of(sex),
        adults: pops[pop].cells.cell_count(sex, population::Stage::Adult),
    }))
    .expect("the sex chosen has somebody free");
    match sex {
        population::Sex::Woman => available[index].women -= 1,
        population::Sex::Man => available[index].men -= 1,
    }
    index
}

/// Release opening staff that cannot be anonymous after named characters are placed.
///
/// # Errors
/// Refuses missing jobs, inconsistent employment or arithmetic overflow.
pub fn reconcile_named_staff(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    named: &population::Population,
) -> Result<(), DataError> {
    let pop = place
        .pops
        .get(pop_index)
        .ok_or_else(|| missing_data("employment".into(), "pop missing"))?;
    let limits = [
        pop.cells.women.adults.checked_sub(named.women.adults),
        pop.cells.men.adults.checked_sub(named.men.adults),
    ];
    for (sex, limit) in [population::Sex::Woman, population::Sex::Man]
        .into_iter()
        .zip(limits)
    {
        let limit =
            limit.ok_or_else(|| missing_data("employment".into(), "named adults exceed cell"))?;
        let mut entries = Vec::new();
        let mut total = 0_u64;
        for (index, building) in place.buildings.iter().enumerate() {
            let entry = building
                .employment
                .get(pop_index)
                .ok_or_else(|| missing_data("employment".into(), "pop dimension missing"))?;
            if !entry.sex_totals_valid() {
                return Err(missing_data("employment".into(), "sex counts disagree"));
            }
            let def = rules
                .buildings
                .iter()
                .find(|d| d.id == building.kind)
                .ok_or_else(|| missing_data("employment".into(), "building missing"))?;
            for (order, pool) in building_job_pools(def, building)?.into_iter().enumerate() {
                let count = entry.sex_jobs.get(&pool.job.id).map_or(0, |s| match sex {
                    population::Sex::Woman => s.women,
                    population::Sex::Man => s.men,
                });
                total = total
                    .checked_add(count)
                    .ok_or_else(|| missing_data("employment".into(), "staff overflow"))?;
                entries.push((
                    building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                    index,
                    order,
                    pool.job.id,
                    count,
                ));
            }
        }
        entries.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
        let mut excess = total.saturating_sub(limit);
        for (_, index, _, id, count) in entries {
            let take = count.min(excess);
            if take == 0 {
                continue;
            }
            let entry = &mut place.buildings[index].employment[pop_index];
            if !entry.remove_sex_job(&id, sex, take) {
                return Err(missing_data("employment".into(), "staff removal failed"));
            }
            place.pops[pop_index].employment[index] = entry.clone();
            excess -= take;
            if excess == 0 {
                break;
            }
        }
    }
    Ok(())
}

pub(super) fn select_provisional_release(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    preferred: population::Sex,
) -> Result<Option<(usize, String, population::Sex)>, DataError> {
    let other = if preferred == population::Sex::Woman {
        population::Sex::Man
    } else {
        population::Sex::Woman
    };
    for sex in [preferred, other] {
        let mut choices = Vec::new();
        for (index, building) in place.buildings.iter().enumerate() {
            let entry = building
                .employment
                .get(pop_index)
                .ok_or_else(|| missing_data("employment".into(), "pop dimension missing"))?;
            let definition = rules
                .buildings
                .iter()
                .find(|d| d.id == building.kind)
                .ok_or_else(|| missing_data("employment".into(), "building missing"))?;
            for (order, pool) in building_job_pools(definition, building)?
                .into_iter()
                .enumerate()
            {
                let count = entry.sex_jobs.get(&pool.job.id).map_or(0, |s| match sex {
                    population::Sex::Woman => s.women,
                    population::Sex::Man => s.men,
                });
                let held = trade::held_job_counts(place, index, pop_index, &pool.job.id)?;
                let reserved = match sex {
                    population::Sex::Woman => held.women,
                    population::Sex::Man => held.men,
                };
                if count.checked_sub(reserved).ok_or_else(|| {
                    missing_data("employment".into(), "held workers exceed job sex count")
                })? > 0
                {
                    choices.push((
                        building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                        index,
                        order,
                        pool.job.id,
                    ));
                }
            }
        }
        if let Some((_, building, _, job)) = choices.into_iter().min() {
            return Ok(Some((building, job, sex)));
        }
    }
    Ok(None)
}

/// The women among the people whom a job without a target may take, in thousandths; none where there is nobody.
pub(super) fn women_share(raw: [u128; 2]) -> Option<u16> {
    let share = (raw[0] * 1000).checked_div(raw[0] + raw[1])?;
    Some(u16::try_from(share).expect("share at most 1000"))
}

/// Whom a job takes next in a pass of the opening's hiring, or nobody; the job's carry follows. `raw` counts the women and the men who
/// may take it and have no work, `space` how many more of each it may hold.
pub(super) fn call_next(
    turn: &mut OpeningTurn,
    pass: usize,
    raw: [u128; 2],
    space: [u64; 2],
) -> Option<population::Sex> {
    use population::Sex;
    let free = |sex| {
        let index = usize::from(sex == Sex::Man);
        raw[index].min(u128::from(space[index]))
    };
    let (share, may_swap) = if let Some(target) = &turn.job.sex_target {
        (target.women, pass == 1)
    } else {
        (women_share(raw)?, true)
    };
    let called = turn.carry.called(share).expect("validated share");
    let other = if called == Sex::Woman {
        Sex::Man
    } else {
        Sex::Woman
    };
    let selected = if free(called) > 0 {
        called
    } else if may_swap && free(other) > 0 {
        other
    } else {
        return None;
    };
    turn.carry.hired(share, selected);
    Some(selected)
}

/// The hiring of one place's start.
struct Hiring<'a> {
    pops: &'a mut [PopState],
    buildings: &'a mut [BuildingState],
    /// The grown people of each household who have no work and are kept for none.
    available: Vec<SexCounts>,
    turns: Vec<OpeningTurn>,
    /// The same jobs with a carry of their own, for the peasants kept for them.
    keeping: Vec<OpeningTurn>,
    /// How many peasants are kept for each job.
    kept: Vec<SexCounts>,
    held: Vec<HeldPeasant>,
}

impl Hiring<'_> {
    /// Whether peasants are kept for the job, who will be labourers in it.
    fn keeps_peasants(&self, at: usize) -> bool {
        let turn = &self.turns[at];
        is_workshop_or_camp(&self.buildings[turn.building].kind)
            && turn.job.newcomers_become() == Some("labourer")
    }

    /// Whether the job's labourers wait until the workshops and camps have theirs: the peasants' own work, and that of monks and nuns.
    fn labourers_come_late(&self, at: usize) -> bool {
        let turn = &self.turns[at];
        let kind = self.buildings[turn.building].kind.as_str();
        matches!(
            (kind, turn.job.id.as_str()),
            ("farm", "peasant_labour") | ("monastery", "monks") | ("nunnery", "nuns")
        )
    }

    /// Whether the job is that of a storehouse without any keeper beside a workshop with labourers. They own the workshop only since they
    /// were hired, after the storehouse had asked its owners.
    fn asks_for_a_keeper_again(&self, at: usize) -> bool {
        let (earlier, rest) = self.buildings.split_at(self.turns[at].building);
        let staffed = |building: &BuildingState| {
            let mut rows = building.employment.iter();
            rows.any(|entry| entry.workers > 0)
        };
        rest[0].kind == "storehouse"
            && !staffed(&rest[0])
            && earlier
                .iter()
                .any(|building| is_craft_workshop(&building.kind) && staffed(building))
    }

    /// Keep peasants without work for a job's places in a pass. They hold no place yet, and the job's own carry does not move.
    fn keep(&mut self, at: usize, pass: usize) {
        use population::Sex;
        let (turn, kept) = (&mut self.keeping[at], &mut self.kept[at]);
        if turn.sits_out(pass) {
            return;
        }
        let building = &self.buildings[turn.building];
        let peasants: Vec<usize> = (0..self.pops.len())
            .filter(|&slot| self.pops[slot].kind == "peasant")
            .collect();
        while kept.women + kept.men < turn.most(pass) {
            let raw = [Sex::Woman, Sex::Man].map(|sex| {
                let free = peasants.iter().map(|&slot| self.available[slot].of(sex));
                free.map(u128::from).sum()
            });
            let space = [Sex::Woman, Sex::Man]
                .map(|sex| opening_space(building, turn, sex).saturating_sub(kept.of(sex)));
            let Some(sex) = call_next(turn, pass, raw, space) else {
                break;
            };
            let giver_slot = take_idle(self.pops, &mut self.available, &peasants, sex);
            match sex {
                Sex::Woman => kept.women += 1,
                Sex::Man => kept.men += 1,
            }
            self.held.push(HeldPeasant {
                building: turn.building,
                job: turn.job.id.clone(),
                giver_slot,
                sex,
            });
        }
    }

    /// Fill a job's places in a pass, but for those that peasants are kept for.
    fn hire(&mut self, at: usize, pass: usize, asked: Asked) {
        use population::Sex;
        let (turn, kept) = (&mut self.turns[at], &self.kept[at]);
        if turn.sits_out(pass) {
            return;
        }
        let eligible = opening_eligible(self.pops, self.buildings, turn, asked, &self.held);
        loop {
            let building = &mut self.buildings[turn.building];
            let filled: u64 = building
                .employment
                .iter()
                .map(|e| e.jobs.get(&turn.job.id).copied().unwrap_or(0))
                .sum();
            if filled + kept.women + kept.men >= turn.most(pass) {
                break;
            }
            let space = [Sex::Woman, Sex::Man]
                .map(|sex| opening_space(building, turn, sex).saturating_sub(kept.of(sex)));
            // Without a target the sex is drawn among the first kind that has somebody for the job, not among all (CK-818).
            let first = eligible.iter().find(|&&i| {
                let free = [self.available[i].women, self.available[i].men];
                free.iter()
                    .zip(&space)
                    .any(|(&free, &room)| free.min(room) > 0)
            });
            let first = first
                .filter(|_| turn.job.is_mixed() && turn.job.sex_target.is_none())
                .map(|&i| &self.pops[i].kind);
            let raw = [Sex::Woman, Sex::Man].map(|sex| {
                eligible
                    .iter()
                    .filter(|&&i| first.is_none_or(|kind| self.pops[i].kind == *kind))
                    .map(|&i| u128::from(self.available[i].of(sex)))
                    .sum()
            });
            let Some(sex) = call_next(turn, pass.min(1), raw, space) else {
                break;
            };
            let slot = take_idle(self.pops, &mut self.available, &eligible, sex);
            let entry = &mut building.employment[slot];
            assert!(
                entry.add_sex_job(&turn.job.id, sex, 1),
                "opening employment overflow"
            );
            self.pops[slot].employment[turn.building] = entry.clone();
            building.abandoned = false;
        }
    }
}

/// The start's hiring in a place. Estates, houses and farms hire first, and at the same time the peasants for workshops and camps are
/// kept, whom it returns in the order they were chosen. Then the labourers left come to the workshops and camps, to the storehouses of
/// those who work there that have no keeper, to the work of peasants, monks and nuns, and last to a camp's places above its fuel hands (CK-821).
pub(super) fn fill_starting_employment(
    rules: &Rules,
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
) -> Vec<HeldPeasant> {
    for pop in pops.iter_mut() {
        pop.employment = vec![Employment::default(); buildings.len()];
    }
    for building in buildings.iter_mut() {
        building.employment = vec![Employment::default(); pops.len()];
        building.hire_carries.clear();
    }
    let available: Vec<SexCounts> = pops
        .iter()
        .map(|p| SexCounts {
            women: p.cells.women.adults,
            men: p.cells.men.adults,
        })
        .collect();
    let order = (0..buildings.len())
        .filter(|&i| buildings[i].kind == "demesne")
        .chain((0..buildings.len()).filter(|&i| buildings[i].kind != "demesne"));
    let mut turns = Vec::new();
    for building in order {
        let state = &buildings[building];
        let def = rules
            .buildings
            .iter()
            .find(|d| d.id == state.kind)
            .expect("validated building");
        let mut pools = building_job_pools(def, state).expect("validated job pools");
        // After the managers, the jobs women may hold least come first, so that men are not hired away from them (CK-704).
        pools.sort_by_key(|pool| {
            let women = pool.job.sex_max.as_ref().map_or(1000, |most| most.women);
            (!pool.job.manager, women)
        });
        for pool in pools {
            turns.push(OpeningTurn {
                building,
                fuel_hands: state.fuel_hands.get(&pool.job.id).copied(),
                job: pool.job,
                places: pool.places,
                carry: population::HireCarry::default(),
            });
        }
    }
    let mut hiring = Hiring {
        pops,
        buildings,
        available,
        keeping: turns.clone(),
        kept: vec![SexCounts::default(); turns.len()],
        turns,
        held: Vec::new(),
    };
    let jobs = 0..hiring.turns.len();
    for pass in 0..2 {
        for at in jobs.clone() {
            if hiring.keeps_peasants(at) {
                hiring.keep(at, pass);
            } else if hiring.labourers_come_late(at) {
                hiring.hire(at, pass, Asked::First);
            } else {
                hiring.hire(at, pass, Asked::Listed);
            }
        }
    }
    for pass in 0..2 {
        for at in jobs.clone() {
            if hiring.keeps_peasants(at) {
                hiring.hire(at, pass, Asked::Listed);
            }
        }
    }
    for at in jobs.clone() {
        if hiring.asks_for_a_keeper_again(at) {
            hiring.hire(at, 1, Asked::Listed);
        }
    }
    for pass in 0..2 {
        for at in jobs.clone() {
            if hiring.labourers_come_late(at) {
                hiring.hire(at, pass, Asked::Later);
            }
        }
    }
    for at in jobs {
        hiring.hire(at, 2, Asked::Listed);
    }
    let Hiring {
        buildings,
        turns,
        held,
        ..
    } = hiring;
    for turn in turns {
        buildings[turn.building]
            .hire_carries
            .insert(turn.job.id, turn.carry);
    }
    held
}
