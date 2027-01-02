//! Funded routing, fuel, clothing and competing destination tests.

use super::*;

/// A good's supplies, one that heats an extra fire as it heats against the cold.
fn supplies(fuel: u128, clothing: u128) -> Supplies {
    Supplies {
        fuel,
        comfort: fuel,
        clothing,
    }
}

#[test]
fn a_combined_herd_row_funds_ordinary_heads_before_status_heads() {
    let mut rows = [Want {
        tier: 2,
        units: 4,
        value: 4000,
        funded: 0,
        funded_value: 0,
        destination: Destination::Herd {
            building: 0,
            species: 0,
            good: 0,
        },
    }];
    fund(&mut rows, 3000).unwrap();
    assert_eq!(rows[0].funded, 3);
    assert_eq!(
        rows[0].funded.saturating_sub(2),
        1,
        "two ordinary heads are filled first"
    );
}

#[test]
fn a_partly_funded_building_input_row_routes_only_the_funded_units() {
    let destination = Destination::BuildingInput {
        building: 0,
        good: 0,
    };
    let mut rows = [Want {
        tier: 2,
        units: 2,
        value: 30_000,
        funded: 0,
        funded_value: 0,
        destination,
    }];
    fund(&mut rows, 15_000).unwrap();
    assert_eq!(rows[0].funded, 1);
    let plan = route(&rows, 0, supplies(0, 0), 15, 2, 0, false, 0, |_| 2).unwrap();
    assert_eq!(plan.deliveries, [(destination, 1)]);
    assert_eq!(
        route(&rows, 0, supplies(0, 0), 15, 2, 0, false, 0, |_| 0)
            .unwrap()
            .units,
        0
    );
}

#[test]
fn route_skips_a_full_household_and_uses_only_a_funded_job() {
    let job = Destination::Job {
        job: 0,
        good: 0,
        species: None,
    };
    let rows = [
        Want {
            tier: 0,
            units: 4,
            value: 4000,
            funded: 4,
            funded_value: 4000,
            destination: Destination::Household(0),
        },
        Want {
            tier: 3,
            units: 4,
            value: 4000,
            funded: 2,
            funded_value: 2000,
            destination: job,
        },
    ];
    let full = route(&rows, 0, supplies(0, 0), 1, 10, 0, false, 0, |_| 4).unwrap();
    assert_eq!(full.units, 2);
    assert_eq!(full.deliveries, [(job, 2)]);
    let partial = route(&rows, 0, supplies(0, 0), 1, 10, 1, false, 0, |_| 4).unwrap();
    assert_eq!(partial.units, 3);
    assert_eq!(
        partial.deliveries,
        [(Destination::Household(0), 1), (job, 2)]
    );
    assert_eq!(rows[0].funded, 4, "planning does not spend the source rows");
    assert_eq!(partial.rows[0].funded, 3);
}

#[test]
fn fuel_load_spends_heat_and_value_across_survival_tiers_before_a_job() {
    let job = Destination::Job {
        job: 0,
        good: 0,
        species: None,
    };
    let rows = [
        Want {
            tier: 0,
            units: 300,
            value: 3000,
            funded: 300,
            funded_value: 3000,
            destination: Destination::Fuel,
        },
        Want {
            tier: 1,
            units: 400,
            value: 3000,
            funded: 400,
            funded_value: 3000,
            destination: Destination::Fuel,
        },
        Want {
            tier: 3,
            units: 1,
            value: 6000,
            funded: 1,
            funded_value: 6000,
            destination: job,
        },
    ];
    let plan = route(&rows, 0, supplies(700, 0), 6, 1, 10, false, 0, |_| 1).unwrap();
    assert_eq!(plan.deliveries, [(Destination::Fuel, 1)]);
    assert_eq!(plan.rows[0].funded + plan.rows[1].funded, 0);
    assert_eq!(plan.rows[2].funded, 1);
}

#[test]
fn fuel_orders_spend_survival_before_comfort_without_sharing_their_budgets() {
    let rows = [
        Want {
            tier: 1,
            units: 1000,
            value: 10_000,
            funded: 1000,
            funded_value: 10_000,
            destination: Destination::Fuel,
        },
        Want {
            tier: 5,
            units: 700,
            value: 6000,
            funded: 700,
            funded_value: 6000,
            destination: Destination::ComfortFuel,
        },
    ];
    let first = route(&rows, 0, supplies(1000, 0), 10, 1, 2, false, 0, |_| 0).unwrap();
    assert_eq!(first.deliveries, [(Destination::Fuel, 1)]);
    assert_eq!((first.rows[0].funded, first.rows[1].funded), (0, 700));
    let second = route(&first.rows, 1, supplies(700, 0), 6, 1, 2, false, 0, |_| 0).unwrap();
    assert_eq!(second.deliveries, [(Destination::ComfortFuel, 1)]);
    assert_eq!((second.rows[1].funded, second.rows[1].funded_value), (0, 0));
    assert_eq!(
        route(&rows, 1, supplies(700, 0), 6, 2, 2, false, 1, |_| 0)
            .unwrap()
            .deliveries,
        [(Destination::Fuel, 1)]
    );
}

#[test]
fn herd_rows_precede_job_rows_and_a_sale_deposit_excludes_both() {
    let herd = Destination::Herd {
        building: 0,
        species: 0,
        good: 1,
    };
    let job = Destination::Job {
        job: 0,
        good: 1,
        species: Some(0),
    };
    let rows = [
        Want {
            tier: 2,
            units: 1,
            value: 1000,
            funded: 1,
            funded_value: 1000,
            destination: herd,
        },
        Want {
            tier: 3,
            units: 1,
            value: 1000,
            funded: 1,
            funded_value: 1000,
            destination: job,
        },
    ];
    let plan = route(&rows, 1, supplies(0, 0), 1, 1, 10, false, 0, |_| 1).unwrap();
    assert_eq!(plan.deliveries, [(herd, 1)]);
    assert_eq!(plan.rows[1].funded, 1);
    assert_eq!(
        route(&rows, 1, supplies(0, 0), 1, 2, 10, true, 0, |_| 1)
            .unwrap()
            .units,
        0
    );
}

#[test]
fn funded_clothing_routes_one_shared_need_and_uses_cheapest_person_days() {
    let rows = [
        Want {
            tier: 0,
            units: 1000,
            value: 40_000,
            funded: 1000,
            funded_value: 40_000,
            destination: Destination::Clothing,
        },
        Want {
            tier: 1,
            units: 5000,
            value: 160_000,
            funded: 5000,
            funded_value: 160_000,
            destination: Destination::Clothing,
        },
    ];
    let plan = route(&rows, 0, supplies(0, 1500), 40, 10, 10, false, 0, |_| 0).unwrap();
    assert_eq!(plan.deliveries, [(Destination::Clothing, 4)]);
    assert_eq!(plan.rows.iter().map(|row| row.funded).sum::<u128>(), 0);
    assert_eq!(
        route(&rows, 0, supplies(1000, 0), 40, 10, 10, false, 0, |_| 0)
            .unwrap()
            .units,
        0
    );
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = Rules::load(path).unwrap();
    let cloth = rules
        .goods
        .iter()
        .position(|good| good.id == "woollen_cloth")
        .unwrap();
    let linen = rules
        .goods
        .iter()
        .position(|good| good.id == "linen")
        .unwrap();
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    prices[linen] = 1;
    assert_eq!(
        price_clothing_order(&rules, &prices, 6000, 1_000_000).unwrap(),
        Some((linen, 3))
    );
    prices[linen] = 500_000;
    prices[cloth] = 1;
    assert_eq!(
        price_clothing_order(&rules, &prices, 6000, 1_000_000).unwrap(),
        Some((cloth, 2))
    );
}

#[test]
fn price_fuel_skips_a_cheaper_heat_good_when_its_base_value_is_unfunded() {
    let rules = crate::swap_tests::herd_rules();
    let wood = ck_economy::fixtures::good(&rules, "hardwood");
    let peat = ck_economy::fixtures::good(&rules, "peat");
    let mut prices: Vec<_> = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    prices[wood] = 1000;
    prices[peat] = 1400;
    assert_eq!(
        price_fuel_order(&rules, &prices, Destination::Fuel, 1050, 9000).unwrap(),
        Some((peat, 1))
    );
    assert_eq!(
        price_fuel_order(&rules, &prices, Destination::Fuel, 1050, 10000).unwrap(),
        Some((wood, 1))
    );
}

#[test]
fn fuel_loads_obey_both_heat_and_base_value() {
    assert_eq!(fuel_loads(1050, 9000, 1000, 10), 0);
    assert_eq!(fuel_loads(1050, 9000, 700, 6), 1);
    assert_eq!(fuel_loads(1050, 10000, 1000, 10), 1);
    assert_eq!(fuel_loads(699, 6000, 700, 6), 0);
}
