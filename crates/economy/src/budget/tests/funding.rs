//! Budget valuation, building inputs and tier funding tests.

use super::*;

#[test]
fn ck499_paused_building_orders_structural_materials() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].units = 5;
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].level_records[0].paused = true;
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let straw = crate::fixtures::good(&rules, "straw");
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut rows = vec![Vec::new()];
    add_building_inputs(
        &rules,
        &place,
        &place,
        &prices,
        &[1_000_000],
        &BTreeMap::new(),
        &mut rows,
    )
    .unwrap();
    assert!(rows[0].iter().any(|row| row.units > 0
        && row.destination
            == Destination::BuildingInput {
                building: farm,
                good: straw
            }));
}

#[test]
fn building_salt_shortfall_funds_one_of_two_units() {
    use crate::swap_tests::{add_building, good, herd_rules, own, place};
    let mut rules = herd_rules();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    farm.methods[method].recipes[0].work_milli = 366_000;
    farm.methods[method].recipes[0].extra_inputs[0]
        .quantity
        .numerator = 2000;
    farm.methods[method].recipes[0].extra_inputs[0]
        .quantity
        .denominator = 1;
    let mut place = place(&rules, 1);
    let index = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, index, 0, 1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.buildings[index].units = 100;
    place.buildings[index].method_levels[method] = 1;
    place.buildings[index]
        .level_records
        .push(crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            None,
            13,
        ));
    place.buildings[index]
        .recipe_state
        .pantry_milli
        .insert("cow_milk".into(), 2500);
    place.buildings[index]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 1000);
    place.buildings[index].stock[good(&rules, "hardwood")] = 5;
    // Isolate the salt row from CK-499's separate structural needs.
    let form_key = place.buildings[index].form.key().to_owned();
    *rules
        .building_costs
        .get_mut("farm")
        .unwrap()
        .get_mut(&form_key)
        .unwrap() = crate::BuildingCost {
        work_days: 1,
        ..crate::BuildingCost::default()
    };
    place.buildings[index].stock[good(&rules, "iron_tools")] = 3;
    let salt = good(&rules, "sea_salt");
    let mut rows = vec![Vec::new()];
    add_building_inputs(
        &rules,
        &place,
        &place,
        &place.prices_milli,
        &[15_000],
        &BTreeMap::new(),
        &mut rows,
    )
    .unwrap();
    fund(&mut rows[0], 15_000).unwrap();
    let row = rows[0]
        .iter()
        .find(|row| {
            row.destination
                == (Destination::BuildingInput {
                    building: index,
                    good: salt,
                })
        })
        .unwrap();
    assert_eq!(
        (row.units, row.funded),
        (2, 1),
        "all funded rows: {:?}",
        rows[0]
    );
}

#[test]
fn building_inputs_use_one_owners_tier_three_budget_without_pooling() {
    let input = Destination::BuildingInput {
        building: 0,
        good: 0,
    };
    let row = Want {
        tier: 2,
        units: 1,
        value: 10_000,
        funded: 0,
        funded_value: 0,
        destination: input,
    };
    let owners = [500, 500];
    let budgets = [5_000, 5_000];
    let payer = crate::supply::choose_payer(&owners, &budgets)
        .unwrap()
        .unwrap();
    let mut rows = [row];
    fund(&mut rows, budgets[payer]).unwrap();
    assert_eq!(payer, 0);
    assert_eq!(rows[0].funded, 0);
    let budgets = [5_000, 12_000];
    let payer = crate::supply::choose_payer(&owners, &budgets)
        .unwrap()
        .unwrap();
    let mut rows = [row];
    fund(&mut rows, budgets[payer]).unwrap();
    assert_eq!((payer, rows[0].funded), (1, 1));
    let herd = Want {
        destination: Destination::Herd {
            building: 0,
            species: 0,
            good: 1,
        },
        ..row
    };
    let mut rows = [row, herd];
    fund(&mut rows, 10_000).unwrap();
    assert_eq!((rows[0].funded, rows[1].funded), (0, 0));
    let mut rows = [row, herd];
    fund(&mut rows, 20_000).unwrap();
    assert_eq!((rows[0].funded, rows[1].funded), (1, 1));
}

#[test]
fn target_kinds_read_their_own_near_term_shares() {
    use crate::swap_tests::{good, herd_rules, place};
    let mut rules = herd_rules();
    let place = place(&rules, 1);
    let oats = good(&rules, "oats");
    let herbs = good(&rules, "herbs");
    let defaults = orders(&rules, &place, &place.prices_milli).unwrap();
    assert!(
        defaults[0]
            .iter()
            .any(|row| row.tier == 0 && row.destination == Destination::Household(oats))
    );
    assert!(
        defaults[0]
            .iter()
            .any(|row| row.tier == 0 && row.destination == Destination::Fuel)
    );
    assert!(
        defaults[0]
            .iter()
            .any(|row| row.tier == 4 && row.destination == Destination::Household(herbs))
    );
    rules.food_near_pm = 0;
    rules.comfort_near_pm = 0;
    rules.fuel_near_pm = 0;
    let later = orders(&rules, &place, &place.prices_milli).unwrap();
    assert!(!later[0].iter().any(|row| row.tier == 0
        && (row.destination == Destination::Household(oats)
            || row.destination == Destination::Fuel)));
    assert!(
        !later[0]
            .iter()
            .any(|row| row.tier == 4 && row.destination == Destination::Household(herbs))
    );
    for which in 0..3 {
        let mut invalid = rules.clone();
        match which {
            0 => invalid.food_near_pm = 1001,
            1 => invalid.comfort_near_pm = 1001,
            _ => invalid.fuel_near_pm = 1001,
        }
        assert!(invalid.validate("fixture").is_err());
    }
}

#[test]
fn budget_sums_two_goods_at_base_values() {
    use crate::swap_tests::{good, herd_rules, place, settle_the_rest, spare};
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, 0, "oats", 10);
    spare(&rules, &mut place, 0, "honey", 7);
    let oats = good(&rules, "oats");
    let honey = good(&rules, "honey");
    let parts = vec![0; rules.goods.len()];
    let amount = surplus_value(&rules, &place, 0, &place.prices_milli, &parts).unwrap();
    assert_eq!(
        amount,
        (10 * u128::from(rules.goods[oats].base_price)
            + 7 * u128::from(rules.goods[honey].base_price))
            * 1000
    );
}

#[test]
fn budget_uses_the_exchange_parts_for_resolved_building_owners() {
    use crate::swap_tests::{add_building, good, herd_rules, own, place, settle_the_rest};
    let rules = herd_rules();
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    let building = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, building, 0, 1);
    own(&mut place, building, 1, 3);
    let herbs = good(&rules, "herbs");
    place.buildings[building].stock[herbs] = 80;
    let split = swap::BuildingParts::new_with(&rules, &place, &place.prices_milli, 0).unwrap();
    let shares = [
        split.spare[building][0][herbs],
        split.spare[building][1][herbs],
    ];
    assert_eq!(shares, [20, 60]);
    for (pop, share) in shares.into_iter().enumerate() {
        let amount = surplus_value(
            &rules,
            &place,
            pop,
            &place.prices_milli,
            &split.spare[building][pop],
        )
        .unwrap();
        assert_eq!(
            amount,
            share * u128::from(rules.goods[herbs].base_price) * 1000
        );
    }
}

#[test]
fn a_private_storehouse_account_funds_only_its_holder() {
    use crate::swap_tests::{add_building, good, herd_rules, place, settle_the_rest};
    let rules = herd_rules();
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    let house = add_building(&rules, &mut place, "storehouse", 1);
    let herbs = good(&rules, "herbs");
    let mut accounts = crate::empty_storehouse_accounts(&rules, 2);
    accounts.pops[1][herbs] = 30;
    place.buildings[house].stock[herbs] = 30;
    place.buildings[house].storehouse_accounts = Some(accounts);
    let parts = swap::BuildingParts::new_with(&rules, &place, &place.prices_milli, 0).unwrap();
    assert_eq!(parts.spare[house][0][herbs], 0);
    assert_eq!(parts.spare[house][1][herbs], 0);
    assert_eq!(
        surplus_value(
            &rules,
            &place,
            0,
            &place.prices_milli,
            &parts.spare[house][0]
        )
        .unwrap(),
        0
    );
    assert_eq!(
        surplus_value(
            &rules,
            &place,
            1,
            &place.prices_milli,
            &parts.spare[house][1]
        )
        .unwrap(),
        30 * u128::from(rules.goods[herbs].base_price) * 1000
    );
}

#[test]
fn daily_production_can_fund_the_exchange_but_not_opening_orders() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    crate::tests::flatten_pasture(&mut rules);
    // The one-fish output must be saleable to demonstrate exchange
    // funding; otherwise the owner's 60-day fish reserve keeps it.
    rules
        .diet_profiles
        .insert("clergy".into(), BTreeMap::from([("oats".into(), 1000)]));
    let mut state = crate::tests::shipped_production_fixture(&rules);
    for pop in &mut state.places[0].pops {
        pop.stock.fill(0);
    }
    for building in &mut state.places[0].buildings {
        building.stock.fill(0);
        // Keep tools available without adding stock the owners can sell.
        building
            .recipe_state
            .pantry_milli
            .insert("iron_tools".into(), 1000);
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.communal.fill(0);
            for account in &mut accounts.pops {
                account.fill(0);
            }
        }
    }
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    let prices = state.places[0].prices_milli.clone();
    let opening = orders(&rules, &state.places[0], &prices).unwrap();
    assert!(opening.iter().flatten().all(|row| row.funded_value == 0));
    crate::run_daily_economy(
        &rules,
        &mut state,
        crate::Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let exchange = orders(&rules, &state.places[0], &prices).unwrap();
    assert!(exchange.iter().flatten().any(|row| row.funded > 0));
}

#[test]
fn waiting_job_changes_the_exchange_snapshot_after_taking_stock() {
    use crate::swap_tests::{good, herd_rules, place, settle_the_rest, spare};
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    settle_the_rest(&rules, &mut place, &[]);

    spare(&rules, &mut place, 0, "oats", 10);
    let oats = good(&rules, "oats");
    let mut needs = vec![0; rules.goods.len()];
    needs[oats] = 4;
    place.trade.jobs.push(crate::Job {
        number: 1,
        pop: 0,
        kind: crate::JobKind::Build {
            vehicle: 0,
            trip: None,
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        hands: None,
        given_up: None,
    });
    let prices = place.prices_milli.clone();
    let before = orders(&rules, &place, &prices).unwrap();
    let job_amount = |rows: &[Want]| {
        rows.iter().filter(|row| matches!(row.destination, Destination::Job { job: 0, good, .. } if good == oats)).map(|row| row.funded).sum::<u128>()
    };
    assert_eq!(job_amount(&before[0]), 4);
    crate::trade::take_waiting(&rules, &mut place, &prices).unwrap();
    let after = orders(&rules, &place, &prices).unwrap();
    assert_eq!(job_amount(&after[0]), 0);
    assert_eq!(place.trade.jobs[0].stock[oats], 4);
    assert_eq!(
        pop_market_holding(&place, 0, oats).unwrap()
            - crate::live_pop_target_units(&rules, &place, 0, oats).unwrap(),
        6
    );
}

#[test]
fn no_spare_means_no_funded_orders() {
    let rules = crate::swap_tests::herd_rules();
    let mut place = crate::swap_tests::place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.buildings.clear();
    let rows = orders(&rules, &place, &place.prices_milli).unwrap();
    assert!(rows[0].iter().any(|row| row.units > 0));
    assert!(rows[0].iter().all(|row| row.funded == 0));
    let market = crate::daily_market_orders(&rules, &place).unwrap();
    assert!(market.buy_units.iter().all(|units| *units == 0));
    let opening = place.prices_milli.clone();
    let mut state = crate::EconomyState {
        places: vec![place],
        ..crate::EconomyState::default()
    };
    crate::update_daily_prices(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].prices_milli, opening);
}

#[test]
fn a_real_pop_cannot_order_more_base_value_than_its_spare() {
    use crate::swap_tests::{good, herd_rules, place, spare};
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    spare(&rules, &mut place, 0, "oats", 10);
    let oats = good(&rules, "oats");
    let budget = 10 * u128::from(rules.goods[oats].base_price) * 1000;
    let rows = orders(&rules, &place, &place.prices_milli).unwrap();
    let funded: u128 = rows[0].iter().map(|row| row.funded_value).sum();
    assert!(funded > 0);
    assert!(funded <= budget);
}

#[test]
fn ck462_partial_tier_prorates_a_trial_and_survival_heat_together() {
    let mut rows = [
        Want {
            tier: 2,
            units: 1,
            value: 10_000,
            funded: 0,
            funded_value: 0,
            destination: Destination::Household(0),
        },
        Want {
            tier: 2,
            units: 10,
            value: 10_000,
            funded: 0,
            funded_value: 0,
            destination: Destination::Fuel,
        },
    ];
    fund(&mut rows, 10_000).unwrap();
    assert_eq!((rows[0].funded, rows[0].funded_value), (0, 5_000));
    assert_eq!((rows[1].funded, rows[1].funded_value), (5, 5_000));
    assert_eq!(fuel_loads(rows[1].funded, rows[1].funded_value, 1, 1), 5);
}

#[test]
fn a_partial_tier_shares_the_remaining_budget_and_blocks_later_tiers() {
    let mut rows = [
        Want {
            tier: 0,
            units: 5,
            value: 10,
            funded: 0,
            funded_value: 0,
            destination: Destination::Household(0),
        },
        Want {
            tier: 0,
            units: 8,
            value: 16,
            funded: 0,
            funded_value: 0,
            destination: Destination::Household(0),
        },
        Want {
            tier: 1,
            units: 7,
            value: 7,
            funded: 0,
            funded_value: 0,
            destination: Destination::Household(0),
        },
    ];
    fund(&mut rows, 13).unwrap();
    assert_eq!(rows.map(|row| row.funded), [2, 4, 0]);
}

#[test]
fn full_tiers_precede_the_partial_tier() {
    let mut rows = [
        Want {
            tier: 0,
            units: 4,
            value: 8,
            funded: 0,
            funded_value: 0,
            destination: Destination::Household(0),
        },
        Want {
            tier: 1,
            units: 3,
            value: 6,
            funded: 0,
            funded_value: 0,
            destination: Destination::Household(0),
        },
        Want {
            tier: 4,
            units: 10,
            value: 20,
            funded: 0,
            funded_value: 0,
            destination: Destination::Household(0),
        },
    ];
    fund(&mut rows, 24).unwrap();
    assert_eq!(rows.map(|row| row.funded), [4, 3, 5]);
}
