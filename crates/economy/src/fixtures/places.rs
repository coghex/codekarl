//! Shared people, buildings, ownership and storehouses of a fixture place.

use super::good;
use crate::{
    BuildingForm, BuildingState, Digging, Employment, LevelRecord, LevelRecords, LocalTools,
    MATURE_PAYDAYS, PlaceState, RecipeState, Rules, StorehouseAccounts, WAGE_HISTORY_MONTHS,
    WorkersPart, building_condition, derive_level_sums, disease, population, upkeep,
    workshop_earnings,
};
use std::collections::BTreeMap;

/// Every pop of the place has `people` people, all workers.
pub fn small(place: &mut PlaceState, people: u64) {
    for pop in &mut place.pops {
        pop.workers = people;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = people;
        pop.clothing_state.balance_tenths = people * 10 * 365;
    }
}

/// Everybody of one pop of the place is gone.
pub fn leave_nobody(place: &mut PlaceState, pop: usize) {
    let pop = &mut place.pops[pop];
    pop.workers = 0;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.disease_state = disease::DiseaseStates::default();
}

pub fn building_state(rules: &Rules, kind: &str, levels: u32, pops: usize) -> BuildingState {
    let goods = rules.goods.len();
    let methods = rules
        .buildings
        .iter()
        .find(|item| item.id == kind)
        .unwrap()
        .methods
        .len();
    BuildingState {
        form: BuildingForm::WattleClay,
        condition: building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        workers_part: WorkersPart::default(),
        digging: Digging::default(),
        storage: None,
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: LocalTools::default(),
        heir: None,
        opening_owner: None,
        owner_type: None,
        abandoned: false,
        kind: kind.to_owned(),
        levels,
        units: if methods == 0 { 0 } else { levels },
        method_levels: vec![0; methods],
        level_records: LevelRecords::default(),
        herds: Vec::new(),
        employment: vec![Employment::default(); pops],
        stock: vec![0; goods],
        storehouse_accounts: None,
        production_carries: vec![vec![0; goods]; methods],
        method_suitability: vec![vec![0; goods]; methods],
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: Vec::new(),
        herd_grazing_sums: Vec::new(),
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),

        fee_pending: vec![0; goods],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    }
}

/// Let a building's workers below its head be of these kinds, in this order: for tests of what does not turn on the shipped lists.
pub fn hire_kinds(rules: &mut Rules, building: &str, kinds: &[&str]) {
    let mut buildings = rules.buildings.iter_mut();
    let building = buildings.find(|item| item.id == building).unwrap();
    let jobs = building.methods.iter_mut().flat_map(|item| &mut item.jobs);
    for job in jobs.filter(|job| !job.manager) {
        job.pop_types = kinds.iter().map(|&kind| kind.to_owned()).collect();
    }
}

pub fn add_building(rules: &Rules, place: &mut PlaceState, kind: &str, levels: u32) -> usize {
    let mut building = building_state(rules, kind, levels, place.pops.len());
    building.employment = vec![Employment::default(); place.pops.len()];
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    place.buildings.len() - 1
}

/// Give a fixture pop ownership under the jobs model.
pub fn own(place: &mut PlaceState, building: usize, pop: usize, owners: u64) {
    let kind = place.buildings[building].kind.clone();
    let id = match kind.as_str() {
        "monastery" => "monks",
        "demesne" => "field_hands",
        "storehouse" => "keepers",
        _ => "peasant_labour",
    };
    let mut job = Employment::default();
    if owners > 0 {
        job.jobs.insert(id.to_owned(), owners);
        job.workers = owners;
    }
    place.buildings[building].employment[pop] = job.clone();
    place.pops[pop].employment[building] = job;
    if kind == "demesne" || kind == "storehouse" {
        place.buildings[building].heir = (owners > 0).then(|| u32::try_from(pop).unwrap());
    }
}

/// Gives a pop a day's capacity of `ml` through a one-level building of its own kind, `farm` for the first pop, `monastery` for the
/// second and `demesne` for the third, the building's number set by the case.
pub fn capacity(rules: &mut Rules, place: &mut PlaceState, pop: usize, ml: u64) {
    let kind = ["farm", "monastery", "demesne"][pop];
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == kind)
        .unwrap();
    def.market_capacity_ml_per_unit = ml;
    def.market_capacity_g_per_unit = ml;
    let building = add_building(rules, place, kind, 1);
    own(place, building, pop, 1);
}

pub fn storehouse(rules: &Rules, place: &mut PlaceState) -> usize {
    let house = add_building(rules, place, "storehouse", 1);
    place.buildings[house].method_levels = vec![1, 1, 1];
    place.buildings[house].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![vec![0; rules.goods.len()]; place.pops.len()],
        communal: vec![0; rules.goods.len()],
    });
    house
}

pub fn account(place: &mut PlaceState, house: usize, pop: usize, good_index: usize, units: u64) {
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[pop][good_index] += units;
    place.buildings[house].stock[good_index] += units;
}

/// A one-level farm of `head` cattle, owned by the `owners` (pop, positions) and worked by 100 hired hands, whose store takes the
/// payments for an animal sold from it.
pub fn cattle_farm(
    rules: &Rules,
    place: &mut PlaceState,
    head: u64,
    owners: &[(usize, u64)],
) -> usize {
    let building = add_building(rules, place, "farm", 1);
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let farming = definition
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap();
    let farm = &mut place.buildings[building];
    farm.method_levels[farming] = 1;
    farm.level_records = vec![LevelRecord {
        ore_claim: None,
        ore_factor_pm: 1000,
        weight_pm: 1000,
        boat: None,
        boat_wear: crate::state_records::work::BoatWear::default(),
        paused: false,
        number: 0,
        method: u32::try_from(farming).unwrap(),
        ground: Some("pasture".into()),
        paydays: MATURE_PAYDAYS,
        unpaid_work: BTreeMap::new(),
        upkeep_year: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        shear_month: upkeep::ShearMonth::default(),
        last_switch: None,
        byproduct_carries: BTreeMap::new(),
        paydays_at_pause: None,
        paused_month: None,
    }]
    .into();
    farm.herds = vec![0; rules.herd_species.len()];
    farm.herds[0] = head;
    farm.herd_birth_carries = vec![0; rules.herd_species.len()];
    farm.herd_death_carries = vec![0; rules.herd_species.len()];
    (farm.method_suitability, farm.herd_grazing_sums) =
        derive_level_sums(rules, definition, &farm.level_records).unwrap();
    for &(pop, positions) in owners {
        own(place, building, pop, positions);
    }
    let total_positions: u64 = owners.iter().map(|(_, positions)| positions).sum();
    for &(pop, positions) in owners {
        let hands = 100 * positions / total_positions;
        place.buildings[building].employment[pop].workers = hands;
        place.buildings[building].employment[pop]
            .jobs
            .insert("peasant_labour".into(), hands);
        place.pops[pop].employment[building].workers = hands;
        place.pops[pop].employment[building]
            .jobs
            .insert("peasant_labour".into(), hands);
    }
    building
}

pub fn stock(rules: &Rules, place: &PlaceState, pop: usize, id: &str) -> u64 {
    place.pops[pop].stock[good(rules, id)]
}

pub fn head(place: &PlaceState, building: usize) -> u64 {
    place.buildings[building].herds[0]
}
