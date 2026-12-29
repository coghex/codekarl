//! In the year before the start a keeping recipe has no claim on fresh food (CK-775): it works on what the homes leave in its own building,
//! on the day it comes in. The same holds for the dairy and the salter (CK-780).

use super::*;
use crate::daily_recipe::keeping::is_fresh;

/// A curer's level, and in its place a level of as many hands and no use for fresh food.
const CURER: &str = "fish_curing";
const KEEPER_OF_BEES: &str = "beekeeping";

#[test]
fn a_curer_makes_no_room_for_fish_of_its_own_or_of_others() {
    let rules = shipped();
    // In play the curer has a target for the cheapest of the fish that serve it.
    let curer = farm(&rules, &[(CURER, 1)], "pasture");
    let cap = |good| crate::building_target_cap(&rules, &curer, good).unwrap();
    let mut fresh = (0..rules.goods.len()).filter(|&good| is_fresh(&rules.goods[good]));
    let fish = fresh.find(|&good| cap(good) > 0).unwrap();
    // Where the fish go that a building lands, by itself (0) or beside it (1). There is room for all by their volume.
    let sent = |level: &str, source: usize, landed: u64| {
        let mut place = empty_fixture(&rules, farm(&rules, &[(level, 1)], "pasture"));
        place.buildings[0].units = 100;
        place.buildings.push(farm(&rules, &[], "pasture"));
        for home in &mut place.pops {
            home.employment.push(Employment::default());
        }
        let mut receipts = Receipts::new(&rules, &place);
        let lost = receipts
            .route(&rules, &place, source, fish, landed)
            .unwrap();
        let mut make = MonthMake::new(&rules, &place).unwrap();
        receipts.commit(&rules, &mut place, &mut make).unwrap();
        let stores = place.buildings.iter().map(|b| b.stock[fish]);
        (stores.collect::<Vec<_>>(), place.pops[0].stock[fish], lost)
    };
    assert_eq!(sent(CURER, 1, 1000), sent(KEEPER_OF_BEES, 1, 1000));
    // Of its own catch it keeps no more either: what its people's places give it room for.
    let places = crate::standing_places(&rules, &curer).unwrap();
    let room = crate::storage_capacity::room_by_places("farm", &rules.goods[fish], places).unwrap();
    assert!(room > 0 && room < cap(fish));
    let own = sent(CURER, 0, 2 * cap(fish));
    assert_eq!(own, sent(KEEPER_OF_BEES, 0, 2 * cap(fish)));
    assert_eq!(own.0[0], room);

    let target = |good| crate::replayed_target_cap(&rules, &curer, good).unwrap();
    assert_eq!(target(fish), 0);
    let salt = good(&rules, "sea_salt");
    assert!(target(salt) > 0);
    assert_eq!(target(salt), cap(salt));
}

#[test]
fn a_curer_takes_fish_from_its_own_building_alone_and_salt_from_any() {
    let rules = shipped();
    let curing = method(&rules, CURER);
    let [fish, salt, cured] = ["white_fish", "sea_salt", "cured_fish"].map(|id| good(&rules, id));
    // Where the fish lie, and where the salt: the curer's building, another, or the home's own store.
    let (here, there, home) = (0, 1, 2);
    for (fish_at, salt_at, works) in [
        (here, here, true),
        (here, there, true),
        (there, here, false),
        (here, home, false),
        (home, here, false),
    ] {
        let mut place = empty_fixture(&rules, farm(&rules, &[(CURER, 1)], "pasture"));
        place.buildings[0].units = 100;
        place.buildings.push(farm(&rules, &[], "pasture"));
        stock(&rules, &mut place, 0, &[("hardwood", 500)]);
        for (at, good, units) in [(fish_at, fish, 100), (salt_at, salt, 50)] {
            if at == home {
                place.pops[0].stock[good] = units;
            } else {
                place.buildings[at].stock[good] = units;
            }
        }
        let before = place.clone();
        let mut case = Case::new(&rules, place);
        case.production.work[0][curing] = Ratio::from(1);
        case.day(&rules).run(day(), Hour::Evening).unwrap();
        let made = if works { 33 } else { 0 };
        assert_eq!(case.ledger.gross_recipe[cured], made, "{fish_at} {salt_at}");
        if !works {
            assert_eq!(case.place, before);
        }
        case.commit(&rules);
        case.finish(&rules);
    }
}

/// Who brings the day's fresh food into the farm.
#[derive(Clone, Copy)]
enum Bringer {
    /// Fishers, with a catch of so many units.
    Catch(u64),
    /// Milkers, with a herd of so many cows.
    Milkers(u64),
    /// A butcher, with so many of a species due that day.
    Butcher(&'static str, u64),
}

/// A species, its heads, and how many of them are due.
type Herd = (usize, u64, u64);

impl Bringer {
    /// The rules of a day on which cattle are milked, cattle and sheep are eaten, and a catch is of this food.
    fn rules(self, food: &str) -> Rules {
        let mut rules = turf_rules();
        let mut cultures = rules.peoples.cultures.iter_mut();
        let culture = cultures.find(|culture| culture.id == "ulaid").unwrap();
        culture.milked_species = Some(vec!["cattle".into()]);
        culture.eaten_species = Some(vec!["cattle".into(), "sheep".into()]);
        if let Self::Catch(units) = self {
            let fishing = method_mut(&mut rules, "sea_fishing");
            only_output(fishing, food, units * 365 / 6);
            fishing.resource = "none".into();
        }
        rules
    }

    /// Its levels, and its herd if it has one.
    fn hands_and_herd(self, rules: &Rules) -> ((&'static str, u32), Option<Herd>) {
        let species = |id: &str| {
            let mut all = rules.herd_species.iter();
            all.position(|species| species.animal == id).unwrap()
        };
        match self {
            Self::Catch(_) => (("sea_fishing", 1), None),
            Self::Milkers(cows) => (("milking", 6), Some((species("cattle"), cows, 0))),
            Self::Butcher(animal, due) => {
                (("butchering", 3), Some((species(animal), 100 * due, due)))
            }
        }
    }
}

/// One day of August at a farm that takes in fresh food and works these levels beside.
struct SameDay {
    /// The fresh food that comes into the store that day.
    brought: u64,
    /// The fresh food that the homes have opened when the keeper begins, and by the end of the day.
    first: u64,
    /// What is kept and the salt that is boiled that day, and the wood that recipes burn.
    kept: u64,
    salt: u64,
    wood: u64,
}

/// `wood` loads stand at the farm. Its homes hold so many `people`, with `oats` and no fuel. A pan takes its fuel at noon.
fn same_day(
    bringer: Bringer,
    levels: [&str; 2],
    food: [&str; 2],
    (people, oats): (u64, u64),
    wood: u64,
) -> SameDay {
    let rules = &bringer.rules(food[0]);
    let (hands, herd) = bringer.hands_and_herd(rules);
    let [fresh, kept] = food.map(|id| good(rules, id));
    let [salt, hardwood] = ["sea_salt", "hardwood"].map(|id| good(rules, id));
    let levels = [hands, (levels[0], 1), (levels[1], 1)];
    let mut place = empty_fixture(rules, farm(rules, &levels, "pasture"));
    (place.pops[0].workers, place.pops[0].dependents) = (people, 0);
    place.buildings[0].recipe_state.culture = Some("ulaid".into());
    place.buildings[0].herds = vec![0; rules.herd_species.len()];
    if let Some((animal, heads, _)) = herd {
        place.buildings[0].herds[animal] = heads;
    }
    place.pops[0].stock[good(rules, "oats")] = oats;
    place.buildings[0].units = 100;
    // The place wants more salted meat than anyone can make.
    place.salted_meat_orders = 1_000_000;
    stock(rules, &mut place, 0, &[("hardwood", wood), ("clay", 1)]);
    let mut production = Production::new(rules, &place, day()).unwrap();
    if let Some((animal, _, due)) = herd {
        production.herds[0].offtake[animal] = Ratio::from(due);
    }
    let mut pantries = Pantries::default();
    let mut homes = Households::new(rules, &place).unwrap();
    let mut make = MonthMake::new(rules, &place).unwrap();
    let mut ledger = PlaceLedger::new(rules, &place).unwrap();
    let mut food_made = FoodMade::new(rules, &place, date(770, 12, 31, 0)).unwrap();
    let mut receipts = Receipts::new(rules, &place);
    let mut credit = Credit::default();
    let output = production.day(rules, &place.buildings[0], &land(1000), 0, day());
    for (g, units) in output.unwrap().into_iter().enumerate() {
        ledger.gross_raw[g] += units;
        ledger.gross_produced[g] += units;
        ledger.overflow_loss[g] += receipts.route(rules, &place, 0, g, units).unwrap();
    }
    work_recipes(
        rules,
        &mut place,
        (day(), 0, Hour::Noon),
        &homes,
        &mut production,
        &mut pantries,
        &mut receipts,
        &mut credit,
        &mut make,
        &mut ledger,
        None,
    )
    .unwrap();
    receipts.commit(rules, &mut place, &mut make).unwrap();
    let mut first = 0;
    let mut keeper = |homes: &Households,
                      place: &mut PlaceState,
                      make: &mut MonthMake,
                      ledger: &mut PlaceLedger,
                      on_plates: u128| {
        first = ledger.household_opened[fresh];
        let receipts = Receipts::new(rules, place);
        keep_in_the_evening(
            rules,
            place,
            (day(), 0),
            homes,
            &mut production,
            &mut pantries,
            receipts,
            &mut credit,
            make,
            ledger,
            &mut food_made,
            on_plates,
        )
    };
    homes
        .day(
            rules,
            &mut place,
            &mut make,
            &mut ledger,
            (day(), 530_000, 0),
            &mut keeper,
        )
        .unwrap();
    SameDay {
        brought: ledger.gross_raw[fresh] - ledger.overflow_loss[fresh],
        first,
        kept: ledger.gross_recipe[kept],
        salt: ledger.gross_recipe[salt],
        wood: ledger.recipe_opened[hardwood],
    }
}

#[test]
fn what_the_homes_leave_is_kept_on_the_day_with_that_days_salt() {
    use Bringer::{Butcher, Catch, Milkers};
    // Each keeper with much of its food in a day, and with so little that so many hungry people eat it whole.
    for (level, food, much, little) in [
        (
            CURER,
            [["white_fish", "cured_fish"]; 2],
            Catch(600),
            (Catch(12), 10),
        ),
        (
            "cheese_making",
            [["cow_milk", "cow_cheese"]; 2],
            Milkers(150),
            (Milkers(3), 10),
        ),
        (
            "meat_salting",
            [["beef", "salted_meat"], ["mutton", "salted_meat"]],
            Butcher("cattle", 3),
            (Butcher("sheep", 1), 60),
        ),
    ] {
        let fed = (10, 5000);
        let keeper = same_day(much, [level, "salt_boiling"], food[0], fed, 1000);
        // Another farm has as many standing places, and nothing to brew or shear.
        let other = same_day(much, ["brewing", "shearing"], food[0], fed, 1000);
        assert!(keeper.salt > 0 && keeper.kept > 0, "{level}");
        assert!(keeper.first > 0 && keeper.first < keeper.brought, "{level}");
        assert_eq!(
            (keeper.brought, keeper.first),
            (other.brought, other.first),
            "{level}"
        );
        assert_eq!(other.kept, 0);

        // Hungry homes eat a small day's food whole.
        let (little, people) = little;
        let hungry = same_day(little, [level, "salt_boiling"], food[1], (people, 0), 1000);
        assert!(hungry.salt > 0 && hungry.first > 0, "{level}");
        assert_eq!(hungry.first, hungry.brought, "{level}");
        assert_eq!(hungry.kept, 0, "{level}");

        // Below the homes' thirty days of fuel nothing is boiled or cured, and none is granted.
        let cold = same_day(much, [level, "salt_boiling"], food[0], fed, 4);
        assert_eq!((cold.salt, cold.kept, cold.wood), (0, 0, 0), "{level}");
    }
}
