//! Shared shipped production, staffing and level-record fixtures.

use super::{good_at, shipped_rules};
use crate::level_records::seasonal_accounts;
use crate::{
    BuildingForm, BuildingState, CounterBuckets, Digging, EconomyState, Employment, LevelRecord,
    LevelRecords, LocalTools, MATURE_PAYDAYS, OpeningPeasantReservations, PlaceState, PlaceTrade,
    PlaceWaters, PopConsumption, PopGenetics, PopState, RecipeState, Rules, StorehouseAccounts,
    SupperState, TradeCounters, WAGE_HISTORY_MONTHS, Waters, WorkersPart, births,
    building_condition, cold, contracts, deaths, derive_level_sums, disease, food_plan,
    good_market, level_job_pools, population, security, upkeep, weight, workshop_earnings,
};
use ck_sim::Date;
use std::collections::BTreeMap;
use std::path::Path;

/// The ground fixture levels stand on: pasture, which `flatten_pasture` gives a suitability of 1000 for every good and
/// the first three species grazing of 1000, 400 and 1000, so a fixture level on it makes what the old fixtures' hand-set
/// sums of 1000 did.
pub const FLAT: &str = "pasture";

pub fn flatten_pasture(rules: &mut Rules) {
    let mut table = BTreeMap::new();
    for good in &rules.goods {
        table.insert(good.id.clone(), 1000_u16);
    }
    for building in &rules.buildings {
        for method in &building.methods {
            if method.suitability != "none" {
                table.insert(method.suitability.clone(), 1000);
            }
        }
    }
    rules.suitability.insert(FLAT.to_owned(), table);
    let grazing = rules
        .herd_species
        .iter()
        .enumerate()
        .map(|(index, species)| {
            (
                species.animal.clone(),
                [1000, 400, 1000].get(index).copied().unwrap_or(1000),
            )
        })
        .collect();
    rules.grazing.insert(FLAT.to_owned(), grazing);
}

/// Rebuild a fixture building's level records from its method counts, every level mature on the flat ground (forest and bog
/// levels on their own), and its derived sums from the records.
pub fn sync_levels(rules: &Rules, building: &mut BuildingState) {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    if definition.methods.is_empty() {
        return;
    }
    building.method_levels.resize(definition.methods.len(), 0);
    building
        .production_carries
        .resize_with(definition.methods.len(), || vec![0; rules.goods.len()]);
    building.level_records.clear();
    for (method, count) in definition
        .methods
        .iter()
        .zip(building.method_levels.clone())
    {
        let ground = match method.resource.as_str() {
            "usable_land" => Some(FLAT.to_owned()),
            "sea" | "none" => None,
            other => Some(other.to_owned()),
        };
        let method_index = definition
            .methods
            .iter()
            .position(|item| item.id == method.id)
            .unwrap();
        for _ in 0..count {
            let number = u32::try_from(building.level_records.len()).unwrap();
            building.level_records.push(LevelRecord {
                ore_claim: None,
                ore_factor_pm: 1000,
                weight_pm: 1000,
                boat: None,
                boat_wear: crate::state_records::work::BoatWear::default(),
                paused: false,
                number,
                method: u32::try_from(method_index).unwrap(),
                ground: ground.clone(),
                paydays: MATURE_PAYDAYS,
                unpaid_work: seasonal_accounts(rules, definition, method),
                upkeep_year: BTreeMap::new(),
                unpaid_month: BTreeMap::new(),
                shear_month: upkeep::ShearMonth::default(),
                last_switch: None,
                byproduct_carries: BTreeMap::new(),
                paydays_at_pause: None,
                paused_month: None,
            });
        }
    }
    let (suitability, grazing) =
        derive_level_sums(rules, definition, &building.level_records).unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
}

pub fn sync_all_levels(rules: &Rules, state: &mut EconomyState) {
    for place in &mut state.places {
        for building in &mut place.buildings {
            sync_levels(rules, building);
        }
    }
}

pub fn shipped_production_fixture(rules: &Rules) -> EconomyState {
    assert_eq!(
        rules.suitability[FLAT]["oats"], 1000,
        "flatten the fixture's rules with flatten_pasture"
    );
    let mut state = shipped_production_fixture_unsynced(rules);
    sync_all_levels(rules, &mut state);
    state
}

#[expect(
    clippy::too_many_lines,
    reason = "The shipped production fixture keeps all rules-indexed state dimensions visible to its literal season test."
)]
fn shipped_production_fixture_unsynced(rules: &Rules) -> EconomyState {
    let goods = rules.goods.len();
    let empty_stock = vec![0; goods];
    let pop = |kind: &str, workers, employment| PopState {
        delivery_plan: births::DeliveryPlan::default(),
        leave_carry: 0,
        ageing: population::Ageing::default(),
        employment_allocations: Default::default(),
        condition_states: None,
        cell_weights: weight::CellWeights::default(),
        cold_state: cold::ColdState::default(),
        clothing_state: crate::state_records::body::ClothingState::default(),
        disease_state: disease::DiseaseStates::default(),
        death_plans: deaths::DeathPlans::default(),
        demography: deaths::DemographyCounters::default(),
        cells: population::Population::default(),
        id: 0,
        kind: kind.to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers,
        dependents: 0,
        employment,
        stock: empty_stock.clone(),
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![PlaceState {
            month_food_reference: None,
            market: good_market::Market::default(),
            month_opening_prices_milli: Vec::new(),
            supply_cache: crate::state_records::supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "fixture".to_owned(),
            pops: vec![
                pop(
                    "peasant",
                    10,
                    vec![
                        Employment {
                            sex_jobs: BTreeMap::new(),
                            jobs: BTreeMap::from([("peasant_labour".into(), 10)]),

                            workers: 10,
                            labour: BTreeMap::new(),
                        },
                        Employment::default(),
                        Employment::default(),
                    ],
                ),
                pop(
                    "clergy",
                    5,
                    vec![
                        Employment::default(),
                        Employment {
                            sex_jobs: BTreeMap::new(),
                            jobs: BTreeMap::new(),

                            workers: 0,
                            labour: BTreeMap::new(),
                        },
                        Employment::default(),
                    ],
                ),
                pop(
                    "labourer",
                    5,
                    vec![
                        Employment::default(),
                        Employment {
                            sex_jobs: BTreeMap::new(),
                            jobs: BTreeMap::from([("fishers".into(), 5)]),

                            workers: 5,
                            labour: BTreeMap::new(),
                        },
                        Employment::default(),
                    ],
                ),
            ],
            buildings: vec![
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
                    kind: "farm".to_owned(),
                    levels: 1,
                    units: 5,
                    method_levels: vec![1, 0, 0, 0],
                    level_records: vec![LevelRecord {
                        ore_claim: None,
                        ore_factor_pm: 1000,
                        weight_pm: 1000,
                        boat: None,
                        boat_wear: crate::state_records::work::BoatWear::default(),
                        paused: false,
                        number: 0,
                        method: 0,
                        ground: Some("pasture".to_owned()),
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
                    .into(),
                    herds: (0..rules.herd_species.len())
                        .map(|i| [9, 6, 5].get(i).copied().unwrap_or(0))
                        .collect(),
                    employment: vec![
                        Employment {
                            sex_jobs: BTreeMap::new(),
                            jobs: BTreeMap::from([("peasant_labour".into(), 10)]),

                            workers: 10,
                            labour: BTreeMap::new(),
                        },
                        Employment::default(),
                        Employment::default(),
                    ],
                    stock: empty_stock.clone(),
                    storehouse_accounts: None,
                    production_carries: vec![vec![0; goods]; 4],
                    method_suitability: vec![vec![1000; goods]; 4],
                    herd_birth_carries: vec![0; rules.herd_species.len()],
                    herd_death_carries: vec![0; rules.herd_species.len()],
                    recipe_state: RecipeState::default(),
                    herd_product_carries: vec![
                        0;
                        rules
                            .herd_species
                            .iter()
                            .map(|s| s.products.len())
                            .sum()
                    ],
                    herd_grazing_sums: (0..rules.herd_species.len())
                        .map(|i| [1000, 400, 1000].get(i).copied().unwrap_or(1000))
                        .collect(),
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
                },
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
                    kind: "monastery".to_owned(),
                    levels: 1,
                    units: 5,
                    method_levels: vec![0, 1],
                    level_records: LevelRecords::default(),
                    herds: Vec::new(),
                    employment: vec![
                        Employment::default(),
                        Employment {
                            sex_jobs: BTreeMap::new(),
                            jobs: BTreeMap::new(),

                            workers: 0,
                            labour: BTreeMap::new(),
                        },
                        Employment {
                            sex_jobs: BTreeMap::new(),
                            jobs: BTreeMap::from([("fishers".into(), 5)]),

                            workers: 5,
                            labour: BTreeMap::new(),
                        },
                    ],
                    stock: empty_stock.clone(),
                    storehouse_accounts: None,
                    production_carries: vec![vec![0; goods]; 2],
                    method_suitability: vec![vec![1000; goods]; 2],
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
                },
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
                    kind: "storehouse".to_owned(),
                    levels: 1,
                    units: 0,
                    method_levels: vec![1, 1, 1],
                    level_records: LevelRecords::default(),
                    herds: Vec::new(),
                    employment: vec![Employment::default(); 3],
                    stock: empty_stock,
                    storehouse_accounts: Some(StorehouseAccounts {
                        pops: vec![vec![0; goods]; 3],
                        communal: vec![0; goods],
                    }),
                    production_carries: Vec::new(),
                    method_suitability: Vec::new(),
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
                    fee_carries: vec![vec![0; goods]; 4],
                    wage_history: vec![0; 12],
                    paid_history: vec![0; WAGE_HISTORY_MONTHS],
                    paid_years: vec![0; WAGE_HISTORY_MONTHS],
                    labour_days: BTreeMap::new(),
                    earnings: workshop_earnings::WorkshopEarnings::default(),
                },
            ],
            prices_milli: vec![0; goods],
            prepared_m2: 0,
            development_pm: 0,
            price_drift_carries: Vec::new(),
            dh_months: vec![0; 12],
            dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
            dh_month_now: 0,
            dh_days_now: 0,
            waters: PlaceWaters::default(),
            last_market_orders: None,
            counters: CounterBuckets::default(),
            trade: PlaceTrade::default(),
            security: security::PlaceRecord::default(),
            dug_ground: Vec::new(),
            opening_food: Vec::new(),
            food_day: food_plan::FoodDay::default(),
            salted_meat_orders: 0,
        }],
        trade: TradeCounters::default(),
    }
}

pub fn stock_fixture_upkeep(rules: &Rules, building: &mut BuildingState) {
    // These production fixtures isolate staffing or timing with full upkeep.
    if building.storehouse_accounts.is_some() {
        return;
    }
    let wood = good_at(rules, "hardwood");
    let hemp = good_at(rules, "hemp");
    let tools = good_at(rules, "iron_tools");
    building.stock[wood] = building.stock[wood].max(20);
    building.stock[hemp] = building.stock[hemp].max(50);
    building.stock[tools] = building.stock[tools].max(20);
}

pub fn two_method_staffing_fixture(annual: u64) -> (Rules, EconomyState) {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    // This staffing fixture isolates the original two pooled-job arrangements.
    for job in monastery.methods.iter_mut().flat_map(|item| &mut item.jobs) {
        if job.id == "monks" {
            job.pop_types = vec!["clergy".into()];
        }
    }
    let prior = monastery.methods[0].jobs[0].clone();
    let mut monks = prior.clone();
    monks.id = "monks".into();
    monks.places = 5;
    monks.manager = false;
    monks.wage_weight_pm = 1000;
    monastery.methods[0].jobs.push(monks.clone());
    let mut fishers = monastery.methods[1].jobs[0].clone();
    fishers.id = "fishermen".into();
    fishers.places = 5;
    monastery.methods[1].id = "test_fishing".into();
    monastery.methods[1].resource = "sea".into();
    monastery.methods[1].suitability = "sea".into();
    monastery.methods[1].size_units = 5;
    monastery.methods[1].jobs = vec![prior, monks, fishers];
    monastery.methods[0].annual_output = BTreeMap::from([("oats".to_owned(), annual)]);
    monastery.methods[0].score_share_pm = BTreeMap::from([("oats".to_owned(), 1000)]);
    monastery.methods[0]
        .made_by
        .retain(|good, _| good == "oats");
    monastery.methods[1].annual_output = BTreeMap::from([("white_fish".to_owned(), annual)]);
    monastery.methods[1].score_share_pm = BTreeMap::from([("white_fish".to_owned(), 1000)]);
    monastery.methods[1].made_by = BTreeMap::from([("white_fish".into(), "fishermen".into())]);
    let season = vec![100, 100, 100, 700, 0, 0, 0, 0, 0, 0, 0, 0];
    rules.seasons.insert("grain".to_owned(), season.clone());
    rules.seasons.insert("white_fish".to_owned(), season);

    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[0].levels = 0;
    place.buildings[0].method_levels = vec![0, 0, 0, 0];
    place.buildings[1].levels = 2;
    place.buildings[1].method_levels = vec![1, 1];
    sync_all_levels(&rules, &mut state);
    set_monastery_staffing(&mut state, 0, 7, 0, 5);
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[1]);
    (rules, state)
}

pub fn set_monastery_staffing(
    state: &mut EconomyState,
    _monk_owners: u64,
    monk_workers: u64,
    _labourer_owners: u64,
    labourer_workers: u64,
) {
    let place = &mut state.places[0];
    let managers = u64::from(place.buildings[1].levels);
    let field_places = u64::from(place.buildings[1].method_levels[0]) * 5;
    let mut monk_jobs = BTreeMap::from([
        ("prior".into(), monk_workers.min(managers)),
        ("monks".into(), monk_workers.saturating_sub(managers)),
    ]);
    let mut labour_jobs = BTreeMap::from([
        ("field_hands".into(), labourer_workers.min(field_places)),
        (
            "fishermen".into(),
            labourer_workers.saturating_sub(field_places),
        ),
    ]);
    monk_jobs.retain(|_, count| *count > 0);
    labour_jobs.retain(|_, count| *count > 0);
    for (index, workers, jobs) in [
        (1, monk_workers, monk_jobs),
        (2, labourer_workers, labour_jobs),
    ] {
        let entry = Employment {
            sex_jobs: BTreeMap::new(),
            jobs,
            workers,
            labour: BTreeMap::new(),
        };
        place.buildings[1].employment[index] = entry.clone();
        place.pops[index].employment[1] = entry;
        place.pops[index].workers = workers;
    }
}

// ---------------------------------------------------------------- CK-406: levels as records, paydays and wide carries

pub fn level_rules() -> Rules {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    with_farm_wood(&mut rules);
    rules
}

/// Let the people keep none of these goods at home, so that they are nobody's food of the year and a move that gives them up
/// costs the place none (CK-776 slice 4, rule 5): for the cases that weigh a field against other work by worth alone.
pub fn homes_keep_none(rules: &mut Rules, goods: &[&str]) {
    for id in goods {
        let good = good_at(rules, id);
        rules.goods[good].pop_limit_milli = 0;
    }
}

/// The shipped farm with a woodcutting method of its own again, before its turf cutting (CK-498 moved woodcutting to the lumber
/// camp): the cases of the farm's switching, pauses and fuel picks that need a wood method on the farm keep one, a copy of the
/// camp's with the farm's labour.
pub fn with_farm_wood(rules: &mut Rules) {
    let mut method = rules
        .buildings
        .iter()
        .find(|building| building.id == "lumber_camp")
        .expect("the shipped lumber camp")
        .methods[0]
        .clone();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .expect("the shipped farm");
    let turf = farm
        .methods
        .iter()
        .position(|candidate| candidate.id == "turf_cutting")
        .expect("the farm's turf cutting");
    method.jobs.clone_from(&farm.methods[turf].jobs);
    farm.methods.insert(turf, method);
}

pub fn level(number: u32, method: u32, ground: Option<&str>, paydays: u8) -> LevelRecord {
    LevelRecord {
        ore_claim: None,
        ore_factor_pm: 1000,
        weight_pm: 1000,
        boat: None,
        boat_wear: crate::state_records::work::BoatWear::default(),
        paused: false,
        number,
        method,
        ground: ground.map(str::to_owned),
        paydays,
        unpaid_work: BTreeMap::new(),
        upkeep_year: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        shear_month: upkeep::ShearMonth::default(),
        last_switch: None,
        byproduct_carries: BTreeMap::new(),
        paydays_at_pause: None,
        paused_month: None,
    }
}

/// The fixture's farm with exactly these records: its counts, level total, sums and employment follow them.
pub fn farm_with(rules: &Rules, state: &mut EconomyState, records: Vec<LevelRecord>) {
    let farm = &mut state.places[0].buildings[0];
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    farm.levels = u32::try_from(records.len()).unwrap();
    farm.units = farm.levels * 5;
    farm.method_levels = vec![0; definition.methods.len()];
    for record in &records {
        farm.method_levels[record.method as usize] += 1;
    }
    farm.level_records = records.into();
    for record in &mut farm.level_records {
        record.unpaid_work = seasonal_accounts(
            rules,
            definition,
            &definition.methods[record.method as usize],
        );
    }
    (farm.method_suitability, farm.herd_grazing_sums) =
        derive_level_sums(rules, definition, &farm.level_records).unwrap();
    let workers = level_job_pools(definition, &farm.method_levels)
        .unwrap()
        .iter()
        .find(|pool| pool.job.id == "peasant_labour")
        .map_or(0, |pool| pool.places);
    farm.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: if workers == 0 {
            BTreeMap::new()
        } else {
            BTreeMap::from([("peasant_labour".into(), workers)])
        },
        workers,
        labour: BTreeMap::new(),
    };
    let employment = farm.employment[0].clone();
    state.places[0].pops[0].employment[0] = employment;
}

pub fn without_horses(mut rules: Rules) -> Rules {
    rules.herd_species.retain(|s| s.animal != "horses");
    // The covered wagon is built with a horse.
    rules.vehicles.retain(|vehicle| {
        vehicle
            .animals
            .iter()
            .all(|animal| animal.species != "horses")
    });
    for building in &mut rules.buildings {
        building.herds.remove("horses");
        building
            .methods
            .retain(|method| method.herding.as_deref() != Some("horses"));
    }
    for grazing in rules.grazing.values_mut() {
        grazing.remove("horses");
    }
    rules
}

pub const SEPTEMBER_DAY: Date = Date {
    year: 768,
    month: 9,
    day: 1,
    hour: 12,
};

/// The shipped production fixture with every building's upkeep stocked, so that no level is short of its tools (CK-454).
pub fn production_fixture(rules: &Rules) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    for building in &mut state.places[0].buildings {
        stock_fixture_upkeep(rules, building);
    }
    state
}
