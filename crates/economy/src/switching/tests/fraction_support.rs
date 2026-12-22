//! Fixtures shared across forecasts, sizing and worker placement tests.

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
    make_move(
        rules,
        place,
        index,
        entry,
        &[],
        year,
        month,
        &prices,
        quality,
        ledger,
        0,
    )
}

pub(super) fn fixture(annual: u64, good: &str) -> (Rules, PlaceState) {
    let mut rules = crate::tests::level_rules();
    rules.fertility_reference_pm = 1000;
    let mut other = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .clone();
    other.id = "other".into();
    other.herds.clear();
    other.methods.truncate(4);
    other.methods[0].annual_output = BTreeMap::from([(good.into(), annual)]);
    rules
        .building_costs
        .insert("other".into(), rules.building_costs["farm"].clone());
    rules.buildings.push(other);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    crate::tests::farm_with(
        &rules,
        &mut state,
        vec![crate::tests::level(0, 0, Some("pasture"), 13)],
    );
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    place.buildings[0].herds.fill(0);
    let mut producer = place.buildings[0].clone();
    producer.kind = "other".into();
    producer.method_levels.truncate(4);
    producer.production_carries.truncate(4);
    producer.method_suitability.truncate(4);
    producer.herds.clear();
    producer.herd_birth_carries.clear();
    producer.herd_death_carries.clear();
    producer.herd_product_carries.clear();
    producer.herd_grazing_sums.clear();
    place.buildings.push(producer);
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    (rules, state.places.remove(0))
}

pub(super) fn ranked_transfer_fixture() -> (Rules, PlaceState, BuildingType) {
    let (mut rules, mut place) = fixture(100, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].kind = "peasant".into();
    place.pops[1].kind = "peasant".into();
    place.pops[0].workers = 1;
    place.pops[1].workers = 1;
    place.prices_milli.fill(1000);
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    let base = def.methods[0].clone();
    def.methods = [("high", 240_000), ("middle", 120_000), ("low", 1200)]
        .into_iter()
        .map(|(id, output)| {
            let mut method = base.clone();
            method.id = id.into();
            method.jobs = vec![crate::ProductionJob {
                activity: 2,
                sex_max: None,
                sex_target: None,
                id: id.into(),
                places: 1,
                pop_types: vec!["peasant".into()],
                wage_weight_pm: 1000,
                manager: false,
            }];
            method.annual_output = BTreeMap::from([("oats".into(), output)]);
            method.made_by = BTreeMap::from([("oats".into(), id.into())]);
            method
        })
        .collect();
    let def = def.clone();
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = Some(0);
    let record = building.level_records[0].clone();
    building.level_records = (0..3)
        .map(|method| {
            let mut record = record.clone();
            record.number = method;
            record.method = method;
            record
        })
        .collect();
    building.method_levels = vec![1, 1, 1];
    building.levels = 3;
    building.wage_offers = ["high", "middle", "low"]
        .into_iter()
        .map(|id| (id.into(), 1_000_000))
        .collect();
    building.employment.fill(crate::Employment::default());
    (rules, place, def)
}

pub(super) fn capacity_review_fixture() -> (Rules, PlaceState, LandCounts, Vec<u64>) {
    let (mut rules, mut place) = fixture(100, "oats");
    for good in &mut rules.goods {
        good.hunger_centi = 0;
        good.niceties_centi = 0;
        good.luxuries_centi = 0;
    }
    for pop_type in &mut rules.pop_types {
        pop_type.fuel_need_milli_day = 0;
    }
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods.truncate(2);
    let job = crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: "maker".into(),
        places: 5,
        pop_types: vec!["peasant".into()],
        wage_weight_pm: 1000,
        manager: false,
    };
    def.methods[0].jobs = vec![job];
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 0)]);
    def.methods[0].made_by = BTreeMap::from([("oats".into(), "maker".into())]);
    def.methods[0].grows = false;
    def.methods[1] = def.methods[0].clone();
    def.methods[1].id = "processor".into();
    def.methods[1].resource = "none".into();
    def.methods[1].size_units = 1;
    def.methods[1].jobs[0].places = 1;
    def.methods[1].annual_output.insert("oats".into(), 10);
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 0;
        pop.employment = vec![crate::Employment::default()];
    }
    place.pops[0].workers = 5;
    let entry = crate::Employment {
        sex_jobs: BTreeMap::new(),
        workers: 5,
        jobs: BTreeMap::from([("maker".into(), 5)]),
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[0] = entry.clone();
    let building = &mut place.buildings[0];
    building.levels = 1;
    building.units = 5;
    building.method_levels = vec![1, 0];
    building.level_records.truncate(1);
    building.level_records[0].unpaid_work = BTreeMap::from([("oats".into(), Big::default())]);
    building.employment = vec![crate::Employment::default(); place.pops.len()];
    building.employment[0] = entry;
    building.production_carries.truncate(2);
    building.method_suitability.truncate(2);
    building.herds.fill(0);
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 20)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 20_000)]),
        fertile_cells: 20,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 20)]),
        sea: 0,
        ..Default::default()
    };
    let prices = vec![1; rules.goods.len()];
    (rules, place, land, prices)
}
