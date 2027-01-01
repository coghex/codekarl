//! Tests for wages.

use super::*;

#[test]
fn extinct_pop_loses_its_wage_claims_and_worked_days_at_once() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.seasons.insert(
        "herd_births".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let place = &mut state.places[0];
    for (pop, workers) in place.pops.iter_mut().zip([100, 2]) {
        pop.workers = workers;
        pop.dependents = 0;
        pop.stock.fill(0);
    }
    place.buildings[0].fee_pending = vec![0; rules.goods.len()];
    place.buildings[0].fee_carries = vec![vec![0; rules.goods.len()]; 3];
    let farm = &mut place.buildings[1];
    farm.heir = Some(0);
    farm.fee_pending = vec![0; rules.goods.len()];
    farm.herds.clear();
    farm.herd_birth_carries.clear();
    farm.herd_death_carries.clear();
    farm.herd_grazing_sums.clear();
    farm.stock.fill(0);
    farm.stock[0] = 100;
    farm.wage_offers.insert("peasant_labour".into(), 6_000);
    farm.wage_arrears = BTreeMap::from([(1, 4_000)]);
    farm.wage_current = BTreeMap::from([(1, 3_000)]);
    farm.employment = vec![Employment::default(); 2];
    assert!(farm.employment[1].add_sex_job("peasant_labour", population::Sex::Man, 1));
    place.pops[0].employment[1] = Employment::default();
    place.pops[1].employment[1] = place.buildings[1].employment[1].clone();
    prepare_test_people(place);
    let owner_days = ((1, 0, "peasant_labour".to_owned()), 5_000_000);
    place.trade.worked_days_millionths = BTreeMap::from([
        owner_days.clone(),
        ((1, 1, "peasant_labour".to_owned()), 30_000_000),
    ]);
    validate_wage_state(&rules, &state).unwrap();
    let die = |state: &mut EconomyState| {
        place_deaths::remove_with_estates(
            &rules,
            &mut state.places[0],
            1,
            &population::Population::default(),
            population::Sex::Man,
            population::Stage::Adult,
            None,
            &mut state.contracts,
        )
        .unwrap();
    };
    // A pop that still has people keeps what it is owed.
    die(&mut state);
    assert_eq!(state.places[0].pops[1].workers, 1);
    assert_eq!(state.places[0].buildings[1].wage_arrears[&1], 4_000);
    assert_eq!(state.places[0].buildings[1].wage_current[&1], 3_000);
    assert_eq!(state.places[0].trade.worked_days_millionths.len(), 2);
    die(&mut state);
    assert_eq!(state.places[0].pops[1].workers, 0);
    validate_wage_state(&rules, &state).unwrap();
    assert!(state.places[0].buildings[1].wage_arrears.is_empty());
    assert!(state.places[0].buildings[1].wage_current.is_empty());
    assert_eq!(
        state.places[0].trade.worked_days_millionths,
        BTreeMap::from([owner_days])
    );
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 10,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.places[0].payday_wages.iter().sum::<u64>(), 0);
    assert_eq!(state.places[0].pops[1].stock.iter().sum::<u64>(), 0);
    assert_eq!(state.places[0].buildings[1].stock[0], 100);
    assert!(state.places[0].buildings[1].wage_arrears.is_empty());
    assert!(state.places[0].buildings[1].wage_current.is_empty());
    validate_wage_state(&rules, &state).unwrap();
}
