//! Tests for step errors.

use super::*;

#[test]
fn ck480_non_first_day_validates_rules_before_production_and_leaves_state_unchanged() {
    let mut rules = fixtures::shipped();
    let farm_index = rules
        .buildings
        .iter()
        .position(|def| def.id == "farm")
        .unwrap();
    let method = rules.buildings[farm_index]
        .methods
        .iter_mut()
        .find(|method| method.id == "cheese_making")
        .unwrap();
    method
        .containers_per_output
        .get_mut("cow_cheese")
        .unwrap()
        .denominator = 0;

    let mut place = fixtures::place(&rules, 1);
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    let cheese_method = rules.buildings[farm_index]
        .methods
        .iter()
        .position(|m| m.id == "cheese_making")
        .unwrap();
    place.buildings[farm].method_levels.fill(0);
    place.buildings[farm].method_levels[cheese_method] = 1;
    place.buildings[farm].level_records =
        vec![level(0, u32::try_from(cheese_method).unwrap(), None, 13)].into();
    let state = fixtures::world(vec![place]);
    let mut candidate = state.clone();
    let error = run_daily_economy(
        &rules,
        &mut candidate,
        Date {
            year: 768,
            month: 10,
            day: 2,
            hour: 12,
        },
    )
    .unwrap_err();
    assert_eq!(
        error,
        missing_data(
            format!("buildings[{farm_index}].methods.cheese_making.containers_per_output"),
            "containers need a known output and a positive ratio",
        )
    );
    assert_eq!(candidate, state);
}

#[test]
fn ck480_market_snapshot_error_precedes_later_price_pass() {
    let rules = fixtures::rules();
    let mut first = fixtures::place(&rules, 1);
    let mut second = first.clone();
    first.price_drift_carries.clear();
    second.id = "second".into();
    // CK-518 adds a prior spoilage pass that rejects malformed stock.
    // Use an invalid market member to retain the intended snapshot error.
    second
        .market
        .enter(u32::try_from(rules.goods.len()).unwrap(), 1000);
    let culture = first.pops[0].culture.clone();
    let mut state = fixtures::world(vec![first, second]);
    state.culture_goods.insert(
        culture,
        vec![
            culture_goods::CultureGood {
                known: true,
                factor_pm: 1000,
                used_year: 0,
                wanted_year: 0,
                arrival: None,
                comparison: None,
                skipped_year: None,
            };
            rules.goods.len()
        ],
    );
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
                    year: 768,
                    month: 10,
                    day: 2,
                    hour: 12,
                },
            )
            .unwrap_err()
        });
        assert_eq!(error.entry, "market.snapshot");
        assert_eq!(candidate, state);
    }
}
