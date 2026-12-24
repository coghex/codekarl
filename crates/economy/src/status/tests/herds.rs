//! Herd reserve, ownership and funded status orders.

use super::{BTreeMap, Canonical, F, Reader, Snapshot, place_targets};

#[test]
fn live_reserve_tracks_current_heads_and_uses_owner_target() {
    let mut rules = crate::fixtures::herd_rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let kind = rules
        .buildings
        .iter()
        .position(|entry| entry.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|entry| entry.herding.as_deref() == Some("cattle"))
        .unwrap();
    let species = rules
        .herd_species
        .iter()
        .position(|entry| entry.animal == "cattle")
        .unwrap();
    rules.herd_species[species].head_per_herder = 10;
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.pops[0].consumption.status = Some(Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(F::integer(10)), None],
    });
    for (heads, expected) in [(8, 8), (10, 10), (11, 10)] {
        place.buildings[farm].herds[species] = heads;
        let plan = super::herd_plan(
            &rules,
            &place,
            &crate::contracts::ContractBook::default(),
            None,
        )
        .unwrap();
        assert_eq!(plan.reserve[farm][species], expected);
    }
}

#[test]
fn one_herd_orders_only_its_remaining_gap_and_protects_live_heads() {
    let targets = [Some(F::integer(20))];
    let shares = [vec![1000]];
    for (heads, ordinary, limit, line, order, reserve) in [
        (14, 17, 25, 20, 6, 14),
        (18, 17, 25, 20, 2, 18),
        (20, 17, 25, 20, 0, 20),
        (21, 17, 25, 21, 0, 20),
        (12, 12, 12, 12, 0, 12),
    ] {
        let base = heads.max(ordinary);
        let (lines, additions) =
            place_targets(&targets, &shares, &[base], &[limit.max(base)]).unwrap();
        assert_eq!(lines[0], line);
        assert_eq!(base - heads + additions[0][0], order);
        let (held, _) = place_targets(&targets, &shares, &[0], &[heads]).unwrap();
        assert_eq!(held[0], reserve);
    }
}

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
    crate::fixtures::settle_the_rest(&rules, &mut place, &["oats"]);
    crate::fixtures::spare(&rules, &mut place, 0, "oats", 100_000);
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
    let plan = super::herd_plan_with_locks(&rules, &place, &locks, true).unwrap();
    assert_eq!(plan.reserve[farm][species], 12);
    assert_eq!(
        crate::herd_wants_with_status(&rules, &place, &locks).unwrap()[farm][0][species],
        0
    );
}

#[test]
fn shared_herd_unequal_gap_is_charged_to_the_owner_who_raises_it() {
    let shares = [vec![250, 750]];
    let targets = [Some(F::integer(4)), Some(F::ratio(27, 4))];
    let (line, increments) = place_targets(&targets, &shares, &[11], &[16]).unwrap();
    assert_eq!(line, [16]);
    assert_eq!(increments, [vec![5, 0]]);
    let (line, increments) = place_targets(&targets, &shares, &[12], &[16]).unwrap();
    assert_eq!(line, [16]);
    assert_eq!(increments, [vec![4, 0]]);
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
    assert_eq!(super::owner_shares(&place, &book).unwrap()[farm][0], 500);
    let physical = super::herd_plan(&rules, &place, &book, None).unwrap();
    let unlocked = super::herd_plan(&rules, &place, &book, Some(&locks)).unwrap();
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
        super::herd_plan(&rules, &place, &book, None)
            .unwrap()
            .reserve[farm][cattle],
        20
    );
}

#[test]
fn estate_settlement_rebuilds_the_reserve_after_full_or_partial_collection() {
    use crate::contracts::{
        Contract, ContractBook, Direction, OrderedBundle, Period, Resource, Schedule,
    };
    let mut rules = crate::fixtures::herd_rules();
    crate::tests::flatten_pasture(&mut rules);
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].head_per_herder = 25;
    let farm_kind = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    rules.buildings[farm_kind]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 25;
    let mut source = crate::fixtures::place(&rules, 2);
    source.id = "estate".into();
    source.pops[0].id = 1;
    source.pops[1].id = 2;
    let farm = crate::swap_tests::cattle_farm(&rules, &mut source, 22, &[(0, 1), (1, 1)]);
    source.pops[0].consumption.status = Some(Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(F::integer(10)), None],
    });
    let mut book = ContractBook::default();
    book.capture_estate(&source, 1).unwrap();
    source.pops[1].workers = 0;
    source.pops[1].dependents = 0;
    source.buildings[farm].herds[cattle] = 20; // two live morning commitments
    let mut destination = crate::fixtures::place(&rules, 1);
    destination.id = "creditor".into();
    destination.pops[0].id = 3;
    let creditor = crate::swap_tests::cattle_farm(&rules, &mut destination, 0, &[(0, 1)]);
    let world = crate::fixtures::world(vec![source, destination]);
    for paid in [11, 4] {
        let mut state = world.clone();
        let mut held = book.clone();
        let due = Resource::Herd(u32::try_from(cattle).unwrap());
        held.insert(Contract {
            kind: "loan".into(),
            parties: [2, 3],
            start: 0,
            number: 0,
            schedule: Schedule::new(
                ck_sim::Date {
                    year: 768,
                    month: 1,
                    day: 1,
                    hour: 0,
                },
                Period::Monthly,
                Some(12),
            )
            .unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                term: OrderedBundle::default(),
                final_payment: BTreeMap::from([(due, paid)]).into(),
                principal: OrderedBundle::default(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap();
        crate::contracts::settle_held_contracts(&rules, &mut state, &mut held, 0).unwrap();
        crate::contracts::release_settled_estates(&rules, &mut state, &mut held).unwrap();
        assert_eq!(state.places[0].buildings[farm].herds[cattle], 20 - paid);
        assert_eq!(state.places[1].buildings[creditor].herds[cattle], paid);
        let plan = super::herd_plan(&rules, &state.places[0], &held, None).unwrap();
        assert_eq!(plan.reserve[farm][cattle], if paid == 11 { 9 } else { 10 });
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        let locks = crate::contracts::PlaceEstateLocks::default();
        let supply = locks.supply_view(&state.places[0], &rules).unwrap();
        let cattle_good = rules.goods.iter().position(|g| g.id == "cattle").unwrap();
        let sells = crate::building_market_sells_with_status(
            &rules,
            &state.places[0],
            &supply,
            &prices,
            &locks,
        )
        .unwrap();
        assert_eq!(sells[farm][cattle_good], 0);
    }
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
    let full = super::herd_plan_with_locks(&full_rules, &saturated, locks, true).unwrap();
    assert!(full.unmet[0][0]);
    assert!(
        !full.room[0][0],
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
    let good = rules
        .goods
        .iter()
        .position(|item| item.id == "cattle")
        .unwrap();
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
    let before = super::herd_plan_with_locks(&rules, &place, &locks, true).unwrap();
    assert_eq!(before.increments[farm][0][species], 0);
    assert!(!before.room[0][0]);
    place.buildings[farm].method_levels[herding] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let after = super::herd_plan_with_locks(&rules, &place, &locks, true).unwrap();
    assert!(after.room[0][0]);
    assert_eq!(after.increments[farm][0][species], 2);
    assert!(
        after.unmet[0][0],
        "the owner who raised the line has an unfunded increment"
    );
    assert!(
        !after.unmet[1][0],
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
    let (rows, _, _) =
        super::funded_status_rows(&rules, &place, &locks, &[vec![row(4, 3)], vec![row(2, 2)]])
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

#[test]
fn shared_lines_charge_only_the_raising_owner_and_reserve_both() {
    let targets = [Some(F::integer(10)), Some(F::integer(15))];
    let shares = vec![vec![500, 500]];
    let (lines, raises) = place_targets(&targets, &shares, &[21], &[30]).unwrap();
    assert_eq!(lines, [30]);
    assert_eq!(raises, [vec![0, 9]]);
    let (reserved, _) = place_targets(&targets, &shares, &[0], &[30]).unwrap();
    assert_eq!(reserved, [30]);
}

#[test]
fn shared_purchase_is_an_increment_not_an_even_split() {
    let targets = [Some(F::integer(10)), Some(F::integer(10))];
    let (lines, raises) = place_targets(&targets, &[vec![500, 500]], &[18], &[25]).unwrap();
    assert_eq!(lines, [20]);
    assert_eq!(raises, [vec![2, 0]]);
}
