//! Stage A of the historical opening on the shipped inputs, before any game day.

use std::{
    fmt::Write as _,
    fs,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use ck_sim::Canonical;
use sha2::{Digest, Sha256};

use super::{Dir, GameTime, PathBuf};
use crate::game::{
    character_storage::Storage,
    economy::starting_economy_inputs,
    setup::{WeatherData, new_game_characters},
};
use ck_economy::{
    EconomyState, Rules, build_structural_state, complete_stage_a,
    opening_replay::{StageAHandoff, readiness_report},
};

#[test]
fn ireland_stage_a_before_imports() {
    let report_path = std::env::temp_dir().join("ck-opening-stocks-ireland.txt");
    match fs::remove_file(&report_path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("cannot remove old Ireland report: {error}"),
    }
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let directory = assets.join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (rules, data, starts) = starting_economy_inputs(&assets, &directory, &scenario)
        .unwrap()
        .unwrap();
    let start = ck_sim::Date {
        year: scenario.start.year,
        month: scenario.start.month,
        day: scenario.start.day,
        hour: scenario.start.hour,
    };
    let climate = WeatherData::load(&assets, &scenario)
        .unwrap()
        .normal_fuel_climate(start, rules.fuel_heat_base_tenths)
        .unwrap();
    let seed = scenario.start_seed;
    let clock = Instant::now();
    let (mut economy, _) =
        build_structural_state(&rules, &data, &starts, start, seed, &climate).unwrap();
    let op0_seconds = clock.elapsed().as_secs_f64();

    let scratch = Dir::new();
    let storage = Storage::empty(&scratch.0).unwrap();
    let clock = Instant::now();
    let _characters = new_game_characters(
        &directory,
        &scenario,
        Some(&rules),
        &mut economy,
        &storage.path,
        seed,
        GameTime::from_date(start).unwrap(),
        &mut |_, _| {},
    )
    .unwrap();
    let people_seconds = clock.elapsed().as_secs_f64();
    let pigs = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "pigs")
        .unwrap();
    let opening_pigs: u64 = economy
        .places
        .iter()
        .flat_map(|place| &place.buildings)
        .map(|building| building.herds.get(pigs).copied().unwrap_or(0))
        .sum();
    let clock = Instant::now();
    let (handoff, ledgers) = complete_stage_a(&rules, &data, &starts, start, &mut economy).unwrap();
    let op1_seconds = clock.elapsed().as_secs_f64();
    handoff.validate_for_state(&rules, &economy).unwrap();
    assert_eq!(ledgers.len(), starts.len());

    for id in ["beef", "wine", "cut_stone"] {
        let g = rules.goods.iter().position(|good| good.id == id).unwrap();
        for place in &handoff.places {
            assert_eq!(place.gross_produced[g], 0, "{} made {id}", place.place_id);
        }
    }

    let readiness = readiness_report(&rules, &economy, &handoff).unwrap();
    let mut report = format!(
        "Stage A stock before imports, cold initialization or trade\nWritten: {:?} since Unix epoch\nOperation 0: {op0_seconds:.6} seconds\nPeople: {people_seconds:.6} seconds\nOpening pigs after people, before replay: {opening_pigs}\nOperation 1: {op1_seconds:.6} seconds\nRayon threads: {}; debug_assertions={}\nThese timings omit imports, cold initialization, trade opening, and other application startup work.\nGood | Pop stocks | Buildings and storehouses | Gross produced | Exportable surplus\n",
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap(),
        rayon::current_num_threads(),
        cfg!(debug_assertions),
    );
    writeln!(
        report,
        "State SHA-256: {:x}",
        Sha256::digest(economy.to_bytes().unwrap())
    )
    .unwrap();
    writeln!(
        report,
        "Handoff SHA-256: {:x}",
        Sha256::digest(handoff.to_bytes().unwrap())
    )
    .unwrap();
    writeln!(
        report,
        "Ledgers SHA-256: {:x}",
        Sha256::digest(format!("{ledgers:?}").as_bytes())
    )
    .unwrap();
    append_stock_table(&mut report, &rules, &economy, &handoff);
    writeln!(report, "\n{readiness:#?}").unwrap();
    fs::write(report_path, report).unwrap();
}

fn append_stock_table(
    report: &mut String,
    rules: &Rules,
    economy: &EconomyState,
    handoff: &StageAHandoff,
) {
    for (g, good) in rules.goods.iter().enumerate() {
        if rules
            .herd_species
            .iter()
            .any(|species| species.animal == good.id)
        {
            continue;
        }
        let pops: u128 = economy
            .places
            .iter()
            .flat_map(|place| &place.pops)
            .map(|pop| u128::from(pop.stock[g]))
            .sum();
        let buildings: u128 = economy
            .places
            .iter()
            .flat_map(|place| &place.buildings)
            .map(|building| u128::from(building.stock[g]))
            .sum();
        let gross: u128 = handoff
            .places
            .iter()
            .map(|place| u128::from(place.gross_produced[g]))
            .sum();
        let surplus: u128 = handoff
            .places
            .iter()
            .map(|place| u128::from(place.export_surplus[g]))
            .sum();
        writeln!(
            report,
            "{} | {pops} | {buildings} | {gross} | {surplus}",
            good.id
        )
        .unwrap();
    }
}
