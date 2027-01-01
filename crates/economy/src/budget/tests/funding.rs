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
            parts: Vec::new(),
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: crate::herd_condition::Conditions::default(),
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

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests damaged building reserve crediting, communal/physical storehouse split, and precomputed orders."
)]
fn building_plan_readonly_matches_building_plan_and_precomputed_orders_match_uncached() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    let place = &mut state.places[0];
    let straw = crate::fixtures::good(&rules, "straw");
    let straw_key = u32::try_from(straw).unwrap();
    // 1. Add a damaged condition, active repair_intent, and RepairSource::Building reserve on the
    // first standing non-storehouse building so `credit_repair_reserve` demonstrably lowers wants.
    let target_b = place
        .buildings
        .iter()
        .position(|b| b.storehouse_accounts.is_none())
        .expect("fixture has a non-storehouse building");
    place.buildings[target_b].condition.value = 60_000;
    place.buildings[target_b].stock[straw] = 5;
    place.buildings[target_b].condition.repair_intent =
        Some(crate::building_condition::RepairIntent {
            target: 120_000,
            remaining_materials: BTreeMap::from([(
                "straw".into(),
                crate::building_condition::RepairAmount(ExactRatio::from(20)),
            )]),
            plan: None,
        });
    place.buildings[target_b]
        .condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            straw_key,
            crate::building_condition::RepairReserveLot {
                earmarked_units: 4,
                pantry_milli: 0,
                reserved_milli: 4_000,
            },
        );
    // 2. Ensure a storehouse has communal stock differing from physical stock (via a private account).
    let storehouse_idx = place
        .buildings
        .iter()
        .position(|b| b.storehouse_accounts.is_some())
        .unwrap_or_else(|| crate::swap_tests::storehouse(&rules, place));
    {
        let sh = &mut place.buildings[storehouse_idx];
        let acc = sh.storehouse_accounts.as_mut().unwrap();
        acc.communal[straw] = 6;
        acc.pops[0][straw] = 15;
        sh.stock[straw] = 21;
    }

    let locks = crate::contracts::PlaceEstateLocks::snapshot(place, &state.contracts).unwrap();
    let supply = locks.supply_view(place, &rules).unwrap();
    let prices = &place.prices_milli;
    // Without crediting the repair reserve, the locked supply view omits the 4 reserved straw units
    // and therefore plans a strictly larger straw want than `building_plan_readonly` / `building_plan`.
    let uncredited_locked_plan =
        crate::supply::cached_plan(&rules, &supply, target_b, prices, "supply.orders").unwrap();
    let mut legacy_view = supply.clone();
    let mut reserved_plan = None;
    for index in 0..place.buildings.len() {
        let readonly = building_plan_readonly(&rules, place, &supply, index, prices)
            .unwrap()
            .map(|arc| (*arc).clone());
        let legacy = building_plan(&rules, place, &mut legacy_view, index, prices).unwrap();
        assert_eq!(readonly, legacy, "building {index} plan mismatch");
        if index == target_b {
            reserved_plan = readonly;
        }
    }
    let reserved_plan = reserved_plan.expect("reserved building produces a plan");
    assert!(
        reserved_plan.wants[straw] < uncredited_locked_plan.wants[straw],
        "crediting the building repair reserve must lower the planned straw want ({} vs {})",
        reserved_plan.wants[straw],
        uncredited_locked_plan.wants[straw]
    );
    assert_ne!(
        place.buildings[storehouse_idx].stock[straw],
        place.buildings[storehouse_idx]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal[straw]
    );
    // Exercise the actual market sell-loop preparation (`targets_complete == false`), including
    // a comfort-group member with a nonzero retained target, and compare its resulting funded
    // rows, budgets, herd wants, and completed targets against the uncached budget path.
    let mut pop_orders: Vec<_> = (0..place.pops.len())
        .map(|_| crate::PopMarketOrders {
            buy_orders: vec![0; rules.goods.len()],
            sell_orders: vec![0; rules.goods.len()],
        })
        .collect();
    let mut sell_units = vec![0_u128; rules.goods.len()];
    let preps = crate::market_orders::build_market_sell_preps(
        &rules,
        place,
        &supply,
        None,
        &crate::food_lots::PlaceFood::now(&rules, &supply, &place.prices_milli, None).unwrap(),
        &mut pop_orders,
        &mut sell_units,
    )
    .unwrap();
    assert!(
        preps.iter().all(|p| !p.targets_complete),
        "sell-loop preparation must leave targets_complete = false for finish_deferred_targets"
    );
    assert!(
        preps
            .iter()
            .any(|p| p.member_targets.iter().any(|&target| target > 0)),
        "fixture must include a comfort-group member with a nonzero retained target"
    );
    let with_preps = orders_with_views_and_parts(
        &rules,
        place,
        &supply,
        prices,
        None,
        Some(&locks),
        None,
        Some(preps),
    )
    .unwrap();
    let without_preps = orders_with_views_and_parts(
        &rules,
        place,
        &supply,
        prices,
        None,
        Some(&locks),
        None,
        None,
    )
    .unwrap();
    assert_eq!(with_preps.funded, without_preps.funded);
    assert_eq!(with_preps.budgets, without_preps.budgets);
    assert_eq!(with_preps.herds, without_preps.herds);
    for (completed, uncached) in with_preps.pop_preps.iter().zip(&without_preps.pop_preps) {
        assert!(completed.targets_complete);
        assert_eq!(completed.targets, uncached.targets);
    }
}

#[test]
fn existing_ownership_memo_matches_individual_reads_for_ruins_and_lazy_error_precedence() {
    let rules = crate::fixtures::rules();
    let spare_good = rules
        .goods
        .iter()
        .position(|g| {
            g.kcal == 0 && g.category_supplied("fuel", 1) == 0 && g.clothing_person_days == 0
        })
        .expect("rules include a non-food, non-fuel, non-clothing good");
    let mut place = crate::fixtures::place(&rules, 3);
    place.pops[0].workers = 5;
    place.pops[1].workers = 3;
    place.pops[2].workers = 0;
    place.pops[2].dependents = 0;
    place.pops[2].cells = crate::population::Population::default();

    // Collapsed unstaffed ruin with saved ruin_owners (pop 0 and pop 1), while live claims point
    // to pop 1 only. Under Existing mode (owner_shares_readonly), both ruin and dependent
    // storehouse belong [0, 1000, 0] (NOT Contract mode's [333, 667, 0] / [625, 375, 0]).
    let ruin = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[ruin].condition.ruins_only = true;
    place.buildings[ruin].condition.ruin_owners = BTreeMap::from([(0, 1), (1, 2), (2, 999)]);
    place.buildings[ruin].opening_owner = Some(1);
    place.buildings[ruin].paused_owners = BTreeMap::from([(1, 1000)]);
    place.buildings[ruin].heir = Some(1);
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[spare_good] = 500;
    place.buildings[house].stock[spare_good] = 500;

    let mut memo =
        crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
    for b in 0..place.buildings.len() {
        let expected = crate::owner_shares_readonly(&place, b).unwrap().0;
        let cached =
            crate::ownership_shares::owner_shares_readonly_cached(&place, b, &mut memo).unwrap();
        assert_eq!(cached, expected.as_slice());
    }
    let parts = swap::BuildingParts::whole(
        &rules,
        &place,
        &place,
        &place.prices_milli,
        0,
        &crate::contracts::PlaceEstateLocks::default(),
        crate::food_lots::PlaceFood::now(&rules, &place, &place.prices_milli, None).unwrap(),
    )
    .unwrap();
    // All storehouse spare must be allocated to pop 1 (Existing mode), zero to pop 0.
    assert_eq!(parts.spare[house][0][spare_good], 0);
    assert!(parts.spare[house][1][spare_good] > 0);

    // Lazy error precedence:
    // (a) A skipped non-herding building with malformed employment must not fail herd_wants.
    let mut skipped_place = crate::fixtures::place(&rules, 2);
    let b0 = crate::swap_tests::add_building(&rules, &mut skipped_place, "farm", 1);
    crate::swap_tests::own(&mut skipped_place, b0, 0, 1);
    skipped_place.buildings[b0].herds = vec![0; rules.herd_species.len()];
    let b1 = crate::swap_tests::add_building(&rules, &mut skipped_place, "farm", 1);
    skipped_place.buildings[b1].herds.clear();
    skipped_place.buildings[b1].employment.clear();
    assert!(crate::herd_capacity::herd_wants(&rules, &skipped_place).is_ok());

    // (b) Competing errors across buildings: building 0's genuine herd_levels failure
    // (unknown building definition) must precede building 1's malformed employment error.
    let mut competing = crate::fixtures::place(&rules, 2);
    let c0 = crate::swap_tests::add_building(&rules, &mut competing, "farm", 1);
    crate::swap_tests::own(&mut competing, c0, 0, 1);
    competing.buildings[c0].herds = vec![0; rules.herd_species.len()];
    competing.buildings[c0].kind = "unknown_building".into();
    let c1 = crate::swap_tests::add_building(&rules, &mut competing, "farm", 1);
    competing.buildings[c1].herds = vec![0; rules.herd_species.len()];
    competing.buildings[c1].employment.clear();
    let err = crate::herd_capacity::herd_wants(&rules, &competing).unwrap_err();
    assert_eq!(err.entry, "buildings.unknown_building");
    assert_eq!(err.problem, "definition is missing");

    // Independently verify building 1 alone fails with its employment error.
    let mut second_only = competing.clone();
    second_only.buildings.remove(c0);
    let second_err = crate::herd_capacity::herd_wants(&rules, &second_only).unwrap_err();
    assert!(
        second_err.entry.ends_with(".employment"),
        "expected building 1 employment error, got {}",
        second_err.entry
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests missing-culture mapping, deferred fuel/clergy targets, budget order, and per-pop sell order."
)]
fn pop_order_prep_preserves_caller_error_mapping_and_per_pop_ordering() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].culture = "known".into();
    place.pops[1].culture = "missing_culture".into();
    let present = vec![true; rules.goods.len()];
    let known = vec![
        crate::culture_goods::CultureGood {
            known: true,
            factor_pm: 1000,
            used_year: 0,
            wanted_year: 0,
            arrival: None,
            comparison: None,
            skipped_year: None,
        };
        rules.goods.len()
    ];
    let cultures = BTreeMap::from([("known".to_owned(), known)]);
    let taste = crate::TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: None,
    };

    // 1. A missing culture is named by the homes' food, which both read first.
    let budget_err = orders_with_views_and_parts(
        &rules,
        &place,
        &place,
        &place.prices_milli,
        Some(&taste),
        None,
        None,
        None,
    )
    .err()
    .expect("missing culture must fail budget orders");
    assert_eq!(budget_err.entry, "market.culture");
    assert_eq!(budget_err.problem, "culture is missing");

    let market_err =
        crate::daily_market_orders_with_pop_orders(&rules, &place, &place, Some(&taste), None)
            .expect_err("missing culture must fail market orders");
    assert_eq!(market_err.entry, "market.culture");
    assert_eq!(market_err.problem, "culture is missing");

    // 2. Market sell-loop defers fuel/clothing pop_target_from_food until budgeting:
    // (a) With hardwood.spoil_ppm = 1_000_001 and pop 1's stock cleared, daily_market_orders
    //     hits pop 1's market.pop.stock error before budgeting inspects hardwood.
    let hardwood = crate::fixtures::good(&rules, "hardwood");
    let mut deferred_rules = rules.clone();
    deferred_rules.goods[hardwood].spoil_ppm = 1_000_001;
    let mut deferred_place = crate::fixtures::place(&deferred_rules, 2);
    deferred_place.pops[1].stock.clear();
    let deferred_err = crate::daily_market_orders_with_pop_orders(
        &deferred_rules,
        &deferred_place,
        &deferred_place,
        None,
        None,
    )
    .expect_err("cleared pop 1 stock must fail before budgeting evaluates hardwood target");
    assert_eq!(deferred_err.entry, "market.pop.stock");
    assert_eq!(deferred_err.problem, "good dimension mismatch");

    // (b) When the sell loop succeeds, budgeting still validates the deferred hardwood target.
    let valid_deferred_place = crate::fixtures::place(&deferred_rules, 1);
    let deferred_budget_err = crate::daily_market_orders_with_pop_orders(
        &deferred_rules,
        &valid_deferred_place,
        &valid_deferred_place,
        None,
        None,
    )
    .expect_err("after sell loop succeeds, budgeting must still validate deferred hardwood target");
    assert_eq!(deferred_budget_err.entry, "market.good");
    assert_eq!(deferred_budget_err.problem, "invalid spoilage rate");

    // (c) Non-fuel, non-clothing comfort-group member (clergy light profile + invalid beeswax
    //     spoil_ppm) must also retain baseline market.good / invalid spoilage rate validation
    //     when precomputed by daily_market_orders_with_pop_orders.
    let mut clergy_rules = crate::fixtures::shipped();
    let beeswax = crate::fixtures::good(&clergy_rules, "beeswax");
    clergy_rules.goods[beeswax].spoil_ppm = 1_000_001;
    let mut clergy_place = crate::fixtures::place(&clergy_rules, 1);
    clergy_place.pops[0].kind = "clergy".into();
    let clergy_market_err = crate::daily_market_orders_with_pop_orders(
        &clergy_rules,
        &clergy_place,
        &clergy_place,
        None,
        None,
    )
    .expect_err("clergy light-group member beeswax must fail deferred target validation");
    assert_eq!(clergy_market_err.entry, "market.good");
    assert_eq!(clergy_market_err.problem, "invalid spoilage rate");
    let clergy_budget_err = orders_with_views_and_parts(
        &clergy_rules,
        &clergy_place,
        &clergy_place,
        &clergy_place.prices_milli,
        None,
        None,
        None,
        None,
    )
    .err()
    .expect("uncached budget must report the same beeswax error");
    assert_eq!(clergy_market_err.entry, clergy_budget_err.entry);
    assert_eq!(clergy_market_err.problem, clergy_budget_err.problem);

    // (d) Repeat both deferred-error cases for a clothing-only good (e.g. wool/cloth) with an
    //     invalid spoilage rate to exercise the separate clothing branch.
    let clothing_only = rules
        .goods
        .iter()
        .position(|g| g.clothing_person_days > 0 && g.category_supplied("fuel", 1) == 0)
        .expect("rules include a clothing-only good");
    let mut clothing_rules = rules.clone();
    clothing_rules.goods[clothing_only].spoil_ppm = 1_000_001;
    let mut clothing_competing = crate::fixtures::place(&clothing_rules, 2);
    clothing_competing.pops[1].stock.clear();
    let clothing_comp_err = crate::daily_market_orders_with_pop_orders(
        &clothing_rules,
        &clothing_competing,
        &clothing_competing,
        None,
        None,
    )
    .expect_err("cleared pop 1 stock must fail before budgeting evaluates clothing target");
    assert_eq!(clothing_comp_err.entry, "market.pop.stock");
    assert_eq!(clothing_comp_err.problem, "good dimension mismatch");

    let valid_clothing_place = crate::fixtures::place(&clothing_rules, 1);
    let clothing_budget_err = crate::daily_market_orders_with_pop_orders(
        &clothing_rules,
        &valid_clothing_place,
        &valid_clothing_place,
        None,
        None,
    )
    .expect_err("after sell loop succeeds, budgeting must validate deferred clothing target");
    assert_eq!(clothing_budget_err.entry, "market.good");
    assert_eq!(clothing_budget_err.problem, "invalid spoilage rate");

    // 3. Budget preparation evaluates targets before fuel_spare price validation:
    // with hardwood.spoil_ppm = 1_000_001 and truncated prices, orders_with_views_and_parts
    // must return market.good / invalid spoilage rate (not class.prices).
    let single_place = crate::fixtures::place(&deferred_rules, 1);
    let truncated_prices = &single_place.prices_milli[..1];
    let budget_order_err = orders_with_views_and_parts(
        &deferred_rules,
        &single_place,
        &single_place,
        truncated_prices,
        None,
        None,
        None,
        None,
    )
    .err()
    .expect("invalid hardwood target must precede fuel_spare price check in budget");
    assert_eq!(budget_order_err.entry, "market.good");
    assert_eq!(budget_order_err.problem, "invalid spoilage rate");

    // 4. Per-pop sell-path ordering in daily_market_orders_with_pop_orders:
    // pop 0's preparation steps (short_of_food, food_targets, fuel_spare, comfort_groups,
    // clothing_spare) all succeed, then pop 0's sell loop fails on a non-fuel, non-clothing
    // good's pop_target_from_food (`market.good` / `invalid spoilage rate`) ahead of pop 1's
    // cleared stock (`market.pop.stock`).
    let non_fuel_non_clothing = rules
        .goods
        .iter()
        .position(|g| {
            g.kcal == 0 && g.category_supplied("fuel", 1) == 0 && g.clothing_person_days == 0
        })
        .expect("rules have a non-food, non-fuel, non-clothing good");
    let mut sell_rules = rules.clone();
    sell_rules.goods[non_fuel_non_clothing].spoil_ppm = 1_000_001;
    let mut sell_place = crate::fixtures::place(&sell_rules, 2);
    sell_place.pops[1].stock.clear();
    // Confirm pop 0's non-sell preparation steps succeed on their own.
    assert!(crate::food_plan::short_of_food(&sell_rules, &sell_place, &sell_place, 0).is_ok());
    assert!(fuel::fuel_year_target(&sell_rules, &sell_place, &sell_place.pops[0]).is_ok());
    // Now run daily_market_orders_with_pop_orders: pop 0's sell-loop `market.good` error must
    // precede pop 1's `market.pop.stock` error.
    let sell_err = crate::daily_market_orders_with_pop_orders(
        &sell_rules,
        &sell_place,
        &sell_place,
        None,
        None,
    )
    .expect_err("pop 0 sell-loop market.good failure must precede pop 1 preparation failure");
    assert_eq!(sell_err.entry, "market.good");
    assert_eq!(sell_err.problem, "invalid spoilage rate");
}
