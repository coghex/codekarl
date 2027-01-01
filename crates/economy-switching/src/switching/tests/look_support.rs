//! Looks and moves with an offer for every job. `ck-economy-world` reads this file by path for its tests of whole days (CK-915).

use super::*;

#[expect(
    clippy::too_many_arguments,
    reason = "The wrapper preserves the forecast API while supplying test offers."
)]
pub(super) fn test_look_in_year(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    let mut place = place.clone();
    for building in &mut place.buildings {
        if let Ok(def) = definition(rules, building) {
            test_offers(def, building);
        }
    }
    look_in_year(rules, &place, land, building, month, year, prices, jobs)
}

pub(super) fn test_offers(def: &BuildingType, building: &mut BuildingState) {
    for method in &def.methods {
        for job in &method.jobs {
            building.wage_offers.entry(job.id.clone()).or_insert(0);
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "The test wrapper supplies the complete offer table before the switch."
)]
pub(super) fn test_make_move(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
    entry: &MoveLook,
    year: u16,
    month: u8,
    quality: u16,
    ledger: &mut crate::PlaceProductionLedger,
) -> Result<(), DataError> {
    let def = definition(rules, &place.buildings[index])?;
    test_offers(def, &mut place.buildings[index]);
    let prices = place.prices_milli.clone();
    let (sources, groups) = levels_of(entry);
    make_move(
        rules,
        place,
        index,
        &sources,
        &groups,
        year,
        month,
        &prices,
        &crate::FarmlandQuality::uniform(quality),
        ledger,
        0,
    )
}

/// The levels a move gives up and the ones it founds, without claims.
pub(super) fn levels_of(entry: &MoveLook) -> (Vec<u32>, Vec<LevelGroup>) {
    let Some(plan) = &entry.plan else {
        let group = level_group(entry.method, std::slice::from_ref(&entry.ground));
        return (vec![entry.level], vec![group]);
    };
    let groups = plan
        .feeders
        .iter()
        .map(|levels| level_group(levels.method as usize, &levels.grounds))
        .chain([level_group(entry.method, &plan.grounds)])
        .collect();
    (plan.sources.clone(), groups)
}

pub(super) fn level_group(method: usize, grounds: &[Option<String>]) -> LevelGroup {
    LevelGroup::without_ore(method, grounds.to_vec())
}

/// The five-unit farm of the splitting cases: one 5-unit level that makes almost nothing, a one-unit `processor` target, and
/// `workers` hands to staff the processors, with the prices all 1,000.
pub(super) fn five_unit_farm(workers: u64) -> (Rules, PlaceState, LandCounts, Vec<u64>) {
    let (mut rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.herds.clear();
    def.methods.truncate(2);
    let job = crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: "maker".into(),
        places: 1,
        pop_types: vec!["peasant".into()],
        wage_weight_pm: 1000,
        manager: false,
    };
    def.methods[0].jobs = vec![job.clone()];
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 1)]);
    def.methods[0].made_by = BTreeMap::from([("oats".into(), "maker".into())]);
    def.methods[1] = def.methods[0].clone();
    def.methods[1].id = "processor".into();
    def.methods[1].resource = "none".into();
    def.methods[1].size_units = 1;
    def.methods[1].annual_output.insert("oats".into(), 10_000);
    def.methods[1].grows = false;
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 0;
        pop.employment = vec![crate::Employment::default(); 2];
    }
    place.pops[0].workers = workers;
    let mut entry = crate::Employment {
        sex_jobs: BTreeMap::new(),
        workers,
        ..crate::Employment::default()
    };
    entry.jobs.insert("maker".into(), workers);
    place.pops[0].employment[0] = entry.clone();
    let building = &mut place.buildings[0];
    building.employment = vec![crate::Employment::default(); place.pops.len()];
    building.employment[0] = entry;
    building.method_levels = vec![1, 0];
    building.production_carries.truncate(2);
    building.method_suitability.truncate(2);
    building.level_records[0].unpaid_work = seasonal_accounts(
        &rules,
        rules.buildings.iter().find(|b| b.id == "farm").unwrap(),
        &rules
            .buildings
            .iter()
            .find(|b| b.id == "farm")
            .unwrap()
            .methods[0],
    );
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        sea: 0,
        ..Default::default()
    };
    let prices = vec![1000; rules.goods.len()];
    (rules, place, land, prices)
}
