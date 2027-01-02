use super::*;
use ck_economy_consumption::fixtures::expeditions::two_places;

#[test]
fn ck622_actual_returns_before_at_and_after_supper() {
    for home in [17_u8, 18, 19] {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let mut plan = the_plan(&rules, 6, 5);
        plan.out[0] = fixed_leg(Mode::Land, 6);
        plan.back[0] = fixed_leg(Mode::Land, u64::from(home - 11));
        let departed = at(10, 5);
        state
            .order_trade(&rules, 0, PEASANT, plan, hours(departed))
            .unwrap();
        for hour in 5..12 {
            run_trade_hour(&rules, &mut state, at(10, hour)).unwrap();
        }
        run_noon_economy(&rules, &mut state, at(10, 12)).unwrap();
        for hour in 12..18 {
            run_trade_hour(&rules, &mut state, at(10, hour)).unwrap();
        }
        assert_eq!(state.places[0].trade.expeditions.is_empty(), home < 18);
        let (meal, segments) =
            run_supper(&rules, &mut state, at(10, 18), &BTreeMap::new()).unwrap();
        assert_eq!(meal.expedition_meals.len(), usize::from(home >= 18));
        assert!(segments.iter().all(daily_ledger::Segment::reconciles));
        if home >= 18 {
            let trip = trip_expedition(&state);
            assert_eq!(trip.fed, Some(hours(at(10, 18))));
            assert!(
                meal.expedition_meals
                    .values()
                    .all(|account| account.total_kcal > 0)
            );
        }
        run_trade_hour(&rules, &mut state, at(10, 18)).unwrap();
        assert_eq!(state.places[0].trade.expeditions.is_empty(), home <= 18);
        if home == 19 {
            run_trade_hour(&rules, &mut state, at(10, 19)).unwrap();
            assert!(state.places[0].trade.expeditions.is_empty());
        }
    }
}

#[test]
fn ck622_returned_opened_food_reconciles_separately_from_whole_goods() {
    let mut rules = herd_rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].spoil_ppm = 0;
    let mut state = two_places(&mut rules);
    let start = hours(at(9, 15));
    initialize_supper(&rules, &mut state, start).unwrap();
    let mut plan = the_plan(&rules, 6, 5);
    plan.out[0] = fixed_leg(Mode::Land, 6);
    plan.back[0] = fixed_leg(Mode::Land, 6);
    state.order_trade(&rules, 0, PEASANT, plan, start).unwrap();
    for hour in 15..=23 {
        if hour == 18 {
            run_supper(&rules, &mut state, at(9, hour), &BTreeMap::new()).unwrap();
        }
        run_trade_hour(&rules, &mut state, at(9, hour)).unwrap();
    }
    let packed = trip_expedition(&state).food.pantry_kcal[oats];
    assert!(packed > 0);
    for hour in 0..12 {
        run_trade_hour(&rules, &mut state, at(10, hour)).unwrap();
    }
    run_noon_economy(&rules, &mut state, at(10, 12)).unwrap();
    for hour in 12..18 {
        run_trade_hour(&rules, &mut state, at(10, hour)).unwrap();
    }
    assert!(state.places[0].trade.expeditions.is_empty());
    let (meal, segments) = run_supper(&rules, &mut state, at(10, 18), &BTreeMap::new()).unwrap();
    let interval = &meal.pantry_intervals[&state.places[0].id];
    assert_eq!(interval.returned_kcal[oats], u128::from(packed));
    assert_eq!(
        interval.opening_kcal[oats] + interval.returned_kcal[oats],
        interval.closing_kcal[oats]
    );
    assert!(segments.iter().all(daily_ledger::Segment::reconciles));
}
