//! CK-810: the barn keeps the food its owners count on, and one division of it serves the whole noon.

use std::collections::BTreeMap;

use ck_economy::internal::testing::lot_of;
use ck_economy::internal::trade::trade_data::in_harness;
use ck_economy_consumption::internal::testing::divide_lots;
use ck_economy_market::internal::testing::market_snapshot;

use crate::contracts::PlaceEstateLocks;
use crate::fixtures::food_lots::{eel_rules, farm, locked};
use crate::fixtures::{account, good, storehouse};
use crate::trade_data::{Job, JobKind};
use crate::{PlaceState, Rules, TasteSnapshot};
use ck_economy_consumption::fixtures::food_lots::{eaters, lacks, read};

/// A pop's job that lacks so much of a food.
fn job(rules: &Rules, place: &mut PlaceState, pop: usize, food: usize, units: u64) {
    let mut need_goods = vec![0; rules.goods.len()];
    need_goods[food] = units;
    place.trade.jobs.push(Job {
        number: place.trade.jobs.len() as u64 + 1,
        pop: u32::try_from(pop).unwrap(),
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::new(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
}

/// Ten free units of a farm that two homes own 60 to 40, which count on five and on one of them, and two more in an estate.
fn shared_farm(rules: &Rules, eels: usize) -> (PlaceState, usize, PlaceEstateLocks) {
    let mut place = eaters(rules, eels, 2);
    let farm = farm(rules, &mut place, &[(0, 600), (1, 400)], eels, 12);
    lacks(rules, &mut place, 0, eels, 500);
    lacks(rules, &mut place, 1, eels, 100);
    let locks = locked(&place, farm, eels, 2);
    (place, farm, locks)
}

#[test]
fn two_waiting_jobs_of_an_owner_load_its_own_spare_once() {
    let (rules, eels) = eel_rules();
    let (mut place, farm, locks) = shared_farm(&rules, eels);
    let prices = place.prices_milli.clone();
    let before = market_snapshot(&rules, &place, None, &locks).unwrap();
    assert_eq!(
        [0, 1].map(|pop| before.food().spare(farm, pop, eels)),
        [1, 3]
    );

    for _ in 0..2 {
        job(&rules, &mut place, 1, eels, 3);
    }
    let mut store = ck_economy_consumption::internal::food_lots::FoodStore::plain(
        &rules, &place, &locks, &prices,
    )
    .unwrap();
    crate::trade::take_waiting_with_locks(&rules, &mut place, &prices, &locks, &mut store).unwrap();
    let loaded: Vec<u64> = place.trade.jobs.iter().map(|job| job.stock[eels]).collect();
    assert_eq!(loaded, [3, 0]);
    assert_eq!(place.buildings[farm].stock[eels], 9);
    assert_eq!(
        [0, 1].map(|pop| lot_of(&store.lots, farm, pop, eels)),
        [6, 1]
    );
    // Only the first owner has one left to part with, and the second's last unit is not divided afresh.
    let view = locks.supply_view(&place, &rules).unwrap();
    let spare = |pop| store.spare_of(&rules, &view, pop).unwrap()[farm][eels];
    assert_eq!([0, 1].map(spare), [1, 0]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One place is read by the look, the preview and the load."
)]
fn a_look_a_preview_and_a_load_give_an_owner_the_same() {
    let (mut rules, eels) = eel_rules();
    // The second home's culture has never had eels, and none are about to try, so nothing in the farm is its food.
    let unknown = crate::culture_goods::CultureGood {
        known: false,
        factor_pm: 1000,
        used_year: 0,
        wanted_year: 0,
        arrival: None,
        comparison: None,
        skipped_year: None,
    };
    let known = crate::culture_goods::CultureGood {
        known: true,
        ..unknown.clone()
    };
    let oats = good(&rules, "oats");
    let diet = BTreeMap::from([("eels".to_owned(), 500), ("oats".to_owned(), 500)]);
    rules.diet_profiles.insert("peasant".into(), diet);
    let mut place = eaters(&rules, eels, 3);
    for pop in &mut place.pops {
        pop.consumption.pantry_kcal[eels] = 0;
    }
    place.pops[1].culture = "norse".into();
    let mut tastes = vec![known; rules.goods.len()];
    let cultures = BTreeMap::from([("gaelic".to_owned(), tastes.clone()), {
        tastes[eels] = unknown;
        ("norse".to_owned(), tastes)
    }]);
    let shared = farm(&rules, &mut place, &[(0, 600), (1, 400)], eels, 100_000_000);
    place.buildings[shared].stock[oats] = 1_000;
    // A stocked ruin, a storehouse its owner serves, a farm nobody owns, and one whose owner has nobody left at home.
    let ruin = farm(&rules, &mut place, &[], eels, 500);
    place.buildings[ruin].condition.ruins_only = true;
    place.buildings[ruin].condition.ruin_owners = BTreeMap::from([(0, 300), (1, 700)]);
    let house = storehouse(&rules, &mut place);
    account(&mut place, house, 1, eels, 7);
    place.buildings[house].stock[eels] += 300;
    let accounts = place.buildings[house].storehouse_accounts.as_mut().unwrap();
    accounts.communal[eels] = 300;
    farm(&rules, &mut place, &[], eels, 90);
    farm(&rules, &mut place, &[(2, 100)], eels, 40);
    crate::swap_tests::leave_nobody(&mut place, 2);

    let locks = PlaceEstateLocks::default();
    let prices = place.prices_milli.clone();
    let mut about = vec![true; rules.goods.len()];
    about[eels] = false;
    ck_economy_market::internal::good_market::snapshot(
        &mut place.market,
        &about,
        &vec![true; rules.goods.len()],
        &prices,
        365,
    )
    .unwrap();
    let present = place.market.day_presence(rules.goods.len()).unwrap();
    let taste = TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: None,
    };
    let look = market_snapshot(&rules, &place, Some(&taste), &locks).unwrap();
    let lots = divide_lots(&rules, &place, &prices).unwrap();
    assert!(look.food().spare(shared, 0, eels) < lot_of(&lots, shared, 0, eels));
    assert_eq!(
        look.food().spare(shared, 1, eels),
        lot_of(&lots, shared, 1, eels)
    );

    let sells =
        ck_economy_consumption::internal::trade::building_market_sells(&rules, &place, &prices)
            .unwrap();
    let owners: Vec<Vec<u64>> = crate::ownership_shares::owner_shares_readonly_all(&place)
        .unwrap()
        .into_iter()
        .map(|(shares, _)| shares)
        .collect();
    let herds: Vec<Vec<u64>> = place
        .buildings
        .iter()
        .map(|item| item.herds.clone())
        .collect();
    let harness: Vec<Vec<u64>> = (0..rules.herd_species.len())
        .map(|species| in_harness(&place, species))
        .collect();
    let mut want = vec![0; rules.goods.len()];
    want[eels] = u64::MAX / 4;
    let none = vec![0; rules.herd_species.len()];
    for pop in 0..3 {
        let own = crate::pop_market_holding(&place, pop, eels).unwrap();
        let spare: u64 = (0..place.buildings.len())
            .map(|building| look.food().spare(building, pop, eels))
            .sum();
        let preview = crate::trade::preview_take_for_vehicle(
            &rules,
            &place,
            &place,
            &prices,
            pop,
            &want,
            &none,
            &locks,
            &sells,
            &owners,
            &herds,
            &harness,
            look.food(),
            Some(&taste),
        )
        .unwrap();
        let mut store = ck_economy_consumption::internal::food_lots::FoodStore::now(
            &rules, &place, &locks, &prices, &cultures, None,
        )
        .unwrap();
        let taken = crate::trade::take(
            &rules,
            &mut place.clone(),
            &prices,
            pop,
            &want,
            &none,
            &locks,
            &vec![0; rules.goods.len()],
            &mut crate::spoilage::Ages::default(),
            true,
            &mut store,
        )
        .unwrap();
        assert_eq!(preview.0, taken.goods, "home {pop}");
        assert_eq!(u128::from(taken.goods[eels]), own + u128::from(spare));
    }
}

/// Beef is the cheaper of two meats and fills the home's need from its own store, so the one unit of pork in the barn is to spare. A
/// job that takes a unit of beef leaves the home counting on the pork: neither the look nor the load may have it.
#[test]
fn a_job_that_takes_the_homes_beef_leaves_the_pork_in_the_barn() {
    let (mut rules, _) = eel_rules();
    let (beef, pork) = (good(&rules, "beef"), good(&rules, "pork"));
    for meat in [beef, pork] {
        rules.goods[meat].kcal = 100;
        rules.goods[meat].spoil_ppm = 0;
    }
    let diet = BTreeMap::from([("meat".to_owned(), 1000)]);
    rules.diet_profiles.insert("peasant".into(), diet);
    let mut place = eaters(&rules, beef, 1);
    lacks(&rules, &mut place, 0, beef, 300);
    (place.prices_milli[beef], place.prices_milli[pork]) = (1_000, 2_000);
    place.pops[0].stock[beef] = 3;
    let barn = farm(&rules, &mut place, &[(0, 1)], pork, 1);
    let locks = PlaceEstateLocks::default();
    let prices = place.prices_milli.clone();
    let none = vec![0; rules.herd_species.len()];
    let harness: Vec<Vec<u64>> = (0..none.len())
        .map(|species| in_harness(&place, species))
        .collect();
    // The beef may lie in the home's store, or in its accounts in two storehouses (CK-831).
    let houses = [0, 1].map(|_| storehouse(&rules, &mut place));
    let owners = vec![vec![1000]; place.buildings.len()];
    let sells =
        ck_economy_consumption::internal::trade::building_market_sells(&rules, &place, &prices)
            .unwrap();
    let herds: Vec<Vec<u64>> = place
        .buildings
        .iter()
        .map(|item| item.herds.clone())
        .collect();
    let without_beef = place.clone();
    let lies = [[3, 0, 0], [0, 0, 3], [1, 1, 1]];
    let wants = [([0, 1], [0, 1]), ([1, 1], [1, 0]), ([3, 1], [3, 0])];
    for ([own, first, second], (wanted, had)) in lies
        .into_iter()
        .flat_map(|lie| wants.map(|want| (lie, want)))
    {
        let mut place = without_beef.clone();
        place.pops[0].stock[beef] = own;
        for (house, units) in houses.into_iter().zip([first, second]) {
            account(&mut place, house, 0, beef, units);
        }
        let food = read(&rules, &place);
        assert_eq!(food.spare(barn, 0, pork), 1);
        let mut want = vec![0; rules.goods.len()];
        (want[beef], want[pork]) = (wanted[0], wanted[1]);
        let (preview, _) = crate::trade::preview_take_for_vehicle(
            &rules, &place, &place, &prices, 0, &want, &none, &locks, &sells, &owners, &herds,
            &harness, &food, None,
        )
        .unwrap();
        let mut store = ck_economy_consumption::internal::food_lots::FoodStore::plain(
            &rules, &place, &locks, &prices,
        )
        .unwrap();
        let taken = crate::trade::take(
            &rules,
            &mut place.clone(),
            &prices,
            0,
            &want,
            &none,
            &locks,
            &vec![0; rules.goods.len()],
            &mut crate::spoilage::Ages::default(),
            true,
            &mut store,
        )
        .unwrap();
        assert_eq!([preview[beef], preview[pork]], had);
        assert_eq!(preview, taken.goods);
    }
}
