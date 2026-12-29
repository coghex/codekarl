//! CK-836: the wood that lies in a farm's store for the fires of its salt pan, and who may use it.

use super::recipes::{Case, stock};
use super::salt::{turf_rules, two_homes};
use super::*;
use crate::{Method, fuel::surplus::tests::flat_rules};
use ck_sim::exact_ratio::ExactRatio as Q;

fn method<'a>(rules: &'a Rules, kind: &str, id: &str) -> (usize, &'a Method) {
    let mut kinds = rules.buildings.iter();
    let methods = &kinds.find(|building| building.id == kind).unwrap().methods;
    let index = methods.iter().position(|method| method.id == id).unwrap();
    (index, &methods[index])
}

/// Put loads for the fires into the first building's store, with whatever lies there.
fn lay(rules: &Rules, place: &mut PlaceState, make: &mut MonthMake, loads: u64) {
    place.buildings[0].stock[good(rules, "hardwood")] += loads;
    make.firewood.put(0, loads).unwrap();
}

/// What a day of the homes of a place opens of hardwood, and what is left for the fires of the first building.
struct Evening {
    opened: u64,
    hearths: Vec<u128>,
    lying: u64,
}

/// Burn and work through a day without cold, on which each home of a hundred needs two loads.
fn evening(rules: &Rules, place: &mut PlaceState, make: &mut MonthMake) -> Evening {
    let wood = good(rules, "hardwood");
    let mut ledger = PlaceLedger::new(rules, place).unwrap();
    let mut households = Households::new(rules, place).unwrap();
    let day = (date(770, 3, 1, 0), 530_000, 0);
    let keeper = &mut consumption::no_keeper;
    let done = households.day(rules, place, make, &mut ledger, day, keeper);
    done.unwrap();
    Evening {
        opened: ledger.household_opened[wood],
        hearths: households.pops.iter().map(|home| home.hearth).collect(),
        lying: make.firewood.of(0, wood),
    }
}

#[test]
fn an_owner_with_nothing_else_opens_what_todays_fire_lacks() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let key = u32::try_from(wood).unwrap();
    let place = two_homes(&rules, &[&[("salt_boiling", 1)]]);
    // Both are cold, and the second has no share in the farm. The first opens the loose load and then one of twenty.
    let mut cold = place.clone();
    let mut make = MonthMake::new(&rules, &cold).unwrap();
    cold.buildings[0].stock[wood] = 1;
    lay(&rules, &mut cold, &mut make, 20);
    let ages = &mut cold.buildings[0].recipe_state.stock_spoilage;
    ages.set(key, 21_000);
    let day = evening(&rules, &mut cold, &mut make);
    assert_eq!((day.opened, day.lying), (2, 19));
    assert_eq!(cold.buildings[0].stock[wood], 19);
    let ages = &cold.buildings[0].recipe_state.stock_spoilage;
    assert_eq!(ages.get(key), 19_000);
    assert_eq!(cold.pops[1].stock[wood], 0);
    // With wood of its own for today and not for a month it opens none.
    let mut warm = place.clone();
    let mut make = MonthMake::new(&rules, &warm).unwrap();
    warm.pops[0].stock[wood] = 3;
    lay(&rules, &mut warm, &mut make, 20);
    let day = evening(&rules, &mut warm, &mut make);
    assert_eq!((day.opened, day.lying), (2, 20));
    assert_eq!(warm.pops[0].stock[wood], 1);
    // Whoever only works at the pan has no right to its wood.
    let mut hands = place.clone();
    hands.pops[1].kind = "labourer".into();
    let work = hands.buildings[0].employment[0].clone();
    hands.buildings[0].employment[1] = work.clone();
    hands.pops[1].employment[0] = work;
    hands.buildings[0].heir = Some(0);
    let shares = crate::owner_shares_readonly(&hands, 0).unwrap().0;
    assert!(shares[0] > 0 && shares[1] == 0);
    let mut make = MonthMake::new(&rules, &hands).unwrap();
    lay(&rules, &mut hands, &mut make, 20);
    assert_eq!(evening(&rules, &mut hands, &mut make).opened, 2);
    // Two owners have their halves, though each needs two loads.
    let mut halved = place;
    crate::swap_tests::own(&mut halved, 0, 0, 1);
    crate::swap_tests::own(&mut halved, 0, 1, 1);
    let mut make = MonthMake::new(&rules, &halved).unwrap();
    lay(&rules, &mut halved, &mut make, 2);
    let day = evening(&rules, &mut halved, &mut make);
    assert_eq!((day.opened, day.lying), (2, 0));
    assert_eq!(day.hearths, [0, 0]);
}

#[test]
fn a_home_that_finds_room_too_late_stays_cold_beside_the_lot() {
    let rules = turf_rules();
    let wood = good(&rules, "hardwood");
    let mut full = rules.clone();
    full.goods[wood].pop_limit_milli = 0;
    // A farm with room for the whole season's wood.
    let mut place = two_homes(&rules, &[&[("salt_boiling", 1), ("turf_cutting", 100)]]);
    place.pops[0].stock[wood] = 2000;
    place.buildings[1].stock[wood] = 1_000_000;
    let start = date(770, 10, 9, 12);
    let window = calendar::window(start).unwrap();
    let mut boilers = SaltContainers::new(&rules, &place, &window).unwrap();
    let mut make = MonthMake::new(&rules, &place).unwrap();
    let mut cut = |rules: &Rules, place: &mut PlaceState, make: &mut MonthMake, day| {
        let homes = HomeDay::new(rules, place, &land(1000), day, start).unwrap();
        let mut receipts = Receipts::new(rules, place)
            .covering_homes(homes)
            .beside(&make.firewood);
        let lot = (wood, 1000);
        receipts
            .route_cut(rules, place, &mut make.part, 1, lot, &mut boilers)
            .unwrap();
        let home = receipts.pop_other[1][wood];
        receipts.commit(rules, place, make).unwrap();
        home
    };
    // The season's wood comes while the second home is full.
    place.pops[1].stock[wood] = 100_000;
    assert_eq!(cut(&rules, &mut place, &mut make, date(769, 11, 14, 0)), 0);
    let lying = make.firewood.of(0, wood);
    assert_eq!(lying, 389);
    // At the next cut it has nothing left, and nobody has any room.
    place.pops[1].stock[wood] = 0;
    assert_eq!(cut(&full, &mut place, &mut make, date(769, 11, 15, 0)), 0);
    assert_eq!(make.firewood.of(0, wood), lying);
    // There is room now. The first home has two loads a day of its own.
    let day = evening(&rules, &mut place, &mut make);
    assert_eq!((day.opened, day.lying), (2, lying));
    assert_eq!(place.pops[1].stock[wood], 0);
    // What an owner takes for its hearth is not made good at the next cut.
    place.pops[0].stock[wood] = 0;
    place.buildings[0].stock[wood] = lying;
    let camp = std::mem::take(&mut place.buildings[1].stock[wood]);
    let day = evening(&rules, &mut place, &mut make);
    assert_eq!((day.opened, day.lying), (2, lying - 2));
    place.buildings[1].stock[wood] = camp;
    assert!(cut(&rules, &mut place, &mut make, date(769, 11, 16, 0)) > 0);
    assert_eq!(make.firewood.of(0, wood), lying - 2);
}

#[test]
fn a_season_of_firewood_ages_once_and_no_payday_or_repair_takes_it() {
    let rules = shipped();
    let wood = good(&rules, "hardwood");
    let key = u32::try_from(wood).unwrap();
    // The same wood without its purpose goes into the farm's repairs.
    let winter = |firewood: u64| {
        let levels = [("salt_boiling", 1), ("turf_cutting", 20)];
        let mut place = empty_fixture(&rules, farm(&rules, &levels, "bog"));
        let mut make = MonthMake::new(&rules, &place).unwrap();
        place.buildings[0].stock[wood] = 389;
        make.firewood.put(0, firewood).unwrap();
        let mut payday = Payday::new(&rules, &place);
        let mut ledger = PlaceLedger::new(&rules, &place).unwrap();
        let mut households = Households::new(&rules, &place).unwrap();
        let mut pantries = Pantries::default();
        let caps = caps::CapTable::default();
        let days = date(769, 11, 1, 0)..date(770, 5, 1, 0);
        let window = calendar::window(date(770, 10, 9, 12)).unwrap();
        for day in window.into_iter().filter(|day| days.contains(day)) {
            let (place, books) = (&mut place, &mut ledger);
            losses::spoil(&rules, place, &mut make, books, &mut pantries, &caps).unwrap();
            if day.day == 1 {
                let receipts = Receipts::new(&rules, place);
                let paid = payday.pay(&rules, place, day, &mut make, books, &receipts);
                paid.unwrap();
            }
            let mut draw = super::super::consumption::draw::DayDraw::new(
                &rules, place, &mut make, books, day.year,
            )
            .unwrap();
            households.upkeep.day(&mut draw, day.year).unwrap();
        }
        let farm = &place.buildings[0];
        let age = farm.recipe_state.stock_spoilage.get(key);
        let lying = make.firewood.of(0, wood);
        make.firewood.release(0);
        assert_eq!(make.firewood.lying(0), None);
        assert_eq!(make.kept[0][wood], 0);
        (farm.stock[wood], age, lying, ledger.upkeep_opened[wood])
    };
    // 389 loads lose 28 parts in a million a day, which is one load in 181 days, and the rest keep what they have aged.
    assert_eq!(winter(389), (388, 968_960, 388, 0));
    let (_, _, lying, repairs) = winter(0);
    assert_eq!(lying, 0);
    assert!(repairs > 0);
}

/// A farm that boils salt and cures fish, with a wright beside it. It holds `loads` of wood, all or none of them for the fires. The curer
/// has fish and salt.
fn case_of(rules: &Rules, loads: u64, fires: bool) -> Case {
    let farm = farm(rules, &[("salt_boiling", 1), ("fish_curing", 1)], "pasture");
    let mut place = empty_fixture(rules, farm);
    let mut wright = building_state(rules, "wright", 1, 1);
    wright.method_levels[0] = 1;
    sync_levels(rules, &mut wright);
    place.pops[0].employment.push(wright.employment[0].clone());
    place.buildings.push(wright);
    stock(
        rules,
        &mut place,
        0,
        &[("white_fish", 100), ("sea_salt", 100)],
    );
    // The home has its month of heat.
    place.pops[0].stock[good(rules, "hardwood")] = 100_000;
    stock(rules, &mut place, 0, &[("hardwood", loads)]);
    let mut case = Case::new(rules, place);
    if fires {
        case.make.firewood.put(0, loads).unwrap();
    }
    let homes = Households::new(rules, &case.place).unwrap();
    let day = date(770, 7, 1, 0);
    case.protection = protection_now(rules, &mut case.place, day, 0, &homes, &case.make).unwrap();
    case.protection.open_fresh_food(rules).unwrap();
    case
}

#[test]
fn a_pan_boils_and_packs_from_its_firewood_and_nobody_else_works_with_it() {
    let rules = shipped();
    let [wood, salt] = ["hardwood", "sea_salt"].map(|id| good(&rules, id));
    let work = |case: &mut Case, b: usize, kind: &str, id: &str, batches: u64| {
        let (index, method) = method(&rules, kind, id);
        let recipe = &method.recipes[0];
        case.setup_work(b, index, recipe, Q::from(batches));
        let done = case.day(&rules).execute(b, index, method, recipe);
        done.unwrap().batches
    };
    let hewing = rules.buildings.iter().find(|kind| kind.id == "wright");
    let hewing = hewing.unwrap().methods[0].id.clone();
    // Both would work with the same wood if it were for nobody.
    for (kind, id) in [("wright", hewing.as_str()), ("farm", "fish_curing")] {
        let mut case = case_of(&rules, 200, false);
        let building = usize::from(kind == "wright");
        assert!(work(&mut case, building, kind, id, 10) > Q::ZERO, "{id}");
    }
    let mut case = case_of(&rules, 10, true);
    assert_eq!(work(&mut case, 1, "wright", &hewing, 10), Q::ZERO);
    assert_eq!(work(&mut case, 0, "farm", "fish_curing", 10), Q::ZERO);
    assert_eq!(case.ledger.recipe_opened[wood], 0);
    // Forty pounds take 0.02 loads to hold them and 2.54 to boil them.
    let boiled = work(&mut case, 0, "farm", "salt_boiling", 40);
    assert_eq!(boiled, Q::from(40_u64));
    assert_eq!(case.ledger.gross_recipe[salt], 40);
    assert_eq!(case.ledger.recipe_opened[wood], 3);
    assert_eq!(case.make.firewood.of(0, wood), 7);
    assert_eq!(case.place.buildings[0].stock[wood], 7);
    // The rest of the third load is opened wood like any other, so the curer may take it now, and no whole load.
    let tail = case.pantries.free[&(0, wood)].total();
    assert_eq!(tail, Q::from(440_u64));
    assert!(work(&mut case, 0, "farm", "fish_curing", 1) > Q::ZERO);
    assert_eq!(case.ledger.recipe_opened[wood], 3);
    case.commit(&rules);
    case.finish(&rules);
    // Two loads are fuel and container by turns: 31.25 pounds, each of 0.064 loads.
    let mut case = case_of(&rules, 2, true);
    let boiled = work(&mut case, 0, "farm", "salt_boiling", 40);
    assert_eq!(boiled, Q::from_unsigned(125, 4));
    assert_eq!(case.make.firewood.of(0, wood), 0);
    assert_eq!(case.place.buildings[0].stock[wood], 0);
}

#[test]
fn firewood_sets_no_turf_free_for_the_pan() {
    let rules = turf_rules();
    let [peat, wood] = ["peat", "hardwood"].map(|id| good(&rules, id));
    let mut place = two_homes(&rules, &[&[("salt_boiling", 1)]]);
    // Thirty days of the home that owns the farm, which has nothing at home.
    place.buildings[0].stock[peat] = 60;
    place.pops[1].stock[wood] = 1000;
    let mut make = MonthMake::new(&rules, &place).unwrap();
    lay(&rules, &mut place, &mut make, 10);
    let homes = Households::new(&rules, &place).unwrap();
    let day = date(770, 8, 1, 0);
    let protection = protection_now(&rules, &mut place, day, 0, &homes, &make).unwrap();
    let open = |firewood| {
        let open = pans::open_to_pan(&rules, &place, &protection, firewood);
        [peat, wood].map(|good| open[&Holding::Building(0)][good])
    };
    assert_eq!(open(&make.firewood), [0, 0]);
    // Counted with the rest it would have.
    assert!(open(&super::super::firewood::Firewood::default())[0] > 0);
}
