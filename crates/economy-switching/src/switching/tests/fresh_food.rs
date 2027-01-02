//! Fresh food counts in the month it comes (CK-776 slice 4).

use super::chain_support::{FarmOf, place_of};
use super::*;
use crate::tests::good_at;
use ck_economy_consumption::fixtures::fresh_food::{
    FISH_YEAR, FULL, LANDED, PEOPLE, made, people, sea_rules,
};

const WHITE_FISH_KCAL: u128 = 370;

/// What the households of a place that makes `standing` a year still want.
fn wants(rules: &Rules, standing: &[(&str, u128)]) -> Wanted {
    let standing = made(rules, standing);
    let (orders, fresh) = household_wants(rules, &people(rules), &standing, None).unwrap();
    let orders = orders
        .into_iter()
        .map(Fraction::integer)
        .collect::<Vec<_>>();
    Wanted {
        goods: orders.clone(),
        jobs: vec![Fraction::integer(0); rules.goods.len()],
        heat: Fraction::integer(0),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh,
    }
    .less(rules, &standing)
}

/// How much of one more level's white fish counts.
fn counted(rules: &Rules, want: &Wanted) -> Fraction {
    let prices = vec![1; rules.goods.len()];
    value(
        rules,
        &made(rules, &[("white_fish", LANDED)]),
        want,
        &prices,
    )
}

#[test]
fn one_more_fishing_level_counts_only_in_the_months_of_its_fish() {
    let rules = sea_rules();
    // The five months have 153 days.
    let room = FISH_YEAR * 153 / 365;
    let mut standing = FULL.to_vec();
    standing.push(("white_fish", LANDED));
    let want = wants(&rules, &standing);
    assert_eq!(
        want.goods[good_at(&rules, "white_fish")],
        Fraction::integer(0)
    );
    assert_eq!(
        counted(&rules, &want),
        Fraction::ratio(room - LANDED * WHITE_FISH_KCAL, WHITE_FISH_KCAL)
    );
    // Once two levels land more than those months eat, a third counts for nothing.
    standing[4].1 = 2 * LANDED;
    assert_eq!(
        counted(&rules, &wants(&rules, &standing)),
        Fraction::integer(0)
    );
}

#[test]
fn a_look_counts_the_fish_of_the_places_own_levels_by_the_month() {
    let rules = sea_rules();
    let fishers = FarmOf {
        levels: &[("sea_fishing", 1)],
        units: 2,
        stock: &[("iron_tools", 100)],
    };
    let mut place = place_of(&rules, &[fishers]);
    place.pops[0].workers = PEOPLE;
    let quality = crate::FarmlandQuality::uniform(1000);
    let prices = vec![1; rules.goods.len()];
    let jobs = BTreeMap::new();
    let base = wanted_base(&rules, &place, &jobs, 1, &quality, 769, &prices, None).unwrap();
    let fish = good_at(&rules, "white_fish");
    assert!(base.produced[fish].positive());
    assert_eq!(base.goods[fish], Fraction::integer(0));
    // Judged without the level's own fish the five months are open again, and one level does not fill them.
    let own = &base.levels_by_building[0];
    let open = wanted_without(&rules, &base, 0, own);
    assert_eq!(counted(&rules, &open), Fraction::integer(LANDED));
}
