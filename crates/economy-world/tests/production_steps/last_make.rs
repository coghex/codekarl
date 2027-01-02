//! What a farm of the start looks forward to beside the make of its last levels.

use ck_economy::ore_claims::free_ground::CutGround::Forest;
use ck_economy::{BuildingState, EconomyState, FarmlandQuality, LandCounts, Rules};
use ck_economy_consumption::internal::opening::opening_output_of_herds;
use ck_economy_opening::fixtures::coast_starts::{SALT, all_adults, begin, count, people, shore};
use ck_economy_production::fixtures::opening_hands::rules;
use ck_economy_production::internal::opening::opening_hands::Levels;
use ck_economy_world::fixtures::nobles::pasture;
use std::collections::BTreeMap;

/// A year's make of the last levels of the first place's only farm, and what its owners look forward to.
fn last_make(
    rules: &Rules,
    state: &EconomyState,
) -> (BTreeMap<String, u64>, BTreeMap<String, u64>) {
    let place = &state.places[0];
    let of_farm = |building: &&BuildingState| building.kind == "farm";
    let farm = place.buildings.iter().find(of_farm).unwrap();
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let hands = Levels::full(kind.unwrap(), &farm.level_records).hands;
    let raw = opening_output_of_herds(
        rules,
        kind.unwrap(),
        (&farm.level_records, Some(&hands)),
        None,
        Some("ulaid"),
        (768, 10),
        &FarmlandQuality::uniform(1000),
    );
    let [(_, forecast)] = &place.opening_food[..] else {
        panic!("one farm");
    };
    (raw.unwrap(), forecast.clone())
}

#[test]
fn a_start_by_the_sea_keeps_the_same_herds_beside_its_dairies() {
    const DAIRIES: [&str; 3] = ["butter_making", "cheese_making", "meat_salting"];
    let mut rules = all_adults(rules(100));
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let farm = farm.unwrap();
    let herding = [
        "cattle_herding",
        "sheep_herding",
        "milking",
        "butchering",
        "shearing",
    ];
    let wanted = ["mixed_farming", SALT];
    farm.methods.retain(|method| {
        let id = &&*method.id;
        wanted.contains(id) || herding.contains(id) || DAIRIES.contains(id)
    });
    // The land has room for three fields, which with the homes' shares of the herds leave the place a little short.
    let field = &mut farm.methods[0];
    field.annual_output = [("oats".to_owned(), 7_600)].into();
    field.score_share_pm = [("oats".to_owned(), 1000)].into();
    field.made_by.retain(|made, _| made == "oats");
    field.weight_byproducts.clear();
    let mut shut = rules.clone();
    for kind in &mut shut.buildings {
        kind.methods
            .retain(|method| !DAIRIES.contains(&&*method.id));
    }
    let coast = LandCounts {
        sea: 1,
        ore_reach: shore(0, &[(2_000, Forest, 12)]).ore_reach,
        ..pasture(600, 1000)
    };
    let start = |rules: &Rules| {
        let (state, _) = begin(rules, 6, &[("fort", people(100, 0, 0), &coast)]);
        let place = state.places[0].clone();
        let dairies = DAIRIES.map(|id| count(rules, &place, id));
        let herds = herding.map(|id| count(rules, &place, id));
        (dairies.iter().sum::<usize>(), herds)
    };
    let (with, without) = (start(&rules), start(&shut));
    assert!(with.0 > 0 && without.0 == 0);
    assert!(with.1[0] > 0 && with.1[2] > 0);
    // A butcher may come with a salter. All else that belongs to the herds is as it was.
    let kept = |herds: [usize; 5]| [herds[0], herds[1], herds[2], herds[4]];
    assert_eq!(kept(with.1), kept(without.1));
    // What the farm is expected to give is the make of its last levels, its shearers among them, less what is kept, once.
    let (state, _) = begin(&rules, 6, &[("fort", people(100, 0, 0), &coast)]);
    let (raw, forecast) = last_make(&rules, &state);
    let of = |output: &BTreeMap<String, u64>, id: &str| output.get(id).copied().unwrap_or(0);
    let used = |id: &str| of(&raw, id) - of(&forecast, id);
    let made = |id: &str| of(&forecast, id) - of(&raw, id);
    assert!(with.1[4] > 0);
    // Each unit of milk is a pound of cheese or goes into the churn, which gives four fifths of it as buttermilk.
    let milk = used("cow_milk") + used("sheep_milk");
    let churned = milk - made("cow_cheese") - made("sheep_cheese");
    assert!(churned > 0 && made("butter") > 0);
    assert!(
        made("buttermilk").abs_diff(churned * 4 / 5) <= 1,
        "{raw:?}\n{forecast:?}"
    );
    // No salter stands here, so the meat is that of the last levels.
    for id in ["beef", "mutton", "tallow", "sheepskins"] {
        assert_eq!(of(&raw, id), of(&forecast, id), "{id}");
    }
}

#[test]
fn a_salter_beside_shearers_takes_his_meat_off_the_last_make_once() {
    let mut rules = all_adults(rules(100));
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let farm = farm.unwrap();
    let wanted = [
        "mixed_farming",
        SALT,
        "cattle_herding",
        "sheep_herding",
        "milking",
        "butchering",
        "shearing",
        "meat_salting",
    ];
    farm.methods.retain(|method| wanted.contains(&&*method.id));
    let field = &mut farm.methods[0];
    field.annual_output = [("oats".to_owned(), 7_600)].into();
    field.score_share_pm = [("oats".to_owned(), 1000)].into();
    field.made_by.retain(|made, _| made == "oats");
    field.weight_byproducts.clear();
    // The beasts are slaughtered in August, when the pans boil.
    let august: [u16; 12] = std::array::from_fn(|month| u16::from(month == 7) * 1000);
    for id in ["beef", "mutton"] {
        rules.seasons.insert(id.to_owned(), august.into());
    }
    let coast = LandCounts {
        sea: 1,
        ore_reach: shore(0, &[(2_000, Forest, 12)]).ore_reach,
        ..pasture(600, 1000)
    };
    let (state, _) = begin(&rules, 6, &[("fort", people(100, 0, 0), &coast)]);
    for id in ["butchering", "meat_salting", SALT, "shearing"] {
        assert!(count(&rules, &state.places[0], id) > 0, "{id}");
    }
    let (raw, forecast) = last_make(&rules, &state);
    let of = |output: &BTreeMap<String, u64>, id: &str| output.get(id).copied().unwrap_or(0);
    // A pound of salted meat takes 1,500 of fresh meat, of which a pound of beef or mutton has as much as it has calories.
    let taken = |id: &str| of(&raw, id) - of(&forecast, id);
    let fresh = |id: &str| {
        let good = rules.goods.iter().find(|good| good.id == id).unwrap();
        taken(id) * good.supplies["fresh_meat"]
    };
    let (beef, mutton) = (fresh("beef"), fresh("mutton"));
    let salted = of(&forecast, "salted_meat");
    assert!(beef > 0 && mutton > 0 && salted > 0 && !raw.contains_key("salted_meat"));
    assert!(
        (beef + mutton).abs_diff(salted * 1_500) <= 2_500,
        "{raw:?}\n{forecast:?}"
    );
    for id in ["cow_milk", "sheep_milk", "tallow", "hides", "sheepskins"] {
        assert_eq!(of(&raw, id), of(&forecast, id), "{id}");
    }
}
