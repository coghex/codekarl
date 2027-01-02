//! Exhausted-sale closure, nicety hold rounds, zero-volume pools, and herd receipt tests.

use super::*;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};

#[test]
fn partially_filled_exhausted_sale_closes_and_live_neighbour_fills() {
    // Review finding #1 (rules 3, 15b, 21): Place 0 has a cheaper oats sale whose pool fits only
    // 1 oat + 1 fish; after Round 1 spends Place 0's pool, Place 0's remaining oats sale closes
    // immediately so Round 2 bids on Place 2's slightly dearer live neighbour sale instead of
    // wasting the final round on the exhausted offer.
    let mut r = clean_market_rules();
    let oats = good(&r, "oats");
    let fish = good(&r, "white_fish");
    r.goods[oats].base_price = 100;
    r.goods[fish].base_price = 100;
    r.goods[oats].volume_ml = 1_000;
    r.goods[oats].weight_g = 100;
    r.goods[fish].volume_ml = 1_000;
    r.goods[fish].weight_g = 100;

    let mut p0 = place(&r, 1);
    p0.id = "cheap_exhausted".into();
    let mut p1 = place(&r, 1);
    p1.id = "buyer_mid".into();
    let mut p2 = place(&r, 1);
    p2.id = "live_neighbour".into();

    for p in [&mut p0, &mut p1, &mut p2] {
        small(p, 10);
        settle_the_rest(&r, p, &["oats", "white_fish"]);
        set_price(&r, p, "oats", 100);
        set_price(&r, p, "white_fish", 100);
    }
    // Place 0: cheaper ask, pool fits only 1 oat + 1 fish (2 L, 200 g) via farm.
    p0.pops[0].consumption.status_pm = 0;
    set_price(&r, &mut p0, "oats", 80);
    set_price(&r, &mut p0, "white_fish", 70); // one fish is a fair payment for one oat
    spare(&r, &mut p0, 0, "oats", 20);
    want(&r, &mut p0, 0, "white_fish", 10);
    exact_pool(&mut r, &mut p0, 2_000, 200);

    // Place 1 & 2 get ample pools via monastery (without overwriting farm's exact pool on p0).
    let mon = r
        .buildings
        .iter_mut()
        .find(|b| b.id == "monastery")
        .unwrap();
    mon.market_capacity_ml_per_unit = 1_000_000_000;
    mon.market_capacity_g_per_unit = 1_000_000_000;

    // Place 1: buyer wants 5 oats, pays fish.
    p1.pops[0].consumption.status_pm = 200;
    want(&r, &mut p1, 0, "oats", 5);
    spare(&r, &mut p1, 0, "barley", 0);
    spare(&r, &mut p1, 0, "white_fish", 20);
    let m1 = add_building(&r, &mut p1, "monastery", 1);
    p1.buildings[m1].levels = 0;

    // Place 2: slightly dearer oats ask (still below p1's willing price), ample pool, wants fish.
    p2.pops[0].consumption.status_pm = 100;
    set_price(&r, &mut p2, "oats", 95);
    set_price(&r, &mut p2, "white_fish", 80);
    spare(&r, &mut p2, 0, "oats", 20);
    want(&r, &mut p2, 0, "white_fish", 10);
    let m2 = add_building(&r, &mut p2, "monastery", 1);
    p2.buildings[m2].levels = 0;

    let mut state = fixtures::world(vec![p0, p1, p2]);
    let mut neighbours = BTreeMap::new();
    neighbours.insert(
        "cheap_exhausted".into(),
        vec![NearbyPlace {
            id: "buyer_mid".into(),
            distance_m: 1_000,
        }],
    );
    neighbours.insert(
        "buyer_mid".into(),
        vec![
            NearbyPlace {
                id: "cheap_exhausted".into(),
                distance_m: 1_000,
            },
            NearbyPlace {
                id: "live_neighbour".into(),
                distance_m: 1_000,
            },
        ],
    );
    neighbours.insert(
        "live_neighbour".into(),
        vec![NearbyPlace {
            id: "buyer_mid".into(),
            distance_m: 1_000,
        }],
    );
    let prices: Vec<Vec<u64>> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    let outcome = run_noon_market_traced(&r, &mut state, &prices, &neighbours, 0, None).unwrap();
    let trace = &outcome.trace;

    assert_eq!(
        trace.len(),
        2,
        "both Round-1 cheap and Round-2 live fills: {trace:?}"
    );
    assert_eq!(trace[0].seller_place, 0);
    assert_eq!(trace[0].quantity, 1);
    assert_eq!(trace[1].seller_place, 2);
    assert_eq!(trace[1].quantity, 4);
}

#[test]
fn option_a_holds_niceties_on_round_1_until_necessities_are_posted() {
    // Owner Option A: on Round 1, a pop with an unmet necessity (tier < 4) holds comfort bids
    // (tier >= 4) until Round 2 so a lower-status herbs sale cannot drain surplus before a
    // higher-status oats sale posts later in Round 1.
    let mut r = clean_market_rules();
    let oats = good(&r, "oats");
    let herbs = good(&r, "herbs");
    let fish = good(&r, "white_fish");
    let wool = good(&r, "wool");
    r.goods[oats].base_price = 100;
    r.goods[herbs].base_price = 100;
    r.goods[fish].base_price = 100;
    r.goods[wool].base_price = 100;
    let mut p = place(&r, 3);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats", "herbs", "white_fish", "wool"]);
    set_price(&r, &mut p, "oats", 90);
    set_price(&r, &mut p, "herbs", 100);
    set_price(&r, &mut p, "white_fish", 100);
    set_price(&r, &mut p, "wool", 100);

    // Pop 0 (status 0): sells herbs, wants fish.
    p.pops[0].consumption.status_pm = 0;
    spare(&r, &mut p, 0, "herbs", 20);
    want(&r, &mut p, 0, "white_fish", 10);
    // Pop 1 (status 100, non-hungry): wants 5 oats (tier 1 necessity) + 5 herbs (tier 4/5 comfort).
    // Holds 10 wool (unwanted by Pop 0/2, so Pop 1 posts wool in Round 1 and both orders fund)
    // plus 4 fish (only enough to buy oats, not both).
    p.pops[1].consumption.status_pm = 100;
    want(&r, &mut p, 1, "oats", 5);
    want(&r, &mut p, 1, "herbs", 5);
    spare(&r, &mut p, 1, "wool", 10);
    spare(&r, &mut p, 1, "white_fish", 4);
    // Pop 2 (status 200): sells oats, wants fish.
    p.pops[2].consumption.status_pm = 200;
    spare(&r, &mut p, 2, "oats", 20);
    want(&r, &mut p, 2, "white_fish", 10);
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    // With all surplus goods posted up front before Round 1 bidding, Pop 2's oats are already
    // open in Round 1, so Pop 1 buys all 5 oats in Round 1 and still does not buy herbs before oats.
    assert!(
        fills.iter().any(|f| {
            f.round == 1 && f.buyer == ParticipantKind::Pop(1) && f.good == oats && f.quantity == 5
        }),
        "Pop 1 should buy all 5 oats on Round 1: {fills:?}"
    );
    assert!(
        !fills
            .iter()
            .any(|f| f.buyer == ParticipantKind::Pop(1) && f.good == herbs),
        "Pop 1 should not buy herbs before oats: {fills:?}"
    );
}

#[test]
fn option_a_buys_nicety_on_round_2_when_missing_necessity_has_no_sale() {
    // Owner Option A: a non-hungry pop missing a tier-0/1 necessity that nobody sells holds
    // comfort bids on Round 1 and skips down to funded niceties on Round 2+.
    let mut r = clean_market_rules();
    let oats = good(&r, "oats");
    let herbs = good(&r, "herbs");
    let fish = good(&r, "white_fish");
    r.goods[oats].base_price = 100;
    r.goods[herbs].base_price = 100;
    r.goods[fish].base_price = 100;
    let mut p = place(&r, 2);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats", "herbs", "white_fish"]);
    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "herbs", 100);
    set_price(&r, &mut p, "white_fish", 100);

    // Pop 0 (status 0): sells herbs, wants fish (nobody sells oats).
    p.pops[0].consumption.status_pm = 0;
    spare(&r, &mut p, 0, "herbs", 20);
    want(&r, &mut p, 0, "white_fish", 10);
    // Pop 1 (status 100, non-hungry): wants 5 oats (no sale) and 4 herbs (funded comfort).
    p.pops[1].consumption.status_pm = 100;
    want(&r, &mut p, 1, "oats", 5);
    want(&r, &mut p, 1, "herbs", 4);
    spare(&r, &mut p, 1, "white_fish", 20);
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    // With all surplus posted up front before Round 1 bidding, Pop 1 sees immediately on Round 1
    // that oats has no open sale and skips down to funded herbs in Round 1.
    assert!(
        fills.iter().any(|f| {
            f.round == 1 && f.buyer == ParticipantKind::Pop(1) && f.good == herbs && f.quantity > 0
        }),
        "Pop 1 should skip unavailable oats and buy herbs on Round 1: {fills:?}"
    );
}

#[test]
fn full_personal_store_buys_non_animal_good_into_owned_herd_building() {
    // Review finding #3 (rule 18 upper bound + CK-430): a buyer with a 100% full personal store
    // paying solely in live heads from an owned building herd can receive a non-animal good into
    // that building's communal store.
    let mut r = herd_rules();
    let mut p = place(&r, 3);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats"]);
    set_price(&r, &mut p, "cattle", 17); // one head is a fair payment for 50 oats
    set_price(&r, &mut p, "oats", 1);
    // Pop 2 (THIRD, status 0) posts oats first; Pop 1 (CLERGY, status 100) buys oats paying cattle.
    p.pops[THIRD].consumption.status_pm = 0;
    p.pops[CLERGY].consumption.status_pm = 100;
    spare(&r, &mut p, THIRD, "oats", 1000);
    want(&r, &mut p, CLERGY, "oats", 50);
    capacity(&mut r, &mut p, THIRD, 100_000_000);
    let buyer_farm = cattle_farm(&r, &mut p, 8, &[(CLERGY, 1)]);
    let seller_farm = cattle_farm(&r, &mut p, 4, &[(THIRD, 1)]);

    // Fill CLERGY's personal store completely with beeswax (not stacked outside, unwanted by THIRD)
    // so personal free volume is less than 1 oat.
    let filler = good(&r, "beeswax");
    assert!(!r.goods[filler].stacked_outside);
    let (_, cap_ml) = pop_store_limits(&r, 10, filler).unwrap();
    let used_ml = volume_used(&r, &p.pops[CLERGY].stock, None).unwrap();
    let filler_vol = u128::from(r.goods[filler].volume_ml);
    let fill_units = u64::try_from(cap_ml.saturating_sub(used_ml) / filler_vol).unwrap();
    p.pops[CLERGY].stock[filler] = p.pops[CLERGY].stock[filler].saturating_add(fill_units);
    let free_after = cap_ml.saturating_sub(volume_used(&r, &p.pops[CLERGY].stock, None).unwrap());
    let oats = good(&r, "oats");
    assert!(
        free_after < u128::from(r.goods[oats].volume_ml),
        "CLERGY personal store must have less than 1 oat of free room (free_after={free_after})"
    );

    let before_bld_oats = p.buildings[buyer_farm].stock[oats];
    let fills = run_single(&r, &mut p);
    assert!(
        fills
            .iter()
            .any(|f| f.buyer == ParticipantKind::Pop(CLERGY) && f.good == oats && f.quantity > 0),
        "buyer with full personal store should buy oats into owned herd building: {fills:?}"
    );
    assert!(
        p.buildings[buyer_farm].stock[oats] > before_bld_oats,
        "oats should land in buyer's herd building communal stock"
    );
    assert_eq!(head(&p, buyer_farm), 7);
    assert_eq!(head(&p, seller_farm), 5);
}

#[test]
fn zero_volume_trade_succeeds_when_pool_has_zero_volume_and_sufficient_weight() {
    // Re-review finding #1 (Rule 3): a place pool with 0 mL volume left still admits zero-volume
    // loads (such as cattle) as long as enough weight remains.
    let mut r = clean_market_rules();
    let oats = good(&r, "oats");
    let fish = good(&r, "white_fish");
    r.goods[oats].base_price = 100;
    r.goods[fish].base_price = 100;
    r.goods[oats].volume_ml = 0;
    r.goods[oats].weight_g = 5;
    r.goods[fish].volume_ml = 0;
    r.goods[fish].weight_g = 5;

    let mut p = place(&r, 2);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats", "white_fish"]);
    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "white_fish", 100);
    p.pops[0].consumption.status_pm = 0;
    p.pops[1].consumption.status_pm = 100;
    spare(&r, &mut p, 0, "oats", 20);
    want(&r, &mut p, 0, "white_fish", 10);
    want(&r, &mut p, 1, "oats", 10);
    spare(&r, &mut p, 1, "white_fish", 20);
    // Zero volume allowance, 100 g weight allowance (fits 10 oats + 9/10 fish = 95-100 g).
    exact_pool(&mut r, &mut p, 0, 100);

    let fills = run_single(&r, &mut p);
    assert_eq!(
        fills.len(),
        1,
        "zero-volume trade should succeed: {fills:?}"
    );
    assert_eq!(fills[0].good, oats);
    assert_eq!(fills[0].quantity, 10);
}

#[test]
fn impossible_cheap_offer_with_split_dimension_wants_closes_so_neighbour_fills() {
    // Re-review finding #2 (rules 3, 15b, 21): Place 0 has pool (3 mL, 3 g), sells oats (1 mL, 1 g),
    // and wants fish (3 mL, 1 g) and barley (1 mL, 3 g). Neither wanted payment good fits with 1 oat
    // in (3, 3) on both dimensions simultaneously, so Place 0's impossible sale must not stay open
    // and trap Place 1's buyer away from Place 2's live neighbour sale.
    let mut r = clean_market_rules();
    let oats = good(&r, "oats");
    let fish = good(&r, "white_fish");
    let barley = good(&r, "barley");
    r.goods[oats].base_price = 100;
    r.goods[fish].base_price = 100;
    r.goods[barley].base_price = 100;
    r.goods[oats].volume_ml = 1;
    r.goods[oats].weight_g = 1;
    r.goods[fish].volume_ml = 3;
    r.goods[fish].weight_g = 1;
    r.goods[barley].volume_ml = 1;
    r.goods[barley].weight_g = 3;

    let mut p0 = place(&r, 1);
    p0.id = "impossible_cheap".into();
    let mut p1 = place(&r, 1);
    p1.id = "buyer_mid".into();
    let mut p2 = place(&r, 1);
    p2.id = "live_neighbour".into();

    for p in [&mut p0, &mut p1, &mut p2] {
        small(p, 10);
        settle_the_rest(&r, p, &["oats", "white_fish", "barley"]);
        set_price(&r, p, "oats", 100);
        set_price(&r, p, "white_fish", 100);
        set_price(&r, p, "barley", 100);
    }
    // Place 0: cheaper oats, pool (3 mL, 3 g), wants fish (3, 1) and barley (1, 3).
    p0.pops[0].consumption.status_pm = 0;
    set_price(&r, &mut p0, "oats", 80);
    spare(&r, &mut p0, 0, "oats", 20);
    want(&r, &mut p0, 0, "white_fish", 10);
    want(&r, &mut p0, 0, "barley", 10);
    exact_pool(&mut r, &mut p0, 3, 3);

    // Place 1 & 2 get ample pools via monastery.
    let mon = r
        .buildings
        .iter_mut()
        .find(|b| b.id == "monastery")
        .unwrap();
    mon.market_capacity_ml_per_unit = 1_000_000;
    mon.market_capacity_g_per_unit = 1_000_000;

    p1.pops[0].consumption.status_pm = 200;
    want(&r, &mut p1, 0, "oats", 5);
    spare(&r, &mut p1, 0, "barley", 0);
    spare(&r, &mut p1, 0, "white_fish", 20);
    let m1 = add_building(&r, &mut p1, "monastery", 1);
    p1.buildings[m1].levels = 0;

    p2.pops[0].consumption.status_pm = 100;
    set_price(&r, &mut p2, "oats", 95);
    spare(&r, &mut p2, 0, "oats", 20);
    want(&r, &mut p2, 0, "white_fish", 10);
    let m2 = add_building(&r, &mut p2, "monastery", 1);
    p2.buildings[m2].levels = 0;

    let mut state = fixtures::world(vec![p0, p1, p2]);
    let neighbours = BTreeMap::from([
        (
            "impossible_cheap".into(),
            vec![NearbyPlace {
                id: "buyer_mid".into(),
                distance_m: 1_000,
            }],
        ),
        (
            "buyer_mid".into(),
            vec![
                NearbyPlace {
                    id: "impossible_cheap".into(),
                    distance_m: 1_000,
                },
                NearbyPlace {
                    id: "live_neighbour".into(),
                    distance_m: 1_000,
                },
            ],
        ),
        (
            "live_neighbour".into(),
            vec![NearbyPlace {
                id: "buyer_mid".into(),
                distance_m: 1_000,
            }],
        ),
    ]);
    let prices: Vec<Vec<u64>> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    let outcome = run_noon_market_traced(&r, &mut state, &prices, &neighbours, 0, None).unwrap();
    assert_eq!(
        outcome.trace.len(),
        1,
        "live neighbour should fill once impossible cheap offer is excluded: {:?}",
        outcome.trace
    );
    assert_eq!(outcome.trace[0].seller_place, 2);
    assert_eq!(outcome.trace[0].quantity, 5);
}

#[test]
fn two_herd_communal_receipt_splits_two_oats_across_both_farms() {
    // Re-review finding #3 (Rule 18): buyer pays 2 cattle drawn equally (1 each) from two owned
    // farms. Farm 0 has room for only 1 oat, Farm 1 has room for many. The two head pay fairly for
    // 2 oats, and the communal split of (1, 1) fits both farms.
    let mut r = herd_rules();
    for cost in r.building_costs.get_mut("farm").unwrap().values_mut() {
        *cost = BuildingCost {
            work_days: 1,
            ..BuildingCost::default()
        };
    }
    let oats = good(&r, "oats");
    let cattle = good(&r, "cattle");
    r.goods[oats].base_price = 10;
    r.goods[cattle].base_price = 20;
    // The farms want iron tools from the budget that buys the cattle or the oats.
    let iron = good(&r, "iron_tools");
    r.goods[iron].base_price = 130;
    let mut p = place(&r, 3);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats"]);
    set_price(&r, &mut p, "cattle", 10);
    set_price(&r, &mut p, "oats", 11);
    p.pops[THIRD].consumption.status_pm = 0;
    p.pops[CLERGY].consumption.status_pm = 100;
    spare(&r, &mut p, THIRD, "oats", 100);
    // CLERGY wants 3 oats at THIRD's ask of 5_500. A head is worth 6_000 to THIRD, which can pay for all three it lacks because
    // nobody sells the tools it wants (CK-678), so the two spare heads, 1 from each farm, pay for 2.
    set_price(&r, &mut p, "cattle", 4);
    want(&r, &mut p, CLERGY, "oats", 3);
    capacity(&mut r, &mut p, THIRD, 100_000_000);
    // Two buyer farms each with 1 spare head (farm target = 7, heads = 8 -> 1 spare each!).
    let buyer_farm_0 = cattle_farm(&r, &mut p, 8, &[(CLERGY, 1)]);
    let buyer_farm_1 = cattle_farm(&r, &mut p, 8, &[(CLERGY, 1)]);
    let _seller_farm = cattle_farm(&r, &mut p, 4, &[(THIRD, 1)]);
    for building in &mut p.buildings {
        building.stock[iron] = 1;
    }

    // Fill CLERGY's personal store completely so personal free room is < 1 oat.
    let filler = good(&r, "beeswax");
    let (_, cap_ml) = pop_store_limits(&r, 10, filler).unwrap();
    let used_ml = volume_used(&r, &p.pops[CLERGY].stock, None).unwrap();
    let filler_vol = u128::from(r.goods[filler].volume_ml);
    let fill_units = u64::try_from(cap_ml.saturating_sub(used_ml) / filler_vol).unwrap();
    p.pops[CLERGY].stock[filler] = p.pops[CLERGY].stock[filler].saturating_add(fill_units);

    // Fill buyer_farm_0's communal store so it fits EXACTLY 1 oat (not 2!).
    let oat_vol = u128::from(r.goods[oats].volume_ml);
    let b0_cap = receipt_capacity_ml(&r, &p.buildings[buyer_farm_0]).unwrap();
    let b0_used = volume_used(&r, &p.buildings[buyer_farm_0].stock, None).unwrap();
    let want_fill_ml = b0_cap.saturating_sub(b0_used).saturating_sub(oat_vol);
    let b0_fill = u64::try_from(want_fill_ml / filler_vol).unwrap();
    p.buildings[buyer_farm_0].stock[filler] =
        p.buildings[buyer_farm_0].stock[filler].saturating_add(b0_fill);
    let b0_free =
        b0_cap.saturating_sub(volume_used(&r, &p.buildings[buyer_farm_0].stock, None).unwrap());
    assert!(
        b0_free >= oat_vol && b0_free < oat_vol * 2,
        "farm 0 must fit exactly 1 oat (b0_free={b0_free}, oat_vol={oat_vol})"
    );

    let b0_oats_before = p.buildings[buyer_farm_0].stock[oats];
    let b1_oats_before = p.buildings[buyer_farm_1].stock[oats];
    let fills = run_single(&r, &mut p);
    assert_eq!(fills.len(), 1, "expected single fill of 2 oats: {fills:?}");
    assert_eq!(fills[0].buyer, ParticipantKind::Pop(CLERGY));
    assert_eq!(fills[0].good, oats);
    assert_eq!(
        fills[0].quantity, 2,
        "two head buy 2 oats, split 1+1: {fills:?}"
    );
    assert_eq!(p.buildings[buyer_farm_0].stock[oats], b0_oats_before + 1);
    assert_eq!(p.buildings[buyer_farm_1].stock[oats], b1_oats_before + 1);
}

#[test]
fn two_herd_seller_receipt_finds_two_head_fill_through_bid_screening() {
    // Re-review finding (Rule 18): seller offers 3 cattle drawn across two owned farms (1 from
    // Farm 0, 2 from Farm 1). Farm 1's communal store is full; Farm 0 has room. 3 cattle have no
    // fair payment in oats; at q=2 the debits are (1, 1) so the 1-oat payment routes to Farm 0
    // (equal-weight tie-break) and succeeds. Bid screening and settlement must both find q=2.
    let mut r = herd_rules();
    for cost in r.building_costs.get_mut("farm").unwrap().values_mut() {
        *cost = BuildingCost {
            work_days: 1,
            ..BuildingCost::default()
        };
    }
    let oats = good(&r, "oats");
    let cattle = good(&r, "cattle");
    r.goods[oats].base_price = 1;
    r.goods[cattle].base_price = 1;
    // The farms want iron tools from the budget that buys the cattle or the oats.
    let iron = good(&r, "iron_tools");
    r.goods[iron].base_price = 130;
    let mut p = place(&r, 3);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats"]);
    // Cattle day price 1 -> ask 500 milli per head; oats day price 1 -> willing price 1_089, so
    // 1 oat is a fair payment for 2 cattle (1_000).
    set_price(&r, &mut p, "cattle", 1);
    set_price(&r, &mut p, "oats", 1);
    set_price(&r, &mut p, "beeswax", 1);
    p.pops[CLERGY].consumption.status_pm = 0;
    p.pops[THIRD].consumption.status_pm = 100;
    want(&r, &mut p, CLERGY, "oats", 10);
    spare(&r, &mut p, THIRD, "oats", 1000);
    ample_pool(&mut r, &mut p);
    // Seller (CLERGY): Farm 0 has 8 heads (1 spare), Farm 1 has 9 heads (2 spare) -> 3 spare total.
    let seller_farm_0 = cattle_farm(&r, &mut p, 8, &[(CLERGY, 1)]);
    let seller_farm_1 = cattle_farm(&r, &mut p, 9, &[(CLERGY, 1)]);
    // Buyer (THIRD): 1 farm with 4 heads (wants 3 cattle).
    let buyer_farm = cattle_farm(&r, &mut p, 4, &[(THIRD, 1)]);
    for building in &mut p.buildings {
        building.stock[iron] = 1;
    }

    // Fill seller_farm_1's communal store completely with 1 oversized unit of beeswax so
    // cattle (3 * 1_000 = 3_000) stays CLERGY's #1 surplus posted in Round 1 while Farm 1 has 0 mL free.
    let filler = good(&r, "beeswax");
    let oat_vol = u128::from(r.goods[oats].volume_ml);
    let f1_cap = receipt_capacity_ml(&r, &p.buildings[seller_farm_1]).unwrap();
    let f1_used = volume_used(&r, &p.buildings[seller_farm_1].stock, None).unwrap();
    r.goods[filler].volume_ml = u64::try_from(f1_cap.saturating_sub(f1_used)).unwrap();
    p.buildings[seller_farm_1].stock[filler] =
        p.buildings[seller_farm_1].stock[filler].saturating_add(1);
    let f1_free =
        f1_cap.saturating_sub(volume_used(&r, &p.buildings[seller_farm_1].stock, None).unwrap());
    assert!(
        f1_free < oat_vol,
        "seller_farm_1 must have less than 1 oat free (f1_free={f1_free}, oat_vol={oat_vol})"
    );

    let f0_oats_before = p.buildings[seller_farm_0].stock[oats];
    let fills = run_single(&r, &mut p);
    assert_eq!(
        fills.len(),
        1,
        "expected single 2-cattle-for-1-oat fill: {fills:?}"
    );
    assert_eq!(fills[0].seller, ParticipantKind::Pop(CLERGY));
    assert_eq!(fills[0].buyer, ParticipantKind::Pop(THIRD));
    assert_eq!(fills[0].good, cattle);
    assert_eq!(fills[0].quantity, 2);
    assert_eq!(fills[0].payment, vec![(oats, 1)]);
    assert_eq!(p.buildings[seller_farm_0].stock[oats], f0_oats_before + 1);
    assert_eq!(head(&p, seller_farm_0), 7);
    assert_eq!(head(&p, seller_farm_1), 8);
    assert_eq!(head(&p, buyer_farm), 6);
}
