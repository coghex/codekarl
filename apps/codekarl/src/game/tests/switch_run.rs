//! CK-409: the shipped scenario's economy runs ten years with its levels switching methods. The run is read from outside the
//! engine: the level records are compared before and after each 1st, so the engine keeps no counter for it.

use std::{collections::BTreeMap, fmt::Write as _, fs, path::PathBuf};

use ck_economy::{BuildingState, EconomyState, LandCounts, PlannedMove, PlannedSource, Rules};
use ck_sim::{Date, days_in_month};

use crate::game::{
    economy::land_counts,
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
                place.herds_after[kind]
                    + place.herd_deaths[kind]
                    + place.herd_starved[kind]
                    + place.herd_slaughter[kind],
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
    quality: BTreeMap<String, ck_economy::FarmlandQuality>,
    shelter: BTreeMap<String, u64>,
    nearby: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    scenario: ck_map::Scenario,
}

fn shipped_setup() -> Shipped {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let rules = Rules::load(assets().join("game/economy.toml")).unwrap();
    let (state, _) = crate::testing::shared_shipped_economy(0);
    let lands = land_counts(&scenario, &rules).unwrap();
    let mut land_by_place = BTreeMap::<String, LandCounts>::new();
    let mut quality = BTreeMap::new();
    let mut shelter = BTreeMap::new();
    for (index, land) in lands.into_iter().enumerate() {
        let id = scenario.locations[index].id.clone();
        quality.insert(id.clone(), ck_economy::FarmlandQuality::of(&land).unwrap());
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
    assert!(ledger.places.iter().any(|place| {
        place
            .intervening_stock_change
            .iter()
            .any(|amount| *amount != 0)
    }));
    let mut world = vec![0_u64; rules.goods.len()];
    assert_eq!(ledger.supper_segments.len(), state.places.len() * 4);
    for ((place, entry), evening) in state
        .places
        .iter()
        .zip(&ledger.places)
        .zip(ledger.supper_segments.chunks_exact(4))
    {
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
        assert_eq!(evening[0].opening, entry.stock_after, "{}", place.id);
        assert_eq!(evening[0].closing, evening[1].opening, "{}", place.id);
        assert_eq!(evening[1].closing, evening[2].opening, "{}", place.id);
        assert_eq!(evening[2].closing, evening[3].opening, "{}", place.id);
        assert_eq!(evening[3].closing, measured, "{}", place.id);
        assert!(
            evening
                .iter()
                .all(ck_economy::daily_ledger::Segment::reconciles)
        );
        for (good, total) in world.iter_mut().enumerate() {
            let production = i128::from(entry.production_stock_after[good])
                - i128::from(entry.stock_before[good]);
            assert_eq!(
                i128::from(entry.stock_before[good])
                    + production
                    + entry.intervening_stock_change[good]
                    + entry.settlement_stock_change[good],
                i128::from(entry.stock_after[good]),
                "{} {}",
                place.id,
                rules.goods[good].id
            );
            *total += entry.stock_after[good];
        }
    }
    assert_eq!(ledger.stock_after, world);
    for (good, total) in world.iter().enumerate() {
        let production =
            i128::from(ledger.production_stock_after[good]) - i128::from(ledger.stock_before[good]);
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
fn the_shipped_economy_runs_ten_years_with_levels_that_switch_without_an_error() {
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

/// The look day a building has in the winter window (CK-483 §2): 0 is 1 November, 61 is 1 January.
fn winter_look_offset(place_id: &str, index: usize) -> u64 {
    let key = format!("{place_id}/{index}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    key % 92
}

/// A level record for the filed milking fixture: nothing saved on it.
fn fixture_record(number: u32, method: u32, ground: Option<&str>) -> ck_economy::LevelRecord {
    ck_economy::LevelRecord {
        ore_claim: None,
        ore_factor_pm: 1000,
        weight_pm: 1000,
        boat: None,
        boat_wear: ck_economy::boat_wear::BoatWear::default(),
        paused: false,
        number,
        method,
        ground: ground.map(str::to_owned),
        paydays: ck_economy::MATURE_PAYDAYS,
        paydays_at_pause: None,
        paused_month: None,
        unpaid_work: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        upkeep_year: BTreeMap::new(),
        shear_month: ck_economy::upkeep::ShearMonth::default(),
        last_switch: None,
        byproduct_carries: BTreeMap::new(),
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness builds the filed milking farm, runs the look day and the 1st, and reads the view and the line together."
)]
fn the_filed_milking_case_reaches_the_building_line_through_the_production_bridge() {
    // CK-541 §5 (spec lines 338-343 and 481-482): a 5-unit mixed-farming source, two herding levels holding 40 cows (two milking
    // levels' work covers them, a third has nothing to milk) and 7 units. The place wants a million cow milk (the economy crate's
    // `test-fixtures` hook, as the economy-side witness fixes it). The public daily step runs the look day (the real scheduled look
    // saves its move) and then the 1st (the real switching step applies it); the game view reads the switched farm and the
    // production bridge (`ViewCache`, `place_function`, the building serialization) hands it to the production Lua.
    let Shipped {
        rules: shipped,
        scenario,
        ..
    } = shipped_setup();
    let mut rules = shipped;
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    // A herd that neither grows nor shrinks, so two levels cover it.
    rules.herd_species[cattle].births_pm_year = rules.herd_species[cattle].deaths_pm_year;
    rules
        .grazing
        .entry("pasture".into())
        .or_default()
        .insert("cattle".into(), 1000);
    let farm = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    farm.methods
        .retain(|item| ["mixed_farming", "cattle_herding", "milking"].contains(&item.id.as_str()));
    for method in &mut farm.methods {
        method.gear_annual_milli.clear();
        if method.id == "milking" {
            method
                .recipes
                .retain(|recipe| matches!(&recipe.input, ck_economy::RecipeInput::Milk(id) if id == "cattle"));
        }
    }
    // Homes keep no crops, so giving the field up costs nobody food (CK-776).
    for id in ["oats", "barley", "peas_beans", "vegetables"] {
        let good = rules.goods.iter_mut().find(|good| good.id == id);
        good.unwrap().pop_limit_milli = 0;
    }
    let farm = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let kept = farm.methods.len();
    let at = |id: &str| {
        u32::try_from(farm.methods.iter().position(|item| item.id == id).unwrap()).unwrap()
    };
    let (mixed, herding, milking) = (at("mixed_farming"), at("cattle_herding"), at("milking"));
    // A scenario place stands for the fixture, so the production bridge can serve it; its first building's look day falls
    // somewhere in the winter window, and the days from it to the next 1st are stepped one by one.
    // It is a scenario place under an id no other test uses, so the wants fixed below are seen by this test's look alone.
    let mut scenario = scenario;
    let place_id = "ck541-milking-override".to_owned();
    scenario.locations[0].id.clone_from(&place_id);
    let offset = winter_look_offset(&place_id, 0);
    let mut place = ck_economy::fixtures::place(&rules, 2);
    ck_economy::fixtures::fishery(&rules, &mut place);
    place.id.clone_from(&place_id);
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 0;
        pop.culture = "connachta".into();
    }
    place.pops[0].workers = 100;
    let mut hands = ck_economy::Employment {
        workers: 100,
        ..ck_economy::Employment::default()
    };
    hands.jobs.insert("peasant_labour".into(), 100);
    hands.sex_jobs.insert(
        "peasant_labour".into(),
        ck_economy::SexCounts { women: 0, men: 100 },
    );
    place.pops[0].cells = ck_economy::population::Population::default();
    place.pops[0].cells.men.adults = 100;
    place.pops[0].employment[0] = hands.clone();
    let goods = rules.goods.len();
    let building = &mut place.buildings[0];
    building.employment[0] = hands;
    building.level_records = vec![
        fixture_record(0, mixed, Some("pasture")),
        fixture_record(1, herding, Some("pasture")),
        fixture_record(2, herding, Some("pasture")),
    ]
    .into();
    // A growing method keeps an account of unpaid seasonal work for each good it makes.
    for record in &mut building.level_records {
        let method = &farm.methods[record.method as usize];
        if method.grows {
            record.unpaid_work = method
                .annual_output
                .keys()
                .map(|good| (good.clone(), ck_economy::bigint::Big::default()))
                .collect();
        }
    }
    building.method_levels = vec![0; kept];
    building.method_levels[mixed as usize] = 1;
    building.method_levels[herding as usize] = 2;
    building.levels = 3;
    building.units = 7;
    building.production_carries = vec![vec![0; goods]; kept];
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 40;
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    building.herd_product_carries = vec![
        0;
        rules
            .herd_species
            .iter()
            .map(|species| species.products.len())
            .sum()
    ];
    building.recipe_state.culture = Some("connachta".into());
    let (suitability, grazing) =
        ck_economy::derive_level_sums(&rules, farm, &building.level_records).unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    for job in farm.methods.iter().flat_map(|method| &method.jobs) {
        building.wage_offers.entry(job.id.clone()).or_insert(0);
    }
    for (id, amount) in [("hardwood", 20), ("hemp", 50), ("iron_tools", 20)] {
        let index = rules.goods.iter().position(|good| good.id == id).unwrap();
        building.stock[index] = building.stock[index].max(amount);
    }
    let mut prices = vec![0_u64; goods];
    prices[rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap()] = 1000;
    place.month_opening_prices_milli = prices;
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        ..LandCounts::default()
    };
    let land_by_place = BTreeMap::from([(place_id.clone(), land)]);
    let mut state = ck_economy::fixtures::world(vec![place]);
    let _wants = ck_economy::switching::fix_place_wants(
        &place_id,
        BTreeMap::from([("cow_milk".to_owned(), 1_000_000_u64)]),
    );
    let step = |state: &mut EconomyState, date: Date| {
        ck_economy::run_daily_economy_with_land(
            &rules,
            state,
            date,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &land_by_place,
        )
        .unwrap();
    };
    let year = scenario.start.year;
    // The look day: 0 is 1 November, 30 is 1 December, 61 is 1 January.
    let (mut month, mut dom, mut when) = match offset {
        0..=29 => (11_u8, u8::try_from(offset + 1).unwrap(), year),
        30..=60 => (12, u8::try_from(offset - 29).unwrap(), year),
        _ => (1, u8::try_from(offset - 60).unwrap(), year + 1),
    };
    let calendar = |year: u16, month: u8, day: u8| Date {
        year,
        month,
        day,
        hour: 12,
    };
    step(&mut state, calendar(when, month, dom));
    let saved = state.places[0].buildings[0]
        .planned_move
        .clone()
        .expect("the look saved its move");
    // Step on to the next 1st, which applies the plan.
    loop {
        dom += 1;
        if dom > days_in_month(when, month).unwrap() {
            dom = 1;
            month = if month == 12 { 1 } else { month + 1 };
            if month == 1 {
                when += 1;
            }
        }
        step(&mut state, calendar(when, month, dom));
        if dom == 1 {
            break;
        }
    }
    let first = calendar(when, month, dom);
    assert_eq!(saved.downsize, None);
    assert_eq!(saved.target, milking);
    assert_eq!(
        saved
            .sources
            .iter()
            .map(|source| source.number)
            .collect::<Vec<_>>(),
        [0]
    );
    // The filed choice: two milking levels (a third ties with two and the smaller count wins).
    assert_eq!(saved.grounds.len(), 2);
    let switched = &state.places[0].buildings[0];
    assert!(switched.planned_move.is_none());
    assert_eq!(switched.method_levels[mixed as usize], 0);
    assert_eq!(switched.method_levels[herding as usize], 2);
    assert_eq!(switched.method_levels[milking as usize], 2);
    assert_eq!(switched.units, 7);
    let ids = vec![place_id.clone()];
    let world =
        crate::game::view::build_with_land(Some(&rules), &state, &ids, &land_by_place, first);
    let view = &world.place(&place_id).unwrap().buildings[0];
    assert_eq!((view.units, view.free_units), (7, 3));
    let lines = crate::ui_link::location_tests::bridge_building_lines(
        std::sync::Arc::new(world.clone()),
        &scenario,
        &place_id,
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("units: 7, unused: 3, levels: cattle_herding 2, milking 2")),
        "{lines:?}"
    );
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
            ore_claims: Vec::new(),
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
            feeders: Vec::new(),
            downsize: None,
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
