//! CK-810: the barn keeps the food its owners count on, and one division of it serves the whole noon.

use std::collections::BTreeMap;

use super::*;
use crate::contracts::{ContractBook, EstateHold, PlaceEstateLocks, Resource};
use crate::fixtures::good;
use crate::swap::{BuildingParts, PlaceMarketSnapshot};
use crate::swap_tests::{account, add_building, own, storehouse};
use crate::trade_data::{Job, JobKind};

/// Rules where everybody eats eels alone, 100 kcal each and never bad.
pub(crate) fn eel_rules() -> (Rules, usize) {
    let mut rules = crate::fixtures::rules();
    let eels = good(&rules, "eels");
    rules.goods[eels].kcal = 100;
    rules.goods[eels].spoil_ppm = 0;
    let diet = BTreeMap::from([("eels".to_owned(), 1000)]);
    for profile in rules.diet_profiles.values_mut() {
        profile.clone_from(&diet);
    }
    (rules, eels)
}

/// A place whose homes have all they need of food in their opened stores.
pub(crate) fn eaters(rules: &Rules, food: usize, pops: usize) -> PlaceState {
    let mut place = crate::fixtures::place(rules, pops);
    for pop in 0..pops {
        place.pops[pop].kind = "peasant".into();
        lacks(rules, &mut place, pop, food, 0);
    }
    place
}

/// Opens so much food that a home still counts on exactly `kcal` more.
pub(crate) fn lacks(rules: &Rules, place: &mut PlaceState, pop: usize, food: usize, kcal: u64) {
    let (target, _) = food_targets::food_total(rules, place, pop).unwrap();
    place.pops[pop].consumption.pantry_kcal[food] = u64::try_from(target).unwrap() - kcal;
}

/// A farm with these owners by pop, holding `units` of a food.
pub(crate) fn farm(
    rules: &Rules,
    place: &mut PlaceState,
    owners: &[(usize, u64)],
    food: usize,
    units: u64,
) -> usize {
    let farm = add_building(rules, place, "farm", 100);
    for &(pop, people) in owners {
        own(place, farm, pop, people);
    }
    place.buildings[farm].stock[food] = units;
    farm
}

fn read(rules: &Rules, place: &PlaceState) -> PlaceFood {
    PlaceFood::now(rules, place, &place.prices_milli, None).unwrap()
}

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

/// An estate's hold on units in a building.
fn locked(place: &PlaceState, building: usize, food: usize, units: u64) -> PlaceEstateLocks {
    let hold = EstateHold {
        pop: place.pops[0].id,
        place: place.id.clone(),
        buildings: BTreeMap::from([(
            u32::try_from(building).unwrap(),
            BTreeMap::from([(Resource::Good(u32::try_from(food).unwrap()), units)]),
        )]),
        ..Default::default()
    };
    let mut book = ContractBook::default();
    book.estates.insert(7, hold);
    PlaceEstateLocks::snapshot(place, &book).unwrap()
}

#[test]
fn a_farm_keeps_what_its_owner_counts_on_and_offers_the_rest() {
    let (rules, eels) = eel_rules();
    let mut place = eaters(&rules, eels, 1);
    // Of 1,250 kcal, 50 are open. The two farms hold the 1,200 and 400 more.
    lacks(&rules, &mut place, 0, eels, 1_200);
    let farms = [6, 10].map(|units| farm(&rules, &mut place, &[(0, 1)], eels, units));
    let house = storehouse(&rules, &mut place);
    place.pops[0].stock[eels] = 2;
    account(&mut place, house, 0, eels, 3);

    let food = read(&rules, &place);
    assert_eq!(farms.map(|farm| food.spare(farm, 0, eels)), [1, 3]);
    assert_eq!(food.home(0).unwrap().targets[eels], 0);
    let parts = |place: &PlaceState| {
        BuildingParts::new_with(&rules, place, &place.prices_milli, 0).unwrap()
    };
    let spare = |place: &PlaceState| farms.map(|farm| parts(place).spare[farm][0][eels]);
    assert_eq!(spare(&place), [1, 3]);
    // The five at home and in the account are to spare too.
    let orders = crate::daily_market_orders(&rules, &place).unwrap();
    assert_eq!((orders.buy_units[eels], orders.sell_units[eels]), (0, 9));

    for (farm, units) in farms.into_iter().zip([6, 4]) {
        place.buildings[farm].stock[eels] = units;
    }
    assert_eq!(spare(&place), [0, 0]);
    assert_eq!(read(&rules, &place).home(0).unwrap().targets[eels], 2);
    let orders = crate::daily_market_orders(&rules, &place).unwrap();
    assert_eq!((orders.buy_units[eels], orders.sell_units[eels]), (0, 3));

    farm(&rules, &mut place, &[(0, 1)], eels, 0);
    assert_eq!(spare(&place), [0, 0]);
    assert_eq!(crate::daily_market_orders(&rules, &place).unwrap(), orders);
}

#[test]
fn each_home_counts_its_own_whole_units_and_no_others() {
    let (rules, eels) = eel_rules();
    // By the owners, what each still counts on and has at home: what it has to hold at home, and its spare in the farm.
    for (owners, lack, home, hold, spare) in [
        ([(0, 600), (1, 400)], [0, 40], [0, 1], [0, 1], [1, 0]),
        ([(0, 500), (1, 500)], [150, 150], [2, 2], [1, 2], [0, 0]),
    ] {
        let mut place = eaters(&rules, eels, 2);
        let farm = farm(&rules, &mut place, &owners, eels, 1);
        for pop in [0, 1] {
            lacks(&rules, &mut place, pop, eels, lack[pop]);
            place.pops[pop].stock[eels] = home[pop];
        }
        let food = read(&rules, &place);
        assert_eq!(
            [0, 1].map(|pop| food.home(pop).unwrap().targets[eels]),
            hold
        );
        assert_eq!([0, 1].map(|pop| food.spare(farm, pop, eels)), spare);
    }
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
    let before = PlaceMarketSnapshot::new(&rules, &place, None, &locks).unwrap();
    assert_eq!(
        [0, 1].map(|pop| before.food().spare(farm, pop, eels)),
        [1, 3]
    );

    for _ in 0..2 {
        job(&rules, &mut place, 1, eels, 3);
    }
    let mut store = FoodStore::plain(&rules, &place, &locks, &prices).unwrap();
    crate::trade::stock::take_waiting_with_locks(&rules, &mut place, &prices, &locks, &mut store)
        .unwrap();
    let loaded: Vec<u64> = place.trade.jobs.iter().map(|job| job.stock[eels]).collect();
    assert_eq!(loaded, [3, 0]);
    assert_eq!(place.buildings[farm].stock[eels], 9);
    assert_eq!([0, 1].map(|pop| store.lots.of(farm, pop, eels)), [6, 1]);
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
    place
        .market
        .snapshot(&about, &vec![true; rules.goods.len()], &prices, 365)
        .unwrap();
    let present = place.market.day_presence(rules.goods.len()).unwrap();
    let taste = TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: None,
    };
    let look = PlaceMarketSnapshot::new(&rules, &place, Some(&taste), &locks).unwrap();
    let lots = FoodLots::divide(&rules, &place, &prices).unwrap();
    assert!(look.food().spare(shared, 0, eels) < lots.of(shared, 0, eels));
    assert_eq!(look.food().spare(shared, 1, eels), lots.of(shared, 1, eels));

    let sells = crate::building_market_sells(&rules, &place, &prices).unwrap();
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
        .map(|species| crate::trade_data::in_harness(&place, species))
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
        let mut store = FoodStore::now(&rules, &place, &locks, &prices, &cultures, None).unwrap();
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
        .map(|species| crate::trade_data::in_harness(&place, species))
        .collect();
    // The beef may lie in the home's store, or in its accounts in two storehouses (CK-831).
    let houses = [0, 1].map(|_| storehouse(&rules, &mut place));
    let owners = vec![vec![1000]; place.buildings.len()];
    let sells = crate::building_market_sells(&rules, &place, &prices).unwrap();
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
        let mut store = FoodStore::plain(&rules, &place, &locks, &prices).unwrap();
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

#[test]
fn ck894_each_owner_of_a_farm_keeps_its_own_grain_there_and_no_bushel_counts_twice() {
    let mut rules = crate::fixtures::rules();
    let oats = good(&rules, "oats");
    crate::food_plan::tests::mark(&mut rules.goods[oats]);
    let eels_only = BTreeMap::from([("eels".to_owned(), 1000)]);
    for diet in rules.diet_profiles.values_mut() {
        diet.clone_from(&eels_only);
    }
    let rules = rules.clone();
    let mut place = crate::fixtures::place(&rules, 2);
    crate::swap_tests::small(&mut place, 1);
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
    }
    let farm = farm(&rules, &mut place, &[(0, 600), (1, 400)], oats, 1_000);
    place.pops[0].stock[oats] = 3;
    let burn = crate::food_energy::household_burn(&rules, &place, 0).unwrap();
    let date = place.now.date().unwrap();
    let (days, _) = crate::food_energy::harvest_month_end(&rules, date).unwrap();
    let bushels = (u128::from(burn.total / 2) * u128::from(days)).div_ceil(40_600);
    assert!(bushels > 3);

    let locks = locked(&place, farm, oats, 200);
    for (locks, shares) in [
        (PlaceEstateLocks::default(), [600, 400]),
        (locks, [480, 320]),
    ] {
        let view = locks.supply_view(&place, &rules).unwrap();
        let food = read(&rules, &view);
        for (pop, share) in shares.into_iter().enumerate() {
            let grain = crate::food_plan::kept_at(&rules, &place, pop, &locks).unwrap();
            let at_farm = grain.at(GrainPlace::Share(farm), oats);
            // What it offers in the farm is what its plan calls free, and what it keeps is enough for all its days.
            assert_eq!(food.spare(farm, pop, oats), share - at_farm);
            let kept = grain.of(oats, false);
            assert!(u128::from(kept) >= bushels);
            // All that the barn loses by then may fall on it, and no more. The home with the larger share leaves enough there for the other one
            // to find its own at the next division (CK-895).
            let lost = 1_000 * u128::from(rules.goods[oats].spoil_ppm) * u128::from(days);
            let most = bushels + lost.div_ceil(1_000_000) + 3;
            let most = if pop == 0 {
                (most * 6).div_ceil(4)
            } else {
                most
            };
            assert!(u128::from(kept) <= most, "{kept}");
            let own = grain.of(oats, true);
            assert_eq!(food.home(pop).unwrap().targets[oats], u128::from(own));
        }
    }
}
