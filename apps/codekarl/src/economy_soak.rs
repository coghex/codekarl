use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as FmtWrite,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use ck_economy::{EconomyState, Rules};
use ck_sim::{Date, days_in_month};

const DEFAULT_SCENARIO: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/scenarios/ireland-768"
);

/// Run the deterministic headless production soak against a real scenario.
#[expect(
    clippy::too_many_lines,
    reason = "The options, the scenario's load and the two modes (the CSV soak and the looks' report) are read in one place."
)]
pub(super) fn run(arguments: impl IntoIterator<Item = String>) -> Result<String, String> {
    let mut scenario = PathBuf::from(DEFAULT_SCENARIO);
    let mut years = 1_u16;
    let mut seed = 1_u64;
    let mut looks = false;
    let mut hours_limit: Option<u64> = None;
    let mut trace: Option<PathBuf> = None;
    let mut limits: BTreeMap<String, u64> = BTreeMap::new();
    let mut args = arguments.into_iter();
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--scenario" => scenario = PathBuf::from(args.next().ok_or("--scenario needs a path")?),
            "--years" => {
                years = args
                    .next()
                    .ok_or("--years needs a number")?
                    .parse()
                    .map_err(|_| "--years must be 1..=1000")?;
            }
            "--seed" => {
                seed = args
                    .next()
                    .ok_or("--seed needs a number")?
                    .parse()
                    .map_err(|_| "--seed must be an unsigned integer")?;
            }
            "--looks" => looks = true,
            "--hours" => {
                hours_limit = Some(
                    args.next()
                        .ok_or("--hours needs a number")?
                        .parse()
                        .map_err(|_| "--hours must be a whole number")?,
                );
            }
            "--trace" => trace = Some(PathBuf::from(args.next().ok_or("--trace needs a path")?)),
            "--limit" => {
                let text = args.next().ok_or("--limit needs KIND=HOURS")?;
                let (kind, hours) = text.split_once('=').ok_or("--limit needs KIND=HOURS")?;
                limits.insert(
                    kind.to_owned(),
                    hours
                        .parse()
                        .map_err(|_| "--limit hours must be a whole number")?,
                );
            }
            "--help" => {
                return Ok(
                    "Usage: economy-soak [--scenario DIR] [--years N] [--seed N] [--looks [--hours N] [--trace FILE] [--limit KIND=HOURS]...]\n\
                     --looks opens the game with trade under way (CK-434), runs the traders' looks hour by hour (CK-433) and prints what the\n                     opening and looking cost instead of the CSV. --trace writes the canonical look trace (CK-455: each look's hour, trader\n                     and outcome, what it made, and a digest of the economy after each day) to FILE; building it is not timed work.\n"
                        .to_owned(),
                );
            }
            other => return Err(format!("unknown argument `{other}`; use --help")),
        }
    }
    if years == 0 || years > 1000 {
        return Err("--years must be 1..=1000".to_owned());
    }
    if trace.is_some() && !looks {
        return Err("--trace needs --looks".to_owned());
    }
    if !limits.is_empty() && !looks {
        return Err("--limit needs --looks".to_owned());
    }
    let scenario = scenario
        .canonicalize()
        .map_err(|error| format!("scenario {}: {error}", scenario.display()))?;
    let assets = scenario
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| "scenario must be under assets/scenarios/<name>".to_owned())?;
    let map = ck_map::load_scenario(&scenario).map_err(|error| error.to_string())?;
    let mut rules =
        Rules::load(assets.join("game/economy.toml")).map_err(|error| error.to_string())?;
    for (kind, hours) in &limits {
        if !rules.expedition.limit_hours.contains_key(kind) {
            return Err(format!("--limit names no pop kind `{kind}`"));
        }
        rules.expedition.limit_hours.insert(kind.clone(), *hours);
    }
    let (state, _) =
        crate::game::economy::starting_economy_seeded(assets, &scenario, &map, map.start_seed)?;
    let quality_by_place = crate::game::economy::land_counts(&map, &rules.terrain_order)?
        .into_iter()
        .enumerate()
        .map(|(index, land)| {
            Ok((
                map.locations[index].id.clone(),
                ck_economy::mean_fertility(&land).map_err(|error| error.to_string())?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    let land_by_place = crate::game::economy::land_counts(&map, &rules.terrain_order)?;
    let shelter_by_place = land_by_place
        .iter()
        .enumerate()
        .map(|(index, land)| {
            Ok((
                map.locations[index].id.clone(),
                ck_economy::natural_shelter(&rules, land).map_err(|error| error.to_string())?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    let nearby_by_place =
        crate::game::setup::nearby_places(&map, crate::game::setup::max_recruit_range_m(&rules));
    let trade_by_place = crate::game::setup::trade_neighbours(&map);
    let weather = if assets.join("game/weather.toml").exists() {
        Some(crate::game::setup::WeatherData::load(assets, &map)?)
    } else {
        None
    };
    if looks {
        let tables = crate::game::setup::DayTables::build(&map, Some(&rules))?;
        let report = looks_report(
            assets,
            &map,
            rules,
            state,
            seed,
            years,
            hours_limit,
            // The tables and the climate the game's day reads, built by the game's own code (CK-434 review 6).
            &tables,
            weather.as_ref(),
            trace.as_deref(),
        )?;
        return Ok(format!(
            "scenario: {}\nseed: {seed}\n{report}",
            scenario.display()
        ));
    }
    let mut date = Date {
        year: map.start.year,
        month: map.start.month,
        day: 1,
        hour: 12,
    };
    if map.start.day > 1 {
        advance_month(&mut date)?;
    }
    let csv = simulate(
        &rules,
        state,
        date,
        seed,
        years,
        &quality_by_place,
        &shelter_by_place,
        &nearby_by_place,
        &trade_by_place,
        Some(&map),
        weather.as_ref(),
    )?;
    let scenario_field = scenario.to_string_lossy().replace('"', "\"\"");
    let mut lines = csv.lines();
    let header = lines.next().ok_or("soak CSV has no header")?;
    let mut output = format!("{header},scenario\n");
    for line in lines {
        writeln!(output, "{line},\"{scenario_field}\"").map_err(|error| error.to_string())?;
    }
    Ok(output)
}

#[expect(
    clippy::too_many_arguments,
    reason = "The soak passes each map-derived economy input explicitly so its simulation loop matches the production API."
)]
fn simulate(
    rules: &Rules,
    state: EconomyState,
    date: Date,
    seed: u64,
    years: u16,
    quality_by_place: &BTreeMap<String, u16>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    trade_by_place: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    scenario: Option<&ck_map::Scenario>,
    weather: Option<&crate::game::setup::WeatherData>,
) -> Result<String, String> {
    simulate_with_supply(
        rules,
        state,
        date,
        seed,
        years,
        quality_by_place,
        shelter_by_place,
        nearby_by_place,
        trade_by_place,
        scenario,
        weather,
        None,
        |_, _| {},
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "The test supply is applied at each noon alongside the normal soak inputs."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The soak keeps its daily and hourly phases beside their shared inputs and output."
)]
fn simulate_with_supply(
    rules: &Rules,
    mut state: EconomyState,
    mut date: Date,
    seed: u64,
    years: u16,
    quality_by_place: &BTreeMap<String, u16>,
    shelter_by_place: &BTreeMap<String, u64>,
    nearby_by_place: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    trade_by_place: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    scenario: Option<&ck_map::Scenario>,
    weather: Option<&crate::game::setup::WeatherData>,
    fixture_land: Option<&BTreeMap<String, ck_economy::LandCounts>>,
    mut supply: impl FnMut(&Rules, &mut EconomyState),
) -> Result<String, String> {
    initialize_soak(rules, &mut state, date, seed, scenario, weather)?;
    let land: BTreeMap<_, _> = match scenario {
        Some(scenario) => crate::game::economy::land_counts(scenario, &rules.terrain_order)?
            .into_iter()
            .enumerate()
            .map(|(index, land)| (scenario.locations[index].id.clone(), land))
            .collect(),
        None => fixture_land.cloned().unwrap_or_default(),
    };
    let mut maps = scenario.map(crate::game::setup::JointMaps::new);
    if let Some(maps) = &mut maps {
        let active: BTreeSet<_> = state.places.iter().map(|place| place.id.as_str()).collect();
        for neighbours in maps.roads.values_mut().chain(maps.seas.values_mut()) {
            neighbours.retain(|place| active.contains(place.id.as_str()));
        }
    }
    let mut fixture_roads = nearby_by_place.clone();
    let mut fixture_seas = BTreeMap::new();
    let active_places: BTreeSet<_> = state.places.iter().map(|place| place.id.clone()).collect();
    for place in &state.places {
        fixture_roads.entry(place.id.clone()).or_default();
        fixture_seas.insert(place.id.clone(), Vec::new());
    }
    let mut csv = String::from(
        "seed,year,month,place,pop,pop_type,size,workers,dependents,needs_pm,intake_pm,food_days_milli,births,deaths,employed_workers,moved_people,crowding_pm,prices,production,stores,herds,wage_offers,losses\n",
    );
    for _ in 0..u32::from(years) * 12 {
        let days = days_in_month(date.year, date.month).map_err(|error| error.to_string())?;
        for day in 1..=days {
            date.day = day;
            supply(rules, &mut state);
            let named: BTreeMap<_, Vec<_>> = state
                .places
                .iter()
                .map(|place| {
                    (
                        place.id.clone(),
                        vec![ck_economy::population::Population::default(); place.pops.len()],
                    )
                })
                .collect();
            let degree_hours = match weather {
                Some(weather) => {
                    weather.soak_degree_hours(date, &active_places, rules.fuel_heat_base_tenths)?
                }
                None => BTreeMap::new(),
            };
            let ledger = ck_economy::run_joint_daily_economy(
                rules,
                &mut state,
                date,
                &ck_economy::JointDailyInputs {
                    named: &named,
                    quality: quality_by_place,
                    shelter: shelter_by_place,
                    recruitment: nearby_by_place,
                    disease_neighbours: maps.as_ref().map_or(&fixture_roads, |m| &m.roads),
                    disease_sea_neighbours: maps.as_ref().map_or(&fixture_seas, |m| &m.seas),
                    land: &land,
                    trade: trade_by_place,
                    degree_hours: &degree_hours,
                    seed,
                    marriage_law: false,
                },
            )
            .map_err(|error| error.to_string())?;
            let noon = ck_sim::GameTime::from_date(date).map_err(|error| error.to_string())?;
            for hour in 0..24 {
                let named: BTreeMap<_, Vec<_>> = state
                    .places
                    .iter()
                    .map(|place| {
                        (
                            place.id.clone(),
                            vec![ck_economy::population::Population::default(); place.pops.len()],
                        )
                    })
                    .collect();
                let when = ck_sim::GameTime::from_hours(noon.hours() + hour);
                let hour_date = when.date().map_err(|error| error.to_string())?;
                let temperature = match weather {
                    Some(weather) => weather.soak_temperatures(hour_date, &active_places)?,
                    None => state
                        .places
                        .iter()
                        .map(|place| (place.id.clone(), 140))
                        .collect(),
                };
                ck_economy::place_hour::apply(
                    rules,
                    &mut state,
                    &ck_economy::place_hour::Inputs {
                        named: &named,
                        temperature: &temperature,
                        seed,
                        when,
                    },
                )
                .map_err(|error| error.to_string())?;
            }
            if day == 1 {
                append_month_rows(
                    &mut csv,
                    seed,
                    date,
                    rules,
                    &state,
                    &ledger,
                    shelter_by_place,
                )?;
            }
        }
        advance_month(&mut date)?;
    }
    Ok(csv)
}

fn empty_census(state: &EconomyState) -> BTreeMap<String, Vec<ck_economy::population::Population>> {
    state
        .places
        .iter()
        .map(|place| {
            (
                place.id.clone(),
                vec![ck_economy::population::Population::default(); place.pops.len()],
            )
        })
        .collect()
}

fn initialize_soak(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    seed: u64,
    scenario: Option<&ck_map::Scenario>,
    weather: Option<&crate::game::setup::WeatherData>,
) -> Result<(), String> {
    let opening = ck_sim::GameTime::from_date(date).map_err(|error| error.to_string())?;
    let characters = ck_characters::CharacterStore::default();
    crate::game::setup::initialize_character_cells(
        rules,
        state,
        &characters,
        opening,
        &mut |_, _| {},
    )?;
    if let Some(scenario) = scenario {
        crate::game::setup::seed_disease_opening(
            rules,
            scenario,
            state,
            &characters,
            scenario.start_seed,
            opening,
        )?;
    } else {
        crate::game::setup::seed_disease_with_ports(
            rules,
            &BTreeMap::new(),
            state,
            &characters,
            seed,
            opening,
        )?;
    }
    let degree_hours = crate::game::setup::degree_hours_for(weather, rules, date)?;
    ck_economy::initialize_cold_coverage(rules, state, &degree_hours)
        .map_err(|error| error.to_string())
}

fn looks_day(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    seed: u64,
    tables: &crate::game::setup::DayTables,
    maps: &crate::game::setup::JointMaps,
    weather: Option<&crate::game::setup::WeatherData>,
) -> Result<ck_economy::ProductionLedger, String> {
    let named = empty_census(state);
    let degree_hours = crate::game::setup::degree_hours_for(weather, rules, date)?;
    ck_economy::run_joint_daily_economy(
        rules,
        state,
        date,
        &ck_economy::JointDailyInputs {
            named: &named,
            quality: &tables.quality_by_place,
            shelter: &tables.shelter_by_place,
            recruitment: &tables.nearby_by_place,
            disease_neighbours: &maps.roads,
            disease_sea_neighbours: &maps.seas,
            land: &tables.land_by_place,
            trade: &tables.trade_by_place,
            degree_hours: &degree_hours,
            seed,
            marriage_law: false,
        },
    )
    .map_err(|error| error.to_string())
}

fn looks_hour(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    seed: u64,
    weather: Option<&crate::game::setup::WeatherData>,
) -> Result<(), String> {
    let named = empty_census(state);
    let temperature = weather.map_or_else(
        || {
            state
                .places
                .iter()
                .map(|place| (place.id.clone(), 140))
                .collect()
        },
        |weather| weather.temperatures(date),
    );
    let when = ck_sim::GameTime::from_date(date).map_err(|error| error.to_string())?;
    ck_economy::place_hour::apply(
        rules,
        state,
        &ck_economy::place_hour::Inputs {
            named: &named,
            temperature: &temperature,
            seed,
            when,
        },
    )
    .map_err(|error| error.to_string())
}

/// A running 64-bit FNV-1a digest of whatever is written to it.
struct Digest(u64);

impl Digest {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl std::fmt::Write for Digest {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        for byte in text.bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        Ok(())
    }
}

/// The canonical digest of the whole economy state, trade included, for the look trace after each day (CK-455 section 1): its
/// `Debug` form has no maps without an order, so equal states give equal digests.
fn full_digest(state: &EconomyState) -> u64 {
    let mut digest = Digest::new();
    write!(digest, "{state:?}").expect("a digest takes any text");
    digest.0
}

/// A look observer that counts, says on standard error how far the opening has got (when `progress`), and keeps the look trace
/// (when `keep`: building it costs time, so a timed run asks for none).
#[derive(Default)]
struct Watcher {
    report: ck_economy::LookReport,
    since: Option<Instant>,
    progress: bool,
    keep: bool,
    text: String,
}

impl ck_economy::LookObserver for Watcher {
    fn observe(&mut self, event: ck_economy::LookEvent) {
        let looks = self.report.looks;
        self.report.observe(event);
        if self.progress {
            let since = *self.since.get_or_insert_with(Instant::now);
            if self.report.looks != looks && self.report.looks.is_multiple_of(50) {
                eprintln!(
                    "opening: {} first looks after {:.1} s",
                    self.report.looks,
                    since.elapsed().as_secs_f64()
                );
            }
        }
    }

    fn tracing(&self) -> bool {
        self.keep
    }

    fn trace(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
    }
}

/// The opening's vehicles by kind and owner type, and its expeditions by what moves them (section 13 evidence), one line each.
fn opening_tally(rules: &Rules, state: &EconomyState) -> Result<String, String> {
    let mut vehicles: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut moving: BTreeMap<String, u64> = BTreeMap::new();
    let mut gathering = 0_u64;
    for place in &state.places {
        for vehicle in &place.trade.vehicles {
            let owner = place.pops[vehicle.pop as usize].kind.clone();
            let kind = rules.vehicles[vehicle.kind as usize].id.clone();
            *vehicles.entry((kind, owner)).or_insert(0) += 1;
        }
        for expedition in &place.trade.expeditions {
            let by = expedition.vehicles.first().map_or_else(
                || "on foot".to_owned(),
                |vehicle| rules.vehicles[vehicle.kind as usize].id.clone(),
            );
            *moving.entry(by).or_insert(0) += 1;
        }
        gathering += place
            .trade
            .jobs
            .iter()
            .filter(|job| matches!(job.kind, ck_economy::JobKind::Trade { .. }))
            .count() as u64;
    }
    let mut out = String::new();
    for ((kind, owner), count) in &vehicles {
        writeln!(out, "opening vehicles: {kind} of {owner} pops: {count}")
            .map_err(|error| error.to_string())?;
    }
    for (by, count) in &moving {
        writeln!(out, "opening expeditions part way out: {by}: {count}")
            .map_err(|error| error.to_string())?;
    }
    writeln!(out, "opening trade jobs gathering: {gathering}")
        .map_err(|error| error.to_string())?;
    Ok(out)
}

/// What a run of the traders' looks cost (CK-433, trade spec 11d.2 rule 3 and section 13): the shipped scenario's economy stepped hour
/// by hour with looks on, read-only evidence and not a game. The opening (CK-434) is run first, before the first tick, with every
/// trader's first look; the year is every hour after it.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The harness passes each map-derived economy input explicitly, as the soak's own loop does, and reports each of its counts."
)]
fn looks_report(
    assets: &Path,
    map: &ck_map::Scenario,
    mut rules: Rules,
    mut state: EconomyState,
    seed: u64,
    years: u16,
    hours_limit: Option<u64>,
    tables: &crate::game::setup::DayTables,
    weather: Option<&crate::game::setup::WeatherData>,
    trace: Option<&Path>,
) -> Result<String, String> {
    use crate::game::trade_ways::{NetworkWays, TradeNetwork, starting_states};
    rules.expedition.looks = true;
    let travel = std::fs::read_to_string(assets.join("game/travel.toml"))
        .map_err(|error| format!("travel.toml: {error}"))?;
    let travel = ck_sim::travel::TravelRules::parse(&travel)?;
    let reach = crate::game::trade_ways::Reach::of(&travel, &rules);
    let network = std::sync::Arc::new(TradeNetwork {
        scenario: map.clone(),
        rules: travel,
        neighbours: tables.trade_by_place.clone(),
        radius_m: rules.expedition.visit_radius_m,
        reach,
    });
    let watch = crate::game::trade_ways::SearchWatch::default();
    let mut ways = NetworkWays::new(network, Some(std::sync::Arc::clone(&watch))).eager();
    let states = starting_states(map);
    let mut date = Date {
        year: map.start.year,
        month: map.start.month,
        day: map.start.day,
        hour: map.start.hour,
    };
    let hours = hours_limit.unwrap_or(u64::from(years) * 365 * 24);
    let start = ck_sim::GameTime::from_date(date)
        .map_err(|error| error.to_string())?
        .hours();
    initialize_soak(&rules, &mut state, date, seed, Some(map), weather)?;
    ck_economy::place_hour::opening(&rules, &mut state, date.hour)
        .map_err(|error| error.to_string())?;
    let maps = crate::game::setup::JointMaps::new(map);
    // The same game without trade, for the hunger and deaths to be read against (section 13), when a whole year is run.
    let baseline = if hours_limit.is_none() {
        // The same hours from the same first hour, the daily economy alone: the same calendar and reporting boundaries as the run with trade.
        let (mut alone, mut at, mut csv) = (state.clone(), date, String::new());
        for _ in 0..hours {
            if at.hour == 12 {
                let ledger = looks_day(&rules, &mut alone, at, seed, tables, &maps, weather)?;
                if at.day == 1 {
                    append_month_rows(
                        &mut csv,
                        seed,
                        at,
                        &rules,
                        &alone,
                        &ledger,
                        &tables.shelter_by_place,
                    )?;
                }
            }
            looks_hour(&rules, &mut alone, at, seed, weather)?;
            step_date(&mut at)?;
        }
        Some(summarize_months(&csv))
    } else {
        None
    };
    // The opening (CK-434, part F): the pops' goods, the fleets and every trader's first look, in one go before the first tick.
    let keep = trace.is_some();
    let mut opening = Watcher {
        progress: true,
        keep,
        ..Watcher::default()
    };
    // The opening includes working the routes of every place on every core (CK-478), which `begin` does for an eager network.
    let opened = Instant::now();
    ways.begin(states.clone())?;
    let opened_with = ck_economy::run_opening(
        &rules,
        &mut state,
        start,
        map.start_seed,
        &mut ways,
        &mut opening,
    )
    .map_err(|error| error.to_string())?;
    let opening_time = opened.elapsed();
    let mut trace_text = std::mem::take(&mut opening.text);
    if keep {
        writeln!(trace_text, "opening digest {:016x}", full_digest(&state))
            .map_err(|error| error.to_string())?;
    }
    let opening = opening.report;
    let opening_searches = watch.lock().ok().map(|counts| counts.clone());
    let opening_vehicles = opening_tally(&rules, &state)?;
    let mut year = ck_economy::LookReport::default();
    let (mut day_time, mut day_max) = (Duration::ZERO, Duration::ZERO);
    let (mut looking_days, mut daily_total) = (0_u64, Duration::ZERO);
    // What the year's trade did, for the evidence: the expeditions made by what moves them, the goods they took out and meant to bring
    // back, and (with the daily economy's monthly rows) the hunger and deaths against the same year without trade.
    let mut moved = Movement::new(rules_goods(&rules), state.trade.expeditions);
    let mut monthly = String::new();
    for _ in 0..hours {
        if date.hour == 12 {
            let ledger = looks_day(&rules, &mut state, date, seed, tables, &maps, weather)?;
            if date.day == 1 {
                append_month_rows(
                    &mut monthly,
                    seed,
                    date,
                    &rules,
                    &state,
                    &ledger,
                    &tables.shelter_by_place,
                )?;
            }
            // After the noon exchange and before the hour's travel: the load an expedition that has just traded starts home with.
            moved.see(&rules, &state);
        }
        looks_hour(&rules, &mut state, date, seed, weather)?;
        ways.begin(states.clone())?;
        let started = Instant::now();
        let mut hour = Watcher {
            keep,
            ..Watcher::default()
        };
        ck_economy::run_trade_hour_with_looks(&rules, &mut state, date, &mut ways, &mut hour)
            .map_err(|error| error.to_string())?;
        let spent = started.elapsed();
        moved.see(&rules, &state);
        let report = hour.report;
        year.add(&report);
        trace_text.push_str(&hour.text);
        if report.looks > 0 {
            day_time += spent;
            daily_total += spent;
        }
        if date.hour == 23 {
            if keep {
                writeln!(
                    trace_text,
                    "day {}-{:02}-{:02} digest {:016x}",
                    date.year,
                    date.month,
                    date.day,
                    full_digest(&state)
                )
                .map_err(|error| error.to_string())?;
            }
            if day_time > Duration::ZERO {
                looking_days += 1;
                day_max = day_max.max(day_time);
            }
            day_time = Duration::ZERO;
        }
        step_date(&mut date)?;
    }
    if let Some(path) = trace {
        std::fs::write(path, &trace_text)
            .map_err(|error| format!("trace {}: {error}", path.display()))?;
    }
    let counts = watch
        .lock()
        .map_err(|_| "the search tally is poisoned".to_owned())?
        .clone();
    let counts = &counts;
    let shown = |report: &ck_economy::LookReport| {
        format!(
            "looks {} (first {}, timer {}, rest {}, build {}), destinations evaluated {}, plans worked {}, plans refused early {}, trade jobs {}, builds {}",
            report.looks,
            report.by_first,
            report.by_timer,
            report.by_rest,
            report.by_build,
            report.destinations,
            report.plans,
            report.refused,
            report.trades,
            report.builds,
        )
    };
    let mut out = String::new();
    writeln!(
        out,
        "trade looks: seed {seed}, {hours} hours from {date_start}",
        date_start = format_args!(
            "{}-{:02}-{:02}",
            map.start.year, map.start.month, map.start.day
        )
    )
    .map_err(|error| error.to_string())?;
    writeln!(out, "opening (before the first tick): {}", shown(&opening))
        .map_err(|error| error.to_string())?;
    writeln!(
        out,
        "opening gave: {} vehicles as fleets and {} with a chosen plan, {} trips chosen of which {} started part way out ({} hours travelled in all), {} traders with no job given a last look",
        opened_with.fleets.len(),
        opened_with.looks.given,
        opened_with.looks.jobs,
        opened_with.looks.started.len(),
        opened_with.looks.started.iter().map(|(_, _, hours)| hours).sum::<u64>(),
        opened_with.last_looks,
    )
    .map_err(|error| error.to_string())?;
    out.push_str(&opening_vehicles);
    for (index, (units, pops)) in opened_with.goods.iter().enumerate() {
        if *units > 0 {
            writeln!(
                out,
                "opening goods: {} {units} units to {pops} pops",
                rules.goods[index].id
            )
            .map_err(|error| error.to_string())?;
        }
    }
    if let Some(counts) = &opening_searches {
        writeln!(
            out,
            "opening searches: prepared {} time(s) in {:.2} s on {} thread(s); forward {} ({:.2} s of thread time), reverse {} ({:.2} s), {} states settled, planners {} ({:.2} s); ways asked {} ({:.2} s), trimmed {} ({:.2} s); the opening hour took {:.1} s",
            counts.prepares,
            counts.prepare_time.as_secs_f64(),
            rayon::current_num_threads(),
            counts.forward,
            counts.forward_time.as_secs_f64(),
            counts.reverse,
            counts.reverse_time.as_secs_f64(),
            counts.settled,
            counts.planners,
            counts.planner_time.as_secs_f64(),
            counts.journeys,
            counts.journey_time.as_secs_f64(),
            counts.clips,
            counts.clip_time.as_secs_f64(),
            opening_time.as_secs_f64()
        )
        .map_err(|error| error.to_string())?;
    }
    if let Some(counts) = &opening_searches {
        // CK-478: where the opening's time went, and how many places each look was given.
        let rest = opening_time
            .saturating_sub(counts.prepare_time)
            .saturating_sub(counts.clip_time);
        writeln!(
            out,
            "opening split: routes prepared {:.2} s, trims {:.2} s, evaluation and the rest {:.1} s of {:.1} s",
            counts.prepare_time.as_secs_f64(),
            counts.clip_time.as_secs_f64(),
            rest.as_secs_f64(),
            opening_time.as_secs_f64()
        )
        .map_err(|error| error.to_string())?;
        let given = mean_of(opening.destinations, opening.looks);
        writeln!(
            out,
            "opening places given: mean {given:.1} per look, largest {}",
            opening.most_destinations,
        )
        .map_err(|error| error.to_string())?;
    }
    writeln!(out, "after the opening: {}", shown(&year)).map_err(|error| error.to_string())?;
    {
        let given = mean_of(year.destinations, year.looks);
        writeln!(
            out,
            "after the opening places given: mean {given:.1} per look, largest {}",
            year.most_destinations,
        )
        .map_err(|error| error.to_string())?;
    }
    writeln!(
        out,
        "all searches: forward {}, reverse {}, planners {}, ways {}, trimmed {}",
        counts.forward, counts.reverse, counts.planners, counts.journeys, counts.clips
    )
    .map_err(|error| error.to_string())?;
    let mean = if looking_days == 0 {
        0.0
    } else {
        daily_total.as_secs_f64() / f64::from(u32::try_from(looking_days).unwrap_or(u32::MAX))
    };
    writeln!(
        out,
        "a day's looks after the opening: {looking_days} days with looks, largest {:.3} s, mean {mean:.3} s",
        day_max.as_secs_f64()
    )
    .map_err(|error| error.to_string())?;
    let (mut away, mut jobs) = (0_usize, 0_usize);
    for place in &state.places {
        away += place.trade.expeditions.len();
        jobs += place.trade.jobs.len();
    }
    writeln!(out, "at the end: {away} expeditions away, {jobs} jobs")
        .map_err(|error| error.to_string())?;
    moved.write(&mut out)?;
    let (deaths, hungry, rows) = summarize_months(&monthly);
    writeln!(
        out,
        "with trade: {deaths} deaths and {hungry} of {rows} pop-months holding under 60 days of food, over the {hours} hours run"
    )
    .map_err(|error| error.to_string())?;
    if let Some((deaths, hungry, rows)) = baseline {
        writeln!(
            out,
            "without trade (the accepted base, the daily economy alone): {deaths} deaths and {hungry} of {rows} pop-months holding under 60 days of food"
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(out)
}

/// `total` over `count` (at least 1), for a report.
fn mean_of(total: u64, count: u64) -> f64 {
    f64::from(u32::try_from(total).unwrap_or(u32::MAX))
        / f64::from(u32::try_from(count.max(1)).unwrap_or(u32::MAX))
}

/// The goods of the rules, by id.
fn rules_goods(rules: &Rules) -> Vec<String> {
    rules.goods.iter().map(|good| good.id.clone()).collect()
}

/// What the expeditions made did, tallied as each is first seen (section 13): by what moves them, and the goods each took out and meant to
/// bring back.
struct Movement {
    goods: Vec<String>,
    seen: u64,
    /// The load each expedition that has traded brings home, as last seen; counted once, when the expedition has unloaded and is gone.
    returning: BTreeMap<u64, Vec<u64>>,
    by_kind: BTreeMap<String, u64>,
    out: Vec<u64>,
    back: Vec<u64>,
}

impl Movement {
    fn new(goods: Vec<String>, seen: u64) -> Self {
        let count = goods.len();
        Self {
            goods,
            seen,
            returning: BTreeMap::new(),
            by_kind: BTreeMap::new(),
            out: vec![0; count],
            back: vec![0; count],
        }
    }

    /// Tallies the expeditions made since the last look by what moves them and what they took out, remembers the load each that has
    /// traded brings home, and counts that load once the expedition is gone from its place (it has unloaded at home). Seen at noon between
    /// the exchange and the hour's travel as well as after the hour, so a return of an hour or less is seen too; a trip still travelling
    /// when the run ends has brought nothing home yet and is not counted.
    fn see(&mut self, rules: &Rules, state: &EconomyState) {
        let mut present = BTreeSet::new();
        for expedition in state
            .places
            .iter()
            .flat_map(|place| &place.trade.expeditions)
        {
            present.insert(expedition.number);
            if expedition.number > self.seen {
                let by = expedition.vehicles.first().map_or_else(
                    || "on foot".to_owned(),
                    |vehicle| rules.vehicles[vehicle.kind as usize].id.clone(),
                );
                *self.by_kind.entry(by).or_insert(0) += 1;
                for (total, units) in self.out.iter_mut().zip(&expedition.plan.cargo) {
                    *total += units;
                }
            }
            if expedition.traded {
                self.returning
                    .insert(expedition.number, expedition.cargo.clone());
            }
        }
        let home: Vec<u64> = self
            .returning
            .keys()
            .copied()
            .filter(|number| !present.contains(number))
            .collect();
        for number in home {
            if let Some(load) = self.returning.remove(&number) {
                for (total, units) in self.back.iter_mut().zip(&load) {
                    *total += units;
                }
            }
        }
        self.seen = state.trade.expeditions;
    }

    fn write(&self, out: &mut String) -> Result<(), String> {
        for (by, count) in &self.by_kind {
            writeln!(out, "expeditions made after the opening: {by}: {count}")
                .map_err(|error| error.to_string())?;
        }
        for (index, good) in self.goods.iter().enumerate() {
            if self.out[index] > 0 || self.back[index] > 0 {
                writeln!(
                    out,
                    "goods moved between places: {good}: {} taken out, {} brought home and unloaded",
                    self.out[index], self.back[index]
                )
                .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}

/// The deaths, the pop-months under 60 days of food and the pop-months of a monthly CSV (the soak's own columns).
fn summarize_months(csv: &str) -> (u64, u64, u64) {
    let (mut deaths, mut hungry, mut rows) = (0_u64, 0_u64, 0_u64);
    for line in csv.lines().filter(|line| !line.starts_with("seed,")) {
        let fields: Vec<&str> = line.split(',').collect();
        let (Some(food), Some(dead)) = (fields.get(11), fields.get(13)) else {
            continue;
        };
        let (Ok(food), Ok(dead)) = (food.parse::<u64>(), dead.parse::<u64>()) else {
            continue;
        };
        rows += 1;
        deaths += dead;
        hungry += u64::from(food < 60_000);
    }
    (deaths, hungry, rows)
}

/// The next hour.
fn step_date(date: &mut Date) -> Result<(), String> {
    date.hour += 1;
    if date.hour == 24 {
        date.hour = 0;
        date.day += 1;
        if date.day > days_in_month(date.year, date.month).map_err(|error| error.to_string())? {
            advance_month(date)?;
            date.hour = 0;
        }
    }
    Ok(())
}

fn advance_month(date: &mut Date) -> Result<(), String> {
    if date.month == 12 {
        date.month = 1;
        date.year = date
            .year
            .checked_add(1)
            .ok_or("soak horizon exceeds calendar range")?;
    } else {
        date.month += 1;
    }
    date.day = 1;
    date.hour = 12;
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "One ordered CSV pass keeps each place and pop snapshot row aligned with the ledger."
)]
fn append_month_rows(
    csv: &mut String,
    seed: u64,
    date: Date,
    rules: &Rules,
    state: &EconomyState,
    ledger: &ck_economy::ProductionLedger,
    shelter_by_place: &BTreeMap<String, u64>,
) -> Result<(), String> {
    let goods = rules
        .goods
        .iter()
        .map(|good| good.id.as_str())
        .collect::<Vec<_>>();
    for (place_index, place) in state.places.iter().enumerate() {
        let shelter = shelter_by_place.get(&place.id).copied().unwrap_or(0);
        let housing =
            ck_economy::housing_fill(rules, place, shelter).map_err(|error| error.to_string())?;
        let place_ledger = ledger
            .places
            .iter()
            .find(|item| item.place_id == place.id)
            .ok_or_else(|| format!("monthly ledger is missing place `{}`", place.id))?;
        let mut herds = [0_u64; 3];
        for building in &place.buildings {
            for (column, animal) in ["cattle", "pigs", "sheep"].iter().enumerate() {
                if let Some(index) = rules
                    .herd_species
                    .iter()
                    .position(|species| species.animal == *animal)
                {
                    herds[column] = herds[column]
                        .checked_add(building.herds.get(index).copied().unwrap_or(0))
                        .ok_or("place herd total overflow")?;
                }
            }
        }
        let prices = goods
            .iter()
            .enumerate()
            .map(|(index, good)| format!("{good}={}", place.prices_milli[index]))
            .collect::<Vec<_>>()
            .join(";");
        let production = quantities(&goods, &place_ledger.produced);
        let losses = quantities(&goods, &place_ledger.lost);
        let herds_field = format!("cattle={};pigs={};sheep={}", herds[0], herds[1], herds[2]);
        let posted_wages = place
            .buildings
            .iter()
            .enumerate()
            .flat_map(|(index, building)| {
                building.wage_offers.iter().map(move |(job, offer)| {
                    format!("building{index}.{}.{job}={offer}", building.kind)
                })
            })
            .collect::<Vec<_>>()
            .join(";");
        let mut stores = Vec::new();
        for (index, pop) in place.pops.iter().enumerate() {
            stores.push(format!("pop{index}:{}", quantities(&goods, &pop.stock)));
        }
        for (index, building) in place.buildings.iter().enumerate() {
            stores.push(format!(
                "building{index}.{}:{}",
                building.kind,
                quantities(&goods, &building.stock)
            ));
            if let Some(accounts) = &building.storehouse_accounts {
                for (account_index, account) in accounts.pops.iter().enumerate() {
                    stores.push(format!(
                        "building{index}.account.pop{account_index}:{}",
                        quantities(&goods, account)
                    ));
                }
                stores.push(format!(
                    "building{index}.account.communal:{}",
                    quantities(&goods, &accounts.communal)
                ));
            }
        }
        let stores = stores.join("|");
        for (pop_index, pop) in place.pops.iter().enumerate() {
            let size = pop
                .workers
                .checked_add(pop.dependents)
                .ok_or("population size overflow")?;
            let _type_rules = rules
                .pop_types
                .iter()
                .find(|entry| entry.id == pop.kind)
                .ok_or_else(|| format!("unknown population type `{}`", pop.kind))?;
            let needs = format!(
                "{}:{}:{}",
                pop.consumption.necessities_pm,
                pop.consumption.niceties_pm,
                pop.consumption.luxuries_pm
            );
            let mut pop_goods = pop.stock.clone();
            for building in &place.buildings {
                if let Some(account) = building
                    .storehouse_accounts
                    .as_ref()
                    .and_then(|accounts| accounts.pops.get(pop_index))
                {
                    if account.len() != pop_goods.len() {
                        return Err(format!(
                            "storehouse account dimensions mismatch at `{}`",
                            place.id
                        ));
                    }
                    for (total, amount) in pop_goods.iter_mut().zip(account) {
                        *total = total
                            .checked_add(*amount)
                            .ok_or("pop food store overflow")?;
                    }
                }
            }
            let food_centi = pop_goods
                .iter()
                .enumerate()
                .try_fold(0_u128, |total, (index, amount)| {
                    total
                        .checked_add(
                            u128::from(*amount) * u128::from(rules.goods[index].hunger_centi),
                        )
                        .ok_or_else(|| "food value overflow".to_owned())
                })?
                .checked_add(
                    pop.consumption
                        .pantry_hunger_centi
                        .iter()
                        .map(|amount| u128::from(*amount))
                        .sum::<u128>(),
                )
                .ok_or("food pantry overflow")?;
            let daily_need = u128::from(size) * 100;
            let food_days_milli = if daily_need == 0 {
                0
            } else {
                food_centi.checked_mul(1000).ok_or("food days overflow")? / daily_need
            };
            let employed_workers = pop.employment.iter().try_fold(0_u64, |sum, employment| {
                sum.checked_add(employment.workers)
                    .ok_or("employment total overflow")
            })?;
            let moved_people = ledger
                .movement_by_pop
                .get(place_index)
                .and_then(|values| values.get(pop_index))
                .copied()
                .unwrap_or(0);
            let crowding_pm = housing
                .pops
                .get(pop_index)
                .and_then(|item| item.crowding_pm)
                .unwrap_or(0);
            let prices_field = csv_field(&prices);
            let place_field = csv_field(&place.id);
            let pop_field = csv_field(&format!("{pop_index}"));
            let production_field = csv_field(&production);
            let stores_field = csv_field(&stores);
            let herds_field = csv_field(&herds_field);
            let posted_wages_field = csv_field(&posted_wages);
            let losses_field = csv_field(&losses);
            let intake_pm = ledger
                .intake_pm
                .get(place_index)
                .and_then(|values| values.get(pop_index))
                .copied()
                .ok_or("daily intake ledger dimensions do not match places and pops")?;
            writeln!(csv, "{seed},{},{},{place_field},{pop_field},{},{},{},{},{},{},{food_days_milli},{},{},{employed_workers},{moved_people},{crowding_pm},{prices_field},{production_field},{stores_field},{herds_field},{posted_wages_field},{losses_field}",
                date.year, date.month, pop.kind, size, pop.workers, pop.dependents, needs, intake_pm,
                pop.counters.current.births, pop.counters.current.deaths)
                .expect("writing to a String is infallible");
        }
    }
    Ok(())
}

fn quantities(goods: &[&str], amounts: &[u64]) -> String {
    goods
        .iter()
        .zip(amounts)
        .filter(|(_, amount)| **amount > 0)
        .map(|(good, amount)| format!("{good}={amount}"))
        .collect::<Vec<_>>()
        .join(";")
}

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn soak_joint_steps_use_scenario_winter_weather_and_preserve_population_cells() {
        let scenario = PathBuf::from(DEFAULT_SCENARIO).canonicalize().unwrap();
        let assets = scenario.parent().and_then(Path::parent).unwrap();
        let map = ck_map::load_scenario(&scenario).unwrap();
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let weather = crate::game::setup::WeatherData::load(assets, &map).unwrap();
        let tables = crate::game::setup::DayTables::build(&map, Some(&rules)).unwrap();
        let maps = crate::game::setup::JointMaps::new(&map);
        let (mut state, _) =
            crate::game::economy::starting_economy_seeded(assets, &scenario, &map, 768).unwrap();
        let date = Date {
            year: 768,
            month: 11,
            day: 1,
            hour: 12,
        };
        assert!(
            weather
                .daily_degree_hours(date, rules.fuel_heat_base_tenths)
                .unwrap()
                .values()
                .any(|&n| n > 0)
        );
        assert!(weather.temperatures(date).values().any(|&t| t < 140));
        let selected: BTreeSet<_> = state
            .places
            .iter()
            .take(2)
            .map(|place| place.id.clone())
            .collect();
        let all_temperatures = weather.temperatures(date);
        let all_degree_hours = weather
            .daily_degree_hours(date, rules.fuel_heat_base_tenths)
            .unwrap();
        let temperatures = weather.soak_temperatures(date, &selected).unwrap();
        let degree_hours = weather
            .soak_degree_hours(date, &selected, rules.fuel_heat_base_tenths)
            .unwrap();
        assert_eq!(
            (temperatures.len(), degree_hours.len()),
            (selected.len(), selected.len())
        );
        for (id, temperature) in temperatures {
            assert_eq!(temperature, all_temperatures[&id]);
        }
        for (id, degree_hours) in degree_hours {
            assert_eq!(degree_hours, all_degree_hours[&id]);
        }
        initialize_soak(&rules, &mut state, date, 768, Some(&map), Some(&weather)).unwrap();
        looks_day(
            &rules,
            &mut state,
            date,
            768,
            &tables,
            &maps,
            Some(&weather),
        )
        .unwrap();
        looks_hour(&rules, &mut state, date, 768, Some(&weather)).unwrap();
        for pop in state.places.iter().flat_map(|place| &place.pops) {
            assert_eq!(
                (pop.workers, pop.dependents),
                (pop.cells.workers(), pop.cells.dependents())
            );
        }
    }

    /// An expedition of the trader that has traded and holds `cargo` (the load it starts home with).
    fn traded(number: u64, goods: usize, cargo: Vec<u64>) -> ck_economy::Expedition {
        ck_economy::Expedition {
            number,
            trader: 0,
            plan: ck_economy::Plan {
                destination: 1,
                out: Vec::new(),
                back: Vec::new(),
                vehicles: Vec::new(),
                people: Vec::new(),
                cargo: vec![0; goods],
                wanted: vec![0; goods],
                supplies: vec![0; goods],
                arrival: None,
            },
            groups: Vec::new(),
            vehicles: Vec::new(),
            cargo,
            fleece: BTreeMap::new(),
            supplies: vec![0; goods],
            pantry_centi: 0,
            gone: false,
            fed: None,
            phase: ck_economy::Phase::Homeward,
            traded: true,
            leg: 0,
            done: ck_economy::Hours::from_integer(0.into()),
            pace_pm: 1000,
            limiter: ck_economy::Limiter::Nothing,
            reckoned: vec![0; goods],
            reckoned_mode: ck_economy::Mode::Land,
            left: 0,
            arrived: Some(0),
            daily: false,
            loaded: vec![0; goods],
        }
    }

    /// The year witness counts what an expedition brings home when it has unloaded: one seen between the noon exchange and the hour's
    /// travel and gone from its place after it (a return of an hour or less) is counted, and one still travelling when the run ends is not.
    #[test]
    fn the_witness_counts_a_return_when_it_has_unloaded_and_not_while_it_travels() {
        let rules = ck_economy::fixtures::rules_with(&["ox_cart"]);
        let goods = rules.goods.len();
        let mut load = vec![0_u64; goods];
        load[0] = 10;
        let mut state = ck_economy::fixtures::world(vec![ck_economy::fixtures::home_place(
            &rules, "home", 40, 40,
        )]);
        state.places[0]
            .trade
            .expeditions
            .push(traded(1, goods, load.clone()));
        state.places[0]
            .trade
            .expeditions
            .push(traded(2, goods, load));
        state.trade.expeditions = 2;
        let mut moved = Movement::new(rules_goods(&rules), 0);
        // Seen after the noon exchange: both have traded and are starting home.
        moved.see(&rules, &state);
        assert_eq!(moved.back[0], 0, "nothing has been brought home yet");
        // Expedition 1 returned and unloaded within the hour; 2 is still on the road when the run ends.
        state.places[0].trade.expeditions.remove(0);
        moved.see(&rules, &state);
        assert_eq!(moved.back[0], 10, "the same-hour return is counted once");
        moved.see(&rules, &state);
        assert_eq!(
            moved.back[0], 10,
            "and only once; the one on the road is not counted"
        );
    }

    fn state_digest(state: &EconomyState) -> u64 {
        let mut digest = Digest(0xcbf2_9ce4_8422_2325);
        for place in &state.places {
            write!(digest, "{} {:?}", place.id, place.prices_milli).unwrap();
            for building in &place.buildings {
                let scaled: Vec<u128> = building
                    .production_carries
                    .iter()
                    .flatten()
                    .copied()
                    .collect();
                write!(
                    digest,
                    " {} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                    building.kind,
                    building.stock,
                    building.herds,
                    building.wage_offers,
                    building.wage_arrears,
                    building.wage_current,
                    building.fee_pending,
                    building.wage_history,
                    building.employment,
                    building.herd_product_carries,
                    scaled
                )
                .unwrap();
            }
            for pop in &place.pops {
                write!(
                    digest,
                    " {} {} {} {:?} {:?}",
                    pop.kind, pop.workers, pop.dependents, pop.stock, pop.employment
                )
                .unwrap();
            }
        }
        digest.0
    }

    /// The soak's own inputs for the shipped scenario, as `run` makes them: the start, the map's fertility, shelter and nearby
    /// places, and the first noon the soak runs on.
    #[test]
    #[ignore = "year-scale: steps a year or more of the shipped scenario; it runs only in the methods.year group, and only when the owner asks for it"]
    fn a_year_of_the_shipped_scenario_follows_its_seeded_opening() {
        let scenario = PathBuf::from(DEFAULT_SCENARIO).canonicalize().unwrap();
        let assets = scenario.parent().and_then(Path::parent).unwrap();
        let map = ck_map::load_scenario(&scenario).unwrap();
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let (state, _) = crate::game::economy::starting_economy(assets, &scenario, &map).unwrap();
        let land_by_place = crate::game::economy::land_counts(&map, &rules.terrain_order).unwrap();
        let quality_by_place = land_by_place
            .iter()
            .enumerate()
            .map(|(index, land)| {
                (
                    map.locations[index].id.clone(),
                    ck_economy::mean_fertility(land).unwrap(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let shelter_by_place = land_by_place
            .iter()
            .enumerate()
            .map(|(index, land)| {
                (
                    map.locations[index].id.clone(),
                    ck_economy::natural_shelter(&rules, land).unwrap(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let nearby_by_place = crate::game::setup::nearby_places(
            &map,
            crate::game::setup::max_recruit_range_m(&rules),
        );
        let mut date = Date {
            year: map.start.year,
            month: map.start.month,
            day: 1,
            hour: 12,
        };
        if map.start.day > 1 {
            advance_month(&mut date).unwrap();
        }
        // The state each day starts from, a year of them from the scenario's own start: production reads each place's mean
        // fertility here, as the game's own scheduler gives it.
        let mut lines = String::new();
        let mut day = 0_u32;
        let weather = crate::game::setup::WeatherData::load(assets, &map).unwrap();
        simulate_with_supply(
            &rules,
            state,
            date,
            1,
            1,
            &quality_by_place,
            &shelter_by_place,
            &nearby_by_place,
            &BTreeMap::new(),
            Some(&map),
            Some(&weather),
            None,
            |_, state| {
                writeln!(lines, "{day} {:016x}", state_digest(state)).unwrap();
                day += 1;
            },
        )
        .unwrap();
        assert!(day >= 365);
        assert_eq!(lines, include_str!("economy_soak_pause_year.txt"));
    }

    #[test]
    #[ignore = "year-scale: steps the shipped scenario's year twice; it runs only in the methods.year group, and only when the owner asks for it"]
    #[expect(
        clippy::too_many_lines,
        reason = "One scenario checks reproducibility and CSV contents together"
    )]
    fn fixed_seed_and_horizon_produce_byte_identical_csv() {
        let scenario = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/scenarios/ireland-768")
            .to_string_lossy()
            .into_owned();
        let arguments = [
            "--scenario".to_owned(),
            scenario,
            "--years".to_owned(),
            "1".to_owned(),
            "--seed".to_owned(),
            "768".to_owned(),
        ];
        let first = run(arguments.clone()).expect("the Ireland soak runs");
        let second = run(arguments).expect("the same Ireland soak runs again");
        assert_eq!(first.as_bytes(), second.as_bytes());
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let mut price_extrema = BTreeMap::<String, (u64, u64)>::new();
        for row in first.lines().skip(1) {
            let fields = row.split(',').collect::<Vec<_>>();
            for pair in fields[17].split(';') {
                let (good, price) = pair.split_once('=').unwrap();
                let price = price.parse::<u64>().unwrap();
                let extrema = price_extrema
                    .entry(good.to_owned())
                    .or_insert((price, price));
                extrema.0 = extrema.0.min(price);
                extrema.1 = extrema.1.max(price);
            }
        }
        for good in &rules.goods {
            let (minimum, maximum) = price_extrema[&good.id];
            assert!(
                minimum >= good.base_price * 200,
                "{} minimum {minimum}",
                good.id
            );
            assert!(
                maximum <= good.base_price * 5000,
                "{} maximum {maximum}",
                good.id
            );
        }
        assert!(
            price_extrema
                .values()
                .any(|(minimum, maximum)| minimum < maximum),
            "the fixture year must show a seasonal price change"
        );
        assert!(first.starts_with("seed,year,month,place,pop,pop_type,size,workers,dependents,needs_pm,intake_pm,food_days_milli,"));
        let first_row = first.lines().nth(1).unwrap();
        let row_fields = first_row.split(',').collect::<Vec<_>>();
        assert_eq!(row_fields.len(), 24);
        assert_eq!(
            row_fields[23],
            format!(
                "\"{}\"",
                Path::new(DEFAULT_SCENARIO)
                    .canonicalize()
                    .unwrap()
                    .display()
            )
        );
        assert_eq!(
            &row_fields[..6],
            ["768", "768", "11", "armagh", "0", "peasant"]
        );
        assert!(
            row_fields[7].parse::<u64>().unwrap() > 0,
            "Armagh has workers"
        );
        assert!(
            row_fields[8].parse::<u64>().unwrap() > 0,
            "Armagh has dependents"
        );
        assert_eq!(row_fields[15], "0", "movement column for the first row");
        row_fields[12].parse::<u64>().expect("births are numeric");
        row_fields[13].parse::<u64>().expect("deaths are numeric");
        let posted_wages = row_fields[21];
        let wage_entries = posted_wages.split(';').collect::<Vec<_>>();
        assert!(
            !wage_entries.is_empty(),
            "the opening has committed job offers"
        );
        assert!(wage_entries.iter().all(|entry| {
            entry.starts_with("building")
                && entry
                    .split_once('=')
                    .is_some_and(|(_, wage)| wage.parse::<u64>().is_ok())
        }));
        assert!(row_fields[17].contains("oats=95000"));
        assert!(
            row_fields[18]
                .split(';')
                .all(
                    |entry| entry.split_once('=').is_some_and(|(good, amount)| rules
                        .goods
                        .iter()
                        .any(|item| item.id == good)
                        && amount.parse::<u64>().is_ok())
                )
        );
        assert!(row_fields[19].contains("pop0:"));
        let herds = row_fields[20].split(';').collect::<Vec<_>>();
        assert_eq!(herds.len(), 3);
        for (entry, animal) in herds.iter().zip(["cattle", "pigs", "sheep"]) {
            let (name, count) = entry.split_once('=').unwrap();
            assert_eq!(name, animal);
            count.parse::<u64>().expect("herd head is numeric");
        }
        assert_eq!(row_fields[22], "", "losses column");
    }

    #[test]
    #[ignore = "year-scale: steps ten soak years; it runs only in the methods.year group, and only when the owner asks for it"]
    fn ten_year_soak_reports_the_surviving_herds() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        rules.herd_opening.keep_pm = 1000;
        rules.herd_opening.spread = [1000, 1000];
        let mut scenario_data =
            ck_economy::ScenarioEconomy::load(assets.join("scenarios/ireland-768/economy.toml"))
                .unwrap();
        scenario_data.horses_always.clear();
        scenario_data.places.insert(
            "herd_fixture".to_owned(),
            ck_economy::StartOverride {
                culture: Some("mide_brega".to_owned()),
                religion: Some("christianity".to_owned()),
                clergy_religion: Some("christianity".to_owned()),
                ..ck_economy::StartOverride::default()
            },
        );
        let (state, report) = ck_economy::starting_state(
            &rules,
            &scenario_data,
            &[ck_economy::StartLocation {
                id: "herd_fixture".to_owned(),
                kind: "monastery".to_owned(),
                size: 1,
                land: ck_economy::LandCounts {
                    land_cells: BTreeMap::from([("pasture".to_owned(), 100)]),
                    fertility_pm: BTreeMap::from([("pasture".to_owned(), 100_000)]),
                    fertile_cells: 100,
                    fertile_cells_by_terrain: BTreeMap::new(),
                    sea: 0,
                },
            }],
            1,
        )
        .expect("the non-starving herd fixture starts with its authored levels");
        assert_eq!(
            report,
            [
                "herd_fixture monastery: sheep without shearers: no unit left",
                "herd_fixture farm: sheep without shearers: no unit left",
                "herd_fixture: building 0 (monastery) job herders: 2 vacancies",
                "herd_fixture: building 0 (monastery) job butcher: 2 vacancies",
            ]
        );
        let fixture_land = BTreeMap::from([(
            "herd_fixture".to_owned(),
            ck_economy::LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 100)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 100_000)]),
                fertile_cells: 100,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
            },
        )]);
        let output = simulate_with_supply(
            &rules,
            state,
            Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 12,
            },
            768,
            10,
            &BTreeMap::from([("herd_fixture".to_owned(), 1000)]),
            &BTreeMap::from([("herd_fixture".to_owned(), 1_000_000)]),
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
            None,
            Some(&fixture_land),
            |_, _| {},
        )
        .expect("the 10-year fixture soak runs");
        for row in output.lines().skip(1) {
            let fields = row.split(',').collect::<Vec<_>>();
            assert_eq!(fields[3], "herd_fixture");
            let herds = fields[20];
            let current = herds
                .split(';')
                .map(|species| {
                    species
                        .split('=')
                        .nth(1)
                        .expect("CSV herd has a count")
                        .parse::<u64>()
                        .expect("CSV herd count is numeric")
                })
                .collect::<Vec<_>>();
            assert_eq!(current.len(), 3);
            assert!(current.iter().any(|count| *count > 0), "{row}");
        }
    }
}

#[test]
fn inishmurray_loaded_opening_places_a_land_method() {
    let directory = PathBuf::from(DEFAULT_SCENARIO);
    let assets = directory.parent().unwrap().parent().unwrap();
    let map = ck_map::load_scenario(&directory).unwrap();
    let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    let (state, _) =
        crate::game::economy::starting_economy_seeded(assets, &directory, &map, 768).unwrap();
    let place = state.places.iter().find(|p| p.id == "inishmurray").unwrap();
    let mut has_land_level = false;
    for building in &place.buildings {
        let definition = rules
            .buildings
            .iter()
            .find(|d| d.id == building.kind)
            .unwrap();
        let roster = definition
            .methods
            .iter()
            .zip(&building.method_levels)
            .filter(|(_, count)| **count > 0)
            .map(|(method, count)| (&method.id, *count, &method.resource))
            .collect::<Vec<_>>();
        eprintln!("Inishmurray {}: {roster:?}", building.kind);
        has_land_level |=
            definition
                .methods
                .iter()
                .zip(&building.method_levels)
                .any(|(method, count)| {
                    *count > 0 && (method.resource == "usable_land" || method.herding.is_some())
                });
    }
    assert!(
        has_land_level,
        "the loaded opening must choose a land method"
    );
}
