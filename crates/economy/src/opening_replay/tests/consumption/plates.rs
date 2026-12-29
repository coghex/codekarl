//! What a home eats on one day of the year before: the diet's mix, second helpings of what will not keep, and what the first pass opens
//! (CK-793).
use super::*;

/// One home of ten men that owns a barn with `stock`, and eats by this diet.
fn home(diet: &[(&str, u16)], stock: &[(&str, u64)]) -> (Rules, PlaceState) {
    let mut rules = shipped();
    let diet = diet.iter().map(|&(id, share)| (id.to_owned(), share));
    rules.diet_profiles.insert("peasant".into(), diet.collect());
    let mut place = fixture(&rules, 1);
    place.pops[0].kind = "peasant".into();
    people(&mut place, 0, 10, 0);
    let barn = owned(&rules, &mut place, "barn", 0);
    for &(id, units) in stock {
        place.buildings[barn].stock[good(&rules, id)] = units;
    }
    (rules, place)
}

/// What the home ate of each of these goods in all.
fn eaten<const N: usize>(rules: &Rules, case: &Case, goods: [&str; N]) -> [u128; N] {
    goods.map(|id| case.ledger.food_consumed_kcal[good(rules, id)])
}

const DAY: u128 = 24_000;

#[test]
fn a_garden_is_eaten_at_its_share_beside_the_grain() {
    let diet = [("oats", 950), ("vegetables", 50)];
    // Three hundred days of the garden's food.
    let (rules, place) = home(&diet, &[("oats", 300), ("vegetables", 300)]);
    let mut case = Case::new(&rules, place);
    case.meal(&rules);
    assert_eq!(
        eaten(&rules, &case, ["oats", "vegetables"]),
        [DAY * 95 / 100, DAY / 20]
    );
    case.finish(&rules);
}

#[test]
fn a_home_without_fresh_food_eats_its_need_or_all_there_is() {
    let diet = [("oats", 500), ("barley", 500)];
    // Enough of both, enough of one alone, and too little of both.
    for (oats, barley, all) in [(300, 300, DAY), (300, 0, DAY), (1, 1, 9_000)] {
        let (mut rules, place) = home(&diet, &[("oats", oats), ("barley", barley)]);
        for (id, kcal) in [("oats", 5_000), ("barley", 4_000)] {
            let good = good(&rules, id);
            rules.goods[good].kcal = kcal;
        }
        let mut case = Case::new(&rules, place);
        case.meal(&rules);
        assert_eq!(case.ledger.food_consumed_kcal.iter().sum::<u128>(), all);
        case.finish(&rules);
    }
}

#[test]
fn an_entry_is_milk_as_far_as_the_milk_goes() {
    let diet = [("oats", 500), ("dairy", 500)];
    let stock = [
        ("oats", 300),
        ("cow_milk", 2),
        ("butter", 1),
        ("cow_cheese", 100),
    ];
    let (rules, place) = home(&diet, &stock);
    let mut case = Case::new(&rules, place);
    case.meal(&rules);
    let ate = eaten(&rules, &case, ["oats", "cow_milk", "butter", "cow_cheese"]);
    // Butter spoils faster than cheese, so it comes first of the two, as before.
    assert_eq!(ate, [12_000, 6_000, 3_250, 2_750]);
    case.finish(&rules);
}

#[test]
fn a_helping_is_a_part_by_the_days_the_food_keeps() {
    let diet = [("oats", 1000)];
    let stock = [
        ("oats", 300),
        ("cow_milk", 2),
        ("white_fish", 10),
        ("beef", 10),
    ];
    let (mut rules, place) = home(&diet, &stock);
    crate::fixtures::enrich(&mut rules, "oats");
    let mut case = Case::new(&rules, place);
    case.meal(&rules);
    let ate = eaten(&rules, &case, ["cow_milk", "white_fish", "beef", "oats"]);
    assert_eq!(ate, [6_000, 1_850, 2_200, DAY - 10_050]);
    case.finish(&rules);
}

#[test]
fn women_leave_more_milk_for_their_iron() {
    let diet = [
        ("oats", 350),
        ("barley", 150),
        ("dairy", 200),
        ("meat", 50),
        ("peas_beans", 70),
        ("vegetables", 80),
        ("fish", 100),
    ];
    let stock = [
        ("oats", 300),
        ("barley", 300),
        ("cow_milk", 100),
        ("beef", 10),
        ("peas_beans", 10),
        ("vegetables", 10),
        ("white_fish", 40),
    ];
    let milk = |women: bool| {
        let (rules, mut place) = home(&diet, &stock);
        if women {
            place.pops[0].cells.women.adults = 10;
        } else {
            place.pops[0].cells.men.adults = 10;
        }
        let mut case = Case::new(&rules, place);
        case.meal(&rules);
        let ate = case.ledger.food_consumed_kcal.iter().sum::<u128>();
        (eaten(&rules, &case, ["cow_milk"])[0], ate)
    };
    let ((men, all_men), (women, all_women)) = (milk(false), milk(true));
    // As a part of what each home eats.
    assert!(
        women * all_men < men * all_women,
        "{women} of {all_women}, {men} of {all_men}"
    );
}

#[test]
fn what_the_first_pass_opens_stays_with_the_home() {
    // A tenth of the plate is oats; the rest is barley from the same barn, which keeps as long and gives way after it.
    let run = |milk: u64| {
        let (mut rules, mut place) = home(
            &[("oats", 100), ("barley", 900)],
            &[("oats", 1), ("barley", 1), ("cow_milk", milk)],
        );
        let (oats, barley) = (good(&rules, "oats"), good(&rules, "barley"));
        crate::fixtures::enrich(&mut rules, "barley");
        let milk = good(&rules, "cow_milk");
        rules.goods[milk].kcal = 1_200;
        rules.goods[barley].kcal = 21_600 * 3;
        let key = u32::try_from(oats).unwrap();
        place.buildings[0]
            .recipe_state
            .stock_spoilage
            .set(key, 500_000);
        let mut case = Case::new(&rules, place);
        case.make = made_and_kept(&rules, &case.place, &[(0, oats, 1)]);
        case.meal(&rules);
        assert_eq!(case.place.buildings[0].stock[oats], 0);
        assert_eq!((case.make.kept[0][oats], case.make.made[0][oats]), (0, 1));
        assert_eq!(case.ledger.household_opened[oats], 1);
        let first = eaten(&rules, &case, ["oats"])[0];
        let pantry = &case.history.pops[0].food[oats];
        assert_eq!(
            u128::from(pantry.kcal) + first,
            u128::from(rules.goods[oats].kcal)
        );
        assert!(pantry.age > 0);
        // The next day's oats come from the pantry.
        case.place.buildings[0].stock[oats] = 1;
        case.meal(&rules);
        assert_eq!(case.place.buildings[0].stock[oats], 1);
        (first, eaten(&rules, &case, ["oats"])[0] - first)
    };
    assert_eq!(run(2), (0, 2_400));
    assert_eq!(run(1), (1_200, 2_400));
}

#[test]
fn homes_with_equal_shares_have_equal_rights_in_the_fish() {
    let mut rules = shipped();
    let fish = good(&rules, "white_fish");
    // The first home wants a little less than two pounds, and the second four.
    rules.goods[fish].kcal = 600;
    crate::fixtures::enrich(&mut rules, "oats");
    for (kind, share) in [("peasant", 480), ("clergy", 1000)] {
        let diet = BTreeMap::from([("fish".into(), share), ("oats".into(), 1000 - share)]);
        rules.diet_profiles.insert(kind.into(), diet);
    }
    let mut place = fixture(&rules, 2);
    let farm = add_building(&rules, &mut place, "farm", 1);
    for (pop, kind) in ["peasant", "clergy"].into_iter().enumerate() {
        place.pops[pop].kind = kind.into();
        place.pops[pop].stock[good(&rules, "oats")] = 10;
        crate::swap_tests::own(&mut place, farm, pop, 1);
    }
    place.buildings[farm].stock[fish] = 6;
    let mut case = Case::new(&rules, place);
    let (mut draw, homes) = case.draw(&rules);
    let mut left = 0;
    let mut keeper = |homes: &Households,
                      place: &mut PlaceState,
                      make: &mut MonthMake,
                      ledger: &mut PlaceLedger,
                      on_plates: u128| {
        left = place.buildings[farm].stock[fish];
        no_keeper(homes, place, make, ledger, on_plates)
    };
    homes.meal(&mut draw, JUNE, &mut keeper).unwrap();
    let took: Vec<_> = draw.consumed.iter().map(|row| row[fish]).collect();
    assert_eq!((left, took), (1, vec![3, 3]));
    case.finish(&rules);
}

/// Two homes that own a brewing farm half and half, with this barley and nothing else in it. `hungry` has so many people and so many bushels
/// of oats, of 23,000 calories and no iron each; the other has ten and plenty of the oats.
fn brewers(hungry: usize, people_there: u64, oats_there: u64, barley_there: u64) -> (Rules, Case) {
    let mut rules = shipped();
    let (oats, barley) = (good(&rules, "oats"), good(&rules, "barley"));
    for id in ["oats", "barley"] {
        crate::fixtures::enrich(&mut rules, id);
    }
    rules.goods[oats].kcal = 23_000;
    rules.goods[oats].iron_mg = 0;
    let diet = BTreeMap::from([("oats".into(), 1000)]);
    rules.diet_profiles.insert("peasant".into(), diet);
    let mut place = fixture(&rules, 2);
    let farm = add_building(&rules, &mut place, "farm", 1);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = kind.unwrap().methods.iter();
    let brewing = methods.position(|method| method.id == "brewing").unwrap();
    place.buildings[farm].method_levels.fill(0);
    place.buildings[farm].method_levels[brewing] = 1;
    sync_levels(&rules, &mut place.buildings[farm]);
    for pop in 0..2 {
        let (count, units) = if pop == hungry {
            (people_there, oats_there)
        } else {
            (10, 50)
        };
        place.pops[pop].kind = "peasant".into();
        people(&mut place, pop, count, 0);
        place.pops[pop].stock[oats] = units;
        crate::swap_tests::own(&mut place, farm, pop, 1);
    }
    place.buildings[farm].stock[barley] = barley_there;
    let key = u32::try_from(barley).unwrap();
    let ages = &mut place.buildings[farm].recipe_state.stock_spoilage;
    ages.set(key, u128::from(barley_there) * 300_000);
    let case = Case::new(&rules, place);
    (rules, case)
}

#[test]
fn a_hungry_owner_eats_before_the_brewer() {
    // Ten people with a bushel of oats lack 1,000 calories of their day. Thirty with nothing lack 72,000, which is more than a bushel.
    for (count, oats_there, eats) in [(10, 1, 1_000), (30, 0, 67_600)] {
        for hungry in [0, 1] {
            let (rules, mut case) = brewers(hungry, count, oats_there, 2);
            let barley = good(&rules, "barley");
            let (mut draw, homes) = case.draw(&rules);
            homes.meal(&mut draw, JUNE, &mut no_keeper).unwrap();
            let mut took = [0, 0];
            took[hungry] = 1;
            for (row, took) in draw.consumed.iter().zip(took) {
                assert_eq!(row[barley], took, "{count} {hungry}");
            }
            let ate = eaten(&rules, &case, ["oats", "barley"]);
            assert_eq!(ate, [DAY + u128::from(oats_there) * 23_000, eats]);
            let pantry = &case.history.pops[hungry].food[barley];
            assert_eq!(u128::from(pantry.kcal), 67_600 - eats);
            assert_eq!(pantry.age > 0, pantry.kcal > 0, "it keeps its age");
            assert_eq!(case.history.pops[1 - hungry].food[barley].kcal, 0);
            let farm = &case.place.buildings[0];
            assert_eq!(farm.stock[barley], 1);
            let key = u32::try_from(barley).unwrap();
            assert_eq!(farm.recipe_state.stock_spoilage.get(key), 300_000);
            assert_eq!(case.ledger.household_opened[barley], 1);
            case.finish(&rules);
        }
    }
}
