//! Butchers in the forecast of a year.

use crate::fixtures::capacity_review::base_prices;
use crate::fixtures::{BOTH, good_at, two_producers as fixture};
use crate::forecast::joint_projection::{
    JointProjection, LookUpkeep, joint_projection_with_upkeep,
};
use ck_economy::fractions::Fraction;
use ck_economy::{FarmlandQuality, Rules, level_job_pools};
use ck_sim::exact_ratio::ExactRatio;
use std::cmp::Ordering;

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
            building.local_tools = BOTH;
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
        quality: &FarmlandQuality::uniform(1000),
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
