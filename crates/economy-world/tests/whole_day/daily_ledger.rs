//! Whole days: daily ledger.

use super::*;

#[test]
fn noon_sheds_stock_after_a_person_is_already_gone() {
    let (rules, mut state) = daily_accounting_fixture();
    let hides = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    let place = &mut state.places[0];
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
        pop.stock.fill(0);
        pop.stock[hides] = 1;
    }
    // The first pop had two people's allowance before one left.
    place.pops[0].stock[hides] = 2;
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].pops[0].stock[hides], 1);
    assert_eq!(state.places[0].pops[1].stock[hides], 1);
    assert_eq!(ledger.daily_consumption.unwrap().lost[hides], 1);
    assert_eq!(state.places[0].pops[0].counters.current.losses, 1);
}

#[test]
fn noon_shedding_gives_the_earlier_pop_the_last_building_room() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let hides = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    rules.goods[hides].pop_limit_milli = 450_000;
    let place = &mut state.places[0];
    place.buildings.remove(0);
    let building = &mut place.buildings[0];
    building.herds.fill(0);
    building.stock[hides] = 59;
    building.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::new(),

        workers: 1,
        labour: BTreeMap::new(),
    };
    building.employment[1] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::new(),

        workers: 0,
        labour: BTreeMap::new(),
    };
    for pop in &mut place.pops {
        pop.employment = vec![Employment::default()];
        pop.stock.fill(0);
        pop.stock[hides] = 451;
    }
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(place.buildings[0].stock[hides], 60);
    assert_eq!(place.pops[0].counters.current.losses, 0);
    assert_eq!(place.pops[1].counters.current.losses, 1);
    assert_eq!(ledger.daily_consumption.unwrap().lost[hides], 1);
}

#[test]
fn noon_sheds_per_good_limits_before_cheapest_volume() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let cheap = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    let dear = rules.goods.iter().position(|g| g.id == "beeswax").unwrap();
    rules.goods[cheap].volume_ml = 720_000;
    rules.goods[cheap].pop_limit_milli = 2_000;
    rules.goods[dear].volume_ml = 720_000;
    rules.goods[dear].pop_limit_milli = 1_000;
    rules.goods[dear].base_price = 10;
    rules
        .ticking_rates_million
        .get_mut("beeswax")
        .unwrap()
        .insert("peasant".to_owned(), 0);
    let place = &mut state.places[0];
    place.buildings.clear();
    place.pops.truncate(1);
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].stock[cheap] = 1;
    place.pops[0].stock[dear] = 2;
    place.prices_milli[cheap] = 1_000;
    place.prices_milli[dear] = 10_000;
    let mut per_good_rules = rules.clone();
    per_good_rules.goods[cheap].volume_ml = 360_000;
    per_good_rules.goods[dear].volume_ml = 360_000;
    let mut per_good_state = state.clone();
    let mut outside_rules = rules.clone();
    outside_rules.goods[cheap].stacked_outside = true;
    outside_rules.goods[cheap].pop_limit_milli = 1_000;
    outside_rules.goods[dear].pop_limit_milli = 2_000;
    let mut outside_state = state.clone();
    outside_state.places[0].pops[0].stock[cheap] = 2;
    let outside = run_daily_economy(
        &outside_rules,
        &mut outside_state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(outside_state.places[0].pops[0].stock[cheap], 1);
    assert_eq!(outside_state.places[0].pops[0].stock[dear], 1);
    let outside_lost = outside.daily_consumption.unwrap().lost;
    assert_eq!((outside_lost[cheap], outside_lost[dear]), (1, 1));
    let first = run_daily_economy(
        &per_good_rules,
        &mut per_good_state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(per_good_state.places[0].pops[0].stock[cheap], 1);
    assert_eq!(per_good_state.places[0].pops[0].stock[dear], 1);
    assert_eq!(first.daily_consumption.unwrap().lost[dear], 1);
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let pop = &state.places[0].pops[0];
    assert_eq!((pop.stock[cheap], pop.stock[dear]), (0, 1));
    let lost = ledger.daily_consumption.unwrap().lost;
    assert_eq!((lost[cheap], lost[dear]), (1, 1));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One full-day accounting witness reconciles all the segments"
)]
fn daily_ledger_conserves_drawing_butchering_opening_ticking_and_benefits() {
    let (mut rules, mut state) = daily_accounting_fixture();
    // This controlled accounting fixture fixes both kcal and output; shipped
    // pork output changed under CK-518 r27 §4.6.
    rules
        .herd_species
        .iter_mut()
        .find(|s| s.animal == "pigs")
        .unwrap()
        .yields
        .iter_mut()
        .find(|y| y.good == "pork")
        .unwrap()
        .units = 88;
    for good in &mut rules.goods {
        if matches!(good.id.as_str(), "food" | "beef" | "pork" | "mutton") {
            good.kcal = 1_000;
            good.necessities_centi = 0;
        }
    }
    for pop in &mut state.places[0].pops {
        pop.cells.men.adults = 1;
    }
    rules.buildings[0].methods[0].jobs[0].places = 1;
    let system_ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let noon = system_ledger.daily_consumption.unwrap();
    let ledger = system_ledger.supper_consumption.unwrap();
    assert_eq!(noon.kcal_eaten, 0);
    assert!(ledger.kcal_eaten > 0, "the live meal records its calories");
    assert_eq!(
        ledger.butchered[rules.goods.iter().position(|g| g.id == "pork").unwrap()],
        88
    );
    assert_eq!(
        ledger.lost[rules.goods.iter().position(|g| g.id == "pork").unwrap()],
        86
    );
    assert_eq!(state.places[0].counters.current.losses, 86);
    assert_eq!(state.places[0].pops[1].counters.current.losses, 86);
    let pork = rules
        .goods
        .iter()
        .position(|good| good.id == "pork")
        .unwrap();
    let herbs = rules
        .goods
        .iter()
        .position(|good| good.id == "herbs")
        .unwrap();
    let counters = &state.places[0].counters.current;
    assert_eq!(counters.produced[pork], 88, "slaughter output is produced");
    assert_eq!(
        counters.used_by_pops[herbs], 1,
        "zero-hunger ticking is use"
    );
    assert_eq!(
        counters.lost[pork], 86,
        "overflow loss is attributed by good"
    );
    assert_eq!(counters.lost.iter().sum::<u64>(), counters.losses);
    for good in 0..rules.goods.len() {
        assert_eq!(
            counters.used_by_pops[good],
            noon.opened[good] + noon.ticked[good] + ledger.opened[good] + ledger.ticked[good],
            "{} counts both opened and ticked units",
            rules.goods[good].id
        );
    }
    for index in 0..rules.goods.len() {
        assert_eq!(
            ledger.stock_before[index] + ledger.butchered[index] + ledger.made[index],
            ledger.stock_after[index]
                + ledger.opened[index]
                + ledger.ticked[index]
                + ledger.lost[index],
            "{} balances in whole units",
            rules.goods[index].id
        );
    }
    assert_eq!(ledger.herds_before, [0, 1, 0]);
    assert_eq!(ledger.herd_slaughter, [0, 1, 0]);
    assert_eq!(ledger.herds_after, [0, 0, 0]);
    for species in 0..3 {
        assert_eq!(
            ledger.herds_before[species],
            ledger.herds_after[species] + ledger.herd_slaughter[species]
        );
    }
    for tier in 0..3 {
        let remaining = state.places[0]
            .pops
            .iter()
            .map(|pop| match tier {
                0 => pop.consumption.necessities_centi,
                1 => pop.consumption.niceties_centi + pop.consumption.food_niceties_centi,
                _ => pop.consumption.luxuries_centi,
            })
            .map(u128::from)
            .sum::<u128>();
        assert_eq!(
            noon.opened_benefits_centi[tier]
                + noon.ticked_benefits_centi[tier]
                + ledger.opened_benefits_centi[tier]
                + ledger.ticked_benefits_centi[tier],
            remaining + noon.benefits_taken_centi[tier] + ledger.benefits_taken_centi[tier],
            "tier {tier} credits equal opened and ticked values"
        );
    }
}
