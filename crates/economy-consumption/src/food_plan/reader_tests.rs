//! Every reader of the food ahead sees the same plan, and nothing takes the grain that it keeps (CK-894).
//!
//! In these homes a bushel of oats is half of what the home burns in a day, and a bag of meal all of it. Five bags are ground of a bushel.

use crate::EconomyState;
use crate::fixtures::food_homes::{Case, case};
use crate::food_plan::home::{kept_at, line};
use crate::food_plan::work::accept;
use ck_economy::contracts::{ContractBook, PlaceEstateLocks};
use ck_economy::fixtures;
use ck_economy::fixtures::food_homes::STORE;
use ck_economy::fixtures::food_homes::reload;
use ck_economy::fixtures::{account, good, storehouse};
use ck_economy::food_energy::{FoodHistory, YearFood};
use ck_economy::food_plan::{Delivery, GrainPlace, MilledBefore};
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::{Canonical, Reader};
use std::collections::BTreeMap;

#[test]
fn ck894_a_bag_counts_for_every_reader_from_its_day_on() {
    // A whole year to the end of the harvest month, and a bushel for each of its days.
    let mut case = case(1, 10, 1);
    case.place.pops[0].stock[case.oats] = 400;
    let none = case.readers();
    assert_eq!((none[0], none[1], none[3], none[4]), (20, 60, 365, 365));
    // By the first day of the twenty bags, the bags, the food that each line still asks for, and the bushels kept with the four for the mill.
    for (by, lines) in [
        (0, [0_u32, 40]),
        (10, [10, 40]),
        (19, [19, 40]),
        (20, [20, 40]),
        (59, [20, 59]),
        (60, [20, 60]),
    ] {
        let mut case = Case {
            rules: case.rules.clone(),
            place: case.place.clone(),
            ..case
        };
        let bags = case.bags(by, &[(STORE, 20)]);
        assert_eq!(
            case.accept(std::slice::from_ref(&bags), &[]),
            Some(vec![bags])
        );
        let readers = case.readers();
        assert_eq!(readers[..2], lines.map(u128::from), "from day {by}");
        assert_eq!(readers[3..], [349, 349], "from day {by}");
        assert!(readers[2] <= none[2], "from day {by}");
    }
    // Nobody counts on a day's bags twice, and the tools' half a year sees them too.
    let half =
        |case: &Case| line(&case.rules, &case.place, 0, (case.burn, 183), None, None).unwrap();
    let before = half(&case);
    let bags = case.bags(30, &[(STORE, 20)]);
    case.accept(&[bags], &[]).unwrap();
    assert_eq!(before - half(&case), 20 * u128::from(case.burn));
}

#[test]
fn ck894_the_last_resort_ends_with_the_harvest_and_the_other_lines_do_not() {
    let mut case = case(1, 9, 30);
    case.place.pops[0].stock[case.oats] = 10;
    let [hungry, alms, _, kept, offered] = case.readers();
    assert_eq!((hungry, alms, kept, offered), (20, 60, 1, 1));
    let bags = case.bags(3, &[(STORE, 15)]);
    case.accept(&[bags], &[]).unwrap();
    // Fifteen days from the fourth on are fed, by three bushels.
    let [hungry, alms, _, kept, offered] = case.readers();
    assert_eq!((hungry, alms, kept, offered), (5, 45, 4, 4));
    assert_eq!(case.hungry(), [0, 1, 2]);
}

#[test]
fn ck894_flour_of_the_history_gives_way_to_the_bags_that_stand_for_it() {
    let mut case = case(1, 9, 30);
    let stock = |case: &mut Case, oats| case.place.pops[0].stock[case.oats] = oats;
    stock(&mut case, 10);
    // Last October four days of food came on the first, and two on the other days.
    let mut year = YearFood {
        first: [0; 12],
        other: [0; 12],
        so_far: 0,
    };
    year.first[9] = 4 * case.burn;
    year.other[9] = 2 * case.burn;
    case.place.pops[0].consumption.food_history = FoodHistory::of_year(&year, 9).unwrap();
    let history = case.readers();
    let row = |first, other| MilledBefore {
        pop: 0,
        month: 10,
        first,
        other,
    };
    let all = row(4 * case.burn, 0);
    let bags = case.bags(5, &[(STORE, 4)]);

    // More than the history holds, more than the bags bring, and the same twice.
    for rows in [
        vec![row(4 * case.burn + 1, 0)],
        vec![row(4 * case.burn, case.burn)],
        vec![row(case.burn, 0), row(case.burn, 0)],
        vec![MilledBefore { month: 13, ..all }],
        vec![MilledBefore { pop: 1, ..all }],
    ] {
        assert_eq!(case.accept(std::slice::from_ref(&bags), &rows), None);
        assert_eq!((case.readers(), case.standing()), (history, vec![]));
    }

    // The flour came on the first, and its bags come on the fifth: nothing feeds the days between.
    let mut twice = Case {
        rules: case.rules.clone(),
        place: case.place.clone(),
        ..case
    };
    twice.accept(std::slice::from_ref(&bags), &[]).unwrap();
    case.accept(std::slice::from_ref(&bags), &[all]).unwrap();
    assert_eq!(twice.hungry(), [0, 9]);
    let hungry = case.hungry();
    assert!(
        [1, 2, 3, 4].iter().all(|day| hungry.contains(day)),
        "{hungry:?}"
    );
    assert!(
        [5, 6, 7, 8].iter().all(|day| !hungry.contains(day)),
        "{hungry:?}"
    );
    assert!(case.readers()[2] >= twice.readers()[2]);
    assert!(
        case.accept(std::slice::from_ref(&bags), &[all]).is_none(),
        "a second time"
    );

    // Without grain for them no bag comes, and the history counts again. With grain for some, it counts as far as they fall short.
    case.place.food_day = ck_economy::food_plan::FoodDay::default();
    stock(&mut case, 1);
    assert_eq!(
        case.accept(std::slice::from_ref(&bags), &[all]),
        Some(vec![])
    );
    assert_eq!(case.hungry(), history_days(&case));
    stock(&mut case, 2);
    let more = case.bags(5, &[(STORE, 10)]);
    let rows = [row(4 * case.burn, 2 * case.burn)];
    let taken = case.accept(&[more], &rows).unwrap();
    assert_eq!(taken[0].bags, 5);
    // Five bags came of ten, so they stand for the four days of the first and for one of the others.
    let whole = |case: &Case| {
        let plan =
            crate::food_plan::home::plan_of(&case.rules, &case.place, 0, None, None).unwrap();
        let gaps = crate::food_plan::home::gaps_in(&plan.unwrap(), 32).unwrap();
        gaps.iter().map(|gap| gap.kcal).sum::<u128>()
    };
    assert_eq!(whole(&case), u128::from(case.burn) * (32 - 5 - 1));
}

/// The hungry days of the next ten with the history alone.
fn history_days(case: &Case) -> Vec<u32> {
    let mut bare = case.place.clone();
    bare.food_day = ck_economy::food_plan::FoodDay::default();
    let plan = crate::food_plan::home::plan_of(&case.rules, &bare, 0, None, None).unwrap();
    let gaps = crate::food_plan::home::gaps_in(&plan.unwrap(), 10).unwrap();
    gaps.iter()
        .flat_map(|gap| gap.from..gap.from + gap.days)
        .collect()
}

#[test]
fn ck894_work_that_no_mill_could_do_changes_nothing() {
    let mut case = case(1, 10, 1);
    case.place.pops[0].stock[case.oats] = 400;
    let house = storehouse(&case.rules, &mut case.place);
    account(&mut case.place, house, 0, case.oats, 2);
    let farm = fixtures::add_building(&case.rules, &mut case.place, "farm", 1);
    let good_one = case.bags(0, &[(STORE, 5)]);
    let before = case.readers();
    let with = |change: &dyn Fn(&mut Delivery)| {
        let mut delivery = good_one.clone();
        change(&mut delivery);
        delivery
    };
    let eels = good(&case.rules, "eels");
    let wrong = [
        with(&|it| it.grain[0].units = ExactRatio::ZERO),
        with(&|it| it.grain.clear()),
        with(&|it| it.bags = 0),
        with(&|it| it.bags = 6),
        with(&|it| it.good = eels),
        with(&|it| it.good = good(&case.rules, "test_barley_meal")),
        with(&|it| it.grain[0].source.good = eels),
        with(&|it| it.grain[0].source.pop = 1),
        with(&|it| it.pop = 1),
        with(&|it| it.grain[0].source.at = GrainPlace::Account(99)),
        // A building that keeps no accounts.
        with(&|it| it.grain[0].source.at = GrainPlace::Account(farm)),
        with(&|it| it.grain.push(it.grain[0].clone())),
    ];
    for delivery in wrong {
        // The sound row before it does not stand either.
        assert_eq!(
            case.accept(&[good_one.clone(), delivery.clone()], &[]),
            None,
            "{delivery:?}"
        );
        assert_eq!(
            (case.readers(), case.standing()),
            (before, vec![]),
            "{delivery:?}"
        );
    }
    // After the last day of the plan nothing is claimed.
    let late = case.bags(366, &[(STORE, 5)]);
    assert_eq!(case.accept(&[late], &[]), Some(vec![]));
    assert_eq!(case.readers(), before);
}

#[test]
fn ck894_the_earlier_meal_takes_the_grain_of_a_later_delivery() {
    let mut case = case(1, 9, 21);
    let house = storehouse(&case.rules, &mut case.place);
    case.place.pops[0].stock[case.oats] = 6;
    account(&mut case.place, house, 0, case.oats, 6);
    let account = GrainPlace::Account(house);
    // Ten bags from both stores for the last day. Nine bushels are for the nine days before it, and one is for that day.
    let late = case.bags(9, &[(STORE, 5), (account, 5)]);
    assert_eq!(
        case.accept(std::slice::from_ref(&late), &[]),
        Some(vec![late.clone()])
    );
    assert_eq!(case.readers()[3], 11);
    // Asked again for two bushels, it finds the one that is still free.
    let more = case.bags(9, &[(STORE, 10)]);
    let again = case.accept(&[more], &[]).unwrap();
    let bags: u64 = again.iter().map(|it| it.bags).sum();
    assert_eq!(bags, 15);
    assert_eq!(case.readers()[3], 12);
    // A delivery for today that wants all of it, named after them, comes first. They go, with all that they claimed in both stores.
    let now = case.bags(0, &[(STORE, 30), (account, 30)]);
    assert_eq!(
        case.accept(std::slice::from_ref(&now), &[]),
        Some(vec![now.clone()])
    );
    assert_eq!(case.standing(), [now]);
    assert_eq!(case.readers()[3], 12);
    assert_eq!(case.hungry(), []);
    // Grain that is gone takes the bags along that counted on it.
    case.place.pops[0].stock[case.oats] = 3;
    crate::food_plan::work::renew(&case.rules, &mut case.place, &ContractBook::default()).unwrap();
    let [left] = &case.standing()[..] else {
        panic!("one delivery stands");
    };
    assert_eq!(
        (left.bags, &left.grain[0].units),
        (30, &ExactRatio::from(3_u64))
    );
}

#[test]
fn ck894_food_that_spoils_before_tomorrow_feeds_nobody_tomorrow() {
    for (rate, kept) in [(0, 0), (1_000_000, 1)] {
        // Two days of meal, for the last two days of the harvest month.
        let mut case = case(1, 9, 29);
        case.place.pops[0].stock[case.oats] = 5;
        case.rules.goods[case.meal].spoil_ppm = rate;
        case.place.pops[0].stock[case.meal] = 2;
        assert_eq!(case.kept(), kept);
        // The same meal as bags that come today.
        case.place.pops[0].stock[case.meal] = 0;
        let bags = case.bags(0, &[(STORE, 2)]);
        case.accept(&[bags], &[]).unwrap();
        // With the bushel that has been begun for the mill.
        assert_eq!(case.kept(), kept + 1);
    }
}

#[test]
fn ck894_after_supper_only_the_rest_of_today_is_lacking() {
    let mut case = case(1, 9, 30);
    case.place.pops[0].stock[case.oats] = 5;
    let hours = case.place.now.hours();
    case.place.now = ck_sim::GameTime::from_hours(hours + 6);
    let half = case.burn / 2;
    for (eaten, kept) in [(0, 1), (half / 2, 1), (case.burn - half, 0), (case.burn, 0)] {
        case.place.pops[0].consumption.last_food_eaten = eaten;
        // Yesterday's supper is no meal of today.
        for (supper, kept) in [(hours - 18, 1), (hours + 6, kept)] {
            let mut state = fixtures::world(vec![case.place.clone()]);
            state.supper.last_completed = Some(supper);
            state.tell_supper();
            let mut bytes = Vec::new();
            state.encode(&mut bytes).unwrap();
            let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
            for state in [state, loaded] {
                let locks = PlaceEstateLocks::default();
                let grain = kept_at(&case.rules, &state.places[0], 0, &locks).unwrap();
                assert_eq!(grain.of(case.oats, false), kept, "{eaten} of {}", case.burn);
            }
        }
    }
}

/// Whether the hungry line finds the home short, and whether any meal of its twenty days is missing.
pub(crate) fn short(case: &Case) -> [bool; 2] {
    let Case { rules, place, .. } = case;
    let hungry = crate::food_plan::short::short_of_food(rules, place, place, 0).unwrap();
    let plan = crate::food_plan::home::plan_of(rules, place, 0, None, None)
        .unwrap()
        .unwrap();
    [
        hungry,
        !crate::food_plan::home::gaps_in(&plan, 20)
            .unwrap()
            .is_empty(),
    ]
}

#[test]
fn ck894_what_is_left_of_an_opened_unit_loses_as_the_pantry_does() {
    // One unit of ready food for two days, and a bushel for the second if the rest of it spoils.
    for (rate, kept) in [(0, 0), (1, 0), (1_000_000, 1)] {
        for bags in [false, true] {
            let mut case = case(1, 9, 29);
            case.rules.goods[case.meal].kcal = 2 * case.burn;
            case.rules.goods[case.meal].spoil_ppm = rate;
            case.place.pops[0].stock[case.oats] = 2;
            if bags {
                let bag = case.bags(0, &[(STORE, 1)]);
                case.accept(&[bag], &[]).unwrap();
            } else {
                case.place.pops[0].stock[case.meal] = 1;
            }
            assert_eq!(case.kept(), kept + u64::from(bags), "{rate} {bags}");
        }
    }
    // What is open before noon still loses today.
    for (rate, kept) in [(0, 0), (1_000_000, 1)] {
        let mut case = case(1, 9, 30);
        case.rules.goods[case.meal].spoil_ppm = rate;
        case.place.pops[0].stock[case.oats] = 2;
        case.feed(0, 1);
        assert_eq!(case.kept(), 0);
        let hours = case.place.now.hours();
        case.place.now = ck_sim::GameTime::from_hours(hours - 2);
        assert_eq!(case.kept(), kept, "{rate}");
    }
}

#[test]
fn ck894_every_line_eats_in_the_same_order() {
    // A day of food that is gone tomorrow, and bags for the other days that lose nothing. Together they feed all of them.
    for days in [20_u64, 60] {
        let mut case = case(1, 10, 1);
        let cheese = good(&case.rules, "butter");
        case.rules.goods[cheese].spoil_ppm = 1_000_000;
        case.place.pops[0].consumption.pantry_kcal[cheese] = case.burn;
        case.place.pops[0].stock[case.oats] = 100;
        let bags = case.bags(0, &[(STORE, days - 1)]);
        case.accept(&[bags], &[]).unwrap();
        let plan =
            crate::food_plan::home::plan_of(&case.rules, &case.place, 0, None, None).unwrap();
        let plan = plan.unwrap();
        assert_eq!(crate::food_plan::home::gaps_in(&plan, days).unwrap(), []);
        assert!(
            crate::food_plan::home::line_of(&plan, days).unwrap() <= case.burn.into(),
            "{days}"
        );
        // A day more, and every reader lacks it.
        assert_eq!(
            crate::food_plan::home::gaps_in(&plan, days + 1)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            crate::food_plan::home::line_of(&plan, days + 1).unwrap(),
            2 * u128::from(case.burn)
        );
        assert_eq!(short(&case), [false; 2]);
        let alms = crate::food_plan::alms::alms_day_of(&case.rules, &case.place).unwrap();
        let burn = u128::from(case.burn);
        assert_eq!(
            ck_economy::internal::consumption_tests::in_need(&alms, 0, burn, burn).unwrap(),
            days == 20
        );
    }
}

#[test]
fn ck894_the_order_counts_only_the_bags_that_are_eaten_in_time() {
    let order = |rate: u32, bags: u64| {
        let mut case = case(1, 9, 30);
        case.rules.goods[case.meal].spoil_ppm = rate;
        case.place.pops[0].stock[case.oats] = 20;
        if bags > 0 {
            let bags = case.bags(0, &[(STORE, bags)]);
            case.accept(&[bags], &[]).unwrap();
        }
        let (target, _) = crate::food_total(&case.rules, &case.place, 0).unwrap();
        let ahead =
            crate::food_energy::food_ahead::FoodAhead::of(&case.rules, &case.place, 0).unwrap();
        let held = 50 * u128::from(case.burn);
        let leanest = ahead.leanest(held).unwrap();
        (target / u128::from(case.burn), leanest.food, leanest.days)
    };
    // A hundred bags that lose nothing are a hundred days of food less to order, as far as the year's cap shows it. Of a hundred that are
    // gone tomorrow only today's bag is.
    let needed = 366;
    assert_eq!(order(0, 0).0, 365);
    assert_eq!(order(0, 100).0, needed - 100);
    assert_eq!(order(1_000_000, 100).0, 365);
    let [sound, rotten, one] = [(0, 100), (1_000_000, 100), (0, 1)].map(|(a, b)| order(a, b));
    assert_eq!((rotten.1, rotten.2), (one.1, one.2));
    assert!(sound.1 > rotten.1);
}

#[test]
fn ck894_a_change_of_the_stock_reaches_every_reader_at_once() {
    // A day of ready food and one bushel. The five bags of tomorrow take the bushel, since today is fed.
    let mut case = case(1, 9, 21);
    case.place.pops[0].stock[case.oats] = 1;
    case.feed(0, 1);
    let bags = case.bags(1, &[(STORE, 5)]);
    assert_eq!(
        case.accept(std::slice::from_ref(&bags), &[]),
        Some(vec![bags.clone()])
    );
    let with = case.readers();
    assert_eq!((with[0], case.hungry()), (15, vec![6, 7, 8, 9]));
    let mut bare = Case {
        rules: case.rules.clone(),
        place: case.place.clone(),
        ..case
    };
    // The food goes to a job. The bushel is today's now, and the bags have nothing to be ground from.
    case.feed(0, 0);
    bare.feed(0, 0);
    bare.place.food_day = ck_economy::food_plan::FoodDay::default();
    let none = bare.readers();
    assert_eq!((none[0], none[3]), (20, 1));
    assert_eq!((case.readers(), case.hungry()), (none, bare.hungry()));
    let mut loaded = Case {
        rules: case.rules.clone(),
        place: reload(&case.place),
        ..case
    };
    assert_eq!(loaded.accept(&[bags], &[]), Some(vec![]));
    assert_eq!(loaded.readers(), none);
    // If the food comes back before anything was told again, so do the bags.
    case.feed(0, 1);
    assert_eq!(case.readers(), with);
    case.feed(0, 0);
    crate::food_plan::work::renew(&case.rules, &mut case.place, &ContractBook::default()).unwrap();
    assert_eq!((case.readers(), case.standing()), (none, vec![]));
}

#[test]
fn ck894_one_state_has_one_plan() {
    let mut case = case(1, 9, 21);
    case.place.pops[0].stock[case.oats] = 3;
    let bags = case.bags(0, &[(STORE, 5)]);
    case.accept(&[bags], &[]).unwrap();
    let plan = |case: &Case| {
        let plan =
            crate::food_plan::home::plan_of(&case.rules, &case.place, 0, None, None).unwrap();
        plan.unwrap()
    };
    let first = plan(&case);
    case.readers();
    assert!(std::sync::Arc::ptr_eq(&first, &plan(&case)));
    case.place.pops[0].stock[case.oats] = 2;
    assert!(!std::sync::Arc::ptr_eq(&first, &plan(&case)));
}

#[test]
fn ck894_numbers_that_do_not_fit_leave_the_place_as_it_was() {
    let mut case = case(1, 9, 21);
    case.rules.goods[case.meal].kcal = 1;
    case.place.pops[0].stock[case.oats] = u64::MAX / 5;
    let all = case.bags(0, &[(STORE, u64::MAX)]);
    assert_eq!(
        case.accept(std::slice::from_ref(&all), &[]),
        Some(vec![all.clone()])
    );
    // Flour of a kcal a bag feeds nobody for long, but all the grain is spoken for.
    assert_eq!(case.kept(), u64::MAX / 5);
    let before = (case.readers(), case.standing());
    // A bag worth more than any number holds.
    case.rules.goods[case.meal].kcal = 2;
    assert_eq!(case.accept(&[all], &[]), None);
    case.rules.goods[case.meal].kcal = 1;
    assert_eq!((case.readers(), case.standing()), before);
}

#[test]
fn ck894_the_age_that_the_mill_leaves_behind_counts_too() {
    // Three days to the harvest's end and ready food for the first. Of two old bushels the mill would have one. It lies there until the mill
    // takes it, and the other would not outlive tomorrow's noon.
    for (lost, stands, kept) in [(0, true, 2), (799_999, false, 1)] {
        let mut case = case(1, 9, 28);
        case.feed(0, 1);
        case.rules.goods[case.oats].spoil_ppm = 300_000;
        case.place.pops[0].stock[case.oats] = 2;
        let key = u32::try_from(case.oats).unwrap();
        let ages = &mut case.place.pops[0].consumption.stock_spoilage;
        ages.set(key, lost);
        let bags = case.bags(2, &[(STORE, 5)]);
        let taken = case.accept(&[bags], &[]).unwrap();
        assert_eq!(!taken.is_empty(), stands, "{lost}");
        assert_eq!(case.kept(), kept, "{lost}");
    }
}

#[test]
fn ck894_what_an_estate_holds_in_the_barn_is_nobodys_flour() {
    let mut case = case(2, 9, 21);
    let farm = fixtures::add_building(&case.rules, &mut case.place, "farm", 1);
    case.place.buildings[farm].stock[case.oats] = 10;
    fixtures::own(&mut case.place, farm, 0, 1);
    let mut book = ContractBook::default();
    let hold = ck_economy::contracts::EstateHold {
        pop: case.place.pops[1].id,
        place: case.place.id.clone(),
        buildings: BTreeMap::from([(
            u32::try_from(farm).unwrap(),
            BTreeMap::from([(
                ck_economy::contracts::Resource::Good(u32::try_from(case.oats).unwrap()),
                6,
            )]),
        )]),
        ..Default::default()
    };
    book.estates.insert(hold.pop, hold);
    let share = GrainPlace::Share(farm);
    let bags = case.bags(0, &[(share, 50)]);
    let locks = PlaceEstateLocks::snapshot(&case.place, &book).unwrap();
    let taken = accept(&case.rules, &mut case.place, &locks, &[bags], &[]).unwrap();
    assert_eq!(taken[0].bags, 20);
    // The readers that see no estates find the same four bushels.
    let plan = |case: &Case| {
        let plan =
            crate::food_plan::home::plan_of(&case.rules, &case.place, 0, None, None).unwrap();
        crate::food_plan::home::gaps_in(&plan.unwrap(), 30).unwrap()
    };
    assert_eq!(plan(&case).first().unwrap().from, 20);
    let kept = kept_at(&case.rules, &case.place, 0, &locks).unwrap();
    assert_eq!(kept.at(share, case.oats), 4);
    // An estate that opens takes the rest, and a view without its goods does not take them off twice.
    book.estates
        .values_mut()
        .next()
        .unwrap()
        .buildings
        .values_mut()
        .for_each(|goods| goods.values_mut().for_each(|units| *units = 8));
    crate::food_plan::work::renew(&case.rules, &mut case.place, &book).unwrap();
    assert_eq!(case.standing()[0].bags, 10);
    assert_eq!(plan(&case).first().unwrap().from, 10);
    let locks = PlaceEstateLocks::snapshot(&case.place, &book).unwrap();
    let view = locks.supply_view(&case.place, &case.rules).unwrap();
    let seen = Case {
        rules: case.rules.clone(),
        place: view,
        ..case
    };
    assert_eq!(plan(&seen).first().unwrap().from, 10);
}

#[test]
fn ck894_a_share_of_a_barn_may_lose_its_unit_first() {
    // Two homes own a barn. One bushel each is enough for the last day, as long as nothing is lost before.
    for (rate, kept) in [(0, 1), (1_000, 2)] {
        let mut case = case(2, 9, 29);
        case.rules.goods[case.oats].spoil_ppm = rate;
        case.feed(0, 1);
        // The other owner needs nothing of it.
        case.feed(1, 9);
        let farm = fixtures::add_building(&case.rules, &mut case.place, "farm", 1);
        case.place.buildings[farm].stock[case.oats] = 10;
        for pop in 0..2 {
            fixtures::own(&mut case.place, farm, pop, 1);
        }
        assert_eq!(case.kept(), kept, "{rate}");
    }
}

#[test]
fn ck894_a_unit_that_is_opened_into_an_old_pantry_shares_its_age() {
    // Two days to the harvest's end. A third of the food is open and all but lost, and the unit beside it is fresh.
    let mut case = case(1, 9, 29);
    let third = case.burn / 2;
    case.rules.goods[case.meal].kcal = 3 * third;
    case.rules.goods[case.meal].spoil_ppm = 500_000;
    let home = &mut case.place.pops[0];
    (home.stock[case.oats], home.stock[case.meal]) = (1, 1);
    home.consumption.pantry_kcal[case.meal] = third;
    let key = u32::try_from(case.meal).unwrap();
    let age = u128::from(third) * 900_000;
    home.consumption.pantry_spoilage.set(key, age);
    assert_eq!(case.hungry(), (1..10).collect::<Vec<_>>());
    assert_eq!(case.kept(), 1);
    // The real meal and the real noon leave less than a day's food.
    let home = &mut case.place.pops[0];
    let (all, age) =
        ck_economy::spoilage::transfer_remainders((1, 0), (third, age), 1, 3 * third).unwrap();
    assert_eq!(all, 0);
    home.stock[case.meal] = 0;
    let left = age - ck_economy::spoilage::moved_remainder(4 * third, age, case.burn).unwrap();
    home.consumption.pantry_kcal[case.meal] = 4 * third - case.burn;
    home.consumption.pantry_spoilage.set(key, left);
    let mut book = ContractBook::default();
    ck_economy_production::internal::spoilage::spoil_place(&case.rules, &mut case.place, &mut book)
        .unwrap();
    let left = case.place.pops[0].consumption.pantry_kcal[case.meal];
    assert!(left < case.burn, "{left} of {}", case.burn);
}

#[test]
fn ck894_held_food_that_spoils_is_no_more_than_bags_that_do() {
    // A hundred bags that are gone tomorrow, before they come and when they lie in the store.
    let mut case = case(1, 9, 30);
    case.rules.goods[case.meal].spoil_ppm = 1_000_000;
    case.place.pops[0].stock[case.oats] = 20;
    let bags = case.bags(0, &[(STORE, 100)]);
    case.accept(&[bags], &[]).unwrap();
    let leanest = |case: &Case, held: u64| {
        let ahead =
            crate::food_energy::food_ahead::FoodAhead::of(&case.rules, &case.place, 0).unwrap();
        let held = u128::from(held) * u128::from(case.burn);
        let order = crate::food_total(&case.rules, &case.place, 0).unwrap();
        (
            ahead.leanest(held).unwrap().food,
            order.0 - held.min(order.0),
        )
    };
    let (coming, order) = leanest(&case, 0);
    assert_eq!(case.hungry(), (1..10).collect::<Vec<_>>());
    case.place.food_day = ck_economy::food_plan::FoodDay::default();
    case.place.pops[0].stock[case.oats] = 0;
    case.place.pops[0].stock[case.meal] = 100;
    let (held, wanted) = leanest(&case, 100);
    assert_eq!((coming, held), (case.burn.into(), case.burn.into()));
    assert_eq!(case.hungry(), (1..10).collect::<Vec<_>>());
    // The order asks for a year of food beside today's, as far as its cap of a year's target lets it show.
    assert!(
        wanted <= order && wanted >= 265 * u128::from(case.burn),
        "{wanted}"
    );
    let year = crate::food_total(&case.rules, &case.place, 0).unwrap();
    assert_eq!(year.0, 365 * u128::from(case.burn));
}

#[test]
fn ck894_the_share_of_a_barn_counts_for_every_reader_alike() {
    // Today's meal lies in the farm of the home, and nineteen bags come tomorrow.
    for (held, fed) in [(0, true), (1, false)] {
        let mut case = case(2, 9, 11);
        case.place.pops[0].stock[case.oats] = 4;
        let farm = fixtures::add_building(&case.rules, &mut case.place, "farm", 1);
        case.place.buildings[farm].stock[case.meal] = 1;
        fixtures::own(&mut case.place, farm, 0, 1);
        let mut book = ContractBook::default();
        if held > 0 {
            let hold = ck_economy::contracts::EstateHold {
                pop: case.place.pops[1].id,
                place: case.place.id.clone(),
                buildings: BTreeMap::from([(
                    u32::try_from(farm).unwrap(),
                    BTreeMap::from([(
                        ck_economy::contracts::Resource::Good(u32::try_from(case.meal).unwrap()),
                        held,
                    )]),
                )]),
                ..Default::default()
            };
            book.estates.insert(hold.pop, hold);
        }
        crate::food_plan::work::renew(&case.rules, &mut case.place, &book).unwrap();
        let locks = PlaceEstateLocks::snapshot(&case.place, &book).unwrap();
        let bags = case.bags(1, &[(STORE, 19)]);
        accept(&case.rules, &mut case.place, &locks, &[bags], &[]).unwrap();
        assert_eq!(short(&case), [!fed; 2]);
        // Who brings the lots along finds the same plan as who does not.
        let free = locks.supply_view(&case.place, &case.rules).unwrap();
        let lots = crate::food_lots::divide_lots(&case.rules, &free, &free.prices_milli);
        let plan = |lots| {
            crate::food_plan::home::plan_of(&case.rules, &case.place, 0, lots, None).unwrap()
        };
        let [with, without] = [plan(Some(&lots.unwrap())), plan(None)].map(Option::unwrap);
        assert_eq!(
            crate::food_plan::home::gaps_in(&with, 60).unwrap(),
            crate::food_plan::home::gaps_in(&without, 60).unwrap()
        );
        assert_eq!(
            crate::food_plan::home::grain_of(&with).unwrap(),
            crate::food_plan::home::grain_of(&without).unwrap()
        );
        assert_eq!(
            crate::food_plan::home::gaps_in(&with, 20)
                .unwrap()
                .is_empty(),
            fed
        );
        let alms = crate::food_plan::alms::alms_day_of(&case.rules, &case.place).unwrap();
        assert!(
            ck_economy::internal::consumption_tests::in_need(&alms, 0, 0, case.burn.into())
                .unwrap()
        );
        // The last resort keeps a bushel for today only where the meal is not the home's.
        assert_eq!(case.hungry(), if fed { vec![] } else { vec![0] });
    }
}

mod held;
mod joint;
