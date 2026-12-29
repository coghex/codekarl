//! Tests for culture goods.

use super::*;

#[test]
fn ck462_goods_require_a_known_display_category() {
    let rules = fixtures::shipped();
    assert!(!rules.categories.is_empty());
    assert!(rules.validate("fixture").is_ok());
    for value in ["", "not_a_category"] {
        let mut broken = rules.clone();
        broken.goods[0].category = value.into();
        let error = broken.validate("fixture").unwrap_err();
        assert!(error.to_string().contains(&broken.goods[0].id));
    }
    let mut broken = rules.clone();
    broken.goods[0].learn_pm = 0;
    assert!(
        broken
            .validate("fixture")
            .unwrap_err()
            .to_string()
            .contains("learn_pm")
    );
    let mut broken = rules.clone();
    broken
        .culture_goods
        .get_mut("isles")
        .unwrap()
        .factor
        .insert(broken.goods[0].id.clone(), 249);
    assert!(
        broken
            .validate("fixture")
            .unwrap_err()
            .to_string()
            .contains("factor")
    );
    let keys: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let opening = culture_goods::opening(
        &keys,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    assert!(
        opening
            .iter()
            .all(|entry| entry.known && entry.factor_pm == 1000)
    );
}

#[test]
fn ck462_loaded_cultures_require_a_complete_valid_goods_table() {
    let rules = fixtures::rules();
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut state = EconomyState::default();
    for culture in &rules.peoples.cultures {
        state
            .culture_goods
            .insert(culture.id.clone(), entries.clone());
    }
    validate_culture_goods(&rules, &state).unwrap();
    let name = rules.peoples.cultures[0].id.clone();
    state.culture_goods.get_mut(&name).unwrap()[0].factor_pm = 0;
    assert!(validate_culture_goods(&rules, &state).is_err());
    state.culture_goods.remove(&name);
    assert!(validate_culture_goods(&rules, &state).is_err());
}

#[test]
fn ck462_real_daily_consumption_records_food_use_by_culture_and_survives_reload() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let oats = fixtures::good(&rules, "oats");
    place.pops[0].stock[oats] = 100_000;
    let culture = place.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut state = EconomyState {
        places: vec![place],
        culture_goods: BTreeMap::from([(culture.clone(), entries)]),
        culture_samples: BTreeMap::new(),
        ..EconomyState::default()
    };
    let date = Date {
        year: 768,
        month: 2,
        day: 2,
        hour: 12,
    };
    run_daily_consumption(&rules, &mut state, date).unwrap();
    let used = state.culture_goods[&culture][oats].used_year;
    assert!(used > 0, "the meal must credit actual food use");
    let saved = state.to_bytes().unwrap();
    let loaded = EconomyState::from_bytes(&saved).unwrap();
    assert_eq!(loaded.culture_goods[&culture][oats].used_year, used);
}

#[test]
fn household_salt_use_is_credited_to_its_culture_and_survives_reload() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let salt = fixtures::good(&rules, "sea_salt");
    place.pops[0].stock[salt] = 100;
    let culture = place.pops[0].culture.clone();
    let ids = rules
        .goods
        .iter()
        .map(|good| good.id.clone())
        .collect::<Vec<_>>();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut state = EconomyState {
        places: vec![place],
        culture_goods: BTreeMap::from([(culture.clone(), entries)]),
        culture_samples: BTreeMap::new(),
        ..EconomyState::default()
    };
    run_daily_consumption(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let used = state.culture_goods[&culture][salt].used_year;
    assert!(used > 0);
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.culture_goods[&culture][salt].used_year, used);
}

#[test]
fn ck462_monthly_learning_uses_the_live_culture_population() {
    let rules = fixtures::rules();
    let place = fixtures::place(&rules, 1);
    let culture = place.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries = culture_goods::opening(
        &ids,
        &culture_goods::Defaults::default(),
        &culture_goods::Defaults::default(),
    );
    let oats = fixtures::good(&rules, "oats");
    entries[oats].used_year = 50_000;
    let mut state = fixtures::world(vec![place]);
    state.culture_goods.insert(culture.clone(), entries);
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert!(state.culture_goods[&culture][oats].known);
}

#[test]
fn ck520_food_reference_stays_frozen_after_expiry_and_reload_until_next_first() {
    let mut rules = fixtures::rules();
    let oats = fixtures::good(&rules, "wine");
    for (index, good) in rules.goods.iter_mut().enumerate() {
        if index != oats && good.kcal > 0 {
            good.base_price = 1_000_000;
        }
    }
    rules.goods[oats].kcal = 72_000;
    rules.goods[oats].base_price = 12;
    let mut place = fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    let key = u32::try_from(oats).unwrap();
    place.market.enter(key, 6_000);
    place.market.0.get_mut(&key).unwrap().absent_days = 364;
    place.month_food_reference = Some(contracts::FoodReference {
        price_milli: 6_000,
        kcal: 72_000,
    });
    let culture = place.pops[0].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut state = fixtures::world(vec![place]);
    state.culture_goods.insert(culture, entries);
    let date = |month, day| Date {
        year: 768,
        month,
        day,
        hour: 12,
    };
    run_daily_economy(&rules, &mut state, date(2, 2)).unwrap();
    assert!(state.places[0].market.price(key).is_none());
    assert_eq!(
        state.places[0].month_food_reference.unwrap().price_milli,
        6_000
    );
    let mut state = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut state).unwrap();
    state.places[0].market.enter(key, 12_000);
    run_daily_economy(&rules, &mut state, date(2, 15)).unwrap();
    assert_eq!(
        state.places[0].month_food_reference.unwrap().price_milli,
        6_000
    );
    run_daily_economy(&rules, &mut state, date(3, 1)).unwrap();
    assert_eq!(
        state.places[0].month_food_reference.unwrap().price_milli,
        12_000
    );
}

#[test]
fn ck462_daily_wanted_is_recorded_for_known_food_and_survives_reload() {
    let rules = fixtures::rules();
    let place = fixtures::place(&rules, 1);
    let culture = place.pops[0].culture.clone();
    let oats = fixtures::good(&rules, "oats");
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut state = fixtures::world(vec![place]);
    state.culture_goods.insert(culture.clone(), entries);
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let wanted = state.culture_goods[&culture][oats].wanted_year;
    assert!(wanted > 0);
    let restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(restored.culture_goods[&culture][oats].wanted_year, wanted);
}

#[test]
fn ck462_mead_two_comfort_tiers_accrue_one_wanted_and_update_once() {
    let mut rules = fixtures::rules();
    let mead = fixtures::good(&rules, "mead");
    let oats = fixtures::good(&rules, "oats");
    rules.goods[mead].niceties_centi = 300;
    rules.goods[mead].luxuries_centi = 700;
    let noble = rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "noble")
        .unwrap();
    noble.niceties_expectation_pm = 1000;
    noble.luxuries_expectation_pm = 500;
    let profiles = rules.comfort_profiles.get_mut("noble").unwrap();
    for tier in ["niceties", "luxuries"] {
        profiles.insert(tier.into(), BTreeMap::from([("mead".into(), 1000)]));
    }
    let mut place = fixtures::place(&rules, 1);
    place.pops[0].kind = "noble".into();
    let culture = place.pops[0].culture.clone();
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut state = fixtures::world(vec![place]);
    state.culture_goods.insert(culture.clone(), entries);
    culture_goods::accrue_daily_wanted(&rules, &mut state, 0).unwrap();
    let entries = state.culture_goods.get_mut(&culture).unwrap();
    assert_eq!(entries[mead].wanted_year, 333_333 + 71_428);
    for (index, entry) in entries.iter_mut().enumerate() {
        if index != mead {
            entry.wanted_year = 0;
        }
        entry.used_year = 0;
    }
    entries[oats].wanted_year = 1_000_000;
    entries[oats].used_year = 1_000_000;
    let learn: Vec<_> = rules.goods.iter().map(|good| good.learn_pm).collect();
    let prices = vec![1000; rules.goods.len()];
    culture_goods::advance_for_tests(entries, 1000, &learn, &prices, true, 100, 250, 2000).unwrap();
    assert_eq!(entries[mead].factor_pm, 900, "one January update, not two");
    assert_eq!((entries[mead].wanted_year, entries[mead].used_year), (0, 0));
}

#[test]
fn ck462_cultural_food_targets_keep_opening_parity_and_admit_a_trial() {
    let mut rules = fixtures::rules();
    for profile in rules.diet_profiles.values_mut() {
        if let Some(share) = profile.remove("dairy") {
            profile.insert("cow_milk".into(), share);
        }
        if let Some(share) = profile.remove("fish") {
            profile.insert("white_fish".into(), share);
        }
    }
    let mut place = fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.pantry_kcal.fill(0);
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let mut present = vec![false; rules.goods.len()];
    assert_eq!(
        live_food_targets_cultured(&rules, &place, 0, &culture, &present).unwrap(),
        live_food_targets(&rules, &place, 0).unwrap()
    );
    let fish = fixtures::good(&rules, "white_fish");
    culture[fish].known = false;
    present[fish] = true;
    let targets = live_food_targets_cultured(&rules, &place, 0, &culture, &present).unwrap();
    assert!(targets[fish] > 0);
}

#[test]
fn cultured_market_targets_route_dairy_to_the_cheapest_known_member() {
    let mut rules = fixtures::rules();
    for good in &mut rules.goods {
        if good.category_supplied("dairy", 1) > 0 {
            good.pop_limit_milli = 1_000_000_000;
        }
    }
    let mut place = fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.pantry_kcal.fill(0);
    rules.diet_profiles.insert(
        place.pops[0].kind.clone(),
        BTreeMap::from([("dairy".into(), 1000)]),
    );
    let ids = rules
        .goods
        .iter()
        .map(|good| good.id.clone())
        .collect::<Vec<_>>();
    let culture = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let present = vec![false; rules.goods.len()];
    let targets = live_food_targets_cultured(&rules, &place, 0, &culture, &present).unwrap();
    let buttermilk = fixtures::good(&rules, "buttermilk");
    let cow = fixtures::good(&rules, "cow_milk");
    assert!(targets[buttermilk] > 0);
    assert_eq!(targets[cow], 0);
}

#[test]
fn ck518_perishable_comfort_target_uses_keep_days() {
    let mut rules = fixtures::rules();
    let place = fixtures::place(&rules, 1);
    let pop = &place.pops[0];
    let profile = &rules.comfort_profiles[&pop.kind]["niceties"];
    let good = rules
        .goods
        .iter()
        .position(|good| good.niceties_centi > 0 && profile.get(&good.id).copied().unwrap_or(0) > 0)
        .unwrap();
    let people = pop.workers + pop.dependents;
    let ordinary = tier_target_units(&rules, &pop.kind, people, good, 1).unwrap();
    rules.goods[good].spoil_ppm = 300_000;
    let short = tier_target_units(&rules, &pop.kind, people, good, 1).unwrap();
    assert_eq!(
        short,
        tier_target_units_for_days(&rules, &pop.kind, people, good, 1, 2).unwrap()
    );
    assert!(short <= ordinary);
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let culture = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let targets =
        live_comfort_targets_cultured(&rules, pop, &culture, &vec![false; rules.goods.len()], true)
            .unwrap();
    let luxury = tier_target_units(&rules, &pop.kind, people, good, 2).unwrap();
    assert_eq!(targets[good], short.max(luxury));
}

#[test]
fn ck462_cultural_comfort_targets_keep_opening_parity() {
    let rules = fixtures::rules();
    let place = fixtures::place(&rules, 1);
    let pop = &place.pops[0];
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let culture = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let targets =
        live_comfort_targets_cultured(&rules, pop, &culture, &vec![false; rules.goods.len()], true)
            .unwrap();
    let people = pop.workers + pop.dependents;
    for (index, target) in targets.into_iter().enumerate() {
        assert_eq!(
            target,
            tier_target_units(&rules, &pop.kind, people, index, 1)
                .unwrap()
                .max(tier_target_units(&rules, &pop.kind, people, index, 2).unwrap())
        );
    }
}

#[test]
fn ck462_neutral_known_profiles_keep_the_existing_price_orders() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 3);
    let oats = fixtures::good(&rules, "oats");
    let wool = fixtures::good(&rules, "wool");
    place.pops[0].stock[oats] = 10_000;
    place.pops[1].stock[wool] = 50_000;
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let entries = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    let cultures = BTreeMap::from([(place.pops[0].culture.clone(), entries)]);
    let present = vec![true; rules.goods.len()];
    let taste = TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: None,
    };
    let baseline = daily_market_orders(&rules, &place).unwrap();
    let actual = daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
    assert_eq!(actual.buy_units, baseline.buy_units);
    assert_eq!(actual.sell_units, baseline.sell_units);
}

#[test]
fn ck462_a_trial_in_two_comfort_tiers_uses_the_larger_unit_want() {
    let mut rules = fixtures::rules();
    let herbs = fixtures::good(&rules, "herbs");
    let wine = fixtures::good(&rules, "wine");
    rules.goods[herbs].niceties_centi = 120;
    rules.goods[herbs].luxuries_centi = 30;
    rules.goods[wine].niceties_centi = 100;
    rules.goods[wine].luxuries_centi = 100;
    let kind = rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap();
    kind.niceties_expectation_pm = 1000;
    kind.luxuries_expectation_pm = 500;
    let profiles = rules.comfort_profiles.get_mut("peasant").unwrap();
    for tier in ["niceties", "luxuries"] {
        profiles.insert(
            tier.into(),
            BTreeMap::from([("herbs".into(), 500), ("wine".into(), 500)]),
        );
    }
    let mut place = fixtures::place(&rules, 1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].consumption.luxuries_pm = 1000;
    place.pops[0].stock[herbs] = 5;
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture = culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &culture_goods::Defaults::default(),
    );
    culture[herbs].known = false;
    let mut present = vec![false; rules.goods.len()];
    present[herbs] = true;
    let targets =
        live_comfort_targets_cultured(&rules, &place.pops[0], &culture, &present, true).unwrap();
    assert_eq!(targets[herbs], 20);
    assert_eq!(
        targets[herbs] - pop_market_holding(&place, 0, herbs).unwrap(),
        15
    );
}
