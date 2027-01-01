//! CK-697: places by the sea boil salt for their tables at the start.

use super::*;
use crate::{
    Ground, KeptLevels, LandCounts, Opening, Placing, Site, divide_place, land_claims::LandBudget,
    make_pop,
};

const SALT: &str = "salt_boiling";
const FIELD: &str = "field";
/// The fuel of one salt level, 6,120 lb at 63.5 thousandths, and the wood of its 3.06 containers.
const BURNT: u128 = 388_620 + 3_060;

/// The shipped rules, where a farm and a demesne have the salt pans and a one-unit field that makes `oats` and needs no
/// ground, and people can store all of it.
fn rules(oats: u64) -> Rules {
    let mut rules = crate::fixtures::shipped_rules();
    let index = good(&rules, "oats");
    rules.goods[index].pop_limit_milli = 1_000_000_000;
    for building in &mut rules.buildings {
        building
            .methods
            .retain(|method| [SALT, "beekeeping"].contains(&&*method.id));
        for method in &mut building.methods {
            if method.id != SALT {
                FIELD.clone_into(&mut method.id);
                method.annual_output = [("oats".to_owned(), oats)].into();
            }
        }
    }
    rules
}

fn good(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

fn building<'a>(rules: &'a Rules, id: &str) -> &'a BuildingType {
    rules.buildings.iter().find(|kind| kind.id == id).unwrap()
}

fn coast() -> LandCounts {
    LandCounts {
        sea: 1,
        ..LandCounts::default()
    }
}

/// The demand of so many people whose year's fuel is `fuel`, with these goods provided, and all their calories if `fed`.
fn demand(
    rules: &Rules,
    people: u64,
    fuel: u128,
    goods: &[(&str, u128)],
    fed: bool,
) -> StartDemand {
    let pops = [make_pop(rules, "peasant", "ulaid", "christianity", people).unwrap()];
    let mut demand = StartDemand::new(rules, &pops).unwrap();
    demand.need[FUEL] = fuel;
    demand.target_need[FUEL] = fuel;
    if fed {
        let oats = good(rules, "oats");
        let year = demand.need[FOOD].div_ceil(rules.goods[oats].kcal.into());
        demand.provide(rules, &vec![(oats, year)]);
    }
    for (id, units) in goods {
        demand.provide(rules, &vec![(good(rules, id), *units)]);
    }
    demand.allow_salt_pans();
    demand
}

/// The methods of the levels that a farm of `units` gets, in order.
fn farm(rules: &Rules, units: u32, mut land: LandCounts, demand: &mut StartDemand) -> Vec<String> {
    let building = building(rules, "farm");
    let site = Site {
        rules,
        building,
        quality_pm: &crate::FarmlandQuality::uniform(1000),
        culture: Some("ulaid"),
        calendar: (768, 9),
    };
    let mut budget = LandBudget::new(&land);
    let mut ground = Ground {
        sea: land.sea,
        land: &mut land,
        budget: Some(&mut budget),
        free: None,
        hands: None,
    };
    let mut placing = Placing::new(&site, units, &mut ground, None).unwrap();
    placing
        .fill(&site, units, &mut ground, demand, None)
        .unwrap();
    levels(placing, &site)
}

fn levels(placing: Placing, site: &Site) -> Vec<String> {
    let records = placing.finish(site).unwrap().level_records;
    records
        .iter()
        .map(|record| site.building.methods[record.method as usize].id.clone())
        .collect()
}

#[test]
fn a_household_orders_a_year_of_salt_and_the_rest_as_before() {
    let rules = crate::fixtures::shipped_rules();
    let pops =
        [40, 3].map(|people| make_pop(&rules, "peasant", "ulaid", "christianity", people).unwrap());
    let demand = StartDemand::new(&rules, &pops).unwrap();
    for (index, good) in rules.goods.iter().enumerate() {
        let expected = if good.id == "sea_salt" {
            // 25 lb a day for a thousand people, rounded up for each household: 365 and 27.375.
            365 + 28
        } else if good.tags.iter().any(|tag| tag == "fuel") {
            0
        } else {
            pops.iter()
                .map(|pop| crate::projected_pop_orders(&rules, pop).unwrap()[index])
                .sum()
        };
        assert_eq!(demand.orders()[index], expected, "{}", good.id);
    }
}

#[test]
fn salt_is_boiled_from_spare_wood_by_the_sea_and_from_no_less() {
    let mut rules = rules(1);
    // Nothing but the pans can fill the two levels' units.
    for building in &mut rules.buildings {
        building.methods.retain(|method| method.id == SALT);
    }
    // 392 loads are the homes' fuel and one level's.
    let wood = [("hardwood", 392)];
    let homes = 392_000 - BURNT;
    let mut exact = demand(&rules, 780, homes, &wood, true);
    let before = exact.clone();
    assert_eq!(farm(&rules, 4, coast(), &mut exact), [SALT]);
    let salt = good(&rules, "sea_salt");
    assert_eq!(exact.provided_goods[salt], 6120);
    assert_eq!(
        (exact.need[FUEL], exact.target_need[FUEL]),
        (392_000, 392_000)
    );
    assert_eq!(exact.provided_need, before.provided_need);
    assert_eq!(exact.nourishment, before.nourishment);

    let mut short = demand(&rules, 780, homes + 1, &wood, true);
    assert!(farm(&rules, 4, coast(), &mut short).is_empty());
    let mut inland = demand(&rules, 780, homes, &wood, true);
    assert!(farm(&rules, 4, LandCounts::default(), &mut inland).is_empty());
    // A trial that fixes the herds never sees the pans.
    let mut trial = before;
    trial.filled_containers = None;
    assert!(farm(&rules, 4, coast(), &mut trial).is_empty());
}

#[test]
fn turf_is_no_container() {
    let mut rules = rules(1);
    for building in &mut rules.buildings {
        building.methods.retain(|method| method.id == SALT);
    }
    let turf = ("peat", 10_000);
    let mut none = demand(&rules, 780, 1000, &[turf], true);
    assert!(farm(&rules, 4, coast(), &mut none).is_empty());
    // Four loads hold one level's 3.06 and not two levels' 6.12, though fuel, room and 998 lb of the order are left.
    let mut four = demand(&rules, 780, 1000, &[turf, ("hardwood", 4)], true);
    assert_eq!(farm(&rules, 4, coast(), &mut four), [SALT]);
    let salt = good(&rules, "sea_salt");
    assert_eq!(four.order[salt] - four.provided_goods[salt], 998);
    assert!(four.provided_need[FUEL] > four.need[FUEL] + BURNT);
    let mut seven = demand(&rules, 780, 1000, &[turf, ("hardwood", 7)], true);
    assert_eq!(farm(&rules, 4, coast(), &mut seven), [SALT, SALT]);
}

#[test]
fn a_building_places_food_for_the_whole_place_before_salt() {
    // The year's calories are seven fields' oats. The demesne has 4 of the 14 units, and so two fields for its own part.
    let kcal = u128::from(rules(1).goods[good(&rules(1), "oats")].kcal);
    let year = 780 * 2400 * YEAR_DAYS;
    let rules = rules(u64::try_from(year.div_ceil(7 * kcal)).unwrap());
    let mut demand = demand(&rules, 780, 1000, &[("hardwood", 10_000)], false);
    let openings = [("demesne", 4), ("farm", 10)].map(|(kind, units)| Opening {
        kind,
        units,
        building: building(&rules, kind),
        culture: Some("ulaid".to_owned()),
        calendar: (768, 9),
        reserved_horse: None,
        excluded_species: std::collections::BTreeSet::new(),
    });
    let mut land = coast();
    let mut budget = LandBudget::new(&land);
    let mut ground = Ground {
        land: &mut land,
        sea: 1,
        budget: Some(&mut budget),
        free: None,
        hands: None,
    };
    let quality = crate::FarmlandQuality::uniform(1000);
    let kept = vec![KeptLevels::default(); 2];
    let placings =
        divide_place(&rules, &openings, kept, &mut ground, &mut demand, &quality).unwrap();
    let placed = placings
        .into_iter()
        .zip(&openings)
        .map(|(placing, opening)| levels(placing, &opening.site(&rules, &quality)))
        .collect::<Vec<_>>();
    assert_eq!(placed[0], [FIELD; 4]);
    assert_eq!(placed[1][..3], [FIELD; 3]);
    assert!(placed[1].iter().any(|method| method == SALT));
}

#[test]
fn a_farm_in_its_own_part_boils_salt_once_the_places_calories_cover_its_year() {
    let mut rules = rules(1);
    // A field gives one unit of wool and no food. The order is for a thousand, so the farm never leaves its own part.
    for building in &mut rules.buildings {
        for method in &mut building.methods {
            if method.id == FIELD {
                method.annual_output = [("wool".to_owned(), 1)].into();
            }
        }
    }
    let placed = |lacking| {
        let mut demand = demand(&rules, 40, 1000, &[("hardwood", 10_000)], true);
        demand.need[FOOD] = demand.year_kcal(&rules) + lacking;
        demand.target_need[FOOD] = demand.need[FOOD];
        let wool = good(&rules, "wool");
        (demand.order[wool], demand.target_order[wool]) = (1000, 1000);
        let opening = Opening {
            kind: "farm",
            units: 6,
            building: building(&rules, "farm"),
            culture: Some("ulaid".to_owned()),
            calendar: (768, 9),
            reserved_horse: None,
            excluded_species: std::collections::BTreeSet::new(),
        };
        let openings = [opening];
        let mut land = coast();
        let mut budget = LandBudget::new(&land);
        let mut ground = Ground {
            land: &mut land,
            sea: 1,
            budget: Some(&mut budget),
            free: None,
            hands: None,
        };
        let quality = crate::FarmlandQuality::uniform(1000);
        let kept = vec![KeptLevels::default()];
        let mut placings =
            divide_place(&rules, &openings, kept, &mut ground, &mut demand, &quality).unwrap();
        levels(placings.remove(0), &openings[0].site(&rules, &quality))
    };
    assert_eq!(placed(0), [SALT, FIELD, FIELD, FIELD, FIELD]);
    assert_eq!(placed(1), [FIELD; 6]);
}

#[test]
fn a_raise_asks_for_no_second_year_of_salt() {
    let rules = rules(500);
    let mut demand = demand(&rules, 40, 1000, &[("hardwood", 10_000)], true);
    let placed = farm(&rules, 40, coast(), &mut demand);
    assert_eq!(placed.iter().filter(|method| *method == SALT).count(), 1);
    assert_eq!(placed.len(), 39);
    let [salt, oats] = ["sea_salt", "oats"].map(|id| good(&rules, id));
    assert_eq!((demand.order[salt], demand.target_order[salt]), (365, 365));
    assert!(demand.target_order[oats] > demand.order[oats]);
}

#[test]
fn what_others_ask_for_is_boiled_by_the_same_rules() {
    let mut rules = rules(1);
    // A hungry place with a food level to place boils nothing, whatever is asked.
    let mut hungry = demand(&rules, 40, 1000, &[("hardwood", 10_000)], false);
    hungry.ask_for_salt(&rules, 6_000).unwrap();
    assert_eq!(farm(&rules, 2, coast(), &mut hungry), [FIELD; 2]);
    for building in &mut rules.buildings {
        building.methods.retain(|method| method.id == SALT);
    }
    let salt = good(&rules, "sea_salt");
    let homes = 392_000 - BURNT;
    let wood = |levels: u128| [("hardwood", (homes + levels * BURNT).div_ceil(1000))];
    // 40 people's 365 pounds and 6,000 more: one level leaves 245 open, which lets the second in.
    let boiled = |asked, levels, fed, trial| {
        let mut demand = demand(&rules, 40, homes, &wood(levels), fed);
        demand.ask_for_salt(&rules, asked).unwrap();
        assert_eq!(demand.order[salt], 365 + asked);
        if trial {
            demand.filled_containers = None;
        }
        let placed = farm(&rules, 40, coast(), &mut demand).len();
        assert_eq!(demand.target_order[salt], 365 + asked);
        let fuel = demand.target_need[FUEL] - homes;
        assert_eq!(fuel, u128::try_from(placed).unwrap() * BURNT);
        placed
    };
    assert_eq!(boiled(0, 2, true, false), 1);
    assert_eq!(boiled(6_000, 2, true, false), 2);
    assert_eq!(boiled(6_000, 1, true, false), 1);
    // No level is left that adds food, so a hungry place boils as one that is fed. A trial of the herds boils none.
    assert_eq!(boiled(6_000, 2, false, false), 2);
    assert_eq!(boiled(6_000, 2, true, true), 0);
}
