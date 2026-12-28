//! CK-787: the table salt that homes had brought, up to three days inland.

use super::common::{Table, add_workshop, good, handoff, ok, place, recipe_of, state};
use crate::expedition::ratio;
use crate::opening::imports::ImportReport;
use crate::{EconomyState, RecipeInput, Rules};

const SALT: &str = "sea_salt";

/// The shipped rules with a share of 750 per-mille, and the shipped thirty days of a target of 240.
fn rules() -> Rules {
    let mut rules = crate::fixtures::rules();
    rules.expedition.looks = true;
    rules.expedition.opening.share_pm = [750, 750];
    rules
}

/// Homes of so many peasants each, `home` first, and the makers with what they made and have to spare.
fn world(rules: &Rules, homes: &[(&str, u64)], makers: &[&str]) -> EconomyState {
    let homes = homes
        .iter()
        .map(|(id, people)| place(rules, id, *people, 0));
    let makers = makers.iter().map(|id| place(rules, id, 40, 0));
    state(homes.chain(makers).collect())
}

fn salt(rules: &Rules, state: &EconomyState, place: usize) -> u64 {
    state.places[place].pops[0].stock[good(rules, SALT)]
}

#[test]
fn a_peasant_home_36_hours_out_gets_its_share_of_a_year() {
    let mut rules = rules();
    recipe_of(&mut rules, RecipeInput::Good(SALT.to_owned()), 1000, 1, 100);
    let oats = good(&rules, "oats");
    // Of its 365 pounds, 750 per-mille of a half; and none past the salt reach. Beside the maker other things come too.
    for (hours, brought) in [(0, 273), (36, 136), (80, 0)] {
        let mut world = world(&rules, &[("home", 40)], &["maker"]);
        let works = add_workshop(&rules, &mut world.places[0]);
        let made = [("maker", SALT, 9, 1000), ("maker", "oats", 9, 100_000)];
        let handoff = handoff(&rules, &world, &made);
        let mut table = Table::new(&[("home", "maker", hours)]);
        ok(&rules, &mut world, &handoff, &mut table);
        assert_eq!(salt(&rules, &world, 0), brought, "{hours}");
        // Food and the workshop's salt keep the peasants' limit.
        let place = &world.places[0];
        assert_eq!(place.pops[0].stock[oats] > 0, hours == 0, "{hours}");
        let at_work = place.buildings[works].stock[good(&rules, SALT)];
        assert_eq!(at_work > 0, hours == 0, "{hours}");
        // The network is asked for ways as far as the salt reach.
        assert!(!table.farthest.is_empty());
        assert!(
            table
                .farthest
                .iter()
                .all(|far| *far == ratio(999 * 144, 2000))
        );
    }
}

#[test]
fn a_home_is_brought_no_more_than_its_year() {
    let rules = rules();
    let mut world = world(&rules, &[("home", 40)], &["maker"]);
    let index = good(&rules, SALT);
    // 300 of its 365 pounds, 50 of them in its account at the storehouse.
    let place = &mut world.places[0];
    let house = crate::swap_tests::add_building(&rules, place, "storehouse", 1);
    place.buildings[house].method_levels = vec![1; 3];
    let mut accounts = crate::empty_storehouse_accounts(&rules, 1);
    accounts.pops[0][index] = 50;
    place.buildings[house].stock[index] = 50;
    place.buildings[house].storehouse_accounts = Some(accounts);
    place.pops[0].stock[index] = 250;
    let handoff = handoff(&rules, &world, &[("maker", SALT, 9, 1000)]);
    let mut table = Table::new(&[("home", "maker", 0)]);
    let report = ok(&rules, &mut world, &handoff, &mut table);
    assert_eq!(report.goods[index], (65, 1));
}

#[test]
fn a_home_that_asks_may_get_nothing() {
    let rules = rules();
    let brought = |report: &ImportReport| report.goods.iter().map(|(units, _)| units).sum::<u64>();
    // The one maker in reach made none, though it has some to spare, and also with a pan.
    for pan in [false, true] {
        let mut none = world(&rules, &[("home", 40)], &["maker"]);
        if pan {
            let farm = crate::swap_tests::add_building(&rules, &mut none.places[1], "farm", 1);
            let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
            let methods = kind.unwrap().methods.iter();
            none.places[1].buildings[farm].method_levels = methods
                .map(|method| u32::from(method.id == "salt_boiling"))
                .collect();
        }
        let made = handoff(&rules, &none, &[("maker", SALT, 0, 1000)]);
        let mut table = Table::new(&[("home", "maker", 36)]);
        assert_eq!(
            brought(&ok(&rules, &mut none, &made, &mut table)),
            0,
            "{pan}"
        );
    }
    // An earlier home takes all that the maker has to spare.
    let mut taken = world(&rules, &[("early", 40), ("late", 40)], &["maker"]);
    let made = handoff(&rules, &taken, &[("maker", SALT, 9, 136)]);
    let mut table = Table::new(&[("early", "maker", 36), ("late", "maker", 36)]);
    assert_eq!(brought(&ok(&rules, &mut taken, &made, &mut table)), 136);
    assert_eq!([0, 1].map(|home| salt(&rules, &taken, home)), [136, 0]);
    // One person 71 hours out: 13 per-mille of ten pounds.
    let mut one = world(&rules, &[("home", 1)], &["maker"]);
    let made = handoff(&rules, &one, &[("maker", SALT, 9, 1000)]);
    let mut table = Table::new(&[("home", "maker", 71)]);
    assert_eq!(brought(&ok(&rules, &mut one, &made, &mut table)), 0);
}

#[test]
fn salt_comes_from_who_made_it() {
    // The first maker was asked for salt and made none in the year; nobody asked the second, and it has some to spare.
    let rules = rules();
    let mut world = world(&rules, &[("home", 40), ("other", 40)], &["asked", "maker"]);
    let made = [("asked", SALT, 0, 1000), ("maker", SALT, 9, 1000)];
    let handoff = handoff(&rules, &world, &made);
    let mut table = Table::new(&[("home", "maker", 36), ("other", "asked", 36)]);
    ok(&rules, &mut world, &handoff, &mut table);
    assert_eq!([0, 1].map(|home| salt(&rules, &world, home)), [136, 0]);
}

#[test]
fn a_household_without_a_limit_asks_for_salt_alone_where_another_has_one() {
    let mut rules = rules();
    let oats = good(&rules, "oats");
    rules.expedition.limit_hours.remove("peasant");
    let brought = |rules: &Rules| {
        let mut world = world(rules, &[("home", 40)], &["maker"]);
        let made = [("maker", SALT, 9, 1000), ("maker", "oats", 9, 100_000)];
        let handoff = handoff(rules, &world, &made);
        let mut table = Table::new(&[("home", "maker", 0)]);
        ok(rules, &mut world, &handoff, &mut table);
        (salt(rules, &world, 0), world.places[0].pops[0].stock[oats])
    };
    // 750 per-mille of the 365 pounds.
    assert_eq!(brought(&rules), (273, 0));
    rules.expedition.limit_hours.clear();
    assert_eq!(brought(&rules), (0, 0));
}
