//! Fixtures shared by the trade and demographic tests.

use super::*;

/// Four-method fixture for the existing demographic transition witnesses. Animal-method integration has separate shipped-rule tests.
pub(super) fn demography_fixture_rules() -> Rules {
    let mut rules = herd_rules();
    let shipped = fixtures::shipped();
    let source = shipped
        .buildings
        .iter()
        .find(|building| building.id == "demesne")
        .unwrap();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    farm.methods.truncate(4);
    let demesne = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "demesne")
        .unwrap();
    let jobs = [
        ("milking", "milkers", 2),
        ("cattle_herding", "herder", 1),
        ("butchering", "butcher", 1),
    ]
    .into_iter()
    .map(|(method, job, places)| {
        let mut value = source
            .methods
            .iter()
            .find(|item| item.id == method)
            .unwrap()
            .jobs
            .iter()
            .find(|item| item.id == job)
            .unwrap()
            .clone();
        value.places = places;
        value
    })
    .collect::<Vec<_>>();
    demesne.methods.truncate(1);
    demesne.methods[0].jobs.extend(jobs);
    rules
}

/// A date in March 768 at an hour.
pub(super) fn at(day: u8, hour: u8) -> Date {
    Date {
        year: 768,
        month: 3,
        day,
        hour,
    }
}

pub(super) fn hours(date: Date) -> u64 {
    GameTime::from_date(date).unwrap().hours()
}

pub(super) fn state_of(place: PlaceState) -> EconomyState {
    EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place],
        trade: TradeCounters::default(),
    }
}

pub(super) fn wood(rules: &Rules) -> usize {
    good(rules, "hardwood")
}

/// Every pop but `only` has no workers at home, so no job can hire any of theirs.
pub(super) fn only_workers(place: &mut PlaceState, only: usize, workers: u64) {
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.workers = if index == only { workers } else { 0 };
    }
}

/// A farm of no levels in which `pop` works with `workers`, whose committed offer is 6,000 (6 value units for each head
/// for a month), so one head for one day is worth 201.
pub(super) fn farm_workers(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    workers: u64,
) -> usize {
    let farm = add_building(rules, place, "farm", 0);
    let employment = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: if workers == 0 {
            BTreeMap::new()
        } else {
            BTreeMap::from([("peasant_labour".into(), workers)])
        },
        workers,
        labour: BTreeMap::new(),
    };
    place.buildings[farm].employment[pop] = employment.clone();
    place.pops[pop].employment[farm] = employment;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6000);
    farm
}

pub(super) fn activate_farm(rules: &Rules, place: &mut PlaceState, farm: usize) {
    place.buildings[farm].method_levels[0] = 1;
    tests::sync_levels(rules, &mut place.buildings[farm]);
    place.buildings[farm].levels = 1;
}

pub(super) fn kind(rules: &Rules, id: &str) -> u32 {
    u32::try_from(rules.vehicles.iter().position(|v| v.id == id).unwrap()).unwrap()
}

/// Two traders' jobs and a build that frees the one hand at home at noon of `day` of March: the place of the case.
pub(super) fn competing_hands(day: u8) -> (Rules, EconomyState) {
    let mut rules = herd_rules();
    // Keep the active job and grain output, without non-cattle herd outputs
    // whose production seasons this trade fixture does not provide.
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods[0];
    method.annual_output.retain(|good, _| good == "oats");
    method.made_by.retain(|good, _| good == "oats");
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood"]);
    only_workers(&mut place, PEASANT, 1);
    let farm = farm_workers(&rules, &mut place, PEASANT, 1);
    // The saved job must belong to an active method for the cell-aware roster.
    place.buildings[farm].method_levels[0] = 1;
    tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].levels = 1;
    // The peasants' store is empty, so it has room for the wage whatever the day's eating and payday leave of its people.
    place.pops[PEASANT].stock.fill(0);
    for pop in [PEASANT, CLERGY, THIRD] {
        place.pops[pop].stock[wood(&rules)] = 2;
    }
    for pop in [CLERGY, THIRD] {
        spare(&rules, &mut place, pop, "oats", 5);
    }
    tests::prepare_test_people(&mut place);
    let mut state = state_of(place);
    let start = hours(at(day, 8));
    for pop in [PEASANT, CLERGY, THIRD] {
        state
            .order_build(&rules, 0, pop, "hand_cart", start)
            .unwrap();
    }
    (rules, state)
}
