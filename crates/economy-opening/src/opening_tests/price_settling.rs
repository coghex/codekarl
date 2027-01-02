//! Opening market price, carry and funding convergence.

use super::*;
use ck_economy_consumption::fixtures::{dest_place, home_place};

#[test]
fn ck477_price_settling_leaves_stocks_and_stops_at_price_and_carry_fixed_points() {
    let rules = rules_with(&["ox_cart"]);
    let mut state = world(vec![
        home_place(&rules, "home", 40, 40),
        dest_place(&rules, "dest", 100, 100),
    ]);
    let stocks: Vec<_> = state
        .places
        .iter()
        .map(|place| {
            place
                .pops
                .iter()
                .map(|pop| pop.stock.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    let herds: Vec<_> = state
        .places
        .iter()
        .map(|place| {
            place
                .buildings
                .iter()
                .map(|building| building.herds.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    let iterations = opening::settle_prices(&rules, &mut state, 240).unwrap();
    eprintln!("CK477_TEST_PRICE_ITERATIONS {iterations:?}");
    assert_eq!(iterations.len(), 2);
    assert!(iterations.iter().all(|count| (1..=240).contains(count)));
    for (index, place) in state.places.iter().enumerate() {
        assert_eq!(
            place
                .pops
                .iter()
                .map(|pop| pop.stock.clone())
                .collect::<Vec<_>>(),
            stocks[index]
        );
        assert_eq!(
            place
                .buildings
                .iter()
                .map(|building| building.herds.clone())
                .collect::<Vec<_>>(),
            herds[index]
        );
        assert_eq!(place.month_opening_prices_milli, place.prices_milli);
    }
    let before: Vec<_> = state
        .places
        .iter()
        .map(|place| {
            (
                place.prices_milli.clone(),
                place.price_drift_carries.clone(),
            )
        })
        .collect();
    update_daily_prices_at(&rules, &mut state, 240, &BTreeMap::new()).unwrap();
    for (index, place) in state.places.iter().enumerate() {
        if iterations[index] < 240 {
            assert_eq!(
                (&place.prices_milli, &place.price_drift_carries),
                (&before[index].0, &before[index].1)
            );
        }
    }
}

#[test]
fn ck477_a_carry_only_change_requires_another_iteration_per_place() {
    let rules = rules_with(&[]);
    let mut first = place(&rules, 1);
    first.id = "first".into();
    first.pops.clear();
    first.buildings.clear();
    first.price_drift_carries[0] = 1;
    let mut second = first.clone();
    second.id = "second".into();
    second.price_drift_carries[0] = 0;
    let mut state = world(vec![first, second]);
    let initial_prices = state.places[0].prices_milli.clone();
    let iterations = opening::settle_prices(&rules, &mut state, 240).unwrap();
    assert_eq!(iterations, [2, 1]);
    assert_eq!(state.places[0].prices_milli, initial_prices);
    assert_eq!(state.places[0].price_drift_carries[0], 0);
}

#[test]
fn ck477_iteration_prices_recompute_funding_and_fuel_spare_on_frozen_stock() {
    let mut rules = rules_with(&[]);
    fixtures::without_brushwood_fuel(&mut rules);
    let wood = good(&rules, "hardwood");
    let peat = good(&rules, "peat");
    let mut home = place(&rules, 1);
    home.pops[0].stock.fill(0);
    home.pops[0].stock[wood] = 5;
    home.pops[0].stock[peat] = 2;
    home.pops[0].consumption.comfort_milli = 0;
    let target = fuel::fuel_year_target(&rules, &home, &home.pops[0]).unwrap();
    home.pops[0].consumption.hearth_milli = u64::try_from(target - 4_800).unwrap();
    home.prices_milli[wood] = 10_000;
    home.prices_milli[peat] = 7_001;
    let mut state = world(vec![home]);
    let frozen = state.places[0].pops[0].stock.clone();
    let rows = |place: &PlaceState| {
        let (funded, _) =
            orders_with_views(&rules, place, place, &place.prices_milli, None, None).unwrap();
        let spare = fuel_spare(
            &rules,
            &place.pops[0].stock,
            place.pops[0].consumption.hearth_milli,
            target,
            &place.prices_milli,
        )
        .unwrap();
        (funded, spare)
    };
    let before = rows(&state.places[0]);
    update_daily_prices_at(&rules, &mut state, 240, &BTreeMap::new()).unwrap();
    let after = rows(&state.places[0]);
    assert_eq!(state.places[0].pops[0].stock, frozen);
    assert_ne!(
        before.1, after.1,
        "the new prices choose different fuel spare"
    );
    assert_ne!(before.0, after.0, "the new prices recompute funded rows");
    update_daily_prices_at(&rules, &mut state, 240, &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[0].stock, frozen);
}

#[test]
fn ck477_price_cap_keeps_the_240th_real_price_step() {
    // This fixed stock-and-price fixture has price-dependent funded orders that are still moving at the cap.
    // Each new good moves the random stream; with CK-724's tallow sample 14 has that property.
    // Manure (CK-739), bone and sheepskins (CK-802), soap (CK-820), flax, woollen cloth and leather (CK-812), night soil (CK-875), and
    // oatmeal, barley flour and husks (CK-877) and hay (CK-887) keep their stock and price and take nothing from the stream.
    const NEW: [&str; 12] = [
        "manure",
        "bone",
        "sheepskins",
        "soap",
        "flax",
        "woollen_cloth",
        "leather",
        "night_soil",
        "oatmeal",
        "barley_flour",
        "husks",
        "hay",
    ];
    let older = |good: &Good| !NEW.contains(&good.id.as_str());
    let mut rules = rules_with(&["ox_cart"]);
    rules.price_k_pm = 10_000;
    let mut random = 0x1234_5678_u64;
    let mut selected = None;
    for sample in 0..=14 {
        let mut state = world(vec![home_place(&rules, "home", 40, 40)]);
        for pop in &mut state.places[0].pops {
            for (_, stock) in rules
                .goods
                .iter()
                .zip(&mut pop.stock)
                .filter(|(good, _)| older(good))
            {
                random = random
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                *stock = stock.saturating_mul((random >> 32) % 5) / 2;
            }
        }
        let prices = rules.goods.iter().zip(&mut state.places[0].prices_milli);
        for (good, price) in prices.filter(|(good, _)| older(good)) {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            *price = 1 + random % (good.base_price * 5000);
        }
        if sample == 14 {
            selected = Some(state);
        }
    }
    let mut settled = selected.unwrap();
    let mut ordinary = settled.clone();
    assert_eq!(
        opening::settle_prices(&rules, &mut settled, 240).unwrap(),
        [240]
    );
    for _ in 0..240 {
        update_daily_prices_at(&rules, &mut ordinary, 240, &BTreeMap::new()).unwrap();
    }
    assert_eq!(
        settled.places[0].prices_milli,
        ordinary.places[0].prices_milli
    );
    assert_eq!(
        settled.places[0].price_drift_carries,
        ordinary.places[0].price_drift_carries
    );
    assert_eq!(
        settled.places[0].last_market_orders,
        ordinary.places[0].last_market_orders
    );
    let before = (
        ordinary.places[0].prices_milli.clone(),
        ordinary.places[0].price_drift_carries.clone(),
    );
    update_daily_prices_at(&rules, &mut ordinary, 240, &BTreeMap::new()).unwrap();
    assert_ne!(
        (
            ordinary.places[0].prices_milli.clone(),
            ordinary.places[0].price_drift_carries.clone()
        ),
        before,
        "the cap stops a still-moving price step"
    );
}
