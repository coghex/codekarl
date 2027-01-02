//! What a method's by-products are worth.

use crate::fixtures::capacity_review::capacity_review_fixture;
use crate::fixtures::good_at;
use crate::forecast::monthly_forecasts::{
    Span, method_units, monthly_level_profit, monthly_level_value,
};
use crate::wage_offers::business_value_at;
use ck_economy::fractions::Fraction;
use ck_economy::{FarmlandQuality, Rules, WeightByproduct};
use ck_sim::Date;
use std::cmp::Ordering;
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One fixture is read three ways: wages, the pause and the estate value."
)]
fn the_wage_pause_and_business_readers_value_a_methods_byproducts() {
    let (mut rules, mut place, _land, mut prices) = capacity_review_fixture();
    let (brushwood, straw, oats) = (
        good_at(&rules, "brushwood"),
        good_at(&rules, "straw"),
        good_at(&rules, "oats"),
    );
    prices[brushwood] = 2;
    prices[straw] = 4;
    prices[oats] = 1;
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[0].annual_output.insert("oats".into(), 1200);
    def.methods[0].byproducts = BTreeMap::from([("brushwood".into(), 12_000)]);
    def.methods[0]
        .made_by
        .insert("brushwood".into(), "maker".into());
    def.methods[0].weight_byproducts = vec![WeightByproduct {
        good: "straw".into(),
        from: vec!["oats".into()],
        ratio_pm: 1500,
    }];
    let mut bare = rules.clone();
    let farm = bare
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    farm.methods[0].byproducts.clear();
    farm.methods[0].weight_byproducts.clear();
    farm.methods[0].made_by.remove("brushwood");
    let value = |rules: &Rules, month: u8| {
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        monthly_level_value(
            rules,
            def,
            &prices,
            &def.methods[0],
            Some("pasture"),
            month,
            &FarmlandQuality::uniform(1000),
            &place.waters,
            None,
        )
        .unwrap()
    };
    // In the cutting months the faggots are worth their season share of 12,000 at the price of 2: a quarter, 6,000.
    let gain = value(&rules, 1).sub(&value(&bare, 1)).unwrap();
    assert_eq!(gain, Fraction::integer(6000));
    // At the harvest the straw is worth the weight of the oats at the ratio, in trusses, at its price.
    let oats_value = value(&bare, 9);
    assert!(oats_value.cmp(&Fraction::integer(0)) == Ordering::Greater);
    let ratio = Fraction::ratio(
        u128::from(rules.goods[oats].weight_g) * 1500,
        1000 * u128::from(rules.goods[straw].weight_g),
    );
    let harvest = value(&rules, 9).sub(&value(&bare, 9)).unwrap();
    assert_eq!(harvest, oats_value.mul(&ratio).mul(&Fraction::integer(4)));

    // The wage and pause reader: a level whose faggots outweigh its wage in the cutting months is not at a loss with them and is
    // without them.
    for building in &mut place.buildings {
        building.wage_offers.insert("maker".into(), 800);
    }
    let profit = |rules: &Rules| {
        let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
        let building = &place.buildings[0];
        monthly_level_profit(
            rules,
            &place.pops,
            &prices,
            building,
            def,
            &building.level_records[0],
            &[1000, 0, 0],
            1,
            &FarmlandQuality::uniform(1000),
            &place.waters,
        )
        .unwrap()
    };
    assert!(profit(&rules).positive());
    assert!(!profit(&bare).positive());

    // The estate value counts them at base prices over a mature year.
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    let building = &place.buildings[0];
    let with = business_value_at(
        &rules,
        &place,
        building,
        0,
        &FarmlandQuality::uniform(1000),
        date,
    )
    .unwrap();
    let without = business_value_at(
        &bare,
        &place,
        building,
        0,
        &FarmlandQuality::uniform(1000),
        date,
    )
    .unwrap();
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let units = method_units(
        &rules,
        def,
        &def.methods[0],
        Some("pasture"),
        &FarmlandQuality::uniform(1000),
        &place.waters,
        Span::Year,
    )
    .unwrap();
    // 12,000 faggots at the base price of 2 are at least 24,000 of it.
    assert!(units[brushwood] == Fraction::integer(12_000));
    assert!(with - without >= 24_000);
    assert!(units[straw].cmp(&Fraction::integer(0)) == Ordering::Greater);
}
