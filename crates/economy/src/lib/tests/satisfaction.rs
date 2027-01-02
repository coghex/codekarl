//! Tests for satisfaction.

use super::*;

#[test]
fn intake_curve_and_joint_apportionment_cover_boundaries_without_overdraw() {
    let curve = [[30, 500], [120, 800], [240, 1000]];
    assert_eq!(curve_value(&curve, 240).unwrap(), 1000);
    assert_eq!(curve_value(&curve, 120).unwrap(), 800);
    assert_eq!(curve_value(&curve, 30).unwrap(), 500);
    assert_eq!(curve_value(&curve, 0).unwrap(), 500);

    for (total, monastery) in [
        (7, vec![2, 3, 4]),
        (19, vec![6, 10, 15]),
        (17, vec![8, 8, 8]),
        (20, vec![2, 7, 11]),
    ] {
        let apportioned = apportion_food(total, &monastery).unwrap();
        assert_eq!(apportioned.iter().sum::<u128>(), total);
        assert!(
            apportioned
                .iter()
                .zip(&monastery)
                .all(|(eaten, held)| eaten <= held)
        );
    }
    assert_eq!(apportion_food(24, &[8, 8, 8]).unwrap(), [8, 8, 8]);
}

#[test]
fn needs_drift_reverses_without_carrying_the_old_direction() {
    let mut carry = 500;
    assert_eq!(
        drift_value(100, 0, 50, 1000, &mut carry, 0, 1000).unwrap(),
        95
    );
    assert_eq!(carry, 0);
    assert_eq!(
        drift_value(95, 100, 50, 1000, &mut carry, 0, 1000).unwrap(),
        95
    );
    assert_eq!(carry, 250);
    assert_eq!(
        satisfaction_baseline(
            &PopType {
                opening_credit_pm: Some([0, 1000]),
                id: "peasant".to_owned(),
                dependent_pm: 400,
                min_wage_pm: 0,
                births_pm_year: 0,
                worker_deaths_pm_year: 0,
                dependent_deaths_pm_year: 0,
                necessities_expectation_pm: 1000,
                niceties_expectation_pm: 0,
                luxuries_expectation_pm: 0,
                fuel_need_milli_day: 0,
                fuel_heat_micro_per_degree_day: 0,
                fuel_comfort_niceties_pm: 0,
                security_retinue_pm: 0,
            },
            [400, 0, 0]
        ),
        -80
    );
}

#[test]
fn satisfaction_baseline_covers_both_niceties_sides_luxuries_extra_and_clamp() {
    let mut labourer = tiny_rules().pop_types[0].clone();
    labourer.id = "labourer".to_owned();
    labourer.niceties_expectation_pm = 300;
    assert_eq!(satisfaction_baseline(&labourer, [1000, 200, 0]), -3);
    assert_eq!(satisfaction_baseline(&labourer, [1000, 400, 200]), 18);
    labourer.niceties_expectation_pm = 10_000;
    assert_eq!(satisfaction_baseline(&labourer, [0, 0, 0]), -100);
}

#[test]
fn the_equilibrium_is_the_baseline_of_the_pops_present_needs_and_none_for_an_unknown_kind() {
    let rules = tiny_rules();
    let mut pop = PopState {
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
        kind: rules.pop_types[0].id.clone(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 0,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![0],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    pop.consumption.necessities_pm = 1000;
    pop.consumption.niceties_pm = 200;
    pop.consumption.luxuries_pm = 0;
    assert_eq!(
        satisfaction_equilibrium(&rules, &pop),
        Some(satisfaction_baseline(&rules.pop_types[0], [1000, 200, 0]))
    );
    let clothed = satisfaction_equilibrium(&rules, &pop).unwrap();
    pop.clothing_state.condition_pm = 800;
    assert_eq!(satisfaction_equilibrium(&rules, &pop), Some(clothed));
    pop.clothing_state.condition_pm = 1000;
    pop.consumption.necessities_pm = 0;
    assert_eq!(satisfaction_equilibrium(&rules, &pop), Some(-100));
    pop.kind = "no such kind".to_owned();
    assert_eq!(satisfaction_equilibrium(&rules, &pop), None);
}
