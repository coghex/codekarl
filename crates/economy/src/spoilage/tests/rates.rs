//! Spoilage rates, age, forecast, storage and food-class data tests.

use super::{daily_loss, effective_rate, keep_days, moved_remainder};

#[test]
fn class_allowances_share_the_perishable_cap_before_preserved_food() {
    use ck_sim::exact_ratio::ExactRatio;
    let whole = |n: i64| ExactRatio::from(n);
    let mut room = whole(240_000);
    let daily = whole(4_000);
    let mut used = whole(0);
    let a = super::member_allowance(&room, &daily, &used, &whole(1_000), 300_000).unwrap();
    assert_eq!(a, 8);
    room -= whole(i64::try_from(a).unwrap() * 1_000);
    used += whole(i64::try_from(a).unwrap() * 1_000);
    let b = super::member_allowance(&room, &daily, &used, &whole(500), 130_000).unwrap();
    assert_eq!(b, 24);
    room -= whole(i64::try_from(b).unwrap() * 500);
    let preserved =
        super::member_allowance(&room, &daily, &whole(20_000), &whole(1_500), 0).unwrap();
    assert_eq!(preserved, 147);
}

#[test]
fn shipped_rates_and_storage_are_loaded_and_overlap_is_checked() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::shipped();
    let good = |id: &str| rules.goods.iter().find(|good| good.id == id).unwrap();
    assert_eq!(good("cow_milk").spoil_ppm, 500_000);
    assert_eq!(good("straw").spoil_ppm, 289);
    assert_eq!(good("hewn_timber_hard").spoil_ppm, 28);
    let granary = rules.buildings.iter().find(|b| b.id == "granary").unwrap();
    assert_eq!(super::multiplier(&granary.spoil_pm, good("oats")), Ok(500));
    let mut modifiers = crate::SpoilageModifiers {
        classes: BTreeMap::from([("fuel".into(), 500), ("wood".into(), 1_500)]),
        ..Default::default()
    };
    let failure = super::validate_modifiers(&modifiers, &rules.goods).unwrap_err();
    assert!(failure.contains("fuel") && failure.contains("wood"));
    modifiers.goods.insert("hardwood".into(), 800);
    let failure = super::validate_modifiers(&modifiers, &rules.goods).unwrap_err();
    assert!(failure.contains("brushwood"));
    modifiers.goods.insert("brushwood".into(), 800);
    assert!(super::validate_modifiers(&modifiers, &rules.goods).is_ok());
    assert_eq!(super::multiplier(&modifiers, good("hardwood")), Ok(800));
    assert_eq!(super::multiplier(&modifiers, good("peat")), Ok(500));
    modifiers.default_pm = 10_001;
    assert!(super::validate_modifiers(&modifiers, &rules.goods).is_err());
}

#[test]
fn ck518_three_day_trip_forecast_uses_live_daily_rounding() {
    assert_eq!(
        super::forecast_survivors(100, 0, 300_000, 3),
        Some((35, 700_000))
    );
    assert_eq!(
        super::forecast_survivors(1, 500_000, 250_000, 2),
        Some((0, 0))
    );
    assert_eq!(
        super::forecast_market_receipts(10, 300_000, 3, 1),
        Some((5, 100_000))
    );
    assert_eq!(
        super::forecast_market_receipts(10, 300_000, 1, 3),
        Some((4, 600_000))
    );
    assert_eq!(
        super::forecast_market_payment(5, 0, 2, 300_000, 2),
        Some((2, 133_334))
    );
    assert_eq!(
        super::forecast_survivors(2, 133_334, 300_000, 1),
        Some((2, 733_334))
    );
}

#[test]
fn curing_methods_and_work_risks_are_authored_for_all_four_hosts() {
    use ck_sim::exact_ratio::ExactRatio;
    let rules = crate::fixtures::shipped();
    for host in ["farm", "monastery", "nunnery", "demesne"] {
        let building = rules.buildings.iter().find(|b| b.id == host).unwrap();
        for (id, input, amount, output, work) in [
            ("fish_curing", "fresh_fish", 1_000, "cured_fish", 30),
            ("meat_salting", "fresh_meat", 1_500, "salted_meat", 20),
        ] {
            let index = building.methods.iter().position(|m| m.id == id).unwrap();
            let method = &building.methods[index];
            let job = if host == "farm" {
                "peasant_labour"
            } else if id == "fish_curing" {
                "curers"
            } else {
                "butcher"
            };
            assert_eq!(method.jobs[0].id, job);
            assert_eq!(method.jobs[0].places, 1);
            let recipe = &method.recipes[0];
            assert_eq!(recipe.input, crate::RecipeInput::Class(input.into()));
            assert_eq!((recipe.input_units, recipe.work_milli), (amount, work));
            assert_eq!(recipe.outputs_milli[output], 1_000);
            let mut levels = vec![0; building.methods.len()];
            levels[index] = 1;
            assert_eq!(
                rules
                    .causes
                    .work_rate(building, &levels, job, crate::population::Sex::Man),
                Some((ExactRatio::from(1_000), ExactRatio::from(2_000)))
            );
        }
    }
}

#[test]
fn ck518_three_input_recipe_rejects_shared_members_at_load() {
    let mut rules = crate::fixtures::shipped();
    rules.validate("fixture").unwrap();
    let method = rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter_mut()
        .find(|m| m.id == "fish_curing")
        .unwrap();
    method.recipes[0]
        .extra_inputs
        .push(crate::RecipeIngredient {
            input: crate::RecipeInput::Good("white_fish".into()),
            quantity: crate::ProductionRatio {
                numerator: 1,
                denominator: 1,
            },
        });
    let error = rules.validate("fixture").unwrap_err();
    assert!(error.entry.contains("fish_curing") && error.entry.contains("recipes[0]"));
    assert!(error.problem.contains("white_fish"));
}

#[test]
fn fresh_and_preserved_goods_keep_the_specified_energy_and_classes() {
    let rules = crate::fixtures::shipped();
    let good = |id: &str| rules.goods.iter().find(|good| good.id == id).unwrap();
    for (id, kcal, price) in [
        ("beef", 1_100, 10),
        ("pork", 1_350, 7),
        ("mutton", 1_250, 8),
        ("white_fish", 370, 8),
        ("oily_fish", 720, 18),
        ("salmon", 640, 39),
        ("eels", 830, 19),
        ("freshwater_fish", 450, 8),
    ] {
        let value = good(id);
        assert_eq!((value.kcal, value.base_price), (kcal, price));
        assert_eq!(value.unit, "pound fresh");
    }
    assert_eq!(good("white_fish").category_supplied("fresh_fish", 1), 370);
    assert_eq!(good("pork").category_supplied("fresh_meat", 1), 1_350);
    assert_eq!(
        (good("cured_fish").kcal, good("cured_fish").base_price),
        (1_000, 25)
    );
    assert_eq!(
        (good("salted_meat").kcal, good("salted_meat").base_price),
        (1_500, 15)
    );
    assert_eq!(
        good("cured_fish").protein_g,
        (good("white_fish").protein_g * 1_000 + 185) / 370
    );
    assert_eq!(
        good("salted_meat").protein_g,
        (good("pork").protein_g * 1_500 + 675) / 1_350
    );
    assert!(
        rules.culture_goods["isles"]
            .known
            .contains(&"cured_fish".to_owned())
    );
    assert!(
        rules.culture_goods["isles"]
            .known
            .contains(&"salted_meat".to_owned())
    );
    for kind in ["peasant", "labourer", "clergy", "noble"] {
        assert!(rules.diet_profiles[kind].contains_key("meat"));
        assert!(!rules.diet_profiles[kind].contains_key("beef"));
    }
}

#[test]
fn transfers_keep_age_and_opening_changes_its_unit() {
    let mut seller = super::Ages::default();
    let mut buyer = super::Ages::default();
    seller.set(0, 600_000);
    buyer.set(0, 600_000);
    seller.transfer(&mut buyer, 0, 2, 2, 2, 1).unwrap();
    assert_eq!((seller.get(0), buyer.get(0)), (0, 1_200_000));
    assert_eq!(daily_loss(4, buyer.get(0), 300_000), Some((2, 400_000)));
    let mut milk = super::Ages::default();
    let mut pantry = super::Ages::default();
    milk.set(0, 500_000);
    milk.transfer(&mut pantry, 0, 1, 1, 0, 3_000).unwrap();
    assert_eq!(pantry.get(0), 1_500_000_000);
    assert_eq!(
        moved_remainder(3_000, pantry.get(0), 1_000),
        Some(500_000_000)
    );
    let old = pantry.clone();
    assert!(milk.transfer(&mut pantry, 0, 0, 1, 3_000, 1).is_none());
    assert_eq!(pantry, old);
}

#[test]
fn sparse_age_roundtrips_over_a_whole_unit_and_validates_the_holding() {
    use ck_sim::{Canonical, Reader};
    let mut age = super::Ages::default();
    age.set(0, 1_200_000);
    age.set(1, 500_000);
    assert!(age.valid_for(&[4, 1]));
    assert!(!age.valid_for(&[4, 0]));
    let mut bytes = Vec::new();
    age.encode(&mut bytes).unwrap();
    let mut loaded = super::Ages::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(loaded, age);
    loaded.set(1, 0);
    assert_eq!(loaded.get(1), 0);
    assert_eq!(daily_loss(4, loaded.get(0), 300_000), Some((2, 400_000)));
}

#[test]
fn oats_first_spoilage_day_is_preserved_across_reload() {
    use ck_sim::{Canonical, Reader};
    let mut age = super::Ages::default();
    let mut loaded = super::Ages::default();
    let mut stock = 5;
    let mut loaded_stock = 5;
    for day in 1..=1_419 {
        if day == 700 {
            let mut bytes = Vec::new();
            age.encode(&mut bytes).unwrap();
            loaded = super::Ages::decode(&mut Reader::new(&bytes)).unwrap();
            loaded_stock = stock;
        }
        let (lost, next) = daily_loss(stock, age.get(0), 141).unwrap();
        assert_eq!(lost, u64::from(day == 1_419));
        stock -= lost;
        age.set(0, next);
        if day >= 700 {
            let (lost_loaded, next_loaded) = daily_loss(loaded_stock, loaded.get(0), 141).unwrap();
            loaded_stock -= lost_loaded;
            loaded.set(0, next_loaded);
            assert_eq!((loaded_stock, loaded.get(0)), (stock, age.get(0)));
        }
    }
    assert_eq!((stock, age.get(0)), (4, 395));
}

#[test]
fn milk_reaches_zero_and_zero_rate_consumes_carried_age() {
    assert_eq!(daily_loss(1, 0, 500_000), Some((0, 500_000)));
    assert_eq!(daily_loss(1, 500_000, 500_000), Some((1, 0)));
    assert_eq!(daily_loss(1_000, 500_000_000, 0), Some((500, 0)));
    assert_eq!(daily_loss(0, 1, 0), None);
}

#[test]
fn joined_age_is_not_lost_until_the_next_pass() {
    assert_eq!(moved_remainder(2, 600_000, 2), Some(600_000));
    assert_eq!(daily_loss(4, 1_200_000, 300_000), Some((2, 400_000)));
    assert_eq!(moved_remainder(3, 900_000, 2), Some(600_000));
    assert_eq!(
        moved_remainder(u64::MAX, u128::from(u64::MAX) * 1_000_000, u64::MAX),
        Some(u128::from(u64::MAX) * 1_000_000)
    );
}

#[test]
fn storage_and_half_life_match_the_specification() {
    assert_eq!(effective_rate(141, 500, 120_000), Some(70));
    assert_eq!(effective_rate(141, 500, 60_000), Some(105));
    assert_eq!(effective_rate(141, 1_500, 0), Some(211));
    assert_eq!(keep_days(0), Some(None));
    assert_eq!(keep_days(1), Some(Some(366)));
    assert_eq!(keep_days(1_000_000), Some(Some(1)));
    assert_eq!(keep_days(300_000), Some(Some(2)));
}
