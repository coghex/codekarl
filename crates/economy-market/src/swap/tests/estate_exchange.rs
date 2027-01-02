//! Estate locks, funded market snapshots and exchange settlement.

use super::*;

#[test]
fn market_orders_exclude_held_stock_without_changing_physical_storage() {
    let rules = crate::fixtures::rules();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].stock[oats] = 1_000_000;
    let mut holds = crate::contracts::ContractBook::default();
    holds.capture_estate(&place, 0).unwrap();
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &holds).unwrap();
    let supply = locks.supply_view(&place, &rules).unwrap();
    let unreserved =
        crate::daily_market_orders_with_views(&rules, &place, &place, None, None).unwrap();
    let reserved =
        crate::daily_market_orders_with_views(&rules, &place, &supply, None, None).unwrap();
    assert!(unreserved.sell_units[oats] > 0);
    assert_eq!(reserved.sell_units[oats], 0);
    let (_, unrestricted_offers) = place_totals_with_taste(&rules, &place, None).unwrap();
    let (_, locked_offers) = place_totals_with_locks(&rules, &place, None, &locks).unwrap();
    let trader = trader_view_with_locks(&rules, &place, 0, None, &locks).unwrap();
    assert!(unrestricted_offers[oats] > 0);
    assert_eq!(locked_offers[oats], 0);
    assert_eq!(trader.spare[oats], 0);
    assert_eq!(place.pops[0].stock[oats], 1_000_000);
}

#[test]
fn ck519_recipe_reservation_excludes_building_stock_from_noon_offers() {
    let rules = crate::fixtures::rules();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    place.buildings[farm].stock[oats] = 1_000_000;
    let (_, unrestricted) = place_totals_with_taste(&rules, &place, None).unwrap();
    let mut locks = crate::contracts::PlaceEstateLocks::default();
    let oats_id = u32::try_from(oats).unwrap();
    crate::reserve_building_good(&mut locks, farm, oats_id, 1_000_000, 0, 1_000_000).unwrap();
    let (_, reserved) = place_totals_with_locks(&rules, &place, None, &locks).unwrap();
    assert!(unrestricted[oats] > 0);
    assert_eq!(reserved[oats], 0);
    assert_eq!(place.buildings[farm].stock[oats], 1_000_000);
}

#[test]
fn ck499_cached_market_snapshot_excludes_repair_reserved_stock() {
    use crate::building_condition::{RepairReserveLot, RepairSource};
    let rules = crate::fixtures::shipped();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    place.buildings[farm].stock[oats] = 1_000_000;
    let unrestricted = PlaceMarketSnapshot::new(
        &rules,
        &place,
        None,
        &crate::contracts::PlaceEstateLocks::default(),
    )
    .unwrap();
    assert!(unrestricted.place_totals().1[oats] > 0);
    place.buildings[farm]
        .condition
        .repair_reserve
        .entry(RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(oats).unwrap(),
            RepairReserveLot::new(1_000_000_000, 0, 1_000_000).unwrap(),
        );
    let locks = crate::contracts::PlaceEstateLocks::snapshot(
        &place,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let reserved = PlaceMarketSnapshot::new(&rules, &place, None, &locks).unwrap();
    assert_eq!(reserved.place_totals().1[oats], 0);
    assert_eq!(place.buildings[farm].stock[oats], 1_000_000);
}

#[test]
fn fuel_refresh_excludes_reserved_personal_stock() {
    let rules = crate::fixtures::rules();
    let peat = ck_economy::fixtures::good(&rules, "peat");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].stock[peat] = 10;
    let mut holds = crate::contracts::ContractBook::default();
    holds.capture_estate(&place, 0).unwrap();
    place.pops[0].stock[peat] += 3;
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &holds).unwrap();
    let supply = locks.supply_view(&place, &rules).unwrap();
    let mut actual = Book::new_with_views(
        &rules,
        &place,
        &supply,
        &place.prices_milli,
        &[],
        None,
        Some(&locks),
    )
    .unwrap();
    let expected = Book::new(&rules, &supply, &place.prices_milli).unwrap();
    actual
        .refresh_fuel(&rules, &place, 0, Some(&locks))
        .unwrap();
    assert_eq!(actual.fuel[0], expected.fuel[0]);
    assert_eq!(place.pops[0].stock[peat], 13);
}

#[test]
fn payment_skips_locked_personal_goods_and_uses_only_unlocked_account() {
    let rules = crate::fixtures::rules();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].stock[oats] = 4;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 3);
    let mut book = crate::contracts::ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    crate::swap_tests::account(&mut place, house, 0, oats, 5);
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let day = crate::market::PlaceDay::new_with_locks(
        &rules,
        &place,
        &place.prices_milli,
        Vec::new(),
        None,
        locks.clone(),
        None,
    )
    .unwrap();
    assert_eq!(day.book.holding[0][oats], 5);
    assert_eq!(place.pops[0].stock[oats], 4);
    assert_eq!(place.buildings[house].stock[oats], 8);
    let exchange = Exchange {
        rules: &rules,
        accounts: true,
        estate_locks: Some(&locks),
        kept: crate::food_plan::Kept::default(),
    };
    exchange.pay_source(&mut place, 0, 0, oats, 5).unwrap();
    assert_eq!(place.pops[0].stock[oats], 4);
    assert_eq!(place.buildings[house].stock[oats], 3);
    assert_eq!(
        place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        3
    );
    assert!(exchange.pay_source(&mut place, 0, 0, oats, 1).is_err());
}

fn nonzero_u128(values: &[u128]) -> Vec<(usize, u128)> {
    values
        .iter()
        .enumerate()
        .filter(|&(_, &v)| v > 0)
        .map(|(i, &v)| (i, v))
        .collect()
}

fn nonzero_u64(values: &[u64]) -> Vec<(usize, u64)> {
    values
        .iter()
        .enumerate()
        .filter(|&(_, &v)| v > 0)
        .map(|(i, &v)| (i, v))
        .collect()
}

struct LockedTasteFixture {
    rules: Rules,
    place: PlaceState,
    locks: crate::contracts::PlaceEstateLocks,
    cultures: BTreeMap<String, Vec<crate::culture_goods::CultureGood>>,
    present: Vec<bool>,
}

fn locked_taste_fixture() -> LockedTasteFixture {
    let rules = crate::fixtures::rules();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let barley = ck_economy::fixtures::good(&rules, "barley");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 101;
    place.pops[1].id = 102;
    place.pops[0].stock[oats] = 200;
    place.pops[0].stock[barley] = 5000;
    place.pops[1].stock[oats] = 10;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock[barley] = 40;
    let mut contracts = crate::contracts::ContractBook::default();
    contracts.capture_estate(&place, 0).unwrap();
    place.pops[0].stock[barley] += 2000;
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &contracts).unwrap();
    let ids: Vec<_> = rules.goods.iter().map(|g| g.id.clone()).collect();
    let default_culture = rules
        .culture_goods
        .values()
        .next()
        .cloned()
        .unwrap_or_default();
    let culture = crate::culture_goods::opening(
        &ids,
        &default_culture,
        &crate::culture_goods::Defaults::default(),
    );
    let present = vec![true; rules.goods.len()];
    let mut cultures = BTreeMap::new();
    cultures.insert(place.pops[0].culture.clone(), culture.clone());
    cultures.insert(place.pops[1].culture.clone(), culture);
    LockedTasteFixture {
        rules,
        place,
        locks,
        cultures,
        present,
    }
}

#[test]
fn place_market_snapshot_matches_accepted_base_with_locks_and_taste() {
    let LockedTasteFixture {
        rules,
        place,
        locks,
        cultures,
        present,
    } = locked_taste_fixture();
    let barley = ck_economy::fixtures::good(&rules, "barley");
    assert!(!locks.is_empty());
    let taste = crate::TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: None,
    };

    let snapshot = PlaceMarketSnapshot::new(&rules, &place, Some(&taste), &locks).unwrap();
    let unlocked = PlaceMarketSnapshot::new(
        &rules,
        &place,
        Some(&taste),
        &crate::contracts::PlaceEstateLocks::default(),
    )
    .unwrap();
    assert!(snapshot.place_totals().1[barley] < unlocked.place_totals().1[barley]);

    // CK-518 r27 §§4.1/5.1 reduce fresh-fish price and target, shifting
    // the same locked budget among the first-tier orders.
    // These are independent of `PlaceMarketSnapshot` / `orders_with_views_and_parts`.
    // CK-538: the households' burns are whole kcal on one body a pop, which moves the wants in their last digits.
    // CK-724 adds tallow, good 27: it is a fuel, so the place's want of fuel counts in pounds of it as in hardwood and peat. Later goods move up one.
    // CK-739 adds manure, good 58, a fuel too: the same want of fuel counts in bundles of it.
    // CK-802 adds bone, good 28, and sheepskins, good 30, which nobody here wants. Later goods move up.
    // CK-820 adds soap, good 28; later goods move up one.
    let exp_want = vec![
        (0, 32),
        (10, 9),
        (23, 478),
        (27, 13),
        (40, 41),
        (41, 68),
        (64, 410),
    ];
    let exp_spare = vec![(barley, 510)];
    assert_eq!(nonzero_u128(snapshot.place_totals().0), exp_want);
    assert_eq!(nonzero_u128(snapshot.place_totals().1), exp_spare);

    let tv0 = snapshot.trader_view(&rules, &place, 0);
    assert_eq!(
        nonzero_u128(&tv0.deficit),
        vec![
            (0, 4962),
            (10, 1492),
            (23, 72985),
            (24, 12000),
            (27, 331_819),
            (40, 7300),
            (41, 10429),
            // A year of table salt for a thousand people (CK-696).
            (47, 9125),
            (64, 73_000)
        ]
    );
    assert_eq!(
        nonzero_u128(&tv0.target),
        vec![
            (0, 4962),
            (1, 1490),
            (10, 1492),
            (23, 72985),
            (24, 12000),
            (47, 9125)
        ]
    );
    assert_eq!(nonzero_u128(&tv0.spare), exp_spare);
    assert!(!tv0.hungry);

    let tv1 = snapshot.trader_view(&rules, &place, 1);
    assert_eq!(
        nonzero_u128(&tv1.deficit),
        vec![
            (0, 5130),
            (1, 1544),
            (10, 1546),
            (23, 75603),
            (24, 12000),
            (27, 331_819),
            (40, 7300),
            (41, 10429),
            (64, 73_000)
        ]
    );
    assert_eq!(
        nonzero_u128(&tv1.target),
        vec![(0, 5140), (1, 1544), (10, 1546), (23, 75603), (24, 12000)]
    );
    assert!(nonzero_u128(&tv1.spare).is_empty());
    assert!(tv1.hungry);

    let goods = rules.goods.len();
    assert!(nonzero_u128(&snapshot.market_claims_of_others(goods, 0)).is_empty());
    assert_eq!(
        nonzero_u128(&snapshot.market_claims_of_others(goods, 1)),
        exp_want
    );

    assert_eq!(snapshot.funded_orders(), &expected_locked_funded_orders());
}

fn expected_locked_funded_orders() -> crate::budget::FundedOrders {
    use crate::budget::{Destination, Want};
    let row = |tier, units, value, funded, funded_value, destination| Want {
        tier,
        units,
        value,
        funded,
        funded_value,
        destination,
    };
    vec![
        vec![
            row(0, 411, 41_100_000, 32, 3_249_274, Destination::Household(0)),
            row(1, 4551, 455_100_000, 0, 0, Destination::Household(0)),
            row(0, 123, 984_000, 9, 77_792, Destination::Household(10)),
            row(1, 1369, 10_952_000, 0, 0, Destination::Household(10)),
            row(
                0,
                6057,
                726_840_000,
                478,
                57_462_351,
                Destination::Household(23),
            ),
            row(1, 66_928, 8_031_360_000, 0, 0, Destination::Household(23)),
            row(4, 1500, 150_000_000, 0, 0, Destination::Household(24)),
            row(5, 10_500, 1_050_000_000, 0, 0, Destination::Household(24)),
            row(4, 1140, 17_100_000, 0, 0, Destination::Household(47)),
            row(5, 7985, 119_775_000, 0, 0, Destination::Household(47)),
            row(0, 605_900, 5_193_429, 47_901, 410_580, Destination::Fuel),
            row(1, 6_694_100, 57_378_000, 0, 0, Destination::Fuel),
            row(
                2,
                5,
                15_000,
                0,
                0,
                Destination::BuildingInput {
                    building: 0,
                    good: 48,
                },
            ),
            row(
                2,
                1,
                2000,
                0,
                0,
                Destination::BuildingInput {
                    building: 0,
                    good: 49,
                },
            ),
            row(
                2,
                2,
                80_000,
                0,
                0,
                Destination::BuildingInput {
                    building: 0,
                    good: 50,
                },
            ),
            row(
                2,
                2,
                6000,
                0,
                0,
                Destination::BuildingInput {
                    building: 0,
                    good: 51,
                },
            ),
        ],
        vec![
            row(0, 416, 41_600_000, 0, 0, Destination::Household(0)),
            row(1, 4714, 471_400_000, 0, 0, Destination::Household(0)),
            row(0, 128, 15_360_000, 0, 0, Destination::Household(1)),
            row(1, 1416, 169_920_000, 0, 0, Destination::Household(1)),
            row(0, 128, 1_024_000, 0, 0, Destination::Household(10)),
            row(1, 1418, 11_344_000, 0, 0, Destination::Household(10)),
            row(0, 6275, 753_000_000, 0, 0, Destination::Household(23)),
            row(1, 69_328, 8_319_360_000, 0, 0, Destination::Household(23)),
            row(4, 1500, 150_000_000, 0, 0, Destination::Household(24)),
            row(5, 10_500, 1_050_000_000, 0, 0, Destination::Household(24)),
            row(0, 605_900, 5_193_429, 0, 0, Destination::Fuel),
            row(1, 6_694_100, 57_378_000, 0, 0, Destination::Fuel),
        ],
    ]
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The visitor's whole trip is written out."
)]
fn live_exchange_with_buildings_and_visitor_preserves_visitor_rows() {
    let rules = crate::fixtures::rules();
    let [oats, barley] = ["oats", "barley"].map(|id| ck_economy::fixtures::good(&rules, id));
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 101;
    place.pops[1].id = 102;
    place.pops[0].stock[oats] = 0;
    place.pops[0].stock[barley] = 5000;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock[barley] = 40;
    let mut contracts = crate::contracts::ContractBook::default();
    contracts.capture_estate(&place, 0).unwrap();
    place.pops[0].stock[barley] += 2000;
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &contracts).unwrap();

    let goods = rules.goods.len();
    let mut visitor_home = crate::fixtures::place(&rules, 1);
    visitor_home.pops[0].stock[oats] = 20;
    let mut cargo = vec![0_u64; goods];
    cargo[oats] = 20;
    let mut wanted = vec![0_u64; goods];
    wanted[barley] = 10;
    let expedition = Expedition {
        number: 1,
        trader: 0,
        plan: crate::Plan {
            market_days: 1,
            back_load: None,
            destination: 0,
            out: Vec::new(),
            back: Vec::new(),
            vehicles: Vec::new(),
            people: Vec::new(),
            cargo: cargo.clone(),
            wanted,
            supplies: vec![0; goods],
            arrival: None,
            planned_food_kcal: 0,
            planning_food: crate::food_expedition::FoodRoster::default(),
        },
        groups: Vec::new(),
        vehicles: Vec::new(),
        cargo,
        fleece: BTreeMap::new(),
        conditions: crate::herd_condition::Conditions::default(),
        supplies: vec![0; goods],
        food: crate::food_expedition::FoodRoster::default(),
        gone: false,
        fed: None,
        phase: crate::Phase::Waiting,
        traded: false,
        received: vec![0; rules.goods.len()],
        received_live: vec![0; rules.goods.len()],
        received_spoilage: crate::spoilage::Ages::default(),
        sold: vec![0; rules.goods.len()],
        homeward_load: vec![0; rules.goods.len()],
        market_packed_cargo: vec![0; rules.goods.len()],
        market_packed_supplies: vec![0; rules.goods.len()],
        market_appended: vec![0; rules.goods.len()],
        market_departure_bought: vec![0; rules.goods.len()],
        market_departure_supplies: vec![0; rules.goods.len()],
        received_fleece: BTreeMap::new(),
        received_conditions: crate::herd_condition::Conditions::default(),
        cargo_spoilage: crate::spoilage::Ages::default(),
        leg: 0,
        done: ck_economy::internal::testing::ratio(0, 1),
        pace_pm: 1000,
        limiter: crate::Limiter::Walkers,
        reckoned: vec![0; goods],
        reckoned_cargo: vec![0; goods],
        reckoned_mode: crate::Mode::Land,
        left: 0,
        arrived: Some(0),
        daily: false,
        loaded: vec![0; goods],
    };
    visitor_home.trade.expeditions.push(expedition);
    let mut state = crate::fixtures::world(vec![place, visitor_home]);
    let opening = vec![
        state.places[0].prices_milli.clone(),
        state.places[1].prices_milli.clone(),
    ];
    let home_locks = crate::contracts::PlaceEstateLocks::default();
    let segments = run_noon_exchange_traced(
        &rules,
        &mut state,
        &opening,
        &BTreeMap::new(),
        1,
        Some(&[locks, home_locks]),
        None,
    )
    .unwrap();
    let place = &state.places[0];
    let returned = &state.places[1].trade.expeditions;
    assert_eq!(returned.len(), 1);
    assert!(returned[0].traded);
    assert_eq!(returned[0].phase, crate::Phase::Homeward);
    assert_eq!(
        nonzero_u64(&place.buildings[farm].stock),
        vec![(barley, 40)]
    );
    assert!(segments[0].reconciles());
}

#[test]
fn ck886_one_payment_joins_each_herd_and_job_once() {
    use crate::animal_lots::{Arrivals, Stand};
    use crate::budget::{Destination, Route};
    use crate::herd_condition::{Condition, HerdTransfer};
    let rules = crate::fixtures::herd_rules();
    let cattle = ck_economy::fixtures::good(&rules, "cattle");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::cattle_farm(&rules, &mut place, 1, &[(0, 1)]);
    let condition = Condition {
        points: 200_000,
        starving: 1_300_000,
        ..Default::default()
    };
    place.buildings[farm]
        .recipe_state
        .conditions
        .set(0, condition);
    let exchange = Exchange {
        rules: &rules,
        accounts: true,
        estate_locks: None,
        kept: crate::food_plan::Kept::default(),
    };
    let mut book = Book::new(&rules, &place, &place.prices_milli).unwrap();
    let mut herds = vec![vec![vec![0; rules.herd_species.len()]]; place.buildings.len()];
    herds[farm][0][0] = 2;
    let herd = Destination::Herd {
        building: farm,
        species: 0,
        good: cattle,
    };
    let route = Route {
        rows: Vec::new(),
        deliveries: vec![(herd, 1), (herd, 1)],
        units: 2,
    };
    let mut animals = Arrivals::of(
        Stand::Apart,
        HerdTransfer::standing(2, 0, 200_003, 1_300_000),
    );
    let mut coming = Coming::new();
    let age = crate::spoilage::Ages::default();
    exchange
        .receive_funded(
            &mut place,
            &mut book,
            &mut herds,
            0,
            cattle,
            2,
            &mut animals,
            &mut coming,
            age,
            None,
            Some(route),
        )
        .unwrap();
    exchange.join_herds(&mut place, 0, coming).unwrap();
    // 200,000 and twice 200,003 are 200,002 on average, and the deaths that they owe make one.
    let condition = place.buildings[farm].recipe_state.conditions.of(0);
    assert_eq!(place.buildings[farm].herds[0], 2);
    assert_eq!((condition.points, condition.starving), (200_002, 100_000));
    assert_eq!(place.counters.current.lost[cattle], 1);
    assert_eq!(herds[farm][0][0], 0);
}
