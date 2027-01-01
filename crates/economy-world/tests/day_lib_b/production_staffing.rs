//! Tests for production staffing.

use super::*;

#[test]
fn payday_combines_daily_current_made_with_july_shearing_and_rolls_abandoned_buildings() {
    let (rules, mut state) = two_method_staffing_fixture(1200);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let oats = good_at(&rules, "oats");
    let wool = good_at(&rules, "wool");
    let sheep = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "sheep")
        .unwrap();
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == state.places[0].buildings[0].kind)
        .unwrap();
    let shearing = definition
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let farm = &mut state.places[0].buildings[0];
    farm.method_levels[shearing] = 1;
    farm.levels = farm.method_levels.iter().sum();
    sync_levels(&rules, farm);
    farm.herds = vec![0; rules.herd_species.len()];
    farm.herds[sheep] = 10;
    farm.recipe_state.fleece.insert("sheep".to_owned(), 120_000);
    let shear_method = u32::try_from(shearing).unwrap();
    let shear_record = farm
        .level_records
        .iter_mut()
        .find(|record| record.method == shear_method)
        .unwrap();
    shear_record
        .shear_month
        .add_work(&fractions::Fraction::ratio(1, 4))
        .unwrap();
    farm.current_made = vec![0; rules.goods.len()];
    farm.current_made[oats] = 42;
    // Building 1 produced earlier in the month, then became abandoned before payday.
    state.places[0].buildings[1].current_made = vec![0; rules.goods.len()];
    state.places[0].buildings[1].current_made[oats] = 9;
    state.places[0].buildings[1].abandoned = true;
    let july_payday = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 7,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert!(
        july_payday.produced[wool] > 0,
        "July payday actually produced sheared wool"
    );
    assert_eq!(
        state.places[0].buildings[0].last_made[oats], 42,
        "daily oats survive July payday alongside shearing"
    );
    assert_eq!(
        state.places[0].buildings[0].last_made[wool], july_payday.produced[wool],
        "July shearing output adds onto last_made"
    );
    assert!(state.places[0].buildings[0].current_made.is_empty());
    assert_eq!(
        state.places[0].buildings[1].last_made[oats], 9,
        "abandoned building still rolls prior mid-month output"
    );
    assert!(state.places[0].buildings[1].current_made.is_empty());
    // Clean fixture passes validation before corrupting `current_made`; mismatched length fails with the specific error.
    let mut shipped = shipped_rules();
    flatten_pasture(&mut shipped);
    let mut clean = shipped_production_fixture(&shipped);
    validate_level_records(&shipped, &clean)
        .expect("clean state must pass level validation before corruption");
    clean.places[0].buildings[0].current_made = vec![1];
    let err = validate_level_records(&shipped, &clean).unwrap_err();
    assert!(
        err.contains("current month output does not match goods"),
        "unexpected error: {err}"
    );
}
