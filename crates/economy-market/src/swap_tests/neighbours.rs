//! Exchange across neighbouring places.

use super::*;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};

#[test]
fn neighbour_exchange_uses_each_sellers_price_and_does_not_cross_a_chain() {
    let mut rules = rules();
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    rules.goods[oats].base_price = 100;
    rules.goods[barley].base_price = 50;
    let mut a = place(&rules, 1);
    let mut b = place(&rules, 1);
    let mut c = place(&rules, 1);
    a.id = "a".into();
    b.id = "b".into();
    c.id = "c".into();
    for p in [&mut a, &mut b, &mut c] {
        settle_the_rest(&rules, p, &["oats", "barley"]);
    }
    set_price(&rules, &mut a, "oats", 100);
    set_price(&rules, &mut b, "barley", 50);
    spare(&rules, &mut a, 0, "oats", 10);
    want(&rules, &mut a, 0, "barley", 20);
    spare(&rules, &mut b, 0, "barley", 20);
    want(&rules, &mut b, 0, "oats", 10);
    capacity(&mut rules, &mut a, 0, 10_000_000);
    let c_before = c.clone();
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![a, b, c],
        trade: TradeCounters::default(),
    };
    let opening: Vec<_> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    let adjacent = BTreeMap::from([
        (
            "a".to_owned(),
            vec![NearbyPlace {
                id: "b".into(),
                distance_m: 3999,
            }],
        ),
        (
            "b".to_owned(),
            vec![NearbyPlace {
                id: "c".into(),
                distance_m: 4000,
            }],
        ),
    ]);
    let segments =
        swap::run_noon_exchange_traced(&rules, &mut state, &opening, &adjacent, 0, None, None)
            .unwrap();
    assert!(segments.iter().all(daily_ledger::Segment::reconciles));
    assert_eq!(segments[0].left["exchange payments"][oats], 10);
    assert_eq!(segments[0].entered["exchange receipts"][barley], 20);
    assert_eq!(segments[1].entered["exchange receipts"][oats], 10);
    assert_eq!(segments[1].left["exchange payments"][barley], 20);
    assert_eq!(position(&rules, &state.places[0], 0, "oats"), (0, 0));
    assert_eq!(position(&rules, &state.places[0], 0, "barley"), (0, 0));
    assert_eq!(state.places[2], c_before);
}

#[test]
fn neighbour_herd_sale_pays_its_building_and_delivers_the_head() {
    let mut rules = herd_rules();
    rules.herd_species[0].shearing_months = vec![6];
    let mut seller = place(&rules, 1);
    seller.id = "a".into();
    let mut buyer = place(&rules, 1);
    buyer.id = "b".into();
    set_price(&rules, &mut seller, "cattle", 24);
    set_price(&rules, &mut seller, "oats", 12); // one oat is worth a head
    set_price(&rules, &mut buyer, "oats", 1);
    settle_the_rest(&rules, &mut seller, &["oats"]);
    settle_the_rest(&rules, &mut buyer, &["oats"]);
    want(&rules, &mut seller, 0, "oats", 100);
    spare(&rules, &mut seller, 0, "honey", 1000);
    spare(&rules, &mut buyer, 0, "oats", 1000);
    let source = cattle_farm(&rules, &mut seller, 8, &[(0, 1)]);
    let destination = cattle_farm(&rules, &mut buyer, 6, &[(0, 1)]);
    seller.buildings[source]
        .recipe_state
        .fleece
        .insert("cattle".into(), 8 * 12_000);
    capacity(&mut rules, &mut buyer, 0, 100_000_000);
    let before = stock(&rules, &buyer, 0, "oats");
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![seller, buyer],
        trade: TradeCounters::default(),
    };
    let opening: Vec<_> = state
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    let adjacent = BTreeMap::from([(
        "a".to_owned(),
        vec![NearbyPlace {
            id: "b".into(),
            distance_m: 3999,
        }],
    )]);
    let segments =
        swap::run_noon_exchange_traced(&rules, &mut state, &opening, &adjacent, 0, None, None)
            .unwrap();
    assert!(segments.iter().all(daily_ledger::Segment::reconciles));
    assert_eq!(head(&state.places[0], source), 7);
    assert_eq!(head(&state.places[1], destination), 7);
    assert_eq!(
        state.places[0].buildings[source].recipe_state.fleece["cattle"],
        7 * 12_000
    );
    assert_eq!(
        state.places[1].buildings[destination].recipe_state.fleece["cattle"],
        12_000
    );
    let moved = before - stock(&rules, &state.places[1], 0, "oats");
    assert!(moved > 0);
    assert_eq!(
        state.places[0].buildings[source].stock[good(&rules, "oats")],
        moved
    );
}

#[test]
fn neighbour_relation_is_strict_and_not_transitive() {
    for (via_b, metres, trades) in [(false, 3999, true), (false, 4000, false), (true, 1, false)] {
        let mut rules = rules();
        let base = rules.goods[good(&rules, "oats")].base_price;
        let other = good(&rules, "barley");
        rules.goods[other].base_price = base;
        let mut a = place(&rules, 1);
        a.id = "a".into();
        let mut b = place(&rules, 1);
        b.id = "b".into();
        let mut c = place(&rules, 1);
        c.id = "c".into();
        for p in [&mut a, &mut b, &mut c] {
            set_price(&rules, p, "oats", 1);
            set_price(&rules, p, "barley", 1);
            settle_the_rest(&rules, p, &["oats", "barley"]);
        }
        spare(&rules, &mut a, 0, "oats", 10);
        want(&rules, &mut a, 0, "barley", 10);
        spare(&rules, &mut c, 0, "barley", 10);
        want(&rules, &mut c, 0, "oats", 10);
        settle_the_rest(&rules, &mut b, &[]);
        capacity(&mut rules, &mut a, 0, 10_000_000);
        let adjacent = if via_b {
            BTreeMap::from([
                (
                    "a".to_owned(),
                    vec![NearbyPlace {
                        id: "b".into(),
                        distance_m: 1,
                    }],
                ),
                (
                    "b".to_owned(),
                    vec![NearbyPlace {
                        id: "c".into(),
                        distance_m: 1,
                    }],
                ),
            ])
        } else {
            BTreeMap::from([(
                "a".to_owned(),
                vec![NearbyPlace {
                    id: "c".into(),
                    distance_m: metres,
                }],
            )])
        };
        let mut state = EconomyState {
            supper: SupperState::default(),
            contracts: contracts::ContractBook::default(),
            culture_goods: BTreeMap::new(),
            culture_samples: BTreeMap::new(),
            waters: Waters::default(),
            next_pop_serial: 1,
            provisional_opening: false,
            opening_peasant_reservations: OpeningPeasantReservations::default(),
            places: vec![a, b, c],
            trade: TradeCounters::default(),
        };
        let opening: Vec<_> = state
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        swap::run_neighbour_swaps_at_prices(&rules, &mut state, &opening, &adjacent).unwrap();
        assert_eq!(
            position(&rules, &state.places[0], 0, "barley").1,
            if trades { 0 } else { 10 }
        );
    }
}
