//! Whole days: step errors.

use super::*;

#[test]
fn the_pending_counts_are_saved_and_a_failing_step_leaves_them() {
    let mut state = accounting_state(12, 3);
    state.places[0].pops[0].pending_births = 4;
    state.places[0].pops[0].pending_deaths = 2;
    let bytes = state.to_bytes().unwrap();
    let loaded = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(loaded.places[0].pops[0].pending_births, 4);
    assert_eq!(loaded.places[0].pops[0].pending_deaths, 2);
    // A malformed heating history fails before commit, preserving the saved counters.
    let rules = accounting_rules(0, 0);
    let mut failing = state.clone();
    failing.places[0].dh_months.clear();
    let before = failing.clone();
    assert!(
        run_daily_economy(
            &rules,
            &mut failing,
            Date {
                year: 800,
                month: 1,
                day: 1,
                hour: 12
            }
        )
        .is_err()
    );
    assert_eq!(failing, before);
}

#[test]
fn ck480_comfort_pass_returns_first_place_error_without_changing_state() {
    let rules = accounting_rules(0, 0);
    let mut state = accounting_state(12, 3);
    let mut second = state.places[0].clone();
    second.id = "second".into();
    state.places[0].dh_months.clear();
    second.dh_months.clear();
    state.places.push(second);
    let first_id = state.places[0].id.clone();
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            run_daily_economy(
                &rules,
                &mut candidate,
                Date {
                    year: 800,
                    month: 1,
                    day: 1,
                    hour: 12,
                },
            )
            .unwrap_err()
        });
        assert!(error.to_string().contains(&first_id));
        assert_eq!(candidate, state);
    }
}

#[test]
fn ck480_price_pass_returns_first_place_error_without_changing_state() {
    let rules = accounting_rules(0, 0);
    let mut state = accounting_state(12, 3);
    let mut second = state.places[0].clone();
    second.id = "second".into();
    state.places[0].price_drift_carries.clear();
    second.price_drift_carries.clear();
    state.places.push(second);
    let expected = format!("places.{}.prices", state.places[0].id);
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            run_daily_economy(
                &rules,
                &mut candidate,
                Date {
                    year: 800,
                    month: 1,
                    day: 2,
                    hour: 12,
                },
            )
            .unwrap_err()
        });
        assert_eq!(error.entry, expected);
        assert_eq!(error.problem, "saved price dimensions do not match goods");
        assert_eq!(candidate, state);
    }

    // With noncontiguous connected components [0, 2] and [1], simultaneous failures at places 1
    // and 2 must still report place 1 in global economy order and leave caller state unchanged.
    let mut grouped = accounting_state(12, 3);
    let mut place1 = grouped.places[0].clone();
    place1.id = "place_1".into();
    place1.price_drift_carries.clear();
    let mut place2 = grouped.places[0].clone();
    place2.id = "place_2".into();
    place2.price_drift_carries.clear();
    let place0_id = grouped.places[0].id.clone();
    grouped.places.extend([place1, place2]);
    let nearby = BTreeMap::from([
        (
            place0_id.clone(),
            vec![NearbyPlace {
                id: "place_2".into(),
                distance_m: 1_000,
            }],
        ),
        (
            "place_2".into(),
            vec![NearbyPlace {
                id: place0_id,
                distance_m: 1_000,
            }],
        ),
    ]);
    for threads in [1, 8] {
        let mut candidate = grouped.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            run_daily_economy_with_trade_neighbours(
                &rules,
                &mut candidate,
                Date {
                    year: 800,
                    month: 1,
                    day: 2,
                    hour: 12,
                },
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &nearby,
            )
            .unwrap_err()
        });
        assert_eq!(error.entry, "places.place_1.prices");
        assert_eq!(error.problem, "saved price dimensions do not match goods");
        assert_eq!(candidate, grouped);
    }
}

#[test]
fn ck480_price_pass_dense_clamp_error_precedes_other_groups() {
    let rules = accounting_rules(0, 0);
    let mut grouped = accounting_state(12, 3);
    let mut place1 = grouped.places[0].clone();
    place1.id = "place_1".into();
    let mut place2 = grouped.places[0].clone();
    place2.id = "place_2".into();
    let place0_id = grouped.places[0].id.clone();
    grouped.places.extend([place1, place2]);
    let nearby = BTreeMap::from([
        (
            place0_id.clone(),
            vec![NearbyPlace {
                id: "place_2".into(),
                distance_m: 1_000,
            }],
        ),
        (
            "place_2".into(),
            vec![NearbyPlace {
                id: place0_id,
                distance_m: 1_000,
            }],
        ),
    ]);
    let maximum = rules.goods[0].base_price * 5000;
    let good_id = &rules.goods[0].id;
    let expected_clamp = format!("places.place_1.prices.{good_id}");
    for (p1_price, p2_price) in [(0, maximum + 1), (maximum + 1, 0)] {
        grouped.places[1].prices_milli[0] = p1_price;
        grouped.places[2].prices_milli[0] = p2_price;
        for threads in [1, 8] {
            let mut candidate = grouped.clone();
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            let error = pool.install(|| {
                run_daily_economy_with_trade_neighbours(
                    &rules,
                    &mut candidate,
                    Date {
                        year: 800,
                        month: 1,
                        day: 2,
                        hour: 12,
                    },
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &nearby,
                )
                .unwrap_err()
            });
            assert_eq!(error.entry, expected_clamp);
            assert_eq!(error.problem, "saved local price is outside its clamp");
            assert_eq!(candidate, grouped);
        }
    }
}
