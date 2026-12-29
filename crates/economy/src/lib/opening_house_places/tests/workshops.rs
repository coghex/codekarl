//! CK-821: the start keeps peasants for workshops and camps, who become labourers there.

use super::*;
use crate::{assign_opening_owners, craft_workshop, resolve_owner_shares, validate_level_records};

/// Places of the farm; the workshops; the men (peasants, labourers, clergy); the peasants kept for smithy and camp and the labourers who
/// start there; and who ends in smithy, camp and farm (peasants and labourers there).
type Case<'a> = (
    u32,
    &'a [(&'a str, Option<u64>)],
    [u64; 3],
    [u64; 4],
    [u64; 4],
);

/// A place without estates: a farm with so many places, and one level of each of these workshops, a camp with its fuel hands.
fn village(farm: u32, shops: &[(&str, Option<u64>)], men: [u64; 3]) -> Fort {
    let rules = rules_with_places(&[("farm", "mixed_farming", "peasant_labour", farm.max(1))]);
    let mut fort = Fort::new(rules, None, |defaults| {
        (defaults.monastery_levels, defaults.storehouse_levels) = (0, 0);
    });
    fort.methods("farm", if farm > 0 { &["mixed_farming"] } else { &[] });
    for (kind, men) in ["peasant", "labourer", "clergy"].into_iter().zip(men) {
        fort.people(kind, adults(0, men));
    }
    for &(kind, fuel_hands) in shops {
        add_shop(&mut fort, kind, fuel_hands);
    }
    fort
}

fn add_shop(fort: &mut Fort, kind: &str, fuel_hands: Option<u64>) {
    let place = &mut fort.state.places[0];
    let mut shop = craft_workshop(&fort.rules, place.pops.len(), "smithy", 1, None).unwrap();
    shop.kind = kind.into();
    if kind == "lumber_camp" {
        shop.owner_type = Some("peasant".into());
    }
    if let Some(hands) = fuel_hands {
        shop.fuel_hands.insert("fellers".into(), hands);
    }
    place.buildings.push(shop);
    for pop in &mut place.pops {
        pop.employment.push(crate::Employment::default());
    }
    let def = fort.rules.buildings.iter().find(|def| def.id == kind);
    let method = def.unwrap().methods[0].id.clone();
    fort.levels(kind, &[(&method, 1)]);
}

/// The start's own hiring. No peasant works in a workshop or camp after it.
fn start(fort: &mut Fort) {
    let place = &mut fort.state.places[0];
    let held = crate::fill_starting_employment(&fort.rules, &mut place.pops, &mut place.buildings);
    assign_opening_owners(&place.pops, &mut place.buildings);
    for building in &place.buildings {
        if crate::is_workshop_or_camp(&building.kind) {
            let mut rows = place.pops.iter().zip(&building.employment);
            assert!(rows.all(|(pop, row)| pop.kind != "peasant" || row.workers == 0));
        }
    }
    fort.state.opening_peasant_reservations.0 = vec![held];
}

/// The men of a kind in a building's one job.
fn men(fort: &Fort, building: &str, job: &str, kind: &str) -> u64 {
    let (women, men) = fort.at_work(building, job, kind);
    assert_eq!(women, 0);
    men
}

#[test]
fn ck821_peasants_and_labourers_come_to_farm_smithy_and_camp_in_order() {
    let smithy = ("smithy", None);
    let camp = |hands| ("lumber_camp", Some(hands));
    let cases: [Case<'_>; 8] = [
        // The smithy stands before the camp, though the last turn offers the camp first.
        (0, &[smithy, camp(2)], [2, 0, 0], [2, 0, 0, 0], [2, 0, 0, 0]),
        // One of each: both to the smithy, none to the farm.
        (2, &[smithy], [1, 1, 0], [1, 0, 1, 0], [2, 0, 0, 0]),
        // A labourer left over comes to the farm once the camp has its fuel hands, before the camp's other places.
        (2, &[smithy, camp(1)], [2, 2, 0], [2, 0, 0, 1], [2, 1, 0, 1]),
        // Two kept places are taken; the labourer stays without work.
        (0, &[smithy], [2, 1, 0], [2, 0, 0, 0], [2, 0, 0, 0]),
        // Labourers fill the camp above its fuel hands, but for the two kept places.
        (0, &[camp(2)], [2, 10, 0], [0, 2, 0, 8], [0, 10, 0, 0]),
        // Too few men: the farm waits.
        (4, &[smithy, camp(2)], [4, 0, 0], [2, 2, 0, 0], [2, 2, 0, 0]),
        // Men enough: the farm goes before the camp's other places, which come last.
        (
            4,
            &[smithy, camp(4)],
            [16, 0, 0],
            [2, 4, 0, 0],
            [2, 10, 4, 0],
        ),
        // A camp that nobody measured takes all it can in its first turn.
        (
            4,
            &[("lumber_camp", None)],
            [12, 0, 0],
            [0, 10, 0, 0],
            [0, 10, 2, 0],
        ),
    ];
    for (farm, shops, people, started, expected) in cases {
        let mut fort = village(farm, shops, people);
        let heads = fort.heads();
        let shop = |fort: &Fort, kind: &str, job: &str| {
            let stands = shops.iter().any(|(shop, _)| *shop == kind);
            if stands {
                men(fort, kind, job, "labourer")
            } else {
                0
            }
        };
        let hands = |fort: &Fort| {
            [("smithy", "smiths"), ("lumber_camp", "fellers")]
                .map(|(kind, job)| shop(fort, kind, job))
        };
        start(&mut fort);
        let kept = ["smithy", "lumber_camp"].map(|kind| {
            let held = fort.state.opening_peasant_reservations.0[0].iter();
            let there = held.filter(|kept| fort.place().buildings[kept.building].kind == kind);
            u64::try_from(there.count()).unwrap()
        });
        let at_work = hands(&fort);
        let before = [kept[0], kept[1], at_work[0], at_work[1]];
        assert_eq!(before, started, "{farm} {shops:?} {people:?}");
        fort.turn();
        let shops_after = hands(&fort);
        let ended = [
            shops_after[0],
            shops_after[1],
            men(&fort, "farm", "peasant_labour", "peasant"),
            men(&fort, "farm", "peasant_labour", "labourer"),
        ];
        assert_eq!(ended, expected, "{farm} {shops:?} {people:?}");
        // Whoever came to a workshop since is a peasant who became a labourer.
        let promoted = expected[0] + expected[1] - started[2] - started[3];
        assert_eq!(fort.cells("peasant"), &adults(0, people[0] - promoted));
        assert_eq!(fort.cells("labourer"), &adults(0, people[1] + promoted));
        assert_eq!(fort.heads(), heads);
        assert!(fort.state.opening_peasant_reservations.0.is_empty());
        validate_level_records(&fort.rules, &fort.state).unwrap();
    }
}

#[test]
fn ck821_a_camp_partly_staffed_takes_its_fuel_hands_before_the_smithy_and_the_rest_last() {
    for (at_work, camp) in [(3, 7), (4, 8)] {
        let shops = [("smithy", None), ("lumber_camp", Some(4))];
        let mut fort = village(0, &shops, [6, at_work, 0]);
        fort.staff("lumber_camp", "fellers", "labourer", 0, at_work);
        // Nobody is kept: the last turn asks the camp first, up to its fuel hands.
        fort.turn();
        let camps = men(&fort, "lumber_camp", "fellers", "labourer");
        assert_eq!(men(&fort, "smithy", "smiths", "labourer"), 2);
        assert_eq!(camps, camp);
    }
}

#[test]
fn ck821_a_named_man_leaves_his_place_to_the_next() {
    let mut fort = village(0, &[("smithy", None)], [1, 0, 0]);
    let first = fort.slot("peasant");
    let second = fort.second("peasant", adults(0, 1));
    let shop = fort.building("smithy");
    start(&mut fort);
    let held = &fort.state.opening_peasant_reservations.0[0];
    let slots: Vec<_> = held.iter().map(|kept| kept.giver_slot).collect();
    assert_eq!(slots, [first, second]);
    let mut named = vec![Population::default(); fort.place().pops.len()];
    named[first] = adults(0, 1);
    let people = OpeningPeople {
        seed: 4,
        named: &BTreeMap::from([("fort".to_owned(), named)]),
    };
    let (rules, state) = (&fort.rules, &mut fort.state);
    fill_house_places(rules, &fort.data, &fort.starts, START, &people, state).unwrap();
    let place = fort.place();
    assert_eq!(place.pops[first].cells, adults(0, 1));
    assert_eq!(place.pops[second].cells, Population::default());
    let hired = place.buildings[shop].employment.iter();
    assert_eq!(hired.map(|row| row.workers).sum::<u64>(), 1);
}

#[test]
fn ck821_a_woman_is_kept_for_a_camp_within_its_tenth() {
    let mut fort = village(0, &[("lumber_camp", None)], [0; 3]);
    fort.people("peasant", adults(5, 3));
    start(&mut fort);
    let camp = fort.building("lumber_camp");
    fort.turn();
    assert_eq!(fort.at_work("lumber_camp", "fellers", "labourer"), (1, 3));
    // The place was taken by a woman against the call, which moves no carry.
    let carries = &fort.place().buildings[camp].hire_carries;
    assert_eq!(carries["fellers"], HireCarry::default());
}

#[test]
fn ck821_a_smithy_keeps_its_peasants_beside_a_monastery_and_monks_take_the_herds() {
    let mut fort = Fort::new(shipped(), None, |_| {});
    fort.methods("farm", &[]);
    fort.methods("monastery", &["cattle_herding"]);
    fort.people("peasant", adults(0, 2));
    fort.people("labourer", Population::default());
    fort.people("clergy", adults(0, 8));
    add_shop(&mut fort, "smithy", None);
    start(&mut fort);
    fort.turn();
    assert_eq!(fort.at_work("smithy", "smiths", "labourer"), (0, 2));
    assert_eq!(fort.at_work("monastery", "herders", "clergy"), (0, 2));
    assert_eq!(fort.at_work("monastery", "herders", "labourer"), (0, 0));
}

#[test]
fn ck821_a_labourer_and_a_monk_own_the_smithy_they_work_in() {
    let mut fort = village(0, &[("smithy", None)], [1, 0, 5]);
    start(&mut fort);
    fort.turn();
    let owners = ["labourer", "clergy"].map(|kind| fort.slot(kind));
    let shop = fort.building("smithy");
    let shares = resolve_owner_shares(&mut fort.state.places[0], shop).unwrap();
    assert_eq!(owners.map(|slot| shares[slot]), [500, 500]);
}

#[test]
fn ck821_who_owns_follows_the_last_peasants_out_of_their_household() {
    // The one peasant goes to the smithy. The wright's workshop, where nobody works, and the camp stay without peasants.
    let shops = [("smithy", None), ("wright", None), ("lumber_camp", Some(1))];
    let mut fort = village(0, &shops, [1, 0, 0]);
    start(&mut fort);
    let peasants = u32::try_from(fort.slot("peasant")).unwrap();
    let wright = fort.building("wright");
    assert_eq!(fort.place().buildings[wright].opening_owner, Some(peasants));
    fort.turn();
    let labourers = u32::try_from(fort.slot("labourer")).unwrap();
    let place = fort.place();
    assert_eq!(place.buildings[wright].opening_owner, Some(labourers));
    let smithy = &place.buildings[fort.building("smithy")];
    assert_eq!(smithy.opening_owner, None);
    validate_level_records(&fort.rules, &fort.state).unwrap();

    // The peasants' camp goes to the labourers who work in it.
    let mut fort = village(0, &[("lumber_camp", Some(2))], [2, 0, 0]);
    start(&mut fort);
    fort.turn();
    let labourers = u32::try_from(fort.slot("labourer")).unwrap();
    let camp = &fort.place().buildings[fort.building("lumber_camp")];
    assert_eq!(camp.heir, Some(labourers));
    validate_level_records(&fort.rules, &fort.state).unwrap();
}

#[test]
fn ck821_a_seat_has_the_same_hands_with_a_smithy_beside_it() {
    let rosters = [false, true].map(|with_shops| {
        let (mut fort, _) = seat(&[("demesne_farming", 1), ("brewing", 1)], adults(1, 5));
        fort.people("noble", Population::default());
        fort.people("peasant", adults(0, 3));
        if with_shops {
            add_shop(&mut fort, "smithy", None);
            add_shop(&mut fort, "lumber_camp", Some(1));
        }
        start(&mut fort);
        fort.turn();
        let demesne = &fort.place().buildings[fort.building("demesne")];
        demesne.employment.clone()
    });
    assert_eq!(rosters[0], rosters[1]);
    assert!(
        rosters[0]
            .iter()
            .any(|row| row.jobs.contains_key("steward"))
    );
}

/// The household of a smithy's hands owns it and so may keep the storehouse, whether they are kept for the smithy or work there.
#[test]
fn ck821_the_third_man_of_a_smithys_household_keeps_the_storehouse() {
    // Five men have two left over for its two places: labourers, who are asked again, fill both in that one turn.
    for (kind, other, men_there, keepers) in [
        ("peasant", "labourer", 3, 1),
        ("labourer", "peasant", 3, 1),
        ("labourer", "peasant", 5, 2),
    ] {
        let mut fort = Fort::new(shipped(), None, |defaults| {
            (defaults.monastery_levels, defaults.storehouse_levels) = (0, 1);
        });
        fort.methods("farm", &[]);
        fort.people(kind, adults(0, men_there));
        fort.people(other, Population::default());
        fort.people("clergy", Population::default());
        add_shop(&mut fort, "smithy", None);
        let (store, shop) = (fort.building("storehouse"), fort.building("smithy"));
        fort.state.places[0].buildings.swap(store, shop);
        start(&mut fort);
        assert_eq!(men(&fort, "storehouse", "keepers", kind), keepers);
        fort.turn();
        assert_eq!(men(&fort, "storehouse", "keepers", kind), keepers);
        assert_eq!(men(&fort, "smithy", "smiths", "labourer"), 2);
    }
}

/// The peasant woman, whose household has a man kept for the smithy, keeps the storehouse. A labourer comes to the smithy after that, and
/// the others of the household are not asked for the storehouse's second place.
#[test]
fn ck821_a_storehouse_with_a_keeper_does_not_ask_again() {
    let mut fort = Fort::new(shipped(), None, |defaults| {
        (defaults.monastery_levels, defaults.storehouse_levels) = (0, 1);
    });
    fort.methods("farm", &[]);
    fort.people("peasant", adults(1, 1));
    fort.people("labourer", adults(0, 3));
    fort.people("clergy", Population::default());
    add_shop(&mut fort, "smithy", None);
    let (store, shop) = (fort.building("storehouse"), fort.building("smithy"));
    fort.state.places[0].buildings.swap(store, shop);
    start(&mut fort);
    assert_eq!(fort.at_work("smithy", "smiths", "labourer"), (0, 1));
    assert_eq!(fort.at_work("storehouse", "keepers", "peasant"), (1, 0));
    assert_eq!(fort.at_work("storehouse", "keepers", "labourer"), (0, 0));
}
