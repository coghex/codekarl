//! Tests for herd pause witness (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_sim::days_in_month;

use super::*;

#[expect(
    clippy::too_many_lines,
    reason = "The daily trace keeps the shared fixture and isolated per-building witness together."
)]
fn herd_daily_trace(fed: bool) -> (String, [[u64; 6]; 3]) {
    use std::fmt::Write as _;

    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    assert_eq!(rules.herd_species.len(), 4);
    assert_eq!(rules.herd_species[3].animal, "horses");
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let wool = rules
        .goods
        .iter()
        .position(|good| good.id == "wool")
        .unwrap();
    let cow_milk = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    for pop in &mut place.pops {
        if fed {
            pop.stock[oats] = 1_000_000;
        }
        pop.workers = 100;
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    let farm = place.buildings[0].clone();
    let mut demesne = farm;
    "demesne".clone_into(&mut demesne.kind);
    place.buildings.push(demesne);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.employment
            .push(place.buildings[3].employment[index].clone());
    }
    for (building_index, worker_pop) in [(0, 0), (1, 2), (3, 2)] {
        let building = &mut place.buildings[building_index];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        building.method_levels = vec![0; definition.methods.len()];
        for name in [
            "cattle_herding",
            "pig_keeping",
            "sheep_herding",
            "butchering",
            "milking",
            "shearing",
        ] {
            let index = definition
                .methods
                .iter()
                .position(|method| method.id == name)
                .unwrap();
            building.method_levels[index] = 1;
        }
        building.levels = 6;
        building.units = 6;
        sync_levels(&rules, building);
        building.herds = vec![9, 6, 5, 0];
        building.herd_birth_carries = vec![0; 4];
        building.herd_death_carries = vec![0; 4];
        building.herd_product_carries.clear();
        building.recipe_state.culture = Some("connachta".into());
        building.employment.fill(Employment::default());
        let mut jobs = BTreeMap::new();
        for (method, count) in definition.methods.iter().zip(&building.method_levels) {
            if *count > 0 {
                for job in &method.jobs {
                    *jobs.entry(job.id.clone()).or_insert(0) += u64::from(job.places);
                }
            }
        }
        let workers = jobs.values().sum();
        building.employment[worker_pop] = Employment {
            jobs,
            workers,
            sex_jobs: BTreeMap::new(),
            labour: BTreeMap::new(),
        };
        for (pop, employment) in place.pops.iter_mut().zip(&building.employment) {
            pop.employment[building_index] = employment.clone();
        }
    }
    prepare_test_people(place);
    let mut trace = String::new();
    let mut exercise = [[0_u64; 6]; 3];
    for year in 768..=769 {
        for month in 1..=12 {
            for day in 1..=days_in_month(year, month).unwrap() {
                let date = Date {
                    year,
                    month,
                    day,
                    hour: 12,
                };
                let mut isolated_output = Vec::new();
                if day == 1 {
                    for (slot, index) in [0, 1, 3].into_iter().enumerate() {
                        let mut isolated = state.clone();
                        for (other, building) in isolated.places[0].buildings.iter_mut().enumerate()
                        {
                            if other != index {
                                building.method_levels.fill(0);
                                building.level_records.clear();
                                building.levels = 0;
                                building.employment.fill(Employment::default());
                                building.herds.clear();
                                building.recipe_state.fleece.clear();
                                building.herd_birth_carries.clear();
                                building.herd_death_carries.clear();
                                building.herd_grazing_sums.clear();
                            }
                        }
                        for pop in &mut isolated.places[0].pops {
                            for (other, employment) in pop.employment.iter_mut().enumerate() {
                                if other != index {
                                    *employment = Employment::default();
                                }
                            }
                        }
                        let isolated_ledger =
                            run_daily_economy(&rules, &mut isolated, date).unwrap();
                        exercise[slot][0] += isolated_ledger.herd_births.iter().sum::<u64>();
                        exercise[slot][1] += isolated_ledger.herd_deaths.iter().sum::<u64>();
                        exercise[slot][2] += isolated_ledger.herd_slaughter.iter().sum::<u64>();
                        exercise[slot][3] += isolated_ledger.produced[cow_milk];
                        if month == 7 {
                            exercise[slot][4 + usize::from(year - 768)] +=
                                isolated_ledger.produced[wool];
                        }
                        isolated_output.push(isolated_ledger.produced);
                    }
                }
                let ledger = run_daily_economy(&rules, &mut state, date)
                    .unwrap_or_else(|error| panic!("herd trace {date:?}: {error:?}"));
                let place = &state.places[0];
                // The accepted literals predate horses and fuel goods. Project the added species and goods
                // from the output, while the full shipped rules and state drive the simulation.
                let goods = rules
                    .goods
                    .iter()
                    .position(|good| good.id == "hardwood")
                    .unwrap();
                assert_eq!(
                    rules.goods[goods..goods + 3]
                        .iter()
                        .map(|g| g.id.as_str())
                        .collect::<Vec<_>>(),
                    ["hardwood", "peat", "horses"]
                );
                let herds: Vec<_> = place
                    .buildings
                    .iter()
                    .map(|b| &b.herds[..b.herds.len().min(3)])
                    .collect();
                let stocks: Vec<_> = place.buildings.iter().map(|b| &b.stock[..goods]).collect();
                let pop_stocks: Vec<_> = place.pops.iter().map(|p| &p.stock[..goods]).collect();
                let wages: Vec<_> = place
                    .buildings
                    .iter()
                    .map(|b| (&b.wage_offers, &b.wage_arrears, &b.wage_current))
                    .collect();
                let isolated_output: Vec<_> = isolated_output.iter().map(|w| &w[..goods]).collect();
                let mut consumption = ledger.daily_consumption.clone();
                if let Some(d) = &mut consumption {
                    for v in [
                        &mut d.stock_before,
                        &mut d.butchered,
                        &mut d.opened,
                        &mut d.ticked,
                        &mut d.lost,
                        &mut d.stock_after,
                    ] {
                        v.truncate(goods);
                    }
                    for v in [
                        &mut d.herds_before,
                        &mut d.herd_slaughter,
                        &mut d.herds_after,
                    ] {
                        v.truncate(3);
                    }
                }
                writeln!(trace, "{year}-{month:02}-{day:02} {herds:?} {:?} {:?} {:?} {:?} {stocks:?} {pop_stocks:?} {wages:?} {isolated_output:?} {:?} {:?}", &ledger.herd_births[..3], &ledger.herd_deaths[..3], &ledger.herd_slaughter[..3], &ledger.produced[..goods], &place.prices_milli[..goods], consumption).unwrap();
            }
        }
    }
    (trace, exercise)
}

#[test]
#[ignore = "year-scale: steps two years of a herd fixture; it runs only in the methods.year group, and only when the owner asks for it"]
fn shipped_herd_daily_pause_witness() {
    let (trace, exercise) = herd_daily_trace(true);
    for (index, counts) in exercise.iter().enumerate() {
        assert!(
            counts[3] > 0,
            "building {index} must exercise milking: {counts:?}"
        );
    }
    assert!(
        exercise
            .iter()
            .any(|counts| counts.iter().all(|count| *count > 0)),
        "at least one building exercises births, deaths, butchering, milking and both June clips: {exercise:?}"
    );
    assert_eq!(
        trace,
        include_str!("../../../economy/tests/herd_paused_daily.txt")
    );
}

#[test]
#[ignore = "year-scale: steps two years of an unfed herd fixture; it runs only in the methods.year group, and only when the owner asks for it"]
fn shipped_herd_starvation_pause_witness() {
    let (trace, _) = herd_daily_trace(false);
    assert_eq!(
        trace,
        include_str!("../../../economy/tests/herd_paused_starvation.txt")
    );
}
