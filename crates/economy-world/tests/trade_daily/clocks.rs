use super::*;
use ck_economy_consumption::fixtures::{dest_place, home_place};

#[test]
fn a_game_saved_between_a_look_and_the_next_noon_goes_on_as_the_unbroken_game_would() {
    let rules = rules();
    let mut unbroken = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let mut ways = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    let start = hours(at(10, 2));
    step(&rules, &mut unbroken, &mut ways, start);
    for hour in start + 1..start + 5 {
        step(&rules, &mut unbroken, &mut ways, hour);
    }
    save_fixture_prices(&mut unbroken);
    let mut bytes = Vec::new();
    unbroken.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded, unbroken);
    let mut ways_loaded = Table::default().both("home", "dest", vec![fixed(6)], vec![fixed(6)]);
    // Through the noons, then the payday of the 1st of April and its noon, which the looks' state must go through as well.
    let april = Date {
        month: 4,
        day: 1,
        ..at(1, 12)
    };
    let payday = hours(april);
    for hour in start + 5..payday {
        step(&rules, &mut unbroken, &mut ways, hour);
        step(&rules, &mut loaded, &mut ways_loaded, hour);
        assert_eq!(loaded, unbroken, "hour {hour}");
    }
    for game in [&mut unbroken, &mut loaded] {
        run_daily_economy(&rules, game, april).unwrap();
    }
    let mut report = [LookReport::default(), LookReport::default()];
    run_trade_hour_with_looks(&rules, &mut unbroken, april, &mut ways, &mut report[0]).unwrap();
    run_trade_hour_with_looks(&rules, &mut loaded, april, &mut ways_loaded, &mut report[1])
        .unwrap();
    assert_eq!(loaded, unbroken, "the payday and its noon");
    assert_eq!(report[0], report[1]);
}
