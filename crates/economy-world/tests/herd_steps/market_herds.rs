//! What the market reads of herds and of the part that an estate holds.

use ck_economy::contracts::{ContractBook, EstateHold, PlaceEstateLocks, Resource};
use ck_economy::fractions::Fraction as F;
use ck_economy::{EconomyState, PlaceState};
use ck_economy_consumption::fixtures::{settle_the_rest, spare};
use ck_economy_consumption::internal::market::building_market_sells_with_status;
use ck_economy_herds_upkeep::internal::market::herd_wants_with_status;
use ck_economy_herds_upkeep::internal::market::status::herd_plan_with_locks;
use ck_economy_herds_upkeep::internal::market_tests::status::owner_shares;
use ck_economy_herds_upkeep::status::{Snapshot, herd_plan};
use ck_economy_market::internal::testing::{market_snapshot, update_daily_prices};
use ck_economy_world::fixtures;
use ck_economy_world::fixtures::{add_building, flatten_pasture, herd_rules, own, sync_levels};
use ck_sim::{Canonical, Reader};
use std::collections::BTreeMap;

#[test]
fn live_market_reads_follow_the_herd_and_survive_reload() {
    let mut rules = herd_rules();
    flatten_pasture(&mut rules);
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
    let mut place = fixtures::place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, farm, 0, 1);
    place.buildings[farm].employment[0].jobs.insert(job, 1);
    place.buildings[farm].method_levels.fill(0);
    place.buildings[farm].method_levels[herding] = 1;
    sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.pops[0].consumption.status = Some(Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(F::integer(20)), None],
    });
    settle_the_rest(&rules, &mut place, &["oats"]);
    spare(&rules, &mut place, 0, "oats", 100_000);
    let locks = PlaceEstateLocks::default();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    for (heads, wanted, offered) in [(14, 6, 0), (18, 2, 0), (20, 0, 0), (21, 0, 1)] {
        place.buildings[farm].herds[species] = heads;
        let mut price_state = fixtures::world(vec![place.clone()]);
        update_daily_prices(&rules, &mut price_state).unwrap();
        assert_eq!(
            price_state.places[0]
                .last_market_orders
                .as_ref()
                .unwrap()
                .buy_units[good],
            u128::from(wanted)
        );
        for _read in 0..2 {
            let wants = herd_wants_with_status(&rules, &place, &locks).unwrap();
            assert_eq!(wants[farm][0][species], wanted, "heads={heads}");
            let supply = locks.supply_view(&place, &rules).unwrap();
            let sells = building_market_sells_with_status(&rules, &place, &supply, &prices, &locks)
                .unwrap();
            assert_eq!(sells[farm][good], offered, "heads={heads}");
            let snapshot = market_snapshot(&rules, &place, None, &locks).unwrap();
            assert_eq!(snapshot.place_totals().1[good], offered);
        }
        if heads == 20 {
            let world = fixtures::world(vec![place.clone()]);
            let mut bytes = Vec::new();
            world.encode(&mut bytes).unwrap();
            let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
            assert_eq!(
                herd_wants_with_status(&rules, &loaded.places[0], &locks).unwrap()[farm][0]
                    [species],
                0
            );
        }
    }
    place.buildings[farm].herds[species] = 12;
    place.buildings[farm].method_levels[herding] = 0;
    sync_levels(&rules, &mut place.buildings[farm]);
    let plan = herd_plan_with_locks(&rules, &place, &locks, true).unwrap();
    assert_eq!(plan.reserve[farm][species], 12);
    assert_eq!(
        herd_wants_with_status(&rules, &place, &locks).unwrap()[farm][0][species],
        0
    );
}

#[test]
fn unsettled_estate_keeps_its_share_and_uses_the_right_herd_view() {
    let rules = herd_rules();
    let mut place = fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    let farm = add_building(&rules, &mut place, "farm", 2);
    own(&mut place, farm, 0, 1);
    own(&mut place, farm, 1, 1);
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
    let mut book = ContractBook::default();
    book.estates.insert(
        2,
        EstateHold {
            pop: 2,
            place: place.id.clone(),
            owner_shares: BTreeMap::from([(u32::try_from(farm).unwrap(), 500)]),
            buildings: BTreeMap::from([(
                u32::try_from(farm).unwrap(),
                BTreeMap::from([(Resource::Herd(u32::try_from(cattle).unwrap()), 11)]),
            )]),
            ..Default::default()
        },
    );
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    assert_eq!(owner_shares(&place, &book).unwrap()[farm][0], 500);
    let physical = herd_plan(&rules, &place, &book, None).unwrap();
    let unlocked = herd_plan(&rules, &place, &book, Some(&locks)).unwrap();
    assert_eq!(physical.reserve[farm][cattle], 20);
    assert_eq!(unlocked.reserve[farm][cattle], 11);
    let cattle_good = rules
        .goods
        .iter()
        .position(|good| good.id == "cattle")
        .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let offers = |place: &PlaceState| {
        let supply = locks.supply_view(place, &rules).unwrap();
        building_market_sells_with_status(&rules, place, &supply, &prices, &locks).unwrap()[farm]
            [cattle_good]
    };
    assert_eq!(offers(&place), 0);
    let market = market_snapshot(&rules, &place, None, &locks).unwrap();
    assert_eq!(market.place_totals().1[cattle_good], 0);
    place.buildings[farm].herds[cattle] = 40;
    assert_eq!(offers(&place), 9);
    let market = market_snapshot(&rules, &place, None, &locks).unwrap();
    assert_eq!(market.place_totals().1[cattle_good], 9);
    place.buildings[farm].herds[cattle] = 20;
    assert_eq!(
        herd_plan(&rules, &place, &book, None).unwrap().reserve[farm][cattle],
        20
    );
}
