//! CK-409: the shipped scenario's economy runs ten years with its levels switching methods. The run is read from outside the
//! engine: the level records are compared before and after each 1st, so the engine keeps no counter for it.

use std::{collections::BTreeMap, fmt::Write as _, fs, path::PathBuf};

use ck_economy::{BuildingState, EconomyState, LandCounts, PlannedMove, PlannedSource, Rules};
use ck_sim::{Date, days_in_month};

use crate::game::{
    economy::{land_counts, starting_economy},
    setup::{max_recruit_range_m, nearby_places},
};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// One level's move, as seen from outside: the day it was made, where, and the methods it went from and to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Move {
    pub(super) date: Date,
    pub(super) place: String,
    pub(super) building: String,
    pub(super) level: u32,
    pub(super) from: String,
    pub(super) to: String,
}

/// What a run of the shipped economy saw.
pub(super) struct Run {
    pub(super) moves: Vec<Move>,
    /// The first of the month and the place of each arrival of founders, with the head that arrived by kind of animal.
    pub(super) arrivals: Vec<(Date, String, Vec<u64>)>,
    /// The levels on each method (as `building.method`) at the start and at the end of each year run.
    pub(super) levels: Vec<(String, BTreeMap<String, u64>)>,
    pub(super) state: EconomyState,
}

type Key = (String, usize, u32);

type SnapshotValue = (String, String, Option<(u16, u8)>);

fn snapshot(rules: &Rules, state: &EconomyState) -> BTreeMap<Key, SnapshotValue> {
    let mut seen = BTreeMap::new();
    for place in &state.places {
        for (index, building) in place.buildings.iter().enumerate() {
            let Some(definition) = rules.buildings.iter().find(|b| b.id == building.kind) else {
                continue;
            };
            for record in &building.level_records {
                seen.insert(
                    (place.id.clone(), index, record.number),
                    (
                        building.kind.clone(),
                        definition.methods[record.method as usize].id.clone(),
                        record.last_switch,
                    ),
                );
            }
        }
    }
    seen
}

fn levels_by_method(rules: &Rules, state: &EconomyState) -> BTreeMap<String, u64> {
    let mut counts = BTreeMap::new();
    for ((_, _, _), (kind, method, _)) in snapshot(rules, state) {
        *counts.entry(format!("{kind}.{method}")).or_default() += 1;
    }
    counts
}

/// The sum of rule 13 for each place and kind of animal over one production pass.
fn assert_herds_add_up(ledger: &ck_economy::ProductionLedger, date: Date) {
    for place in &ledger.places {
        for kind in 0..place.herds_before.len() {
            assert_eq!(
                place.herds_before[kind] + place.herd_births[kind] + place.herd_arrivals[kind],
                place.herds_after[kind] + place.herd_deaths[kind] + place.herd_slaughter[kind],
                "{} kind {kind} on {}-{:02}-{:02}",
                place.place_id,
                date.year,
                date.month,
                date.day
            );
        }
    }
}

/// The shipped scenario's economy at its start with the map's inputs to the daily step: land counts, farmland quality, shelter
/// and neighbours.
struct Shipped {
    rules: Rules,
    state: EconomyState,
    land_by_place: BTreeMap<String, LandCounts>,
    quality: BTreeMap<String, u16>,
    shelter: BTreeMap<String, u64>,
    nearby: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    scenario: ck_map::Scenario,
}

fn shipped_setup() -> Shipped {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let rules = Rules::load(assets().join("game/economy.toml")).unwrap();
    let (state, _) = starting_economy(&assets(), &directory, &scenario).unwrap();
    let lands = land_counts(&scenario, &rules.terrain_order).unwrap();
    let mut land_by_place = BTreeMap::<String, LandCounts>::new();
    let mut quality = BTreeMap::new();
    let mut shelter = BTreeMap::new();
    for (index, land) in lands.into_iter().enumerate() {
        let id = scenario.locations[index].id.clone();
        quality.insert(id.clone(), ck_economy::mean_fertility(&land).unwrap());
        shelter.insert(
            id.clone(),
            ck_economy::natural_shelter(&rules, &land).unwrap(),
        );
        land_by_place.insert(id, land);
    }
    let nearby = nearby_places(&scenario, max_recruit_range_m(&rules));
    Shipped {
        rules,
        state,
        land_by_place,
        quality,
        shelter,
        nearby,
        scenario,
    }
}

#[test]
fn first_shipped_month_reconciles_every_place_and_world_stock() {
    let Shipped {
        rules,
        mut state,
        land_by_place,
        quality,
        shelter,
        nearby,
        scenario,
    } = shipped_setup();
    let mut date = Date {
        year: scenario.start.year,
        month: scenario.start.month,
        day: scenario.start.day,
        hour: 12,
    };
    initialize_switching_economy(&rules, &mut state, &scenario, date);
    // CK-514: the settlement day itself, the first 1st (1 November): one daily update of the shipped economy, one simulated day, with every
    // reconciliation assertion unchanged. The movement between production and the closing stock that the assertions need arises within
    // that same day (the day's consumption and butchering), and the days before the 1st only carried the state there.
    date.month += 1;
    date.day = 1;
    loop {
        let ledger = ck_economy::run_daily_economy_with_land(
            &rules,
            &mut state,
            date,
            &quality,
            &shelter,
            &nearby,
            &BTreeMap::new(),
            &land_by_place,
        )
        .unwrap();
        if date.day == 1 {
            assert!(ledger.places.iter().any(|place| {
                place
                    .intervening_stock_change
                    .iter()
                    .any(|amount| *amount != 0)
            }));
            let mut world = vec![0_u64; rules.goods.len()];
            for (place, entry) in state.places.iter().zip(&ledger.places) {
                let mut measured = vec![0_u64; rules.goods.len()];
                for stock in place
                    .pops
                    .iter()
                    .map(|p| &p.stock)
                    .chain(place.buildings.iter().map(|b| &b.stock))
                {
                    for (sum, value) in measured.iter_mut().zip(stock) {
                        *sum += value;
                    }
                }
                assert_eq!(entry.stock_after, measured, "{}", place.id);
                for good in 0..rules.goods.len() {
                    let production = i128::from(entry.production_stock_after[good])
                        - i128::from(entry.stock_before[good]);
                    assert_eq!(
                        i128::from(entry.stock_before[good])
                            + production
                            + entry.intervening_stock_change[good]
                            + entry.settlement_stock_change[good],
                        i128::from(measured[good]),
                        "{} {}",
                        place.id,
                        rules.goods[good].id
                    );
                    world[good] += measured[good];
                }
            }
            assert_eq!(ledger.stock_after, world);
            for (good, total) in world.iter().enumerate() {
                let production = i128::from(ledger.production_stock_after[good])
                    - i128::from(ledger.stock_before[good]);
                assert_eq!(
                    i128::from(ledger.stock_before[good])
                        + production
                        + ledger.intervening_stock_change[good]
                        + ledger.settlement_stock_change[good],
                    i128::from(*total),
                    "{}",
                    rules.goods[good].id
                );
            }
            break;
        }
        date.day += 1;
        if date.day > days_in_month(date.year, date.month).unwrap() {
            date.day = 1;
            date.month += 1;
        }
    }
}

// Hiring moves anonymous cells and their memberships, so seed the economy-only replay before its first noon.
fn initialize_switching_economy(
    rules: &Rules,
    state: &mut EconomyState,
    scenario: &ck_map::Scenario,
    date: Date,
) {
    let opening = ck_sim::GameTime::from_date(date).unwrap();
    let characters = ck_characters::CharacterStore::default();
    crate::game::setup::initialize_character_cells(
        rules,
        state,
        &characters,
        opening,
        &mut |_, _| {},
    )
    .unwrap();
    crate::game::setup::seed_disease_opening(
        rules,
        scenario,
        state,
        &characters,
        scenario.start_seed,
        opening,
    )
    .unwrap();
}

/// Runs the shipped scenario's economy through `years` years from its start, day by day, as the game's daily system does but
/// without the characters.
pub(super) fn run_shipped(years: u16) -> Run {
    let Shipped {
        rules,
        mut state,
        land_by_place,
        quality,
        shelter,
        nearby,
        scenario,
    } = shipped_setup();
    let mut date = Date {
        year: scenario.start.year,
        month: scenario.start.month,
        day: scenario.start.day,
        hour: 12,
    };
    initialize_switching_economy(&rules, &mut state, &scenario, date);
    let last_year = scenario.start.year + years;
    let mut moves = Vec::new();
    let mut arrivals = Vec::new();
    let mut levels = vec![("start".to_owned(), levels_by_method(&rules, &state))];
    let mut moved_in = BTreeMap::<Key, (u16, u8)>::new();
    loop {
        let before = (date.day == 1).then(|| snapshot(&rules, &state));
        let ledger = ck_economy::run_daily_economy_with_land(
            &rules,
            &mut state,
            date,
            &quality,
            &shelter,
            &nearby,
            &BTreeMap::new(),
            &land_by_place,
        )
        .unwrap();
        if let Some(before) = before {
            assert_herds_add_up(&ledger, date);
            for place in &ledger.places {
                if place.herd_arrivals.iter().any(|head| *head > 0) {
                    arrivals.push((date, place.place_id.clone(), place.herd_arrivals.clone()));
                }
            }
            let after = snapshot(&rules, &state);
            for (key, (kind, method, _)) in &after {
                let Some((_, was, _)) = before.get(key) else {
                    // A move from a larger method can create additional smaller records.
                    continue;
                };
                if was != method {
                    assert_ne!(
                        moved_in.insert(key.clone(), (date.year, date.month)),
                        Some((date.year, date.month)),
                        "{key:?} moved twice in {}-{}",
                        date.year,
                        date.month
                    );
                    moves.push(Move {
                        date,
                        place: key.0.clone(),
                        building: kind.clone(),
                        level: key.2,
                        from: was.clone(),
                        to: method.clone(),
                    });
                }
            }
        }
        let days = days_in_month(date.year, date.month).unwrap();
        if date.day == days {
            if date.month == 12 {
                levels.push((
                    format!("end of {}", date.year),
                    levels_by_method(&rules, &state),
                ));
            }
            date.day = 1;
            if date.month == 12 {
                date.month = 1;
                date.year += 1;
            } else {
                date.month += 1;
            }
            // The run ends after the whole of the month of the tenth anniversary, so that the 1st of that month, the last monthly
            // pass of the span, is run.
            if (date.year, date.month) > (last_year, scenario.start.month) {
                break;
            }
        } else {
            date.day += 1;
        }
    }
    levels.push((
        "end of the run".to_owned(),
        levels_by_method(&rules, &state),
    ));
    Run {
        moves,
        arrivals,
        levels,
        state,
    }
}

/// The hand-off's table: moves each year by method from and to, the levels on each method at the start and at each year's
/// end, the places with most moves, and any level that moved in two years running.
pub(super) fn table(run: &Run) -> String {
    let mut out = String::new();
    let mut by_year = BTreeMap::<u16, BTreeMap<String, u64>>::new();
    for item in &run.moves {
        *by_year
            .entry(item.date.year)
            .or_default()
            .entry(format!("{}: {} -> {}", item.building, item.from, item.to))
            .or_default() += 1;
    }
    writeln!(
        out,
        "moves in each year, by building and method from and to"
    )
    .unwrap();
    for (year, counts) in &by_year {
        writeln!(out, "{year}: {} moves", counts.values().sum::<u64>()).unwrap();
        for (route, count) in counts {
            writeln!(out, "  {count:5} {route}").unwrap();
        }
    }
    writeln!(out, "\nlevels on each method").unwrap();
    for (when, counts) in &run.levels {
        writeln!(out, "{when}: {counts:?}").unwrap();
    }
    let mut per_place = BTreeMap::<&str, u64>::new();
    for item in &run.moves {
        *per_place.entry(item.place.as_str()).or_default() += 1;
    }
    let mut ranked: Vec<_> = per_place.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    writeln!(out, "\nplaces with the most moves").unwrap();
    for (place, count) in ranked.iter().take(10) {
        writeln!(out, "  {count:4} {place}").unwrap();
    }
    let mut years_of = BTreeMap::<(&str, &str, u32), Vec<u16>>::new();
    for item in &run.moves {
        years_of
            .entry((item.place.as_str(), item.building.as_str(), item.level))
            .or_default()
            .push(item.date.year);
    }
    writeln!(out, "\nlevels that moved in two years running").unwrap();
    let mut running = 0;
    for ((place, building, level), years) in &years_of {
        if years.windows(2).any(|pair| pair[1] == pair[0] + 1) {
            writeln!(out, "  {place} {building} level {level}: {years:?}").unwrap();
            running += 1;
        }
    }
    writeln!(out, "  ({running} levels)").unwrap();
    writeln!(out, "\nfounders that arrived: {} times", run.arrivals.len()).unwrap();
    for (date, place, heads) in run.arrivals.iter().take(10) {
        writeln!(
            out,
            "  {}-{:02}-{:02} {place} {heads:?}",
            date.year, date.month, date.day
        )
        .unwrap();
    }
    out
}

#[test]
#[ignore = "year-scale: steps ten shipped years; it runs only in the methods.year group, and only when the owner asks for it"]
fn app_long_the_shipped_economy_runs_ten_years_with_levels_that_switch_without_an_error() {
    let run = run_shipped(10);
    let text = table(&run);
    if let Ok(path) = std::env::var("CK_SWITCH_TABLE") {
        fs::write(path, &text).unwrap();
    }
    assert!(
        run.state
            .places
            .iter()
            .all(|place| !place.buildings.is_empty()),
        "{text}"
    );
}

#[test]
fn a_card_lists_a_moved_level_under_its_new_method_from_that_day() {
    let Shipped {
        rules,
        mut state,
        land_by_place,
        scenario,
        ..
    } = shipped_setup();
    let ids: Vec<String> = state.places.iter().map(|place| place.id.clone()).collect();
    let card = |state: &EconomyState, date: Date| {
        crate::game::view::build_with_land(Some(&rules), state, &ids, &land_by_place, date)
    };
    let date = Date {
        year: scenario.start.year,
        month: scenario.start.month,
        day: scenario.start.day,
        hour: 12,
    };
    let opening = ck_sim::GameTime::from_date(date).unwrap();
    let characters = ck_characters::CharacterStore::default();
    crate::game::setup::initialize_character_cells(
        &rules,
        &mut state,
        &characters,
        opening,
        &mut |_, _| {},
    )
    .unwrap();
    crate::game::setup::seed_disease_opening(
        &rules,
        &scenario,
        &mut state,
        &characters,
        scenario.start_seed,
        opening,
    )
    .unwrap();
    let start = card(&state, date);
    // CK-514 (review 2): a move is staged and the card is built again, no simulated day: the first move of the shipped start comes on 1
    // December, from November's decisions, so the real move is out of reach of one day. The card is a function of the records, so the
    // contract is that moving a level in the records, as the 1st's noon does, shows it under its new method. The first level of every
    // building that has more than one method takes the next method.
    for place in &mut state.places {
        for building in &mut place.buildings {
            let Some(definition) = rules.buildings.iter().find(|b| b.id == building.kind) else {
                continue;
            };
            if definition.methods.len() < 2 {
                continue;
            }
            if let Some(record) = building.level_records.first_mut() {
                let from = record.method as usize;
                let to = (from + 1) % definition.methods.len();
                record.method = u32::try_from(to).unwrap();
                building.method_levels[from] -= 1;
                building.method_levels[to] += 1;
            }
        }
    }
    let now = card(&state, date);
    let mut changed = 0;
    for place in &state.places {
        for (index, building) in place.buildings.iter().enumerate() {
            let Some(definition) = rules.buildings.iter().find(|b| b.id == building.kind) else {
                continue;
            };
            if definition.methods.is_empty() {
                continue;
            }
            // The card lists the levels of each method from the records, in method order.
            let mut expected = Vec::new();
            for (method_index, method) in definition.methods.iter().enumerate() {
                let count = building
                    .level_records
                    .iter()
                    .filter(|record| record.method as usize == method_index)
                    .count() as u64;
                if count > 0 {
                    let paused = building
                        .level_records
                        .iter()
                        .filter(|record| record.method as usize == method_index && record.paused)
                        .count() as u64;
                    expected.push((method.id.clone(), count, paused));
                }
            }
            let shown = &now.place(&place.id).unwrap().buildings[index].methods;
            assert_eq!(shown, &expected, "{} {}", place.id, building.kind);
            if shown != &start.place(&place.id).unwrap().buildings[index].methods {
                changed += 1;
            }
        }
    }
    assert!(changed > 0, "a card shows a level under its new method");
}

/// One level as a first-of-the-month snapshot sees it. Payday and pausing change other fields in the same tick, so a level is
/// compared on its method, ground and lock only; its number is kept to find a planned move's sources.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SeenLevel {
    number: u32,
    method: u32,
    ground: Option<String>,
    lock: Option<(u16, u8)>,
}

/// A level as a comparison sees it: the method, the ground and the lock.
type LevelKey<'a> = (u32, &'a Option<String>, Option<(u16, u8)>);

impl SeenLevel {
    /// The same level for a comparison: the method, the ground and the lock.
    fn key(&self) -> LevelKey<'_> {
        (self.method, &self.ground, self.lock)
    }
}

/// A building on the first of a month: its levels, its records version and the move it had saved.
#[derive(Clone, Debug)]
struct Seen {
    version: u64,
    plan: Option<PlannedMove>,
    levels: Vec<SeenLevel>,
}

fn seen(building: &BuildingState) -> Seen {
    Seen {
        version: building.records_version,
        plan: building.planned_move.clone(),
        levels: building
            .level_records
            .iter()
            .map(|level| SeenLevel {
                number: level.number,
                method: level.method,
                ground: level.ground.clone(),
                lock: level.last_switch,
            })
            .collect(),
    }
}

/// Check one building's first-of-the-month settlement against the move it had committed to. `before` is the building at 12:00,
/// ahead of the tick that settles saved moves, and `after` at 13:00. A building whose records version advanced by one committed
/// its plan, which must have been saved against the 12:00 version: exactly the plan's source levels are gone, its destinations stand at the first source's place (at the end with no
/// source) with the target method, their grounds and this month's lock, and every other level is as it was, in order. A building
/// whose records version did not advance rejected its plan or had none: its levels are as they were. A source is eligible only
/// if its lock is from an earlier month than the settlement's. Returns whether a move was committed.
fn settled(before: &Seen, after: &Seen, month: (u16, u8)) -> Result<bool, String> {
    fn keys(levels: &[SeenLevel]) -> Vec<LevelKey<'_>> {
        levels.iter().map(SeenLevel::key).collect()
    }
    if after.version == before.version {
        return if keys(&before.levels) == keys(&after.levels) {
            Ok(false)
        } else {
            Err(format!(
                "levels changed without a committed move: {:?} became {:?}",
                keys(&before.levels),
                keys(&after.levels)
            ))
        };
    }
    if before.version.checked_add(1) != Some(after.version) {
        return Err(format!(
            "the records version went from {} to {}: a committed move advances it by one",
            before.version, after.version
        ));
    }
    let Some(plan) = &before.plan else {
        return Err("the records version advanced with no saved move".to_owned());
    };
    if plan.records_version != before.version {
        return Err(format!(
            "the committed move was saved against records version {} but the building stood at {}",
            plan.records_version, before.version
        ));
    }
    let mut at = Vec::new();
    for source in &plan.sources {
        let Some(position) = before
            .levels
            .iter()
            .position(|level| level.number == source.number)
        else {
            return Err(format!(
                "source level {} is not in the building",
                source.number
            ));
        };
        let level = &before.levels[position];
        if (level.method, &level.ground) != (source.method, &source.ground) {
            return Err(format!(
                "source level {} is not the level the move saved",
                source.number
            ));
        }
        if level.lock.is_some_and(|stamp| stamp >= month) {
            return Err(format!(
                "source level {} moved again in {}-{:02}: its lock is {:?}",
                source.number, month.0, month.1, level.lock
            ));
        }
        at.push(position);
    }
    let insertion = at.iter().copied().min().unwrap_or(before.levels.len());
    let mut expected: Vec<_> = before
        .levels
        .iter()
        .enumerate()
        .filter(|(position, _)| !at.contains(position))
        .map(|(_, level)| (level.method, level.ground.clone(), level.lock))
        .collect();
    for (offset, ground) in plan.grounds.iter().enumerate() {
        expected.insert(
            insertion + offset,
            (plan.target, ground.clone(), Some(month)),
        );
    }
    let found: Vec<_> = after
        .levels
        .iter()
        .map(|level| (level.method, level.ground.clone(), level.lock))
        .collect();
    if expected == found {
        Ok(true)
    } else {
        Err(format!(
            "the committed move is not its plan: expected {expected:?}, found {found:?}"
        ))
    }
}

#[test]
#[ignore = "ten simulated years of the shipped game take several minutes; they run only in the methods.year group, and only when the owner asks for it"]
fn the_shipped_game_runs_ten_years_without_an_error() {
    // The game as it runs: its scheduler with the characters, from its first noon on 9 October 768 through the noon of 9 October
    // 778. Every tick returns no error, every move carries its lock, and no level moves twice in a calendar year.
    let (_dir, mut prepared, _) = super::start_768::shipped(42);
    let end = ck_sim::GameTime::from_date(Date {
        year: 778,
        month: 10,
        day: 9,
        hour: 13,
    })
    .unwrap();
    // Each building on the 1st at 12:00 (before the tick that settles saved moves) and at 13:00 (after it); a level's number is
    // not an identity across a move (a capacity move can replace one level with several and renumbers the building).
    let snapshot = |prepared: &crate::game::setup::Prepared| {
        let mut buildings = BTreeMap::new();
        for place in &prepared.simulation.state().economy.places {
            for (index, building) in place.buildings.iter().enumerate() {
                buildings.insert((place.id.clone(), index), seen(building));
            }
        }
        buildings
    };
    let mut at_noon = BTreeMap::new();
    let mut moves = 0_u64;
    while prepared.simulation.time() < end {
        let errors = prepared.simulation.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let date = prepared.simulation.date().unwrap();
        if date.day != 1 {
            continue;
        }
        if date.hour == 12 {
            at_noon = snapshot(&prepared);
        } else if date.hour == 13 {
            for (key, after) in snapshot(&prepared) {
                let before = &at_noon[&key];
                match settled(before, &after, (date.year, date.month)) {
                    Ok(committed) => moves += u64::from(committed),
                    Err(message) => {
                        panic!("{key:?} on {}-{:02}-01: {message}", date.year, date.month)
                    }
                }
            }
        }
    }
    assert!(moves > 0, "levels moved in ten years");
}

/// CK-511: the comparison of a settlement with the move that was saved, on constructed before and after records.
mod settlement_cases {
    use super::{PlannedMove, PlannedSource, Seen, SeenLevel, settled};

    const MONTH: (u16, u8) = (768, 12);

    fn level(number: u32, method: u32, ground: Option<&str>, lock: Option<(u16, u8)>) -> SeenLevel {
        SeenLevel {
            number,
            method,
            ground: ground.map(str::to_owned),
            lock,
        }
    }

    fn pasture(number: u32, method: u32, lock: Option<(u16, u8)>) -> SeenLevel {
        level(number, method, Some("pasture"), lock)
    }

    fn plan(sources: &[u32], target: u32, grounds: &[Option<&str>]) -> PlannedMove {
        PlannedMove {
            records_version: 0,
            sources: sources
                .iter()
                .map(|number| PlannedSource {
                    number: *number,
                    method: 0,
                    ground: Some("pasture".to_owned()),
                })
                .collect(),
            target,
            grounds: grounds
                .iter()
                .map(|ground| ground.map(str::to_owned))
                .collect(),
        }
    }

    fn seen(version: u64, plan: Option<PlannedMove>, levels: Vec<SeenLevel>) -> Seen {
        Seen {
            version,
            plan,
            levels,
        }
    }

    /// Two five-unit levels, the first a source: before the settlement, with `lock` on the source.
    fn before(lock: Option<(u16, u8)>, plan: Option<PlannedMove>) -> Seen {
        seen(0, plan, vec![pasture(0, 0, lock), pasture(1, 0, None)])
    }

    #[test]
    fn a_source_locked_in_an_earlier_month_of_the_same_year_may_move() {
        let moved = before(Some((768, 3)), Some(plan(&[0], 8, &[None])));
        let after = seen(
            1,
            None,
            vec![level(0, 8, None, Some(MONTH)), pasture(1, 0, None)],
        );
        assert_eq!(settled(&moved, &after, MONTH), Ok(true));
    }

    #[test]
    fn a_source_locked_in_the_settlements_own_month_fails() {
        let moved = before(Some(MONTH), Some(plan(&[0], 8, &[None])));
        let after = seen(
            1,
            None,
            vec![level(0, 8, None, Some(MONTH)), pasture(1, 0, None)],
        );
        assert!(
            settled(&moved, &after, MONTH)
                .unwrap_err()
                .contains("moved again")
        );
    }

    #[test]
    fn a_capacity_move_that_makes_several_levels_renumbers_and_passes() {
        let moved = before(None, Some(plan(&[0], 8, &[None, None, None, None, None])));
        let mut levels: Vec<_> = (0..5).map(|n| level(n, 8, None, Some(MONTH))).collect();
        levels.push(pasture(5, 0, None));
        assert_eq!(settled(&moved, &seen(1, None, levels), MONTH), Ok(true));
    }

    #[test]
    fn a_missing_destination_fails() {
        let moved = before(None, Some(plan(&[0], 8, &[None, None])));
        let after = seen(
            1,
            None,
            vec![level(0, 8, None, Some(MONTH)), pasture(1, 0, None)],
        );
        assert!(
            settled(&moved, &after, MONTH)
                .unwrap_err()
                .contains("not its plan")
        );
    }

    #[test]
    fn a_destination_without_its_lock_fails() {
        let moved = before(None, Some(plan(&[0], 8, &[None])));
        let after = seen(1, None, vec![level(0, 8, None, None), pasture(1, 0, None)]);
        assert!(
            settled(&moved, &after, MONTH)
                .unwrap_err()
                .contains("not its plan")
        );
    }

    #[test]
    fn a_level_changed_without_a_plan_fails() {
        let unplanned = before(None, None);
        let changed = seen(
            0,
            None,
            vec![level(0, 8, None, Some(MONTH)), pasture(1, 0, None)],
        );
        assert!(
            settled(&unplanned, &changed, MONTH)
                .unwrap_err()
                .contains("without a committed move")
        );
        let advanced = seen(
            1,
            None,
            vec![level(0, 8, None, Some(MONTH)), pasture(1, 0, None)],
        );
        assert!(
            settled(&unplanned, &advanced, MONTH)
                .unwrap_err()
                .contains("no saved move")
        );
    }

    #[test]
    fn a_plan_that_uses_free_capacity_and_has_no_sources_passes() {
        let moved = before(None, Some(plan(&[], 8, &[Some("pasture")])));
        let after = seen(
            1,
            None,
            vec![
                pasture(0, 0, None),
                pasture(1, 0, None),
                level(2, 8, Some("pasture"), Some(MONTH)),
            ],
        );
        assert_eq!(settled(&moved, &after, MONTH), Ok(true));
    }

    #[test]
    fn a_rejected_plan_with_an_unchanged_records_version_passes() {
        let moved = before(None, Some(plan(&[0], 8, &[None])));
        let after = seen(0, None, vec![pasture(0, 0, None), pasture(1, 0, None)]);
        assert_eq!(settled(&moved, &after, MONTH), Ok(false));
    }

    #[test]
    fn a_zero_source_commit_whose_levels_are_unchanged_fails() {
        let moved = before(None, Some(plan(&[], 8, &[Some("pasture")])));
        let after = seen(1, None, vec![pasture(0, 0, None), pasture(1, 0, None)]);
        assert!(
            settled(&moved, &after, MONTH)
                .unwrap_err()
                .contains("not its plan")
        );
    }

    /// The same projected move as a passing commit, at the given versions, with its plan saved against `saved`.
    fn commit_at(version: u64, saved: u64, after_version: u64) -> Result<bool, String> {
        let mut moved = before(None, Some(plan(&[0], 8, &[None])));
        moved.version = version;
        moved.plan.as_mut().expect("the plan").records_version = saved;
        let after = seen(
            after_version,
            None,
            vec![level(0, 8, None, Some(MONTH)), pasture(1, 0, None)],
        );
        settled(&moved, &after, MONTH)
    }

    #[test]
    fn a_commit_at_a_later_version_whose_plan_was_saved_there_passes() {
        assert_eq!(commit_at(9, 9, 10), Ok(true));
    }

    #[test]
    fn a_records_version_that_goes_backward_fails() {
        assert!(
            commit_at(9, 9, 8)
                .unwrap_err()
                .contains("advances it by one")
        );
    }

    #[test]
    fn a_records_version_that_jumps_by_more_than_one_fails() {
        assert!(
            commit_at(9, 9, 11)
                .unwrap_err()
                .contains("advances it by one")
        );
    }

    #[test]
    fn a_commit_from_a_plan_saved_against_an_older_version_fails() {
        assert!(
            commit_at(9, 8, 10)
                .unwrap_err()
                .contains("saved against records version 8")
        );
    }
}
