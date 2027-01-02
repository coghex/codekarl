//! Whole-day brushwood, driftwood, and shore gathering tests (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy::internal::testing::water_spreads;

use super::*;

fn shipped_rules_flat() -> Rules {
    let mut rules = shipped();
    flatten_pasture(&mut rules);
    rules
}

#[test]
fn a_woodcutting_level_makes_3000_faggots_in_the_cutting_months_and_a_farm_level_270() {
    let rules = shipped_rules_flat();
    let camp = rules
        .buildings
        .iter()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let cutting = camp.methods.iter().find(|m| m.id == "woodcutting").unwrap();
    assert_eq!(cutting.byproducts["brushwood"], 3000);
    assert_eq!(farm.methods[0].byproducts["brushwood"], 270);
    assert_eq!(
        rules.seasons["brushwood"],
        vec![250, 250, 0, 0, 0, 0, 0, 0, 0, 0, 250, 250]
    );
    let mut state = production_fixture(&rules);
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let brushwood = good_at(&rules, "brushwood");
    for (month, expected) in [(12, 2), (6, 0)] {
        let mut fixture = state.clone();
        let day = run_daily_economy(
            &rules,
            &mut fixture,
            Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        assert_eq!(day.produced[brushwood], expected, "month {month}");
    }
}

#[test]
fn a_methods_brushwood_is_staffed_by_the_methods_own_job_and_an_unstaffed_method_makes_none() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    // The shipped data names each method's producing job for its brushwood, as the fixture has done for its grain and its fish.
    monastery.methods[0]
        .made_by
        .insert("brushwood".into(), "field_hands".into());
    monastery.methods[1]
        .made_by
        .insert("brushwood".into(), "fishermen".into());
    assert_eq!(monastery.methods[0].byproducts["brushwood"], 270);
    // The fixture's second method is a plain fishery with the job of its own; it makes 70 faggots a year for the case.
    monastery.methods[1].byproducts = BTreeMap::from([("brushwood".to_owned(), 70)]);
    let brushwood = good_at(&rules, "brushwood");
    let run = |mut day: EconomyState| {
        prepare_test_people(&mut day.places[0]);
        rehydrate_market_prices(&rules, &mut day).unwrap();
        let ledger = run_daily_economy(
            &rules,
            &mut day,
            Date {
                year: 768,
                month: 1,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        let carry = &day.places[0].buildings[1].production_carries;
        (
            ledger.produced[brushwood],
            carry[0][brushwood],
            carry[1][brushwood],
        )
    };
    let field_only = run(state.clone());
    set_monastery_staffing(&mut state, 0, 7, 0, 10);
    let both = run(state);
    assert!(field_only.0 > 0);
    assert_eq!(
        field_only.1, both.1,
        "fishing staff do not change farming's carry"
    );
    assert_eq!(field_only.2, 0, "unstaffed fishery makes none");
    assert!(
        both.2 > 0,
        "staffed fishery accrues its own fractional faggots"
    );
}

#[test]
fn a_shore_gathering_level_makes_70_faggots_of_driftwood_a_year_and_a_fishery_none() {
    let rules = shipped_rules_flat();
    for (building, job) in [
        ("farm", "peasant_labour"),
        ("monastery", "gatherers"),
        ("demesne", "gatherers"),
    ] {
        let definition = rules.buildings.iter().find(|b| b.id == building).unwrap();
        let shore = definition
            .methods
            .iter()
            .find(|method| method.id == "shore_gathering")
            .unwrap();
        assert_eq!(shore.byproducts["brushwood"], 70, "{building}");
        assert_eq!(shore.made_by["brushwood"], job, "{building}");
        let sea = definition
            .methods
            .iter()
            .find(|method| method.id == "sea_fishing")
            .unwrap();
        assert!(
            sea.byproducts.is_empty(),
            "{building}: no driftwood from fishing"
        );
    }
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let shore = farm
        .methods
        .iter()
        .position(|method| method.id == "shore_gathering")
        .unwrap();
    let mut state = production_fixture(&rules);
    let records = vec![level(
        0,
        u32::try_from(shore).unwrap(),
        None,
        MATURE_PAYDAYS,
    )];
    farm_with(&rules, &mut state, records);
    let building = &mut state.places[0].buildings[0];
    let (hardwood, hemp, brushwood) = (
        good_at(&rules, "hardwood"),
        good_at(&rules, "hemp"),
        good_at(&rules, "brushwood"),
    );
    building.stock[hardwood] = 10_000;
    building.stock[hemp] = 10_000;
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    assert_eq!(
        rules.seasons["brushwood"]
            .iter()
            .map(|&value| u64::from(value))
            .sum::<u64>(),
        1000
    );
    for (month, in_season) in [(12, true), (6, false)] {
        let mut fixture = state.clone();
        let ledger = run_daily_economy(
            &rules,
            &mut fixture,
            Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        let ticks = u128::from(ledger.produced[brushwood]) * daily_production::TICKS_PER_UNIT
            + fixture.places[0].buildings[0].production_carries[shore][brushwood];
        assert_eq!(ticks > 0, in_season, "month {month}");
    }
}

#[test]
fn driftwood_follows_brushwoods_own_water_draw_not_shellfishs() {
    let mut rules = shipped_rules_flat();
    let season = rules.seasons["brushwood"].clone();
    rules.seasons.insert("shellfish".to_owned(), season);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let shore = farm
        .methods
        .iter()
        .position(|method| method.id == "shore_gathering")
        .unwrap();
    farm.methods[shore].byproducts = BTreeMap::from([("brushwood".to_owned(), 70_000_000)]);
    farm.methods[shore].annual_output = BTreeMap::from([("shellfish".to_owned(), 70_000_000)]);
    farm.methods[shore].score_share_pm = BTreeMap::from([("shellfish".to_owned(), 1000)]);
    farm.methods[shore].made_by = BTreeMap::from([
        ("shellfish".to_owned(), "peasant_labour".to_owned()),
        ("brushwood".to_owned(), "peasant_labour".to_owned()),
    ]);
    let (hardwood, hemp, brushwood, shellfish) = (
        good_at(&rules, "hardwood"),
        good_at(&rules, "hemp"),
        good_at(&rules, "brushwood"),
        good_at(&rules, "shellfish"),
    );
    let (sigma, good_sigma) = water_spreads("shore_gathering").unwrap();
    let date = Date {
        year: 768,
        month: 12,
        day: 15,
        hour: 12,
    };
    let sums = |seed: u64| {
        let draw = |good: &str| {
            daily_production::catch_factor(seed, "fixture", 0, 0, date, good, sigma, good_sigma, 0)
        };
        (draw("brushwood"), draw("shellfish"))
    };
    let seed = (1..200_u64)
        .find(|seed| {
            let (b, s) = sums(*seed);
            b.abs_diff(s) * 10 > b.max(s)
        })
        .expect("a seed whose two keys differ by a tenth");
    let (b, s) = sums(seed);
    let mut state = production_fixture(&rules);
    state.waters.seed = seed;
    farm_with(
        &rules,
        &mut state,
        vec![level(
            0,
            u32::try_from(shore).unwrap(),
            None,
            MATURE_PAYDAYS,
        )],
    );
    state.places[0].buildings[0].stock[hardwood] = 10_000;
    state.places[0].buildings[0].stock[hemp] = 10_000;
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let day = run_daily_economy(&rules, &mut state, date).unwrap();
    let (made_b, made_s) = (day.produced[brushwood], day.produced[shellfish]);
    assert!(made_b > 100_000 && made_s > 100_000, "{made_b} {made_s}");
    let left = u128::from(made_b) * s;
    let right = u128::from(made_s) * b;
    assert!(
        left.abs_diff(right) * 100_000 < left.max(right),
        "brushwood {made_b} shellfish {made_s} against sums {b} {s}"
    );
    assert_ne!(made_b, made_s, "the keys draw differently for seed {seed}");
}

#[test]
fn each_shore_house_keeps_annual_rates_and_produces_a_daily_catch() {
    let rules = shipped_rules_flat();
    let date = Date {
        year: 768,
        month: 7,
        day: 15,
        hour: 12,
    };
    for (kind, job) in [
        ("farm", "peasant_labour"),
        ("monastery", "gatherers"),
        ("demesne", "gatherers"),
    ] {
        let mut state = shore_house_fixture(&rules, kind, job);
        let definition = rules.buildings.iter().find(|b| b.id == kind).unwrap();
        let method = definition
            .methods
            .iter()
            .position(|m| m.id == "shore_gathering")
            .unwrap();
        let shore = &definition.methods[method];
        let goods = [("shellfish", 2400_u64), ("seaweed", 3000), ("shells", 108)];
        for (good, annual) in goods {
            assert_eq!(shore.annual_output[good], annual);
            assert_eq!(
                rules.seasons[good]
                    .iter()
                    .map(|&share| u64::from(share))
                    .sum::<u64>(),
                1000
            );
        }
        prepare_test_people(&mut state.places[0]);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        let seed = state.waters.seed;
        let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
        for (good, annual) in goods {
            let index = good_at(&rules, good);
            let factor =
                daily_production::catch_factor(seed, "fixture", 0, 0, date, good, 300, 200, 0);
            let ticks = u128::from(annual)
                * u128::from(rules.seasons[good][6])
                * factor
                * daily_production::TICKS_PER_UNIT
                / (1000 * 31 * 1_000_000_000);
            assert_eq!(
                u128::from(ledger.produced[index]) * daily_production::TICKS_PER_UNIT
                    + state.places[0].buildings[0].production_carries[method][index],
                ticks,
                "{kind} {good}"
            );
        }
    }
}

fn shore_house_fixture(rules: &Rules, kind: &str, job: &str) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    let def = rules.buildings.iter().find(|item| item.id == kind).unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.id == "shore_gathering")
        .unwrap();
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
        pop.employment[0] = Employment::default();
    }
    let building = &mut place.buildings[0];
    kind.clone_into(&mut building.kind);
    building.levels = 1;
    building.units = def.methods[method].size_units;
    building.level_records = vec![level(
        0,
        u32::try_from(method).unwrap(),
        None,
        MATURE_PAYDAYS,
    )]
    .into();
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[method] = 1;
    building.production_carries = vec![vec![0; rules.goods.len()]; def.methods.len()];
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(rules, def, &building.level_records).unwrap();
    building.employment.fill(Employment::default());
    let workers = u64::from(
        def.methods[method]
            .jobs
            .iter()
            .find(|entry| entry.id == job)
            .unwrap()
            .places,
    );
    let pop = if kind == "farm" { 0 } else { 2 };
    building.employment[pop] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([(job.to_owned(), workers)]),
        workers,
        labour: BTreeMap::new(),
    };
    place.pops[pop].employment[0] = building.employment[pop].clone();
    stock_fixture_upkeep(rules, building);
    state
}
