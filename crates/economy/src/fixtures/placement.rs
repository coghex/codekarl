//! A farm beside a second producer, and buildings whose workers look for a place.

use std::collections::BTreeMap;

use crate::{BuildingType, PlaceState, Rules};

/// A farm with one field and a second building that makes `annual` of `good` in a year, in a place where nobody works.
pub fn two_producers(annual: u64, good: &str) -> (Rules, PlaceState) {
    let mut rules = crate::fixtures::level_rules();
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
    let mut state = crate::fixtures::shipped_production_fixture(&rules);
    crate::fixtures::farm_with(
        &rules,
        &mut state,
        vec![crate::fixtures::level(0, 0, Some("pasture"), 13)],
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

pub fn ranked_transfer_fixture() -> (Rules, PlaceState, BuildingType) {
    let (mut rules, mut place) = two_producers(100, "oats");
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

/// Add a one-level lumber camp of the nobles, abandoned with none of them left. It keeps a repair plan, owes a peasant and a
/// labourer, and offers `below` the peasants' minimum wage. Returns its index.
pub fn add_abandoned_camp(rules: &Rules, place: &mut PlaceState, below: u64) -> usize {
    use crate::fixtures::PEASANT;
    let slot = crate::fixtures::add_building(rules, place, "lumber_camp", 1);
    let pop = &place.pops[PEASANT];
    let minimum =
        crate::wages::pop_minimum_wage(rules, &place.prices_milli, pop, &pop.kind).unwrap();
    let camp = &mut place.buildings[slot];
    camp.owner_type = Some("noble".into());
    camp.units = 5;
    camp.method_levels[0] = 1;
    crate::fixtures::sync_levels(rules, camp);
    camp.level_records[0].paydays = 0;
    camp.wage_offers.insert("fellers".into(), minimum - below);
    camp.wage_arrears = BTreeMap::from([(0, 500), (2, 300)]);
    camp.wage_current = BTreeMap::from([(0, 40)]);
    camp.condition.repair_intent = Some(crate::building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::new(),
        plan: None,
    });
    camp.abandoned = true;
    slot
}

/// A two-level storehouse after an abandoned camp and a farm that the peasants own, with `keepers` labourers (none or one) keeping
/// it: the peasants own it too. Returns its index.
pub fn storehouse_after_a_peasant_farm(keepers: u64) -> (Rules, PlaceState, usize) {
    use crate::{fixtures::PEASANT, population::Sex};
    const LABOURER: usize = 2;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 3);
    assert_eq!(add_abandoned_camp(&rules, &mut place, 1), 0);
    let farm = crate::fixtures::add_building(&rules, &mut place, "farm", 1);
    crate::fixtures::own(&mut place, farm, PEASANT, 1);
    let store = crate::fixtures::add_building(&rules, &mut place, "storehouse", 2);
    let building = &mut place.buildings[store];
    building.method_levels = vec![1, 1, 0];
    if keepers > 0 {
        assert!(building.employment[LABOURER].add_sex_job("keepers", Sex::Man, keepers));
    }
    place.pops[LABOURER].employment[store] = building.employment[LABOURER].clone();
    assert_eq!(
        crate::resolve_owner_shares(&mut place.clone(), store).unwrap(),
        [1000, 0, 0]
    );
    (rules, place, store)
}

/// The row of one of the peasants' men who comes back after his place in `job` was released.
pub fn released_man(building: usize, job: &str) -> crate::away::AwayRow {
    crate::away::AwayRow {
        building: Some(u32::try_from(building).unwrap()),
        job: Some(job.into()),
        sex: crate::population::Sex::Man,
        count: 1,
        flagged: 1,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [1, 0, 0, 0],
    }
}

/// An abandoned camp's place before and after a peasant whose place there was released comes back to an offer `below` their minimum.
pub fn return_to_an_abandoned_camp(below: u64) -> (Rules, PlaceState, PlaceState) {
    use crate::fixtures::PEASANT;
    let mut rules = crate::fixtures::shipped();
    crate::fixtures::hire_kinds(&mut rules, "lumber_camp", &["peasant", "labourer"]);
    let mut place = crate::fixtures::place(&rules, 3);
    let camp = add_abandoned_camp(&rules, &mut place, below);
    let before = place.clone();
    let rows = [released_man(camp, "fellers")];
    crate::worker_settlement::offer_flagged_returns(
        &rules,
        &mut place,
        PEASANT,
        &rows,
        1,
        &crate::FarmlandQuality::uniform(1000),
        0,
    )
    .unwrap();
    (rules, before, place)
}
