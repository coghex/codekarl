//! What the place's work would use is a want (CK-776 slice 1).

use super::chain_support::{FarmOf, open, place_of};
use super::*;
use crate::tests::good_at;

const YEAR: u16 = 769;

fn base(rules: &Rules, place: &PlaceState, prices: &[u64]) -> WantedBase {
    let quality = crate::FarmlandQuality::uniform(1000);
    wanted_base(
        rules,
        place,
        &BTreeMap::new(),
        1,
        &quality,
        YEAR,
        prices,
        None,
    )
    .unwrap()
}

/// What the place wants when the first farm is judged.
fn wants(rules: &Rules, place: &PlaceState) -> Wanted {
    let prices = vec![1000; rules.goods.len()];
    let base = base(rules, place, &prices);
    wanted_without(rules, &base, 0, &base.produced)
}

fn boiler<'a>() -> FarmOf<'a> {
    FarmOf {
        levels: &[("salt_boiling", 1)],
        units: 2,
        stock: &[],
    }
}

/// A year's 3,650 batches of cheese by one worker take a pound of milk and 125/4000 of salt each.
fn cheese_salt() -> Fraction {
    Fraction::ratio(3650 * 125, 4000)
}

#[test]
fn a_cheese_level_with_milk_wants_its_year_of_salt_and_no_more() {
    let rules = crate::fixtures::shipped();
    let cheese = FarmOf {
        levels: &[("cheese_making", 1)],
        units: 1,
        stock: &[("cow_milk", 100)],
    };
    let place = place_of(&rules, &[boiler(), cheese]);
    let want = wants(&rules, &place);
    let salt = good_at(&rules, "sea_salt");
    assert_eq!(want.goods[salt], Fraction::integer(0));
    assert_eq!(
        want.classes,
        BTreeMap::from([("salt".into(), cheese_salt())])
    );
    let mut boiled = vec![Fraction::integer(0); rules.goods.len()];
    let mut prices = vec![0; rules.goods.len()];
    prices[salt] = 7;
    boiled[salt] = Fraction::integer(100);
    assert_eq!(
        value(&rules, &boiled, &want, &prices),
        Fraction::integer(700)
    );
    boiled[salt] = Fraction::integer(6120);
    assert_eq!(
        value(&rules, &boiled, &want, &prices),
        cheese_salt().mul(&Fraction::integer(7))
    );
}

#[test]
fn a_cheese_level_without_milk_wants_nothing() {
    let rules = crate::fixtures::shipped();
    let cheese = FarmOf {
        levels: &[("cheese_making", 1)],
        units: 1,
        stock: &[],
    };
    let place = place_of(&rules, &[boiler(), cheese]);
    let want = wants(&rules, &place);
    assert!(want.classes.is_empty());
    assert!(want.goods.iter().all(|amount| !amount.positive()));
}

#[test]
fn a_curer_whose_fuel_lies_open_wants_its_salt() {
    let rules = crate::fixtures::shipped();
    let salt = |milli: u64, kept: bool| {
        let curer = FarmOf {
            levels: &[("fish_curing", 1)],
            units: 1,
            stock: &[("white_fish", 100)],
        };
        let mut place = place_of(&rules, &[boiler(), curer]);
        open(&mut place.buildings[1], &rules, "brushwood", milli, kept);
        let mut classes = wants(&rules, &place).classes;
        classes.remove("salt").unwrap_or_default()
    };
    // A quarter pound for each of the year's 365,000 / 30 batches.
    let year = Fraction::ratio(365_000, 30 * 4);
    assert_eq!(salt(500, false), year);
    assert_eq!(salt(500, true), Fraction::default());
    assert_eq!(salt(0, false), Fraction::default());
}

#[test]
fn a_boiler_with_only_tallow_to_burn_wants_no_bone() {
    let rules = crate::fixtures::shipped();
    let bone = |fuel: &str| {
        let bones = FarmOf {
            levels: &[("bone_boiling", 1)],
            units: 1,
            stock: &[(fuel, 100)],
        };
        let want = wants(&rules, &place_of(&rules, &[boiler(), bones]));
        want.goods[good_at(&rules, "bone")].clone()
    };
    assert_eq!(bone("tallow"), Fraction::default());
    assert!(bone("peat").positive());
}

#[test]
fn milk_is_wanted_by_a_cheese_level_that_has_salt() {
    let rules = crate::fixtures::shipped();
    let cheese = FarmOf {
        levels: &[("cheese_making", 1)],
        units: 1,
        stock: &[("sea_salt", 1)],
    };
    let want = wants(&rules, &place_of(&rules, &[boiler(), cheese]));
    for milk in ["cow_milk", "sheep_milk"] {
        assert_eq!(want.goods[good_at(&rules, milk)], Fraction::integer(3650));
    }
    assert!(want.classes.is_empty());
}

#[test]
fn a_salt_level_elsewhere_raises_the_heat_by_its_yearly_fuel() {
    let rules = crate::fixtures::shipped();
    let pan = FarmOf {
        levels: &[("salt_boiling", 1)],
        units: 2,
        stock: &[("peat", 500)],
    };
    let want = wants(&rules, &place_of(&rules, &[boiler(), pan]));
    // 153 days from May to September, two workers, 0.05 of a day and 0.0635 loads a pound.
    assert_eq!(want.heat, Fraction::ratio(153 * 2 * 20 * 127, 2000));
    assert!(want.classes.is_empty());
}

#[test]
fn a_place_without_recipes_wants_what_it_did() {
    let rules = crate::fixtures::shipped();
    let farm = |levels| FarmOf {
        levels,
        units: 10,
        stock: &[("sea_salt", 5), ("peat", 5)],
    };
    let mut place = place_of(
        &rules,
        &[boiler(), farm(&[("mixed_farming", 1), ("beekeeping", 2)])],
    );
    place.pops[0].workers = 600;
    place.pops[0].dependents = 400;
    let prices = vec![1000; rules.goods.len()];
    let base = base(&rules, &place, &prices);
    assert_eq!(base.work_by_building[1], WorkWants::default());
    let want = wanted_without(
        &rules,
        &base,
        0,
        &vec![Fraction::integer(0); rules.goods.len()],
    );
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("fuel", 1) == 0 {
            assert_eq!(
                want.goods[index],
                base.goods[index].saturating_sub(&base.produced[index])
            );
        }
    }
    // A thousand people salt their meals with a fortieth of a pound a day.
    assert_eq!(
        base.goods[good_at(&rules, "sea_salt")],
        Fraction::integer(9125)
    );
}

#[test]
fn barley_a_farm_brews_itself_is_counted_and_debited_alike() {
    let rules = crate::fixtures::shipped();
    let barley = good_at(&rules, "barley");
    let farm = |brewers| {
        let mut place = place_of(
            &rules,
            &[FarmOf {
                levels: &[("mixed_farming", 1), ("brewing", 1)],
                units: 6,
                stock: &[("iron_tools", 20), ("hardwood", 20), ("hemp", 50)],
            }],
        );
        place.pops[0].workers = 1;
        crate::swap_tests::own(&mut place, 0, 0, brewers);
        place
    };
    let mut prices = vec![0; rules.goods.len()];
    prices[barley] = 120;
    let judged = |place: &PlaceState| {
        let base = base(&rules, place, &prices);
        let forecast = base.joint_by_building[0].clone().unwrap();
        let kept = base.levels_by_building[0].clone();
        let mut own = kept.clone();
        add_quantities(&mut own, &forecast.output);
        let mut open = wanted_without(&rules, &base, 0, &own);
        // Nobody else wants the barley.
        open.goods[barley] = Fraction::integer(0);
        let (left, served) = open.after_own_use(&rules, &kept, Some(&forecast), &prices);
        (forecast, kept, left, served)
    };
    let (forecast, kept, left, served) = judged(&farm(11));
    let used = Fraction::integer(forecast.used[barley].into());
    assert!(used.positive() && used.cmp(&kept[barley]).is_le());
    assert_eq!(forecast.debit, used.mul(&Fraction::integer(120)));
    assert_eq!(served, forecast.debit);
    assert_eq!(left.goods[barley], Fraction::integer(0));
    // With nobody to brew there is no use of it, and no want.
    let (idle, _, left, served) = judged(&farm(0));
    assert_eq!(idle.used[barley], 0);
    assert_eq!(served, Fraction::integer(0));
    assert_eq!(left.goods[barley], Fraction::integer(0));
}
