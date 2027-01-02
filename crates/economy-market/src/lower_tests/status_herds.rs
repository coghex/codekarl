//! Herd reserve, ownership and funded status orders.

use std::collections::BTreeMap;

use crate::fractions::Fraction as F;
use crate::status::{Snapshot, plan_increments, plan_room, plan_unmet};
use ck_sim::{Canonical, Reader};

#[test]
fn live_market_reads_follow_the_herd_and_survive_reload() {
    let mut rules = crate::fixtures::herd_rules();
    crate::tests::flatten_pasture(&mut rules);
    rules.herd_standard_pm = 680;
    let farm_kind = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    rules.buildings[farm_kind]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 25;
    let herding = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("cattle"))
        .unwrap();
    let job = rules.buildings[farm_kind].methods[herding]
        .producer
        .clone()
        .unwrap();
    let species = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[species].head_per_herder = 25;
    let good = rules.goods.iter().position(|g| g.id == "cattle").unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].employment[0].jobs.insert(job, 1);
    place.buildings[farm].method_levels.fill(0);
    place.buildings[farm].method_levels[herding] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.pops[0].consumption.status = Some(Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(F::integer(20)), None],
    });
    ck_economy_consumption::fixtures::settle_the_rest(&rules, &mut place, &["oats"]);
    ck_economy_consumption::fixtures::spare(&rules, &mut place, 0, "oats", 100_000);
    let locks = crate::contracts::PlaceEstateLocks::default();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    for (heads, wanted, offered) in [(14, 6, 0), (18, 2, 0), (20, 0, 0), (21, 0, 1)] {
        place.buildings[farm].herds[species] = heads;
        let mut price_state = crate::fixtures::world(vec![place.clone()]);
        crate::update_daily_prices(&rules, &mut price_state).unwrap();
        assert_eq!(
            price_state.places[0]
                .last_market_orders
                .as_ref()
                .unwrap()
                .buy_units[good],
            u128::from(wanted)
        );
        for _read in 0..2 {
            let wants = crate::herd_wants_with_status(&rules, &place, &locks).unwrap();
            assert_eq!(wants[farm][0][species], wanted, "heads={heads}");
            let supply = locks.supply_view(&place, &rules).unwrap();
            let sells =
                crate::building_market_sells_with_status(&rules, &place, &supply, &prices, &locks)
                    .unwrap();
            assert_eq!(sells[farm][good], offered, "heads={heads}");
            let snapshot =
                crate::swap::PlaceMarketSnapshot::new(&rules, &place, None, &locks).unwrap();
            assert_eq!(snapshot.place_totals().1[good], offered);
        }
        if heads == 20 {
            let world = crate::fixtures::world(vec![place.clone()]);
            let mut bytes = Vec::new();
            world.encode(&mut bytes).unwrap();
            let loaded = crate::EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
            assert_eq!(
                crate::herd_wants_with_status(&rules, &loaded.places[0], &locks).unwrap()[farm][0]
                    [species],
                0
            );
        }
    }
    place.buildings[farm].herds[species] = 12;
    place.buildings[farm].method_levels[herding] = 0;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let plan = crate::status::herd_plan_with_locks(&rules, &place, &locks, true).unwrap();
    assert_eq!(plan.reserve[farm][species], 12);
    assert_eq!(
        crate::herd_wants_with_status(&rules, &place, &locks).unwrap()[farm][0][species],
        0
    );
}

#[test]
fn unsettled_estate_keeps_its_share_and_uses_the_right_herd_view() {
    let rules = crate::fixtures::herd_rules();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[cattle] = 22;
    place.pops[0].consumption.status = Some(Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(F::integer(10)), None],
    });
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    let mut book = crate::contracts::ContractBook::default();
    book.estates.insert(
        2,
        crate::contracts::EstateHold {
            pop: 2,
            place: place.id.clone(),
            owner_shares: BTreeMap::from([(u32::try_from(farm).unwrap(), 500)]),
            buildings: BTreeMap::from([(
                u32::try_from(farm).unwrap(),
                BTreeMap::from([(
                    crate::contracts::Resource::Herd(u32::try_from(cattle).unwrap()),
                    11,
                )]),
            )]),
            ..Default::default()
        },
    );
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
    assert_eq!(
        crate::status::owner_shares(&place, &book).unwrap()[farm][0],
        500
    );
    let physical = crate::status::herd_plan(&rules, &place, &book, None).unwrap();
    let unlocked = crate::status::herd_plan(&rules, &place, &book, Some(&locks)).unwrap();
    assert_eq!(physical.reserve[farm][cattle], 20);
    assert_eq!(unlocked.reserve[farm][cattle], 11);
    let cattle_good = rules
        .goods
        .iter()
        .position(|good| good.id == "cattle")
        .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let offers = |place: &crate::PlaceState| {
        let supply = locks.supply_view(place, &rules).unwrap();
        crate::building_market_sells_with_status(&rules, place, &supply, &prices, &locks).unwrap()
            [farm][cattle_good]
    };
    assert_eq!(offers(&place), 0);
    let market = crate::swap::PlaceMarketSnapshot::new(&rules, &place, None, &locks).unwrap();
    assert_eq!(market.place_totals().1[cattle_good], 0);
    place.buildings[farm].herds[cattle] = 40;
    assert_eq!(offers(&place), 9);
    let market = crate::swap::PlaceMarketSnapshot::new(&rules, &place, None, &locks).unwrap();
    assert_eq!(market.place_totals().1[cattle_good], 9);
    place.buildings[farm].herds[cattle] = 20;
    assert_eq!(
        crate::status::herd_plan(&rules, &place, &book, None)
            .unwrap()
            .reserve[farm][cattle],
        20
    );
}

fn assert_no_room_above_the_ordinary_line(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
) {
    let mut saturated = place.clone();
    for pop in &mut saturated.pops {
        pop.consumption.status.as_mut().unwrap().targets[0] = Some(F::integer(20));
    }
    let mut full_rules = rules.clone();
    full_rules.herd_standard_pm = 1000;
    let full = crate::status::herd_plan_with_locks(&full_rules, &saturated, locks, true).unwrap();
    assert!(plan_unmet(&full)[0][0]);
    assert!(
        !plan_room(&full)[0][0],
        "an ordinary line at its limit leaves no room for status"
    );
}

#[test]
fn funded_status_part_belongs_to_the_owner_that_raised_the_line() {
    use crate::budget::{Destination, Want};
    let mut rules = crate::fixtures::herd_rules();
    crate::tests::flatten_pasture(&mut rules);
    rules.herd_standard_pm = 720;
    let kind = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    rules.buildings[kind]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 25;
    let herding = rules.buildings[kind]
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    let job = rules.buildings[kind].methods[herding]
        .producer
        .clone()
        .unwrap();
    let species = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules.herd_species[species].head_per_herder = 13;
    let good = ck_economy::fixtures::good(&rules, "cattle");
    let mut place = crate::fixtures::place(&rules, 2);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    for owner in 0..2 {
        crate::swap_tests::own(&mut place, farm, owner, 1);
        place.buildings[farm].employment[owner]
            .jobs
            .insert(job.clone(), 1);
        place.buildings[farm].employment[owner].workers += 1;
        place.pops[owner].consumption.status = Some(Snapshot {
            status_pm: 0,
            wanted_pm: 900,
            culture: "ulaid".into(),
            components: Vec::new(),
            targets: [Some(F::integer(10)), None],
        });
    }
    place.buildings[farm].method_levels.fill(0);
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[species] = 14;
    let locks = crate::contracts::PlaceEstateLocks::default();
    let before = crate::status::herd_plan_with_locks(&rules, &place, &locks, true).unwrap();
    assert_eq!(plan_increments(&before)[farm][0][species], 0);
    assert!(!plan_room(&before)[0][0]);
    place.buildings[farm].method_levels[herding] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let after = crate::status::herd_plan_with_locks(&rules, &place, &locks, true).unwrap();
    assert!(plan_room(&after)[0][0]);
    assert_eq!(plan_increments(&after)[farm][0][species], 2);
    assert!(
        plan_unmet(&after)[0][0],
        "the owner who raised the line has an unfunded increment"
    );
    assert!(
        !plan_unmet(&after)[1][0],
        "the co-owner is already credited by the same line"
    );
    assert_no_room_above_the_ordinary_line(&rules, &place, &locks);
    let wants = crate::herd_wants_with_status(&rules, &place, &locks).unwrap();
    assert_eq!([wants[farm][0][species], wants[farm][1][species]], [4, 2]);
    let row = |units, funded| Want {
        tier: 2,
        units,
        value: units * 1000,
        funded,
        funded_value: funded * 1000,
        destination: Destination::Herd {
            building: farm,
            species,
            good,
        },
    };
    let (rows, _, _) = crate::status::funded_status_rows(
        &rules,
        &place,
        &locks,
        &[vec![row(4, 3)], vec![row(2, 2)]],
    )
    .unwrap();
    assert_eq!(
        rows,
        [crate::StatusOrder {
            pop: 0,
            building: farm,
            species,
            heads: 1
        }]
    );
}
