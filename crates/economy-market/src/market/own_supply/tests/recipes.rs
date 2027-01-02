//! CK-782: owners supply every building of theirs that works with goods, once their homes have what they need.

use super::*;
use crate::BuildingForm;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::settle_the_rest;

/// A building of a household with one level of one method, and nothing in store.
pub(super) fn maker(
    rules: &Rules,
    place: &mut PlaceState,
    kind: &str,
    method: &str,
    pop: usize,
) -> usize {
    let building = owned(rules, place, kind, 100, pop);
    let definition = rules.buildings.iter().find(|item| item.id == kind).unwrap();
    let state = &mut place.buildings[building];
    state.method_levels = definition
        .methods
        .iter()
        .map(|item| u32::from(item.id == method))
        .collect();
    crate::tests::sync_levels(rules, state);
    assert_eq!(state.level_records.len(), 1, "{method}");
    building
}

/// What a building's repairs and month still take of a good that its owners bring.
fn room(rules: &Rules, place: &PlaceState, building: usize, good: usize) -> u64 {
    let mut view = place.clone();
    let prices = &place.prices_milli;
    let plan = crate::building_plan(rules, place, &mut view, building, prices);
    let wants = plan.unwrap().unwrap().wants;
    let limits =
        Limits::for_own_supply(rules, place, &view, building, prices, &wants, true).unwrap();
    limits.room(good).unwrap()
}

/// Stocks a building so that its month lacks exactly `units` of a good.
pub(super) fn short_by(
    rules: &Rules,
    place: &mut PlaceState,
    building: usize,
    good: usize,
    units: u64,
) {
    place.buildings[building].stock[good] = 0;
    place.buildings[building].stock[good] = room(rules, place, building, good) - units;
    assert_eq!(room(rules, place, building, good), units);
}

/// A household's camp that lacks nothing for its repairs, so that all wood it is given besides is to spare.
fn full_camp(rules: &Rules, place: &mut PlaceState) -> usize {
    let camp = owned(rules, place, "lumber_camp", 10, PEASANT);
    fill(rules, place, camp);
    camp
}

pub(super) fn held(place: &PlaceState, building: usize, good: usize) -> u64 {
    place.buildings[building].stock[good]
}

/// The place in the year the pans are first lit, its first household warm and fed.
fn place_of(rules: &Rules, pops: usize) -> PlaceState {
    let mut place = crate::fixtures::place(rules, pops);
    place.supply_year = 769;
    settle_the_rest(rules, &mut place, &[]);
    place
}

/// Makes the household a home of forty.
fn forty(rules: &Rules, place: &mut PlaceState) {
    let pop = &mut place.pops[PEASANT];
    (pop.workers, pop.dependents) = (24, 16);
    pop.cells = crate::population::Population::opening(24, 16, false);
    settle_the_rest(rules, place, &[]);
}

#[test]
fn spare_firewood_fills_a_pan_though_brushwood_and_turf_are_cheaper() {
    let mut rules = crate::fixtures::rules();
    let [wood, brush, turf, tallow] =
        ["hardwood", "brushwood", "peat", "tallow"].map(|id| good(&rules, id));
    rules.goods[brush].supplies.insert("fuel".into(), 250);
    let mut place = place_of(&rules, 1);
    let camp = owned(&rules, &mut place, "lumber_camp", 10, PEASANT);
    let pan = maker(&rules, &mut place, "farm", "salt_boiling", PEASANT);
    place.buildings[pan].form = BuildingForm::Drystone;
    place.buildings[camp].stock[wood] = 500;
    // The plan names wood only for the containers of the year.
    assert!(want(&rules, &place, pan, wood) < 10 && want(&rules, &place, pan, brush) > 100);

    // 31.94 loads of heat and a quarter of a container; 20 loads of turf are 14 of the heat; tallow lights lamps.
    for (stock, sent) in [
        (vec![], 33),
        (vec![(turf, 20)], 19),
        (vec![(tallow, 1000)], 33),
        (vec![(wood, 33)], 0),
        (vec![(wood, 40)], 0),
    ] {
        let mut noon = place.clone();
        for &(good, units) in &stock {
            noon.buildings[pan].stock[good] = units;
        }
        let before = held(&noon, pan, wood);
        step(&rules, &mut noon);
        assert_eq!(held(&noon, pan, wood), before + sent, "{stock:?}");
        assert_eq!(held(&noon, camp, wood), 500 - sent);
        step(&rules, &mut noon);
        assert_eq!(held(&noon, camp, wood), 500 - sent, "a month is enough");
    }
    // What the household may pay for at the market is as it was: no month for a pan.
    assert_eq!(month_room(&rules, &place, pan, wood), 0);
}

#[test]
fn a_dairy_takes_the_milk_of_a_second_species_as_long_as_it_keeps() {
    let mut rules = crate::fixtures::rules();
    let [cow, sheep] = ["cow_milk", "sheep_milk"].map(|id| good(&rules, id));
    // A farm's store has 100 litres for each place of work, less than the milk would fill.
    for milk in [cow, sheep] {
        rules.goods[milk].volume_ml = 1;
    }
    let mut place = place_of(&rules, 1);
    let farm = owned(&rules, &mut place, "farm", 10, PEASANT);
    let dairy = maker(&rules, &mut place, "farm", "butter_making", PEASANT);
    let days = room(&rules, &place, dairy, cow);
    // A gallon of sheep's milk makes as much butter as 1.7 of cow's.
    assert_eq!(room(&rules, &place, dairy, sheep), (days * 10).div_ceil(17));
    // A month of butter takes thirty days of milk, but milk is sour long before.
    assert!(days > 0 && days < 30 * 25 / 2, "{days}");
    // The plan asks for the cheaper of the two alone.
    assert_eq!(want(&rules, &place, dairy, cow), 0);

    let mut later = place.clone();
    later.buildings[dairy].stock[cow] = days - 7;
    let rest = room(&rules, &later, dairy, sheep);
    assert!((1..7).contains(&rest));
    place.buildings[farm].stock[cow] = days - 7;
    place.buildings[farm].stock[sheep] = 50;
    step(&rules, &mut place);
    // Fewer gallons of sheep's milk make up for the cow's that is lacking still.
    assert_eq!(
        [cow, sheep].map(|milk| held(&place, dairy, milk)),
        [days - 7, rest]
    );
    assert_eq!(
        [cow, sheep].map(|milk| held(&place, farm, milk)),
        [0, 50 - rest]
    );
}

#[test]
fn a_home_keeps_its_heat_before_two_pans_share_what_is_left() {
    let rules = crate::fixtures::rules();
    let wood = good(&rules, "hardwood");
    // The loads the camp has, those the home lacks, and the loads for which the first pan has room.
    for (loads, home, space, sent) in [
        (10, 6, None, [3, 1]),
        (7, 0, None, [5, 2]),
        (7, 0, Some(0), [0, 3]),
        (10, 10, None, [0, 0]),
        (30, 6, None, [6, 3]),
    ] {
        let mut place = place_of(&rules, 1);
        let pans = [(); 2].map(|()| maker(&rules, &mut place, "farm", "salt_boiling", PEASANT));
        let camp = full_camp(&rules, &mut place);
        for (pan, units) in pans.into_iter().zip([6, 3]) {
            place.buildings[pan].form = BuildingForm::Drystone;
            short_by(&rules, &mut place, pan, wood, units);
        }
        if let Some(space) = space {
            leave_room(&rules, &mut place, pans[0], wood, space);
        }
        place.buildings[camp].stock[wood] += loads;
        let at_camp = held(&place, camp, wood);
        place.pops[PEASANT].stock[wood] -= home;
        let before = pans.map(|pan| held(&place, pan, wood));
        let all = total(&place, wood);

        step(&rules, &mut place);
        let got = [0, 1].map(|at| held(&place, pans[at], wood) - before[at]);
        assert_eq!(got, sent, "{loads} loads, {home} short at home");
        assert_eq!(held(&place, camp, wood), at_camp - sent[0] - sent[1]);
        assert_eq!(total(&place, wood), all);
    }
}

#[test]
fn a_cold_home_sends_no_wood_to_its_workshop_or_its_repairs() {
    let rules = crate::fixtures::rules();
    let [wood, ore] = ["hardwood", "bog_ore"].map(|id| good(&rules, id));
    // The month of the wright goes before the walls of the farm.
    for (cold, at_the_wright) in [(0, 751), (1, 751), (2000, 0)] {
        let mut place = place_of(&rules, 1);
        // Dear brushwood, so that walls ask for wood.
        place.prices_milli[wood] = 5000;
        place.prices_milli[good(&rules, "brushwood")] = 10_000;
        let camp = full_camp(&rules, &mut place);
        let shop = owned(&rules, &mut place, "wright", 1, PEASANT);
        place.buildings[shop].form = BuildingForm::WattleClay;
        let farm = owned(&rules, &mut place, "farm", 100, PEASANT);
        let bloomery = full_shop(&rules, &mut place, "bloomery", Some(PEASANT));
        place.buildings[bloomery].stock[ore] = 0;
        place.buildings[camp].stock[ore] = 5;
        let repairs = room(&rules, &place, farm, wood);
        place.buildings[camp].stock[wood] += 751 + repairs;
        place.pops[PEASANT].stock[wood] -= cold;

        step(&rules, &mut place);
        assert_eq!(
            held(&place, shop, wood),
            at_the_wright,
            "{cold} loads short"
        );
        assert!(repairs > 1);
        assert_eq!(held(&place, farm, wood), repairs.saturating_sub(cold));
        assert_eq!(held(&place, bloomery, ore), 5, "ore warms nobody");
    }
}

#[test]
fn a_home_gives_a_curer_no_salt_of_its_year() {
    let rules = crate::fixtures::rules();
    let salt = good(&rules, "sea_salt");
    let foods = ["oats", "barley", "white_fish", "honey"].map(|id| good(&rules, id));
    for (pounds, fed, sent) in [
        (365, true, 0),
        (368, true, 3),
        (365, false, 0),
        (368, false, 3),
    ] {
        let mut place = place_of(&rules, 1);
        forty(&rules, &mut place);
        let curer = maker(&rules, &mut place, "farm", "fish_curing", PEASANT);
        assert!(room(&rules, &place, curer, salt) >= 200);
        place.pops[PEASANT].stock[salt] = pounds;
        if !fed {
            for food in foods {
                place.pops[PEASANT].stock[food] = 0;
            }
        }
        let offer = |place: &PlaceState| {
            let food = PlaceFood::now(&rules, place, &place.prices_milli, None).unwrap();
            crate::market_orders::household_offers(&rules, place, place, PEASANT, None, &food)
                .unwrap()
                .0[salt]
        };
        // A hungry home may still sell all of it for food.
        assert_eq!(
            offer(&place),
            if fed {
                u128::from(sent)
            } else {
                u128::from(pounds)
            }
        );

        step(&rules, &mut place);
        assert_eq!(held(&place, curer, salt), sent, "{pounds} lb, fed: {fed}");
        assert_eq!(place.pops[PEASANT].stock[salt], pounds - sent);
    }
}

#[test]
fn a_home_gives_a_brewer_only_the_barley_it_would_sell_and_once() {
    let mut rules = crate::fixtures::rules();
    let barley = good(&rules, "barley");
    // A farm's store has 100 litres for each place of work, less than the barley would fill.
    rules.goods[barley].volume_ml = 1;
    let mut place = place_of(&rules, 1);
    let brewers = [(); 2].map(|()| maker(&rules, &mut place, "farm", "brewing", PEASANT));
    let target = ck_economy_consumption::fixtures::target(&rules, &place, PEASANT, "barley");
    assert!(target > 100 && brewers.map(|at| room(&rules, &place, at, barley)) == [38, 38]);
    for (spare, sent) in [(0, [0, 0]), (5, [3, 2])] {
        let mut noon = place.clone();
        noon.pops[PEASANT].stock[barley] = target + spare;
        step(&rules, &mut noon);
        assert_eq!(brewers.map(|at| held(&noon, at, barley)), sent);
        assert_eq!(noon.pops[PEASANT].stock[barley], target);
    }
}

#[test]
fn a_hungry_owner_sends_no_fish_from_home_or_from_another_building() {
    let rules = crate::fixtures::rules();
    let fish = ["white_fish", "eels"].map(|id| good(&rules, id));
    for fed in [true, false] {
        let mut place = place_of(&rules, 1);
        let barn = owned(&rules, &mut place, "barn", 20, PEASANT);
        let curer = maker(&rules, &mut place, "farm", "fish_curing", PEASANT);
        if !fed {
            place.pops[PEASANT]
                .stock
                .iter_mut()
                .zip(&rules.goods)
                .for_each(|(units, item)| {
                    if item.kcal > 0 {
                        *units = 0;
                    }
                });
        }
        // Nobody's diet has eels, so they are all to spare, at home and in the barn.
        place.pops[PEASANT].stock[fish[1]] = 30;
        place.buildings[barn].stock[fish[1]] = 40;
        let all = total(&place, fish[1]);
        assert!(room(&rules, &place, curer, fish[1]) > 70);

        step(&rules, &mut place);
        assert_eq!(held(&place, curer, fish[1]), if fed { 70 } else { 0 });
        assert_eq!(total(&place, fish[1]), all);
    }
}

#[test]
fn each_owner_sends_its_own_part_with_its_age_and_the_plans_follow() {
    let rules = crate::fixtures::rules();
    let eels = good(&rules, "eels");
    let key = u32::try_from(eels).unwrap();
    let mut place = place_of(&rules, 3);
    let barn = owned(&rules, &mut place, "barn", 20, PEASANT);
    let curer = maker(&rules, &mut place, "farm", "fish_curing", PEASANT);
    place.buildings[curer].opening_owner = None;
    shared(&mut place, curer, "peasant_labour", [PEASANT, THIRD]);
    let other = maker(&rules, &mut place, "farm", "fish_curing", THIRD);
    place.buildings[barn].stock[eels] = 12;
    place.buildings[barn]
        .recipe_state
        .stock_spoilage
        .set(key, 600_000);
    for pop in [PEASANT, THIRD] {
        place.pops[pop].stock[eels] = 20;
        place.pops[pop]
            .consumption
            .stock_spoilage
            .set(key, 1_000_000);
    }
    let ages = |place: &PlaceState| -> u128 {
        let homes = place
            .pops
            .iter()
            .map(|pop| pop.consumption.stock_spoilage.get(key));
        let stores = place.buildings.iter();
        homes
            .chain(stores.map(|item| item.recipe_state.stock_spoilage.get(key)))
            .sum()
    };
    assert_eq!(ages(&place), 2_600_000);
    let all = total(&place, eels);
    let month = room(&rules, &place, curer, eels);
    assert_eq!(room(&rules, &place, other, eels), month);

    let prices = place.prices_milli.clone();
    let locks = PlaceEstateLocks::default();
    let mut supply = OwnSupply::new(&rules, &place, &prices, &locks, None, None).unwrap();
    supply.share_materials(&mut place).unwrap();
    // The first household's 32 go to the curer they share. The other's 20 are dealt over what that one has room for and its own.
    let dealt = crate::largest_remainder(20, &[month - 32, month]).unwrap();
    assert!(dealt[0] < dealt[1]);
    let expected = [32 + dealt[0], dealt[1], 0];
    assert_eq!(
        [curer, other, barn].map(|at| held(&place, at, eels)),
        expected
    );
    assert_eq!((total(&place, eels), ages(&place)), (all, 2_600_000));
    for building in [barn, curer, other] {
        let wants = &supply.plans[building].as_ref().unwrap().wants;
        for (item, &wanted) in wants.iter().enumerate() {
            assert_eq!(wanted, want(&rules, &place, building, item));
        }
    }
}

#[test]
fn ck802_owners_give_their_smithy_the_two_pounds_of_bone_that_it_is_a_handle_short_of() {
    let rules = crate::fixtures::rules();
    let mut place = place_of(&rules, 1);
    crate::fixtures::warm_by_turf(&rules, &mut place);
    let bone = good(&rules, "bone");
    let smithy = ck_economy_consumption::fixtures::full_smithy(&rules, &mut place, PEASANT);
    // The smithy has its month of a hundred handles but for one: eighty in wood and nineteen in bone.
    place.buildings[smithy].stock[good(&rules, "hardwood")] = 4;
    short_by(&rules, &mut place, smithy, bone, 2);
    let before = held(&place, smithy, bone);
    assert_eq!(before, 38);
    let needed = ck_economy_production::fixtures::handles_needed(&rules, &place, smithy);
    place.pops[PEASANT].stock[bone] += 2;
    step(&rules, &mut place);
    assert_eq!(held(&place, smithy, bone), before + 2);
    assert_eq!(place.pops[PEASANT].stock[bone], 0);
    // The order that the market sees is smaller by the handle.
    let after = ck_economy_production::fixtures::handles_needed(&rules, &place, smithy);
    assert_eq!(needed - after, 1000);
}

#[test]
fn ck813_an_owner_brings_its_craft_the_material_that_leaves_the_most_and_no_other() {
    let mut rules = crate::fixtures::rules();
    // There is room for whatever they lack.
    for item in &mut rules.goods {
        item.volume_ml = 1;
    }
    // A month is 15 hides or 3.1 pounds of wool. Only the market goes on to the next material.
    let skins = ["hides", "sheepskins"];
    for (method, ids, home, in_store, brought) in [
        ("tanning", skins, [40, 100], 0, 15),
        ("tanning", skins, [5, 100], 0, 5),
        ("tanning", skins, [0, 100], 0, 0),
        // Four skins in store are two days of the month.
        ("tanning", skins, [40, 100], 4, 14),
        ("weaving", ["wool", "flax"], [20, 20], 0, 4),
        ("weaving", ["wool", "flax"], [0, 20], 0, 0),
    ] {
        let mut place = place_of(&rules, 1);
        crate::fixtures::warm_by_turf(&rules, &mut place);
        let farm = maker(&rules, &mut place, "farm", method, PEASANT);
        let goods = ids.map(|id| good(&rules, id));
        for (good, units) in goods.into_iter().zip(home) {
            place.pops[PEASANT].stock[good] = units;
        }
        place.buildings[farm].stock[goods[1]] = in_store;
        step(&rules, &mut place);
        let got = goods.map(|good| held(&place, farm, good));
        assert_eq!(got, [brought, in_store], "{home:?}");
        let left = goods.map(|good| place.pops[PEASANT].stock[good]);
        assert_eq!(left, [home[0] - brought, home[1]]);
    }
}

#[test]
fn ck790_a_dairy_is_brought_what_its_owner_has_beyond_its_year_of_salt() {
    let rules = crate::fixtures::rules();
    let salt = good(&rules, "sea_salt");
    for (pounds, sent) in [(365, 0), (368, 3)] {
        let mut place = place_of(&rules, 1);
        forty(&rules, &mut place);
        let dairy = maker(&rules, &mut place, "farm", "cheese_making", PEASANT);
        assert!(room(&rules, &place, dairy, salt) >= 3);
        place.pops[PEASANT].stock[salt] = pounds;
        step(&rules, &mut place);
        assert_eq!(held(&place, dairy, salt), sent);
        assert_eq!(place.pops[PEASANT].stock[salt], pounds - sent);
    }
}

/// A home whose grain must be milled, with brewers that want barley. A unit of barley is a day's food and nobody has any other.
fn barley_days(units: [u64; 2], spoil: u32) -> (Rules, PlaceState, usize, [usize; 2], usize) {
    let mut rules = crate::fixtures::rules();
    let [oats, barley] = ["oats", "barley"].map(|id| good(&rules, id));
    crate::fixtures::mark_unmilled(&mut rules.goods[oats]);
    for diet in rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("honey".to_owned(), 1000)]);
    }
    let mut place = place_of(&rules, 1);
    let burn = crate::food_energy::household_burn(&rules, &place, PEASANT).unwrap();
    let item = &mut rules.goods[barley];
    (item.kcal, item.spoil_ppm, item.volume_ml) = (burn.total, spoil, 1);
    let rules = rules.clone();
    let store = owned(&rules, &mut place, "barn", 20, PEASANT);
    let brewers = [(); 2].map(|()| maker(&rules, &mut place, "farm", "brewing", PEASANT));
    let home = &mut place.pops[PEASANT];
    for (good, item) in rules.goods.iter().enumerate() {
        if item.food_value() > 0 {
            home.stock[good] = 0;
            home.consumption.pantry_kcal[good] = 0;
        }
    }
    (home.stock[barley], place.buildings[store].stock[barley]) = (units[0], units[1]);
    (rules, place, store, brewers, barley)
}

#[test]
fn ck894_an_owner_sends_its_workshops_no_food_of_its_twenty_days() {
    // However the units lie in its own store and its store, twenty of them stay, and two workshops together get no more than the rest.
    for (units, spoil) in [
        ([1, 20], 0),
        ([20, 1], 0),
        ([1, 25], 0),
        ([13, 12], 0),
        ([6, 24], 9_000),
    ] {
        let (rules, mut place, store, brewers, barley) = barley_days(units, spoil);
        assert!(
            brewers
                .iter()
                .all(|&at| room(&rules, &place, at, barley) > 10)
        );
        let days = |place: &PlaceState| {
            let plan = crate::food_plan::home::plan_of(&rules, place, PEASANT, None, None);
            let plan = plan.unwrap().unwrap();
            assert!(
                crate::food_plan::home::gaps_in(&plan, 20)
                    .unwrap()
                    .is_empty(),
                "{units:?}"
            );
            plan
        };
        let before = days(&place);
        step(&rules, &mut place);
        let sent: u64 = brewers.iter().map(|&at| held(&place, at, barley)).sum();
        let left = place.pops[PEASANT].stock[barley] + held(&place, store, barley);
        assert_eq!(left + sent, units[0] + units[1]);
        assert!(crate::food_plan::home::feeds_home(&before, 20, &[(barley, sent)]).unwrap());
        if spoil == 0 {
            assert!(left >= 20, "{units:?}");
        }
        // What it has sent is gone, and it still has its days.
        days(&place);
    }
}

#[test]
fn ck894_a_home_tries_the_very_number_that_moves() {
    // Five units at home that lose 5.4 in a hundred a day, and 349 tomorrow. With one kept for today the home is fed. Every other one that
    // is kept too costs more in losses over the nineteen days than it brings, as they are reckoned.
    let mut case = ck_economy_consumption::fixtures::food_homes::case(1, 9, 11);
    case.rules.goods[case.meal].spoil_ppm = 54_000;
    case.place.pops[0].stock[case.meal] = 5;
    case.place.pops[0].stock[case.oats] = 70;
    let bags = case.bags(1, &[(GrainPlace::Store, 349)]);
    assert_eq!(case.accept(&[bags], &[]).unwrap()[0].bags, 349);
    let plan = crate::food_plan::home::plan_of(&case.rules, &case.place, 0, None, None).unwrap();
    let may = |units| {
        let plan = plan.as_ref().unwrap();
        crate::food_plan::home::feeds_home(plan, 20, &[(case.meal, units)]).unwrap()
    };
    assert_eq!([3, 4, 5].map(may), [false, true, false]);
    let mut home = Home {
        plan: plan.clone(),
        ..Home::default()
    };
    let spare = |home: &Home, units: u128| home.spare(case.burn, case.meal, units).unwrap();
    // The receiver has room for four or for three: the four may go, and of three none.
    assert_eq!([4, 3, 1].map(|room| spare(&home, room)), [4, 0, 0]);
    // What has been sent counts.
    home.sent.push((case.meal, 3));
    assert_eq!([1, 2].map(|room| spare(&home, room)), [1, 1]);
}
