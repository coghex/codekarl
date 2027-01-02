//! Tests for alms and overflow.

use super::*;

#[test]
fn alms_go_to_a_home_with_less_than_sixty_days_of_food_of_its_own() {
    let (rules, food) = fixtures::food_lots::eel_rules();
    let mut place = fixtures::place(&rules, 1);
    let pop = &mut place.pops[0];
    pop.consumption.last_food_burn = 1_000;
    for (units, opened, order) in [
        (590, 999, vec![0]),
        (590, 1_000, vec![]),
        (0, 59_000, vec![0]),
    ] {
        pop.stock[food] = units;
        pop.consumption.pantry_kcal[food] = opened;
        assert_eq!(
            alms_order(
                &rules,
                &food_plan::AlmsDay::default(),
                std::slice::from_ref(pop),
                &[]
            )
            .unwrap(),
            order
        );
    }
}

#[test]
fn alms_order_puts_labourers_first_then_the_hungriest_pop() {
    let mut rules = tiny_rules();
    rules.goods[0].hunger_centi = 100;
    let pop = |kind: &str, food| PopState {
        delivery_plan: births::DeliveryPlan::default(),
        leave_carry: 0,
        ageing: population::Ageing::default(),
        employment_allocations: Default::default(),
        condition_states: None,
        cell_weights: weight::CellWeights::default(),
        cold_state: cold::ColdState::default(),
        clothing_state: state_records::body::ClothingState::default(),
        disease_state: disease::DiseaseStates::default(),
        death_plans: deaths::DeathPlans::default(),
        demography: deaths::DemographyCounters::default(),
        cells: population::Population::default(),
        id: 0,
        kind: kind.to_owned(),
        culture: "ulaid".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 1,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![food],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    let pops = vec![pop("peasant", 0), pop("clergy", 10), pop("labourer", 100)];
    assert_eq!(
        alms_order(&rules, &food_plan::AlmsDay::default(), &pops, &[]).unwrap(),
        [2, 0, 1]
    );
    rules.goods[0].kcal = 10;
    let mut fractional = vec![pop("peasant", 1), pop("clergy", 1), pop("labourer", 100)];
    fractional[0].consumption.last_food_burn = 2;
    fractional[1].consumption.last_food_burn = 3;
    assert_eq!(
        alms_order(&rules, &food_plan::AlmsDay::default(), &fractional, &[]).unwrap(),
        [2, 1, 0]
    );
}
