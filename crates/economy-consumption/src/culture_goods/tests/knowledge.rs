//! Cultural knowledge and taste factor tests.

use super::*;

fn row(share_pm: u16, factor_pm: u16, known: bool, present: bool) -> ProfileRow {
    ProfileRow {
        share_pm,
        factor_pm,
        known,
        present,
    }
}

#[test]
fn profile_rows_follow_good_order_and_cultural_state() {
    let rules = ck_economy::fixtures::rules();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let fish = ck_economy::fixtures::good(&rules, "white_fish");
    let mut culture = vec![
        CultureGood {
            known: false,
            factor_pm: 1000,
            used_year: 0,
            wanted_year: 0,
            arrival: None,
            comparison: None,
            skipped_year: None,
        };
        rules.goods.len()
    ];
    culture[fish].known = true;
    culture[fish].factor_pm = 1500;
    let mut present = vec![false; rules.goods.len()];
    present[oats] = true;
    let profile = std::collections::BTreeMap::from([
        ("white_fish".to_owned(), 300),
        ("oats".to_owned(), 700),
    ]);
    let rows = profile_rows(&rules, &profile, &culture, &present).unwrap();
    assert_eq!(rows[oats], row(700, 1000, false, true));
    assert_eq!(rows[fish], row(300, 1500, true, false));
    assert_eq!(
        rows.iter()
            .map(|entry| u64::from(entry.share_pm))
            .sum::<u64>(),
        1000
    );
}

#[test]
fn reweighted_shares_preserve_one_million_and_tie_in_good_order() {
    // Apples precede ale, mead and honey in authored good order.
    let rows = [
        row(100, 1000, true, true),
        row(600, 1000, true, true),
        row(200, 2000, true, true),
        row(100, 1000, true, true),
    ];
    assert_eq!(
        known_shares(&rows).unwrap(),
        [83_334, 500_000, 333_333, 83_333]
    );
    assert_eq!(
        known_shares(&[row(1, 250, true, true), row(999, 2000, true, true)]).unwrap(),
        [125, 999_875]
    );
}

#[test]
fn trials_are_carved_out_and_unknown_remainder_is_unassigned() {
    let rows = [row(600, 1000, true, true), row(400, 1000, false, true)];
    assert_eq!(targets(1000, &rows, 100, 1000).unwrap(), [960, 40]);
    assert_eq!(targets(1000, &rows, 100, 500).unwrap(), [980, 20]);
    let mut many = vec![row(1, 250, true, true)];
    many.extend((0..11).map(|i| row(if i < 2 { 90 } else { 91 }, 1000, false, true)));
    let actual = targets(1000, &many, 100, 1000).unwrap();
    assert_eq!(actual[0], 901);
    assert!(actual[1..].iter().all(|v| *v == 9));
    many[0].known = false;
    many[0].present = false;
    let actual = targets(1000, &many, 100, 1000).unwrap();
    assert_eq!(actual.iter().sum::<u128>(), 99);
}

#[test]
fn daily_wanted_and_realised_food_use_round_at_the_unit_boundary() {
    assert_eq!(wanted_thousandths(600, 500_000, 150), Some(2000));
    assert_eq!(food_used_thousandths(100, 300), Some(333));
}

#[test]
fn nominal_wanted_uses_the_post_trial_remainder_and_rounds_only_at_good_units() {
    let rows = [row(600, 1000, true, true), row(400, 1000, false, true)];
    assert_eq!(
        daily_known_wanted(1000, &rows, &[100, 100], 100, 1000),
        Some(vec![9600, 0])
    );
    let known = [row(500, 1000, true, true), row(500, 1000, true, true)];
    assert_eq!(
        daily_known_wanted(1, &known, &[3, 3], 100, 1000),
        Some(vec![166, 166])
    );
    assert_eq!(daily_known_wanted(1, &known, &[0, 3], 100, 1000), None);
    let half = ck_sim::exact_ratio::ExactRatio::from_signed(1, 2);
    assert_eq!(
        daily_known_wanted_exact(&half, &known, &[3, 3], 100, 1000),
        Some(vec![83, 83])
    );
    let comfort = ck_sim::exact_ratio::ExactRatio::from(1000);
    assert_eq!(
        daily_known_wanted_quantized(&comfort, &rows, &[100, 100], 100, 1000, 100),
        Some(vec![10000, 0])
    );
    let fractional = ck_sim::exact_ratio::ExactRatio::from_signed(2001, 2);
    assert_eq!(
        exact_group_targets(&fractional, &rows, 100, 1000, 1),
        Some(vec![
            ck_sim::exact_ratio::ExactRatio::from_signed(1921, 2),
            ck_sim::exact_ratio::ExactRatio::from(40),
        ])
    );
}
