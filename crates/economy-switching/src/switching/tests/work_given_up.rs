//! The margin rests on what the levels given up earn, whatever takes their place (CK-784).

use super::butchers::{animal, herd_farm};
use super::chains::coast;
use super::*;
use crate::tests::good_at;

fn money(value: i64) -> SignedFraction {
    let size = Fraction::integer(u128::from(value.unsigned_abs()));
    let none = Fraction::integer(0);
    if value < 0 {
        SignedFraction::difference(&none, &size)
    } else {
        SignedFraction::difference(&size, &none)
    }
}

fn units(value: u128) -> Fraction {
    Fraction::integer(value)
}

/// What a move gains whose levels given up make `old` themselves, when the building's year goes from `before` to `after`, and
/// is `vacant` without them.
fn weighed(
    rules: &Rules,
    (old, new): (u128, u128),
    [before, after, vacant]: [i64; 3],
    losses: u128,
) -> SignedFraction {
    let (before, after) = (money(before), money(after));
    let staying = units(old).add(&positive_difference(&before, &after));
    let switching = units(new).add(&positive_difference(&after, &before));
    let earned = earned(&units(old), &before, &money(vacant));
    let (losses, none) = (units(losses), units(0));
    gain(
        &switching,
        &staying,
        [&losses, &none, &none],
        &margin(rules, &earned),
    )
}

#[test]
fn work_that_earns_through_the_year_alone_has_its_margin() {
    let rules = crate::fixtures::shipped();
    // A milker brings 100 to a year in which the rest earns the same with and without it.
    for rest in [500, 0, -700, 90_000] {
        let gain = |more| weighed(&rules, (0, 0), [rest + 100, rest + more, rest], 0);
        assert_eq!(gain(120), money(0), "{rest}");
        assert_eq!(gain(121), money(1), "{rest}");
        // Other work that only brings the old earnings back leaves the margin at 20.
        assert_eq!(gain(100), money(-20), "{rest}");
    }
}

#[test]
fn the_margin_counts_a_level_s_own_output_and_the_year_together() {
    let mut rules = crate::fixtures::shipped();
    assert_eq!(earned(&units(100), &money(-40), &money(-10)), units(70));
    // A gain of 34 before losses of 20.
    let gain = |rules: &Rules| weighed(rules, (100, 134), [-40, -40, -10], 20);
    assert_eq!(gain(&rules), money(0));
    rules.method_switch_margin_pm = 100;
    assert_eq!(gain(&rules), money(7));
    // Work whose going helps the rest by as much as it makes earns nothing.
    for better in [60, 61, 500] {
        let earned = earned(&units(100), &money(-40), &money(better));
        assert_eq!(earned, units(0), "{better}");
    }
}

#[test]
fn a_set_of_levels_is_priced_once() {
    let mut given_up = GivenUp::default();
    assert_eq!(given_up.plan(&[], false), None);
    let slots = [&[3, 1][..], &[2, 1], &[1, 3], &[1], &[1, 2]];
    let slots = slots.map(|set| given_up.plan(set, false).unwrap());
    assert_eq!(slots, [0, 1, 0, 2, 1]);
    assert_eq!(given_up.sets, [vec![1, 3], vec![1, 2], vec![1]]);
    assert_eq!(given_up.plan(&[1, 3], true), Some(3));
}

/// The first farm's winter look with these prices in thousandths and all other goods free.
fn look_of(rules: &Rules, place: &PlaceState, worth: &[(&str, u64)]) -> Look {
    let mut prices = vec![0; rules.goods.len()];
    for (id, price) in worth {
        prices[good_at(rules, id)] = *price;
    }
    let jobs = BTreeMap::new();
    look_in_year(rules, place, &coast(), 0, 12, Some(769), &prices, &jobs).unwrap()
}

/// The margin that a move was asked for.
fn margin_of(item: &MoveLook) -> Fraction {
    let before = gain(
        &item.switching,
        &item.staying,
        [&item.unpaid, &item.slow_start, &item.herd_cost],
        &units(0),
    );
    positive_difference(&before, &item.surplus)
}

/// The margins of the moves by the levels that they give up.
fn margins(look: &Look) -> BTreeMap<Vec<u32>, Vec<Fraction>> {
    let mut margins = BTreeMap::<_, Vec<_>>::new();
    for item in &look.moves {
        let sources = item.plan.as_ref().unwrap().sources.clone();
        margins.entry(sources).or_default().push(margin_of(item));
    }
    margins
}

#[test]
fn the_last_pasture_earns_the_growth_of_its_herd() {
    let rules = crate::fixtures::shipped();
    let place = herd_farm(&rules, &[("cattle_herding", 1)], ("cattle", 17), 400, 8);
    let whole = place.clone();
    let look = look_of(&rules, &place, &[("cattle", 2_400_000)]);
    assert_eq!(place, whole);
    let margins = margins(&look);
    let given_up = &margins[&vec![0]];
    assert!(given_up.len() > 1);
    // Nine more head by the end of the year, month by month, at 2,400 each, and a fifth of that.
    let margin = units(9 * 2_400_000 / 5);
    assert!(given_up.iter().all(|asked| *asked == margin));
}

#[test]
fn the_last_pigs_earn_the_meat_of_their_increase_and_not_that_of_the_herd() {
    let rules = crate::fixtures::shipped();
    let levels = [("pig_keeping", 1), ("butchering", 1)];
    let place = herd_farm(&rules, &levels, ("pigs", 42), 400, 8);
    let look = look_of(&rules, &place, &[("pigs", 600_000), ("pork", 10_500)]);
    let margins = margins(&look);
    for (set, all) in &margins {
        assert!(all.iter().all(|margin| margin == &all[0]), "{set:?}");
    }
    // 59 pigs are cut up in the year with the pigs and 42 are left. The year without them has no meat of the 42.
    assert_eq!(margins[&vec![0]][0], Fraction::ratio(145_375_587, 10));
}

#[test]
fn free_space_and_a_rate_of_nothing_ask_for_no_margin() {
    let mut rules = crate::fixtures::shipped();
    let levels = [("cattle_herding", 2), ("milking", 1)];
    let mut place = herd_farm(&rules, &levels, ("cattle", 30), 400, 8);
    place.buildings[0].units += 1;
    let worth = [("cattle", 2_400_000), ("cow_milk", 2000), ("beef", 7000)];
    let asked = margins(&look_of(&rules, &place, &worth));
    assert!(asked[&Vec::new()].iter().all(|margin| *margin == units(0)));
    assert!(asked.iter().any(|(_, all)| all[0].positive()));
    for (set, all) in &asked {
        assert!(all.iter().all(|margin| margin == &all[0]), "{set:?}");
    }
    rules.method_switch_margin_pm = 0;
    rules.invalidate_derived_caches();
    let asked = margins(&look_of(&rules, &place, &worth));
    assert!(asked.values().flatten().all(|margin| *margin == units(0)));
}

/// The first farm's year once these levels are gone, started in December.
fn without(rules: &Rules, place: &PlaceState, gone: &[u32]) -> ReplayInput {
    let building = &place.buildings[0];
    let def = definition(rules, building).unwrap();
    let vacant = candidate_for_move(
        rules,
        place,
        building,
        def,
        0,
        gone,
        &[],
        769,
        12,
        &place.prices_milli,
        &crate::FarmlandQuality::uniform(1000),
        ck_sim::GameTime::from_date(crate::fixtures::noon(769, 12, 1)).unwrap(),
        0,
    )
    .unwrap();
    vacant_year(rules, place, building, def, vacant).unwrap()
}

/// The numbers of the first farm's levels of a method.
fn numbers(rules: &Rules, place: &PlaceState, id: &str) -> Vec<u32> {
    let building = &place.buildings[0];
    let def = definition(rules, building).unwrap();
    let mut methods = def.methods.iter();
    let method = methods.position(|method| method.id == id).unwrap();
    let records = building.level_records.iter();
    let of = records.filter(|record| record.method as usize == method);
    of.map(|record| record.number).collect()
}

#[test]
fn a_herd_that_loses_room_starts_the_vacant_year_at_its_smaller_standard() {
    let rules = crate::fixtures::shipped();
    let levels = [("cattle_herding", 2), ("sheep_herding", 1)];
    let mut place = herd_farm(&rules, &levels, ("cattle", 34), 400, 8);
    let (cattle, sheep) = (animal(&rules, "cattle"), animal(&rules, "sheep"));
    let building = &mut place.buildings[0];
    building.herds[sheep] = 60;
    for (flock, fleece) in [("cattle", 34_000), ("sheep", 60_000)] {
        building.recipe_state.fleece.insert(flock.into(), fleece);
    }
    let pastures = numbers(&rules, &place, "cattle_herding");
    // One pasture of 25 keeps 17 of the 34, with their share of the fleece. The sheep are as they were.
    let one = without(&rules, &place, &pastures[1..]).building;
    assert_eq!((one.herds[cattle], one.herds[sheep]), (17, 60));
    assert_eq!(one.recipe_state.fleece["cattle"], 17_000);
    assert_eq!(one.recipe_state.fleece["sheep"], 60_000);
    let none = without(&rules, &place, &pastures).building;
    assert_eq!((none.herds[cattle], none.herds[sheep]), (0, 60));
    // A paused pasture gives its herd room too.
    let paused = |record: &&mut LevelRecord| record.number == pastures[1];
    let mut records = place.buildings[0].level_records.iter_mut();
    records.find(paused).unwrap().paused = true;
    let one = without(&rules, &place, &pastures[1..]).building;
    assert_eq!(one.herds[cattle], 17);
    let all = without(&rules, &place, &[0, 1, 2]).building;
    assert!(all.level_records.is_empty());
    assert_eq!((all.herds[cattle], all.herds[sheep]), (0, 0));
}

#[test]
fn a_maker_and_its_user_are_missed_together() {
    let rules = crate::fixtures::shipped();
    let pigs = ("pig_keeping", 2);
    let farm = |levels: &[(&str, u32)]| herd_farm(&rules, levels, ("pigs", 40), 400, 8);
    let whole = farm(&[pigs, ("butchering", 1), ("meat_salting", 1)]);
    let def = definition(&rules, &whole.buildings[0]).unwrap();
    let year = |place: &PlaceState, gone: Option<&[u32]>| {
        let context = LookUpkeep {
            place,
            quality: &crate::FarmlandQuality::uniform(1000),
            reserved: &vec![0; rules.goods.len()],
            spare: &[],
            salting: None,
        };
        let prices = &place.prices_milli;
        if let Some(gone) = gone {
            let left = without(&rules, place, gone);
            joint_projection_with_upkeep(
                &rules,
                &left.building,
                def,
                &left.pools,
                &left.staff,
                left.manager,
                769,
                12,
                prices,
                Some(&context),
                Some(&left.nominal_staff),
            )
        } else {
            let building = &place.buildings[0];
            current_joint_projection(&rules, building, def, 769, 12, prices, &context)
        }
        .unwrap()
    };
    let (butchers, salters) = (
        numbers(&rules, &whole, "butchering"),
        numbers(&rules, &whole, "meat_salting"),
    );
    // The year without some levels is that of a farm that never had them.
    for (gone, rest) in [
        ([&butchers[..], &salters].concat(), &[pigs][..]),
        (salters.clone(), &[pigs, ("butchering", 1)]),
        (butchers.clone(), &[pigs, ("meat_salting", 1)]),
    ] {
        let (left, never) = (year(&whole, Some(&gone)), year(&farm(rest), None));
        assert_eq!(left.output, never.output, "{rest:?}");
        assert_eq!((&left.cut, &left.used), (&never.cut, &never.used));
        assert_eq!((&left.debit, &left.growth), (&never.debit, &never.growth));
    }
    let pork = good_at(&rules, "pork");
    assert!(year(&whole, None).cut[pork].positive());
}
