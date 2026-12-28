//! CK-787: the places that boil salt are asked for the salt of the places in their reach.

use super::*;
use crate::opening::imports::tests::common::Table;
use crate::salt_asks::asks;

const SALT: &str = "salt_boiling";

/// A place by the sea with forest of its own for the camp listed for it.
fn coast() -> LandCounts {
    LandCounts {
        sea: 1,
        ..land(4, 0, &[])
    }
}

/// A place by the sea where nothing burns, so that it boils no salt.
fn bare() -> LandCounts {
    LandCounts {
        sea: 1,
        ..land(0, 0, &[])
    }
}

/// What the places are asked for, from a start with nothing asked.
fn asked(places: &[(&str, StartOverride, &LandCounts)], mut ways: Table) -> Vec<(String, u128)> {
    let rules = rules(20);
    let (state, _) = begin(&rules, 6, places);
    let asked = asks(&rules, &state, &mut ways).unwrap();
    asked.into_iter().collect()
}

fn of(asks: &[(&str, u128)]) -> Vec<(String, u128)> {
    let asks = asks.iter();
    asks.map(|(id, asked)| ((*id).to_owned(), *asked)).collect()
}

/// So many levels that boil salt at a place.
fn pans(rules: &Rules, place: &PlaceState) -> usize {
    let buildings = place.buildings.iter().map(|building| {
        let kind = rules.buildings.iter().find(|kind| kind.id == building.kind);
        let records = building.level_records.iter();
        records
            .filter(|record| kind.unwrap().methods[record.method as usize].id == SALT)
            .count()
    });
    buildings.sum()
}

#[test]
fn a_places_year_is_asked_of_the_salt_places_it_reaches_by_its_nearness() {
    let (coast, bare, inland) = (coast(), bare(), land(4, 0, &[]));
    let home = || people(40, 0, 0);
    let two = [
        ("a", listed(1), &coast),
        ("b", listed(1), &coast),
        ("home", home(), &inland),
    ];
    // 365 pounds, by 500 and 750 per-mille, to two places.
    let even = Table::new(&[("home", "a", 36), ("home", "b", 36)]);
    assert_eq!(asked(&two, even), of(&[("a", 68), ("b", 68)]));
    // The hours out count, and not those of the way back: 666 per-mille at 24 hours.
    let uneven = Table::new(&[("home", "a", 36), ("home", "b", 24)]).one_way("b", "home", 60);
    assert_eq!(asked(&two, uneven), of(&[("a", 68), ("b", 91)]));
    // The second boils none: the first is asked for all, and by the second too if it is in reach.
    let one = [
        ("a", listed(1), &coast),
        ("b", home(), &bare),
        ("home", home(), &inland),
    ];
    let apart = [("home", "a", 36), ("home", "b", 36), ("a", "b", 90)];
    assert_eq!(asked(&one, Table::new(&apart)), of(&[("a", 136)]));
    let near = [("home", "a", 36), ("home", "b", 36), ("a", "b", 36)];
    assert_eq!(asked(&one, Table::new(&near)), of(&[("a", 272)]));
    assert_eq!(asked(&one, Table::new(&[("home", "a", 90)])), []);
}

#[test]
fn the_people_of_a_place_are_asked_for_as_one() {
    let (coast, inland) = (coast(), land(4, 0, &[]));
    // 13 and 27 people, whose years rounded up apart are 119 and 247 pounds.
    let mut split = people(40, 0, 0);
    split.pagan_share_pm = Some(325);
    let places = [("a", listed(1), &coast), ("home", split, &inland)];
    let ways = || Table::new(&[("home", "a", 0)]);
    assert_eq!(asked(&places, ways()), of(&[("a", 273)]));

    // At a seat the noble and the hands taken on count too, as the first build leaves them.
    let rules = rules(20);
    let mut data = start_data(None, 0, 0, 6);
    let noble = NobleStart {
        culture: "ulaid".into(),
        religion: "christianity".into(),
        people: 10,
        demesne_levels: 1,
    };
    data.nobles.insert("home".into(), noble);
    let places = [
        ("a", listed(1), &coast),
        ("home", people(40, 0, 0), &inland),
    ];
    let (state, _) = begin_with(&rules, data, &places, None);
    let people = |kind: &str| {
        let pops = state.places[1].pops.iter().filter(|pop| pop.kind == kind);
        pops.map(|pop| pop.workers + pop.dependents).sum::<u64>()
    };
    let all = ["peasant", "noble", "labourer"].map(people);
    assert_eq!(all[..2], [40, 10]);
    assert!(all[2] > 0);
    let year = (u128::from(all.iter().sum::<u64>()) * 25 * 365).div_ceil(1000);
    let asked = asks(&rules, &state, &mut ways()).unwrap();
    assert_eq!(asked["a"], year * 750 / 1000);
}

#[test]
fn a_place_is_asked_for_salt_by_what_its_levels_make() {
    let rules = rules(20);
    let (coast, inland) = (coast(), land(4, 0, &[]));
    let places = [
        ("a", listed(1), &coast),
        ("home", people(40, 0, 0), &inland),
    ];
    let (state, _) = begin(&rules, 6, &places);
    assert_eq!(pans(&rules, &state.places[0]), 1);
    // The same level that burns the same fuel, but for fish.
    let mut curers = rules.clone();
    for method in curers
        .buildings
        .iter_mut()
        .flat_map(|kind| &mut kind.methods)
    {
        for recipe in method.recipes.iter_mut().filter(|_| method.id == SALT) {
            recipe.outputs_milli = [("smoked_fish".to_owned(), 1000)].into();
        }
    }
    let mut ways = Table::new(&[("home", "a", 0)]);
    assert!(asks(&curers, &state, &mut ways).unwrap().is_empty());
    // Where no kind of household has a limit, nobody asks.
    let mut still = rules.clone();
    still.expedition.limit_hours.clear();
    assert!(asks(&still, &state, &mut ways).unwrap().is_empty());
    assert_eq!(asks(&rules, &state, &mut ways).unwrap()["a"], 273);
}

#[test]
fn the_start_with_routes_boils_for_the_places_in_reach() {
    let rules = rules(20);
    let (coast, inland) = (coast(), land(4, 0, &[]));
    let start = |homes: u64, land: &LandCounts, ways: Option<&mut dyn Ways>| {
        let places = [
            ("a", listed(1), land),
            ("home", people(homes, 0, 0), &inland),
        ];
        begin_with(&rules, start_data(None, 0, 0, 8), &places, ways)
    };
    let mut ways = Table::new(&[("home", "a", 0)]);
    // Its own 913 pounds and 273 are one level's work; with 6,844 more it takes two.
    for (homes, levels) in [(40, 1), (1000, 2)] {
        let (alone, _) = start(homes, &coast, None);
        let (now, _) = start(homes, &coast, Some(&mut ways));
        assert_eq!(pans(&rules, &alone.places[0]), 1, "{homes}");
        assert_eq!(pans(&rules, &now.places[0]), levels, "{homes}");
        // There is ground and work to spare: the households and the claims are the same, and so is every other place.
        let people = |state: &EconomyState| {
            let pops = state.places.iter().flat_map(|place| &place.pops);
            pops.map(|pop| (pop.id, pop.workers, pop.dependents))
                .collect::<Vec<_>>()
        };
        assert_eq!(people(&now), people(&alone), "{homes}");
        assert_eq!(
            cuts(&rules, &now.places[0]),
            cuts(&rules, &alone.places[0]),
            "{homes}"
        );
        assert_eq!(now.places[1], alone.places[1], "{homes}");
        assert_eq!(now == alone, levels == 1, "{homes}");
    }
    // Away from the sea nobody boils, and the start with routes is the start without.
    assert_eq!(
        start(1000, &inland, Some(&mut ways)),
        start(1000, &inland, None)
    );
}

#[test]
fn the_start_is_the_second_build_where_another_pan_takes_hands_on() {
    let mut rules = rules(20);
    // The seat's demesne only boils salt, and nobody else does.
    for kind in &mut rules.buildings {
        let seat = kind.id == "demesne";
        kind.methods.retain(|method| (method.id == SALT) == seat);
    }
    let (coast, inland) = (coast(), land(4, 0, &[]));
    let mut data = start_data(None, 0, 0, 6);
    let noble = NobleStart {
        culture: "ulaid".into(),
        religion: "christianity".into(),
        people: 10,
        demesne_levels: 1,
    };
    data.nobles.insert("a".into(), noble);
    let places = [
        ("a", listed(1), &coast),
        ("home", people(1000, 0, 0), &inland),
    ];
    let mut ways = Table::new(&[("home", "a", 0)]);
    let (first, _) = begin_with(&rules, data.clone(), &places, None);
    let (second, _) = begin_with(&rules, data, &places, Some(&mut ways));
    let hands = |state: &EconomyState| {
        let pops = state.places[0].pops.iter();
        let hired = pops.filter(|pop| pop.kind == "labourer");
        hired.map(|pop| pop.workers).sum::<u64>()
    };
    assert_eq!(
        [&first, &second].map(|state| pans(&rules, &state.places[0])),
        [1, 2]
    );
    assert_eq!(hands(&second), hands(&first) + 2);
}
