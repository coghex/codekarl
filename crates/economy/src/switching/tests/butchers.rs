//! What butchers short of tools make in a forecast year, and what their meat is worth (CK-783).

use super::chain_support::{FarmOf, place_of};
use super::chains::coast;
use super::more_food::eaters;
use super::place_food::field;
use super::*;
use crate::switching::more_food::Making;
use crate::tests::good_at;

fn base_prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}

/// Among the tools of a forecast: a stone and a stick from the place's own ground.
const GROUND: &str = "ground";

/// A year of a farm with one butchers' level that has work for `pigs` pigs with iron tools, and 40 pigs to take them from.
fn forecast(tools: &[(&str, u64)], pigs: u64) -> (Rules, JointProjection) {
    let (mut rules, mut place) = fixture(100, "oats");
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    let pig = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "pigs")
        .unwrap();
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.id == "butchering")
        .unwrap();
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[pig] = 40;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.herd_grazing_sums.fill(0);
    building.recipe_state.culture = Some("connachta".into());
    building.stock.fill(0);
    for &(id, units) in tools {
        if id == GROUND {
            building.local_tools = crate::fixtures::BOTH;
        } else {
            building.stock[good_at(&rules, id)] = units;
        }
    }
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    // A pig is 800 thousandths of a day, and 769 has 365 days.
    let staffed = pools
        .iter()
        .map(|_| ExactRatio::from_signed(i128::from(pigs) * 800, 365_000))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let prices = base_prices(&rules);
    let context = LookUpkeep {
        place: &place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let result = joint_projection_with_upkeep(
        &rules,
        &place.buildings[0],
        def,
        &pools,
        &staffed,
        1000,
        769,
        1,
        &prices,
        Some(&context),
        None,
    )
    .unwrap();
    (rules, result)
}

/// A year's pork is so many millionths of a pound, but for the part of a thousandth that each month drops.
fn assert_pork(made: &Fraction, millionths: u128) {
    let least = Fraction::ratio(millionths - 12_000, 1_000_000);
    let most = Fraction::ratio(millionths, 1_000_000);
    assert!(made.cmp(&least) == Ordering::Greater, "{made:?}");
    assert!(made.cmp(&most) != Ordering::Greater, "{made:?}");
}

#[test]
fn a_forecast_year_takes_as_many_pigs_as_the_tools_allow() {
    // Stone and hardwood in the store are no tools; those of the ground are (CK-778).
    let stored = [("stone", 5), ("hardwood", 5)];
    let ground = [(GROUND, 1)];
    for (tools, pork) in [
        (&[("iron_tools", 5)][..], 469_332),
        (&ground[..], 351_999),
        (&stored[..], 234_666),
        (&[][..], 234_666),
    ] {
        let (rules, year) = forecast(tools, 4);
        let good = good_at(&rules, "pork");
        assert_pork(&year.output[good], pork * 1000);
        assert_pork(&year.cut[good], pork * 1000);
    }
}

#[test]
fn a_year_that_ends_halfway_through_a_pig_pays_for_the_whole_animal_and_half_its_meat() {
    let (rules, year) = forecast(&[], 3);
    let good = good_at(&rules, "pork");
    assert_pork(&year.output[good], 175_999_500);
    // The two animals are charged, and beside them nothing but upkeep.
    let price = u128::from(rules.goods[good_at(&rules, "pigs")].base_price * 1000);
    assert!(year.debit.cmp(&Fraction::integer(2 * price)) != Ordering::Less);
    assert!(year.debit.cmp(&Fraction::integer(3 * price)) == Ordering::Less);
}

/// Wants for `units` of a good and nothing else.
fn wants(rules: &Rules, good: usize, units: u128) -> Wanted {
    let mut goods = vec![Fraction::integer(0); rules.goods.len()];
    goods[good] = Fraction::integer(units);
    Wanted {
        jobs: vec![Fraction::integer(0); goods.len()],
        goods,
        heat: Fraction::integer(0),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh: FreshWants::default(),
    }
}

/// `units` of one good.
fn only(rules: &Rules, good: usize, units: Fraction) -> Vec<Fraction> {
    let mut made = vec![Fraction::integer(0); rules.goods.len()];
    made[good] = units;
    made
}

#[test]
fn what_is_cut_from_a_carcass_is_worth_its_price_without_orders() {
    let rules = crate::fixtures::shipped();
    let pork = good_at(&rules, "pork");
    let mut prices = vec![0; rules.goods.len()];
    prices[pork] = 10_500;
    let pig = only(&rules, pork, Fraction::ratio(117_333, 1000));
    let nothing = only(&rules, pork, Fraction::integer(0));
    let worth =
        |cut, orders| value_with_cuts(&rules, &pig, cut, &wants(&rules, pork, orders), &prices);
    // 1,231.9965 against the 600 of the live pig, whatever is ordered.
    for orders in [0, 50, 500] {
        assert_eq!(
            worth(&pig, orders),
            Fraction::ratio(12_319_965, 10),
            "{orders}"
        );
    }
    assert_eq!(worth(&nothing, 0), Fraction::integer(0));
    assert_eq!(worth(&nothing, 50), Fraction::integer(525_000));
    // Two that are cut meet the orders before three that are made in another way.
    let (made, cut) = (
        only(&rules, pork, Fraction::integer(5)),
        only(&rules, pork, Fraction::integer(2)),
    );
    for (orders, paid) in [(0, 2), (4, 4), (8, 5)] {
        let units = paid_units(&rules, &made, &cut, &wants(&rules, pork, orders));
        assert_eq!(units[pork], Fraction::integer(paid), "{orders}");
    }
}

#[test]
fn meat_that_has_its_price_is_not_paid_for_again_as_food() {
    let (rules, eaters) = eaters(10_000);
    let oats = good_at(&rules, "oats");
    let mut prices = vec![0; rules.goods.len()];
    prices[oats] = 7;
    let at = eaters
        .foods
        .iter()
        .position(|food| food.good == oats)
        .unwrap();
    let mut end = vec![0; eaters.foods.len()];
    end[at] = 50;
    let made = only(&rules, oats, Fraction::integer(50));
    let none = only(&rules, oats, Fraction::integer(0));
    let worth = |cut: u128, orders| {
        let cut = only(&rules, oats, Fraction::integer(cut));
        let makes = [Making {
            with: &made,
            without: Some(&none),
            cut: Some((&cut, &none)),
        }];
        let want = wants(&rules, oats, orders);
        let meals = eaters.meals(vec![0; end.len()]);
        eaters.worth_of_more(&rules, &meals, &end, &makes, &want, &prices)
    };
    // Hungry people eat all fifty: what is neither ordered nor cut is food past the orders.
    assert_eq!(worth(0, 0), Fraction::integer(350));
    assert_eq!(worth(20, 0), Fraction::integer(210));
    assert_eq!(worth(50, 0), Fraction::integer(0));
    assert_eq!(worth(20, 10), Fraction::integer(210));
    assert_eq!(worth(20, 30), Fraction::integer(140));
}

/// The farm of a place with plenty of food: a herd of pigs, `butchers` levels that cut them up and one unit of land to spare.
/// Two levels of pigs, these levels and a brewer with nothing to brew, whose hands can take up other work.
fn pig_farm(rules: &Rules, more: &[(&str, u32)]) -> PlaceState {
    let levels = [&[("pig_keeping", 2), ("brewing", 1)], more].concat();
    herd_farm(rules, &levels, ("pigs", 40), 60, 4)
}

/// A full farm of these levels with one herd, tools and salt, and `fields` farms of five fields beside it.
pub(super) fn herd_farm(
    rules: &Rules,
    levels: &[(&str, u32)],
    (herd, heads): (&str, u64),
    hands: u64,
    fields: usize,
) -> PlaceState {
    let farm = FarmOf {
        levels,
        units: levels.iter().map(|(_, count)| count).sum::<u32>() + 1,
        stock: &[
            ("iron_tools", 100),
            ("sea_salt", 10_000),
            ("hardwood", 100),
            ("salted_meat", 0),
        ],
    };
    let mut farms = vec![farm];
    farms.extend((0..fields).map(|_| field(5)));
    let mut place = place_of(rules, &farms);
    place.pops[0].workers = hands;
    // A farm eats what its people eat, and Gaels eat no pigs.
    place.pops[0].culture = "connachta".into();
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let building = &mut place.buildings[0];
    building.herds[animal(rules, herd)] = heads;
    building.recipe_state.culture = Some("connachta".into());
    for record in &mut building.level_records {
        if def.methods[record.method as usize].id == "pig_keeping" {
            record.ground = Some("forest".into());
        }
    }
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(rules, def, &building.level_records).unwrap();
    place
}

pub(super) fn animal(rules: &Rules, id: &str) -> usize {
    let mut species = rules.herd_species.iter();
    species.position(|item| item.animal == id).unwrap()
}

/// What the look tries on the pig farm with pork at `pork` thousandths and these orders.
fn tried(rules: &Rules, place: &PlaceState, pork: u64, orders: &[(&str, u64)]) -> Look {
    let mut prices = base_prices(rules);
    prices[good_at(rules, "pork")] = pork;
    let orders = orders.iter().map(|(id, units)| ((*id).to_owned(), *units));
    look_in_year(
        rules,
        place,
        &coast(),
        0,
        12,
        Some(769),
        &prices,
        &orders.collect(),
    )
    .unwrap()
}

/// The move of a look that puts one level of `to` in the place of the only level of `from`.
fn swap<'a>(
    rules: &Rules,
    place: &PlaceState,
    look: &'a Look,
    from: &str,
    to: &str,
) -> &'a MoveLook {
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let method = |id: &str| {
        def.methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()
    };
    let mut records = place.buildings[0].level_records.iter();
    let given_up = records
        .find(|record| record.method as usize == method(from))
        .unwrap()
        .number;
    let mut moves = look.moves.iter();
    moves
        .find(|item| {
            let plan = item.plan.as_ref().unwrap();
            item.method == method(to) && plan.sources == [given_up] && plan.grounds.len() == 1
        })
        .unwrap()
}

/// What a pound more of the price of pork adds to a move, in pounds of pork, where nobody orders any.
fn pork_gained(rules: &Rules, place: &PlaceState, from: &str, to: &str) -> SignedFraction {
    let [low, high] = [7000, 10_500].map(|pork| {
        let look = tried(rules, place, pork, &[]);
        swap(rules, place, &look, from, to).clone()
    });
    let per_pound = |sum: Fraction| sum.div(&Fraction::integer(3500));
    SignedFraction::difference(
        &per_pound(high.switching.add(&low.staying)),
        &per_pound(high.staying.add(&low.switching)),
    )
}

#[test]
fn a_fed_farm_s_pork_counts_the_same_before_and_after_a_move() {
    let rules = crate::fixtures::shipped();
    let butchers = pig_farm(&rules, &[("butchering", 1)]);
    let none = pig_farm(&rules, &[]);
    let zero = Fraction::integer(0);
    let pigs = |count: u128| Fraction::ratio(count * 117_333, 1000);
    // A move beside the butchers leaves the pork's worth in both years.
    let beside = pork_gained(&rules, &butchers, "brewing", "beekeeping");
    assert_eq!(beside, SignedFraction::difference(&zero, &zero));
    // One in their place loses it, and one that brings butchers gains it, in whole pigs.
    let given_up = pork_gained(&rules, &butchers, "butchering", "beekeeping");
    assert_eq!(given_up, SignedFraction::difference(&zero, &pigs(47)));
    let taken_up = pork_gained(&rules, &none, "brewing", "butchering");
    assert_eq!(taken_up, SignedFraction::difference(&pigs(26), &zero));
}

#[test]
fn a_farm_with_hands_to_spare_salts_the_pork_that_homes_order_salted() {
    let mut rules = crate::fixtures::shipped();
    let place = pig_farm(&rules, &[("butchering", 1)]);
    // What others than the homes order leaves the salter no room, however much it is (CK-835).
    let orders = [("salted_meat", 20_000)];
    for pork in [7000, 10_500] {
        for orders in [&orders[..], &[]] {
            let look = tried(&rules, &place, pork, orders);
            assert!(!swap(&rules, &place, &look, "brewing", "meat_salting").passes());
        }
    }
    let salted = good_at(&rules, "salted_meat");
    rules.goods[salted].pop_limit_milli = 1_000_000_000;
    for diet in rules.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("oats".into(), 400), ("salted_meat".into(), 600)]);
    }
    rules.invalidate_derived_caches();
    let gains = [7000, 10_500].map(|pork| {
        let look = tried(&rules, &place, pork, &[]);
        let salting = swap(&rules, &place, &look, "brewing", "meat_salting");
        assert_eq!(salting.staying, Fraction::integer(0));
        assert!(salting.passes());
        salting.switching.clone()
    });
    assert!(gains[0].cmp(&gains[1]).is_gt());
}
