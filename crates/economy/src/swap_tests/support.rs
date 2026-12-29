//! Shared swap rules, ownership, stock, storehouse and herd fixtures.

use std::collections::BTreeMap;

use super::*;

/// The profiles of the hunger cases: every pop eats fish alone, and wants herbs and beeswax for comfort, so a pop's days of food are
/// its pounds of fish over ten (six people need 600 centi a day, a pound of fish gives 60).
pub(super) fn hunger_rules() -> Rules {
    let mut rules = rules();
    rules.food_energy.basal_pm = 1000;
    rules.food_energy.basal[1][0] = [0, 999];
    rules.food_energy.nonjob_activity_half_met[1] = 2;
    let fish = good(&rules, "white_fish");
    rules.goods[fish].kcal = 600;
    // Hunger-threshold cases use fish as a stable unit of food; separate
    // CK-518 witnesses exercise fresh fish and its spoilage.
    rules.goods[fish].spoil_ppm = 0;
    for kind in ["peasant", "clergy", "labourer", "noble"] {
        rules.diet_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([("white_fish".to_owned(), 1000)]),
        );
        rules.comfort_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([
                (
                    "niceties".to_owned(),
                    BTreeMap::from([("herbs".to_owned(), 500), ("beeswax".to_owned(), 500)]),
                ),
                ("luxuries".to_owned(), BTreeMap::new()),
            ]),
        );
    }
    rules.validate("fixture").unwrap();
    rules
}

/// Every pop of the place has `people` people, all workers.
pub(crate) fn small(place: &mut PlaceState, people: u64) {
    for pop in &mut place.pops {
        pop.workers = people;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = people;
        pop.clothing_state.balance_tenths = people * 10 * 365;
    }
}

/// Everybody of one pop of the place is gone.
pub(crate) fn leave_nobody(place: &mut PlaceState, pop: usize) {
    let pop = &mut place.pops[pop];
    pop.workers = 0;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.disease_state = disease::DiseaseStates::default();
}

pub(crate) fn building_state(rules: &Rules, kind: &str, levels: u32, pops: usize) -> BuildingState {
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
        paused_owners: std::collections::BTreeMap::new(),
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
        wage_offers: std::collections::BTreeMap::new(),
        wage_arrears: std::collections::BTreeMap::new(),
        wage_current: std::collections::BTreeMap::new(),

        fee_pending: vec![0; goods],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: std::collections::BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    }
}

/// Let a building's workers below its head be of these kinds, in this order: for tests of what does not turn on the shipped lists.
pub(crate) fn hire_kinds(rules: &mut Rules, building: &str, kinds: &[&str]) {
    let mut buildings = rules.buildings.iter_mut();
    let building = buildings.find(|item| item.id == building).unwrap();
    let jobs = building.methods.iter_mut().flat_map(|item| &mut item.jobs);
    for job in jobs.filter(|job| !job.manager) {
        job.pop_types = kinds.iter().map(|&kind| kind.to_owned()).collect();
    }
}

pub(crate) fn add_building(
    rules: &Rules,
    place: &mut PlaceState,
    kind: &str,
    levels: u32,
) -> usize {
    let mut building = building_state(rules, kind, levels, place.pops.len());
    building.employment = vec![Employment::default(); place.pops.len()];
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    place.buildings.len() - 1
}

/// Give a fixture pop ownership under the jobs model.
pub(crate) fn own(place: &mut PlaceState, building: usize, pop: usize, owners: u64) {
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
pub(crate) fn capacity(rules: &mut Rules, place: &mut PlaceState, pop: usize, ml: u64) {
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

pub(crate) fn stock(rules: &Rules, place: &PlaceState, pop: usize, id: &str) -> u64 {
    place.pops[pop].stock[good(rules, id)]
}

pub(super) fn position(rules: &Rules, place: &PlaceState, pop: usize, id: &str) -> (u128, u128) {
    let found = pop_position(rules, place, pop, good(rules, id)).unwrap();
    (found.spare, found.want)
}

pub(crate) fn exchange(rules: &Rules, place: &mut PlaceState) {
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place.clone()],
        trade: TradeCounters::default(),
    };
    swap::run_daily_swaps(rules, &mut state).unwrap();
    *place = state.places.remove(0);
}

/// Every pop's store and account of every good, and the building stocks: the whole of what an exchange could change.
pub(super) fn goods_everywhere(place: &PlaceState) -> Vec<Vec<u64>> {
    let mut all = place
        .pops
        .iter()
        .map(|pop| pop.stock.clone())
        .collect::<Vec<_>>();
    for building in &place.buildings {
        all.push(building.stock.clone());
        if let Some(accounts) = &building.storehouse_accounts {
            all.extend(accounts.pops.iter().cloned());
            all.push(accounts.communal.clone());
        }
    }
    all
}

/// The place's physical total of each good: the pops' stores plus the storehouse's stock.
pub(super) fn total(rules: &Rules, place: &PlaceState) -> Vec<u64> {
    let mut sum = vec![0_u64; rules.goods.len()];
    for pop in &place.pops {
        for (index, units) in pop.stock.iter().enumerate() {
            sum[index] += units;
        }
    }
    for building in &place.buildings {
        for (index, units) in building.stock.iter().enumerate() {
            sum[index] += units;
        }
    }
    sum
}

/// The case of the design's example A, one turn by the named starter: oats 101, fish 30; the peasants have 20 bushels spare and want
/// 40 lb of fish, the monks 25 lb spare and want 6 bushels. Only `starter` has capacity (a day's, `ml`).
pub(super) fn example_a(starter: usize, ml: u64) -> (Rules, PlaceState) {
    let mut rules = rules();
    // Example A uses the old keeping fish as a fixed-price trade commodity.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    let mut place = place(&rules, 2);
    set_price(&rules, &mut place, "oats", 101);
    set_price(&rules, &mut place, "white_fish", 30);
    spare(&rules, &mut place, PEASANT, "oats", 20);
    want(&rules, &mut place, PEASANT, "white_fish", 40);
    spare(&rules, &mut place, CLERGY, "white_fish", 25);
    want(&rules, &mut place, CLERGY, "oats", 6);
    // The other goods sit at their targets, so nothing else is offered or wanted.
    settle_the_rest(&rules, &mut place, &["oats", "white_fish"]);
    capacity(&mut rules, &mut place, starter, ml);
    (rules, place)
}

pub(crate) fn storehouse(rules: &Rules, place: &mut PlaceState) -> usize {
    let house = add_building(rules, place, "storehouse", 1);
    place.buildings[house].method_levels = vec![1, 1, 1];
    place.buildings[house].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![vec![0; rules.goods.len()]; place.pops.len()],
        communal: vec![0; rules.goods.len()],
    });
    house
}

pub(crate) fn account(
    place: &mut PlaceState,
    house: usize,
    pop: usize,
    good_index: usize,
    units: u64,
) {
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[pop][good_index] += units;
    place.buildings[house].stock[good_index] += units;
}

/// Fills the storehouse's grain kind with the communal account's filler so that exactly `free_ml` of its volume is free.
pub(super) fn fill_grain_room_to(
    rules: &mut Rules,
    place: &mut PlaceState,
    house: usize,
    free_ml: u128,
) {
    let peas = good(rules, "peas_beans");
    rules.goods[peas].volume_ml = 1;
    let capacity = 36_000_000_u128;
    let used: u128 = rules
        .goods
        .iter()
        .zip(&place.buildings[house].stock)
        .filter(|(item, _)| storehouse_group(&item.id) == Some(0))
        .map(|(item, units)| u128::from(item.volume_ml) * u128::from(*units))
        .sum();
    let filler = u64::try_from(capacity - free_ml - used).unwrap();
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[peas] = filler;
    place.buildings[house].stock[peas] = filler;
}

/// A pop's store takes no more of a good than it holds.
pub(super) fn at_its_limit(rules: &mut Rules, place: &PlaceState, pop: usize, id: &str) {
    let index = good(rules, id);
    let people = place.pops[pop].workers + place.pops[pop].dependents;
    rules.goods[index].pop_limit_milli = place.pops[pop].stock[index] * 1000 / people;
    // The limit's room is none: at most what the pop holds (the division may round the limit down a unit or two).
    assert!(
        u128::from(rules.goods[index].pop_limit_milli) * u128::from(people) / 1000
            <= u128::from(place.pops[pop].stock[index]),
        "{id}: the pop's store has no room for more"
    );
}

// CK-430 (trade part A): live animals in the swap and the herds' standard level (r163).

/// A one-level farm of `head` cattle, owned by the `owners` (pop, positions) and worked by 100 hired hands, whose store takes the
/// payments for an animal sold from it.
pub(crate) fn cattle_farm(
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
        boat_wear: boat_wear::BoatWear::default(),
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

pub(crate) fn head(place: &PlaceState, building: usize) -> u64 {
    place.buildings[building].herds[0]
}
