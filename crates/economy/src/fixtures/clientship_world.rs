//! The people, buildings and contracts that the clientship tests of several crates share.

use std::collections::BTreeMap;

use ck_sim::{Date, GameTime};

use crate::{
    BuildingState, Employment, PlaceState, Rules,
    contracts::{Contract, ContractBook, Period, Schedule},
    population::{Population, Sex, Stage},
    security,
};

pub fn date(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

pub fn good_index(rules: &Rules, id: &str) -> usize {
    rules
        .goods
        .iter()
        .position(|good| good.id == id)
        .expect("good exists")
}

pub fn species_index(rules: &Rules, animal: &str) -> usize {
    rules
        .herd_species
        .iter()
        .position(|entry| entry.animal == animal)
        .expect("species exists")
}

pub fn set_pop_people(pop: &mut crate::PopState, men: u64, women: u64) {
    pop.cells = Population::default();
    pop.cells.men.adults = men;
    pop.cells.women.adults = women;
    pop.workers = men + women;
    pop.dependents = 0;
    pop.disease_state = crate::disease::DiseaseStates::default();
    pop.condition_states = None;
}

pub fn init_disease_and_conditions(_rules: &Rules, pop: &mut crate::PopState) {
    let mut disease_cells = std::array::from_fn(|_| crate::disease::DiseaseCell::default());
    let memberships = std::array::from_fn(|cell| {
        let sex = if cell % 2 == 0 { Sex::Man } else { Sex::Woman };
        let stage = match cell / 2 {
            0 => Stage::Infant,
            1 => Stage::Child,
            2 => Stage::Adult,
            3 => Stage::Disabled,
            _ => Stage::Elder,
        };
        let count = pop.cells.cell_count(sex, stage);
        pop.disease_state.plague[cell] = crate::disease::PlagueCell::new(count, 0, 0, 0);
        disease_cells[cell] = crate::disease::DiseaseCell::new(count, 0, 0);
        crate::population::Memberships::new(count, vec![vec![count, 0, 0, 0]]).unwrap()
    });
    pop.disease_state.diseases.insert(
        "smallpox".to_owned(),
        crate::disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    pop.condition_states = Some(
        crate::conditions::ConditionStates::new(vec!["pku_mark".to_owned()], memberships).unwrap(),
    );
    for allocation in &mut pop.employment_allocations {
        *allocation = crate::population::EmploymentAllocation::default();
    }
}

pub fn set_security(pop: &mut crate::PopState, security_pm: u16, wanted_pm: u16) {
    pop.consumption.security_pm = security_pm;
    pop.consumption.security = Some(security::Snapshot {
        security_pm,
        wanted_pm,
        modifiers: Vec::new(),
    });
}

pub fn make_building(
    rules: &Rules,
    kind: &str,
    method_levels: &[u32],
    pop_count: usize,
    herds: Vec<u64>,
) -> BuildingState {
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == kind)
        .expect("building kind exists");
    let mut records = Vec::new();
    let mut next_number = 1_u32;
    for (method, &count) in method_levels.iter().enumerate() {
        for _ in 0..count {
            records.push(crate::LevelRecord {
                ore_claim: None,
                ore_factor_pm: 1000,
                weight_pm: 1000,
                boat: None,
                boat_wear: crate::state_records::work::BoatWear::default(),
                number: next_number,
                method: u32::try_from(method).expect("method fits"),
                ground: Some("pasture".to_owned()),
                paused: false,
                paydays: crate::MATURE_PAYDAYS,
                paydays_at_pause: None,
                paused_month: None,
                upkeep_year: BTreeMap::new(),
                shear_month: crate::upkeep::ShearMonth::default(),
                unpaid_work: crate::seasonal_accounts(rules, def, &def.methods[method]),
                unpaid_month: BTreeMap::new(),
                last_switch: None,
                byproduct_carries: BTreeMap::new(),
            });
            next_number += 1;
        }
    }
    let levels: u32 = method_levels.iter().sum();
    let units: u32 = method_levels
        .iter()
        .zip(&def.methods)
        .map(|(&count, method)| count * method.size_units)
        .sum();
    let (suitability, grazing) =
        crate::derive_level_sums(rules, def, &records).expect("derive sums");
    BuildingState {
        form: crate::BuildingForm::WattleClay,
        condition: crate::building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        workers_part: crate::WorkersPart::default(),
        digging: crate::Digging::default(),
        storage: None,
        owner_type: None,
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: crate::LocalTools::default(),
        heir: None,
        opening_owner: None,
        abandoned: false,
        kind: kind.to_owned(),
        levels,
        units,
        method_levels: method_levels.to_owned(),
        level_records: records.into(),
        herds,
        employment: vec![Employment::default(); pop_count],
        stock: vec![0; rules.goods.len()],
        storehouse_accounts: None,
        production_carries: vec![vec![0; rules.goods.len()]; def.methods.len()],
        method_suitability: suitability,
        herd_birth_carries: vec![0; rules.herd_species.len()],
        herd_death_carries: vec![0; rules.herd_species.len()],
        recipe_state: crate::RecipeState::default(),
        herd_product_carries: vec![
            0;
            rules
                .herd_species
                .iter()
                .map(|species| species.products.len())
                .sum()
        ],
        herd_grazing_sums: grazing,
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),
        fee_pending: vec![0; rules.goods.len()],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; 12],
        paid_years: vec![0; 12],
        labour_days: BTreeMap::new(),
        earnings: crate::workshop_earnings::WorkshopEarnings::default(),
    }
}

pub fn add_building(place: &mut PlaceState, building: BuildingState) -> usize {
    let index = place.buildings.len();
    for (pop_index, pop) in place.pops.iter_mut().enumerate() {
        pop.employment.push(building.employment[pop_index].clone());
    }
    place.buildings.push(building);
    index
}

pub fn add_base_clientship(book: &mut ContractBook, lord: u64, client: u64, start: Date) -> u64 {
    let hours = GameTime::from_date(start).unwrap().hours();
    book.insert(Contract {
        kind: "base_clientship".to_owned(),
        parties: [lord, client],
        start: hours,
        number: 0,
        schedule: Schedule::new(start, Period::Monthly, Some(84)).unwrap(),
        directions: Vec::new(),
    })
    .unwrap()
}
