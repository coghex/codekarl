//! The start of a fort with a noble house, its demesne, and homes that pay rent.

use std::{collections::BTreeMap, path::Path};

use crate::{
    BuildingForm, BuildingState, BuildingType, CounterBuckets, Digging, EconomyState, Employment,
    LandCounts, LevelRecords, LocalTools, NobleStart, PlaceProductionLedger, PlaceState,
    PlaceTrade, PlaceWaters, PopConsumption, PopGenetics, PopState, RecipeState, Rules,
    ScenarioEconomy, StartDefaults, StartOverride, WAGE_HISTORY_MONTHS, WorkersPart, births,
    building_condition, clothing, cold, collect_monthly_rent, deaths, disease, food_plan,
    good_market, housing_fill, population, security, supply, total_stored_goods, weight,
    workshop_earnings,
};

pub fn pasture(cells: u32, fertility_each: u64) -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), cells)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), u64::from(cells) * fertility_each)]),
        fertile_cells: cells,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".to_owned(), cells)]),
        sea: 0,
        ..Default::default()
    }
}

/// One ringfort `fort` with 100 peasants and the given labourers, monastery and farm levels.
pub fn start_data(
    noble: Option<NobleStart>,
    labourers: u64,
    monastery_levels: u32,
    farm_levels: u32,
) -> ScenarioEconomy {
    ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 100,
                    clergy: 0,
                    labourers,
                    farm_levels,
                    monastery_levels,
                    storehouse_levels: 0,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: BTreeMap::from([(
            "fort".to_owned(),
            StartOverride {
                culture: Some("ulaid".to_owned()),
                religion: Some("christianity".to_owned()),
                clergy_religion: Some("christianity".to_owned()),
                ..StartOverride::default()
            },
        )]),
        nobles: noble
            .into_iter()
            .map(|noble| ("fort".to_owned(), noble))
            .collect(),
        opening_contracts: Vec::new(),
    }
}

/// Food for three days and a day of milk in every home, and oats in the stores of the estates.
pub fn give_food(rules: &Rules, state: &mut EconomyState) {
    let oats = good(rules, "oats");
    let milk = good(rules, "cow_milk");
    for place in &mut state.places {
        for pop in &mut place.pops {
            let heads = pop.workers + pop.dependents;
            pop.stock[oats] = heads * 3;
            pop.stock[milk] = heads;
        }
        for building in &mut place.buildings {
            if matches!(
                building.kind.as_str(),
                "farm" | "monastery" | "nunnery" | "demesne"
            ) {
                building.stock[oats] = 2;
            }
        }
    }
}

pub fn building_index(place: &PlaceState, kind: &str) -> usize {
    place
        .buildings
        .iter()
        .position(|item| item.kind == kind)
        .unwrap()
}

pub fn rules() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .unwrap()
}

pub fn good(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|item| item.id == id).unwrap()
}

pub fn building<'a>(rules: &'a Rules, id: &str) -> &'a BuildingType {
    rules.buildings.iter().find(|item| item.id == id).unwrap()
}

pub fn house(culture: &str, people: u64, levels: u32) -> NobleStart {
    NobleStart {
        culture: culture.to_owned(),
        religion: "christianity".to_owned(),
        people,
        demesne_levels: levels,
    }
}

pub fn kind_index(place: &PlaceState, kind: &str) -> usize {
    place.pops.iter().position(|pop| pop.kind == kind).unwrap()
}

pub fn ordinary_positions(rules: &Rules, state: &BuildingState) -> u64 {
    let definition = building(rules, &state.kind);
    definition
        .methods
        .iter()
        .zip(&state.method_levels)
        .map(|(method, count)| {
            u64::from(*count)
                * method
                    .jobs
                    .iter()
                    .filter(|job| !job.manager)
                    .map(|job| u64::from(job.places))
                    .sum::<u64>()
        })
        .sum()
}

/// A rules set where the housing of the demesne and the farm is a single place a level.
pub fn rules_with_small_housing() -> Rules {
    let mut rules = rent_rules();
    rules
        .housing_milli_per_unit
        .insert("demesne".to_owned(), 200);
    rules.housing_milli_per_unit.insert("farm".to_owned(), 200);
    rules
}

pub struct Tenant {
    kind: &'static str,
    culture: &'static str,
    workers: u64,
    dependents: u64,
    stock: Vec<(&'static str, u64)>,
    flagged: bool,
    /// `(building index, owners, workers)` for every building the pop is employed in.
    jobs: Vec<(usize, u64, u64)>,
}

impl Tenant {
    pub fn new(kind: &'static str, culture: &'static str, workers: u64) -> Self {
        Self {
            kind,
            culture,
            workers,
            dependents: 0,
            stock: Vec::new(),
            flagged: false,
            jobs: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_stock(mut self, stock: &[(&'static str, u64)]) -> Self {
        self.stock = stock.to_vec();
        self
    }

    #[must_use]
    pub fn flagged(mut self) -> Self {
        self.flagged = true;
        self
    }

    #[must_use]
    pub fn dependents(mut self, dependents: u64) -> Self {
        self.dependents = dependents;
        self
    }

    #[must_use]
    pub fn job(mut self, building: usize, owners: u64, workers: u64) -> Self {
        self.jobs.push((building, owners, workers));
        self
    }
}

pub fn building_state(rules: &Rules, kind: &str, levels: u32, pops: usize) -> BuildingState {
    let goods = rules.goods.len();
    let methods = building(rules, kind).methods.len();
    let mut method_levels = vec![0; methods];
    if let Some(first) = method_levels.first_mut() {
        *first = levels;
    }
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
        units: if methods == 0 { 0 } else { levels * 5 },
        method_levels,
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

/// A place of the given buildings (kind, levels) and tenants, priced as given in milli-units a good.
#[expect(
    clippy::too_many_lines,
    reason = "The fixture lists every field of a place and its homes."
)]
pub fn place_of(
    rules: &Rules,
    buildings: &[(&str, u32)],
    tenants: Vec<Tenant>,
    prices: &[(&str, u64)],
) -> PlaceState {
    let goods = rules.goods.len();
    let mut place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "fixture".to_owned(),
        pops: Vec::new(),
        buildings: buildings
            .iter()
            .map(|(kind, levels)| building_state(rules, kind, *levels, tenants.len()))
            .collect(),
        prices_milli: rules
            .goods
            .iter()
            .map(|item| item.base_price * 1000)
            .collect(),
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: vec![0; goods],
        dh_months: vec![0; 12],
        dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
        dh_month_now: 0,
        dh_days_now: 0,
        waters: PlaceWaters::default(),
        last_market_orders: None,
        counters: CounterBuckets::for_place(goods),
        trade: PlaceTrade::default(),
        security: security::PlaceRecord::default(),
        dug_ground: Vec::new(),
        opening_food: Vec::new(),
        food_day: food_plan::FoodDay::default(),
        salted_meat_orders: 0,
    };
    for (id, price) in prices {
        place.prices_milli[good(rules, id)] = *price;
    }
    for (pop_index, tenant) in tenants.into_iter().enumerate() {
        let mut stock = vec![0; goods];
        for (id, units) in &tenant.stock {
            stock[good(rules, id)] = *units;
        }
        let mut employment = vec![Employment::default(); buildings.len()];
        for (building_index, owners, workers) in &tenant.jobs {
            let kind = place.buildings[*building_index].kind.as_str();
            let (job, count) = match (kind, tenant.kind) {
                ("demesne", "noble") => ("steward", (*workers).max(*owners)),
                ("farm", "peasant") => ("peasant_labour", (*workers).max(*owners)),
                ("monastery", "clergy") => ("monks", *workers),
                _ => ("field_hands", *workers),
            };
            employment[*building_index] = Employment {
                sex_jobs: BTreeMap::new(),
                jobs: if count == 0 {
                    BTreeMap::new()
                } else {
                    BTreeMap::from([(job.to_owned(), count)])
                },
                workers: count,
                labour: BTreeMap::new(),
            };
            place.buildings[*building_index].employment[pop_index] =
                employment[*building_index].clone();
        }
        place.pops.push(PopState {
            delivery_plan: births::DeliveryPlan::default(),
            leave_carry: 0,
            ageing: population::Ageing::default(),
            employment_allocations: Default::default(),
            condition_states: None,
            cell_weights: weight::CellWeights::default(),
            cold_state: cold::ColdState::default(),
            clothing_state: clothing::ClothingState::default(),
            disease_state: disease::DiseaseStates::default(),
            death_plans: deaths::DeathPlans::default(),
            demography: deaths::DemographyCounters::default(),
            cells: population::Population::default(),
            id: 0,
            kind: tenant.kind.to_owned(),
            culture: tenant.culture.to_owned(),
            religion: "christianity".to_owned(),
            literacy_pm: 0,
            workers: tenant.workers,
            dependents: tenant.dependents,
            employment,
            stock,
            consumption: PopConsumption {
                #[cfg(test)]
                pantry_hunger_centi: Vec::new(),
                ticking_carries: vec![0; goods],
                ..PopConsumption::default()
            },
            counters: CounterBuckets::default(),
            short_on_rent: tenant.flagged,
            housed_last: tenant.flagged,
            genetics: PopGenetics::default(),
            pending_births: 0,
            pending_deaths: 0,
        });
    }
    place
}

// ---------------------------------------------------------------- rent

/// Shipped rules with simple one-good diets so the rent has worked numbers: a person's month of
/// necessities is `days` units of oats (labourers, nobles) or barley (peasants).
pub fn rent_rules() -> Rules {
    let mut rules = rules();
    for id in ["oats", "barley"] {
        let index = good(&rules, id);
        rules.goods[index].kcal = 2400;
    }
    for (profile, id) in [
        ("labourer", "oats"),
        ("noble", "oats"),
        ("peasant", "barley"),
    ] {
        rules
            .diet_profiles
            .insert(profile.to_owned(), BTreeMap::from([(id.to_owned(), 1000)]));
    }
    rules
}

/// Run the rent pass on a place once, as the monthly pass does after the housing fill.
pub fn pay_rent(
    rules: &Rules,
    place: &mut PlaceState,
    shelter: u64,
    days: u64,
) -> PlaceProductionLedger {
    let fill = housing_fill(rules, place, shelter).unwrap();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    ledger.stock_after = total_stored_goods(rules, place).unwrap();
    collect_monthly_rent(rules, place, &fill, days, &mut ledger).unwrap();
    ledger
}

pub fn paid_and_short(pop: &PopState) -> (u64, u64) {
    (
        pop.counters.current.rent_paid_milli,
        pop.counters.current.rent_short_milli,
    )
}
