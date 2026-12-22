//! Generation death arithmetic and validation.

use super::{edit, life_text, names_text, parse, refused_life, shipped_rules};

// --- Death arithmetic (CK-364 §2) ---------------------------------------------------------------------------------------------

use crate::{
    bigint::Big,
    lifecycle::{DeathInputs, DeathRules},
};

fn death() -> &'static DeathRules {
    &shipped_rules().lifecycle.generation_death
}

fn neutral(age: u32) -> DeathInputs {
    DeathInputs {
        age,
        constitution: 10_000,
        longevity: 10_000,
        pressure: 1_000_000_000,
        weight: 1000,
    }
}

#[test]
fn the_tables_and_the_annual_chance_match_independently_computed_values() {
    // Pinned from an independent computation of the specification's procedure (exact fractions, the same roundings).
    let rules = death();
    assert_eq!(rules.tables.infant.len(), 106);
    assert_eq!(rules.tables.exponent.len(), 86);
    assert_eq!(rules.tables.infant[1], 606_530_659, "E1 = e^(-1/2)");
    assert_eq!(
        rules.tables.exponent[1],
        Big::new(1_090_507_732),
        "R = 2^(1/8)"
    );
    // The old-age factor at age 0 reads the exponent table, not an age-indexed one.
    assert_eq!(rules.old_age_factor(0), Big::new(176_776_698));
    for (age, infant, old, annual) in [
        (0, 1_000_000_000, 176_776_698, 207_088_388),
        (1, 606_530_659, 192_776_356, 128_402_519),
        (2, 367_879_440, 210_224_107, 80_681_000),
        (19, 74_850, 917_004_043, 7_473_472),
        (20, 45_398, 1_000_000_000, 7_509_079),
        (40, 1, 5_656_854_153, 9_828_427),
        (60, 0, 31_999_999_036, 22_999_999),
        (80, 0, 181_019_328_297, 97_509_664),
        (100, 0, 1_023_999_944_003, 518_999_972),
    ] {
        assert_eq!(rules.infant_factor(age), infant, "E({age})");
        assert_eq!(rules.old_age_factor(age), Big::new(old), "G({age})");
        assert_eq!(rules.annual_ppb(&neutral(age)), annual, "p({age})");
    }
    // Death is certain from certain_at, and the chance is capped below it.
    assert_eq!(rules.annual_ppb(&neutral(105)), 1_000_000_000);
    assert_eq!(rules.annual_ppb(&neutral(200)), 1_000_000_000);
    assert_eq!(rules.annual_ppb(&neutral(104)), 731_077_302);
    let hungry = DeathInputs {
        pressure: 100_000_000_000,
        ..neutral(104)
    };
    assert_eq!(rules.annual_ppb(&hungry), 1_000_000_000, "capped at 1");
}

#[test]
fn live_age_curve_is_authored_and_independent_of_historical_generation() {
    let live = &shipped_rules().lifecycle.death;
    assert_eq!(
        (
            live.live_age_from,
            live.live_age_ppb,
            live.live_age_doubling,
            live.live_certain_at
        ),
        (60, 5_000_000, 8, 105)
    );
    assert_eq!(live.live_age_factor(59), Big::default());
    assert_eq!(live.live_age_factor(60), Big::new(1_000_000_000));
    let mut historical = death().clone();
    historical.old_doubling = 4;
    historical.tables = crate::lifecycle::DeathTables::build(&historical).unwrap();
    assert!((1_999_999_970..=2_000_000_000).contains(&live.live_age_factor(68).to_u128().unwrap()));
    assert_ne!(historical.old_age_factor(60), death().old_age_factor(60));
}

#[test]
fn the_chance_scales_with_the_pop_the_character_and_the_weight() {
    let rules = death();
    // K scales the base and old-age terms, not the infant term.
    let at = |age, pressure| {
        rules.annual_ppb(&DeathInputs {
            pressure,
            ..neutral(age)
        })
    };
    assert_eq!(at(40, 2_000_000_000), 19_656_854);
    assert_eq!(at(40, 500_000_000), 4_914_213);
    assert_eq!(at(0, 3_000_000_000), 221_265_165);
    // Constitution scales the base term x(1 - 0.04 x (constitution - 10)); longevity the old-age term x(1 - 0.05 x ...), both
    // floored at 0.3.
    let with = |age, constitution, longevity| {
        rules.annual_ppb(&DeathInputs {
            constitution,
            longevity,
            ..neutral(age)
        })
    };
    assert_eq!(with(40, 14_000, 10_000), 8_708_427);
    assert_eq!(with(40, 25_000, 10_000), 5_628_427);
    assert_eq!(with(40, 40_000, 10_000), 4_928_427, "the floor 0.3");
    assert_eq!(with(40, 25_000, 10_000) - with(40, 40_000, 10_000), 700_000);
    assert_eq!(with(80, 10_000, 3_000), 129_188_046);
    assert_eq!(with(80, 10_000, 30_000), 34_152_899);
    assert_eq!(with(80, 10_000, 40_000), 34_152_899, "the floor 0.3");
    assert_eq!(with(80, 10_000, 0), 142_764_496);
    // The weight multiplier scales the whole.
    let weighted = |age, weight| {
        rules.annual_ppb(&DeathInputs {
            weight,
            ..neutral(age)
        })
    };
    assert_eq!(weighted(40, 1200), 11_794_112);
    assert_eq!(weighted(40, 1300), 12_776_955);
    assert_eq!(weighted(0, 1200), 248_506_066);
    // The pop's multipliers apply only when the data says so.
    let without = DeathRules {
        use_pop_curves: false,
        ..rules.clone()
    };
    assert_eq!(
        without.annual_ppb(&DeathInputs {
            pressure: 7_000_000_000,
            ..neutral(40)
        }),
        without.annual_ppb(&neutral(40))
    );
}

#[test]
fn a_weight_extreme_multiplies_by_a_step_per_further_five_percent() {
    let rules = death();
    // A rolled weight of 70 kg: below 80% is under 56 kg. A heavy weight is obesity, not an extreme here (CK-459 §3.3).
    for (shown, expected) in [
        (70_000, 1000),
        (56_000, 1000),
        (55_999, 1200),
        (53_200, 1200),
        (52_500, 1300),
        (49_000, 1400),
        (87_500, 1000),
        (87_501, 1000),
        (95_000, 1000),
        (150_000, 1000),
    ] {
        assert_eq!(rules.weight_multiplier(shown, 70_000), expected, "{shown}");
    }
    assert_eq!(
        rules.weight_multiplier(10_000, 0),
        1000,
        "no rolled weight, no extreme"
    );
}

#[test]
fn the_monthly_chance_is_the_smallest_whose_twelve_rolls_reach_the_annual_one() {
    let exact = |annual: u32, monthly: u32| {
        let target =
            Big::new(u128::from(1_000_000_000 - annual)).mul(&Big::new(1_000_000_000).pow(11));
        let keeps = |m: u32| Big::new(u128::from(1_000_000_000 - m)).pow(12);
        assert_ne!(
            keeps(monthly).cmp(&target),
            std::cmp::Ordering::Greater,
            "{annual}: m is enough"
        );
        if monthly > 0 {
            assert_eq!(
                keeps(monthly - 1).cmp(&target),
                std::cmp::Ordering::Greater,
                "{annual}: m - 1 is not"
            );
        }
    };
    assert_eq!(DeathRules::monthly_ppb(200_000_000), 18_423_471);
    exact(200_000_000, 18_423_471);
    for (annual, monthly) in [
        (207_088_388, 19_151_201),
        (7_509_079, 627_921),
        (22_999_999, 1_937_174),
        (518_999_972, 59_167_976),
    ] {
        assert_eq!(DeathRules::monthly_ppb(annual), monthly);
        exact(annual, monthly);
    }
    assert_eq!(DeathRules::monthly_ppb(0), 0);
    assert_eq!(DeathRules::monthly_ppb(1_000_000_000), 1_000_000_000);
    // The monthly chance reproduces the annual one to within twelve ppb: 1 - (1 - m)^12 is at least the annual chance.
    for annual in [1_u32, 999, 123_456_789, 999_999_999] {
        let monthly = DeathRules::monthly_ppb(annual);
        exact(annual, monthly);
        assert!(monthly <= annual && u64::from(monthly) * 12 >= u64::from(annual));
    }
}

#[test]
fn the_death_scales_are_bounded_so_the_tables_stay_small() {
    refused_life(
        "certain_at = 105",
        "certain_at = 201",
        "generation_death.certain_at",
        "at most",
    );
    refused_life(
        "infant_years = 2",
        "infant_years = 1001",
        "generation_death.infant_years",
        "at most",
    );
    refused_life(
        "old_doubling = 8 ",
        "old_doubling = 1001 ",
        "generation_death.old_doubling",
        "at most",
    );
}

#[test]
fn a_doubling_of_one_year_loads_with_exact_powers_of_any_width() {
    // R = 2: the powers are 2^k ppb-scaled, beyond 64 bits from k = 34 and beyond 128 from k = 99.
    let life = edit(life_text(), "old_doubling = 8 ", "old_doubling = 1 ");
    let rules = parse(&life, names_text()).expect("a doubling of one year is permitted");
    let death = &rules.generation_death;
    let power = |k: u32| Big::new(1_000_000_000).mul(&Big::new(2).pow(k));
    assert_eq!(death.tables.exponent[10], power(10));
    assert_eq!(death.tables.exponent[85], power(85));
    assert_eq!(death.old_age_factor(20 + 85), power(85));
    assert_eq!(
        death.old_age_factor(0),
        Big::new(1_000_000_000_000_000_000).divmod(&power(20)).0
    );
    assert_eq!(
        death.annual_ppb(&neutral(100)),
        1_000_000_000,
        "capped, and no overflow"
    );
    assert_eq!(
        death.annual_ppb(&neutral(20)),
        7_509_079,
        "at old_from the old-age factor is 1 either way"
    );
    // A terminal age of 120 puts 2^99 x 10^9 in the table (above 128 bits), and it loads and is used exactly.
    let long = edit(&life, "certain_at = 105", "certain_at = 120");
    let rules = parse(&long, names_text()).expect("a long span of ages loads");
    let death = &rules.generation_death;
    assert!(power(99).to_u128().is_none(), "the case is beyond 128 bits");
    assert_eq!(death.tables.exponent[99], power(99));
    assert_eq!(death.old_age_factor(119), power(99));
    assert_eq!(death.annual_ppb(&neutral(119)), 1_000_000_000);
    assert_eq!(death.annual_ppb(&neutral(20)), 7_509_079);
    // And the longest the loader allows, 200, with `old_from` 0.
    let longest = edit(
        &edit(&life, "certain_at = 105", "certain_at = 200"),
        "old_from = 20",
        "old_from = 0",
    );
    let death = &parse(&longest, names_text())
        .expect("the widest span loads")
        .generation_death;
    assert_eq!(death.old_age_factor(199), power(199));
    assert_eq!(death.annual_ppb(&neutral(199)), 1_000_000_000);
}
