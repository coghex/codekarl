//! How a look groups equal levels.

use super::*;

#[test]
fn equal_size_look_groups_records_and_picks_the_lower_unpaid_account() {
    let (rules, mut state, mut land) = march();
    land.land_cells.insert("forest".into(), 8);
    farm_with(
        &rules,
        &mut state,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("pasture"), 13),
        ],
    );
    state.places[0].buildings[0].herds.fill(0);
    state.places[0].buildings[0].level_records[1]
        .unpaid_work
        .insert("oats".into(), Big::new(50 * 144_000));
    let prices = vec![1; rules.goods.len()];
    let result = look_in_year_with_test_offers(
        &rules,
        &state.places[0],
        &land,
        0,
        3,
        Some(YEAR),
        &prices,
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(
        result
            .moves
            .iter()
            .any(|entry| entry.method == 2 && entry.level == 0)
    );
    assert!(
        !result
            .moves
            .iter()
            .any(|entry| entry.method == 2 && entry.level == 1)
    );
    let best = &result.moves[result.answer.unwrap()];
    assert_eq!((best.method, best.level), (2, 0));
}
