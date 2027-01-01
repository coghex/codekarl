//! CK-816: a year and a margin of food, heat and salt come first, then the place's clothing, then the other fields.

use crate::tests::opening_hands_tests::hands;
use std::collections::BTreeSet;

use super::*;
use crate::{
    BTreeMap, BuildingAssignment, FarmlandQuality,
    fixtures::shipped_rules,
    make_pop,
    opening_hands::crew,
    opening_level_selection::crafts::{empty_crafts, year_of_wear},
    opening_level_selection::opening_level,
    opening_replay::year_clip,
};

const SALT: &str = "salt_boiling";
const FIELD: &str = "field";
/// The calories of one field's oats.
const HARVEST: u128 = 1_000;

fn good(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

/// The shipped rules, where every building has weavers, tanners, pans and a field of one unit that needs no ground. A field gives oats
/// of `HARVEST` calories and these goods.
fn rules(field: &[(&str, u64)]) -> Rules {
    let mut rules = shipped_rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = u64::try_from(HARVEST).unwrap();
    for building in &mut rules.buildings {
        let kept = [SALT, "beekeeping", "weaving", "tanning", "shearing"];
        building
            .methods
            .retain(|method| kept.contains(&&*method.id));
        for method in &mut building.methods {
            if method.id == "beekeeping" {
                FIELD.clone_into(&mut method.id);
                let goods = field.iter().map(|(id, units)| ((*id).to_owned(), *units));
                method.annual_output = goods.chain([("oats".to_owned(), 1)]).collect();
            }
        }
    }
    rules
}

/// A place of buildings on the coast, with so many fields' harvests and so much hardwood before any of them picks.
struct Place {
    rules: Rules,
    buildings: Vec<(&'static str, u32)>,
    harvests: u128,
    /// The year's food in fields' harvests, and its margin in calories.
    year: u128,
    food: u128,
    wear: u128,
    fuel: u128,
    wood: u128,
    orders: Vec<(&'static str, u128)>,
    people: Option<Vec<(&'static str, u64)>>,
    /// The building that has eight sheep and their shearer before any picks.
    sheep: Option<usize>,
}

impl Place {
    /// A farm of `units` whose first field gives the last of its margin of food.
    fn farm(field: &[(&str, u64)], units: u32) -> Self {
        Self {
            rules: rules(field),
            buildings: vec![("farm", units)],
            harvests: 4,
            year: 4,
            food: 5 * HARVEST,
            wear: u128::MAX,
            fuel: 1_000,
            wood: 10_000,
            orders: Vec::new(),
            people: None,
            sheep: None,
        }
    }

    fn with(mut self, change: impl FnOnce(&mut Self)) -> Self {
        change(&mut self);
        self
    }

    /// The methods of each building's levels in order, or none where the place is to be divided without clothing.
    fn divide(&self) -> Option<Vec<Vec<String>>> {
        let rules = &self.rules;
        let mut demand = StartDemand::fixture(rules, self.year * HARVEST, self.fuel);
        for (id, units) in &self.orders {
            demand.order_more(good(rules, id), *units);
        }
        let stock = [("oats", self.harvests), ("hardwood", self.wood)];
        for (id, units) in stock {
            demand.provide(rules, &vec![(good(rules, id), units)]);
        }
        demand.allow_salt_pans();
        let openings = self.buildings.iter().map(|(kind, units)| Opening {
            kind,
            units: *units,
            building: rules
                .buildings
                .iter()
                .find(|item| item.id == *kind)
                .unwrap(),
            culture: Some("ulaid".to_owned()),
            calendar: (768, 1),
            reserved_horse: None,
            excluded_species: BTreeSet::new(),
        });
        let openings = openings.collect::<Vec<_>>();
        let mut land = LandCounts {
            sea: 1,
            ..LandCounts::default()
        };
        let mut budget = land_claims::LandBudget::new(&land);
        let mut ground = Ground {
            sea: 1,
            land: &mut land,
            budget: Some(&mut budget),
            free: None,
            hands: self.people.as_ref().map(|people| hands(rules, people)),
        };
        let herds = |opening: &Opening, building: &BuildingAssignment| {
            let methods = &opening.building.methods;
            let mut levels = building.level_records.iter();
            let shorn = levels.any(|level| methods[level.method as usize].id == "shearing");
            let heads = if shorn { 8 } else { 0 };
            let species = rules.herd_species.iter();
            Ok(species
                .map(|kind| if kind.animal == "sheep" { heads } else { 0 })
                .collect())
        };
        let clothing = Clothing {
            wear: self.wear,
            food: self.food,
            herds: &herds,
        };
        let quality = FarmlandQuality::uniform(1000);
        let kept = (0..openings.len()).map(|index| KeptLevels {
            shearing: self.sheep == Some(index),
            ..KeptLevels::default()
        });
        let kept = kept.collect::<Vec<_>>();
        let plan = (&clothing, None);
        let placings = divide_clothed(
            rules,
            &openings,
            kept,
            &mut ground,
            &mut demand,
            &quality,
            plan,
        )
        .unwrap()?;
        let buildings = placings.into_iter().zip(&openings);
        Some(
            buildings
                .map(|(placing, opening)| {
                    let site = opening.site(rules, &quality);
                    let records = placing.finish(&site).unwrap().level_records.into_iter();
                    records
                        .map(|record| opening.building.methods[record.method as usize].id.clone())
                        .collect()
                })
                .collect(),
        )
    }

    fn levels(&self) -> Vec<String> {
        self.divide().unwrap().remove(0)
    }
}

#[test]
fn a_short_wardrobe_takes_the_craft_that_makes_most_wear() {
    // Ten pounds of leather last 800 days and two of cloth 450. One skin gives one pound.
    let hide = [("hides", 1), ("wool", 3)];
    let skin = [("sheepskins", 1), ("wool", 3)];
    assert_eq!(Place::farm(&hide, 2).levels(), [FIELD, "tanning"]);
    assert_eq!(
        Place::farm(&hide, 3).levels(),
        [FIELD, "tanning", "weaving"]
    );
    assert_eq!(Place::farm(&skin, 2).levels(), [FIELD, "weaving"]);
    // Where the margin was there before the first pick, a field for a second year brings the hide.
    let fed = Place::farm(&hide, 2).with(|place| place.food = 4 * HARVEST);
    assert_eq!(fed.levels(), [FIELD, "tanning"]);
}

#[test]
fn nothing_is_woven_without_the_margin_the_heat_a_hand_or_a_fleece() {
    let wool = [("wool", 3)];
    let place = |change: fn(&mut Place)| Place::farm(&wool, 2).with(change).divide();
    assert!(place(|_| ()).is_some());
    assert!(place(|place| place.food = 6 * HARVEST).is_none());
    assert!(place(|place| place.food += 1).is_none());
    // A load of hardwood gives a thousand of fuel.
    assert!(place(|place| (place.wood, place.fuel) = (2, 2_000)).is_some());
    assert!(place(|place| (place.wood, place.fuel) = (2, 2_001)).is_none());
    assert!(place(|place| place.people = Some(vec![("peasant", 2)])).is_some());
    assert!(place(|place| place.people = Some(vec![("peasant", 1)])).is_none());
    assert!(Place::farm(&[], 2).divide().is_none());
}

#[test]
fn a_house_without_food_weaves_once_a_later_farm_has_met_the_margin() {
    let mut rules = rules(&[]);
    let house = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "monastery");
    let field = house
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == FIELD);
    field.unwrap().annual_output = [("wool".to_owned(), 3)].into();
    let place = Place::farm(&[], 1).with(|place| {
        place.rules = rules;
        place.buildings = vec![("monastery", 3), ("farm", 2)];
        (place.harvests, place.orders) = (3, vec![("wool", 3)]);
    });
    let levels = place.divide().unwrap();
    assert_eq!(levels[0][..2], [FIELD, "weaving"]);
    assert_eq!(levels[1], [FIELD; 2]);
}

#[test]
fn a_later_house_with_fleeces_weaves_before_an_earlier_one_begins() {
    // Two of the four labourers shear for the nuns. The monks would take the other two for their fields, but one of them weaves first.
    let place = |sheep| {
        let place = Place::farm(&[], 2).with(|place| {
            place.buildings = vec![("farm", 2), ("monastery", 3), ("nunnery", 2)];
            place.people = Some(vec![("peasant", 2), ("labourer", 4)]);
            (place.sheep, place.orders) = (sheep, vec![("oats", 100)]);
        });
        place.divide()
    };
    let levels = place(Some(2)).unwrap();
    assert_eq!(levels[0], [FIELD, FIELD]);
    assert_eq!(levels[1], [FIELD]);
    assert_eq!(levels[2], ["shearing", "weaving"]);
    assert!(place(None).is_none());
}

#[test]
fn twenty_flax_keep_two_weavers_and_no_third() {
    let rules = rules(&[("flax", 20)]);
    let place = |units, wear| {
        let place = Place::farm(&[], units).with(|place| {
            (place.rules, place.wear) = (rules.clone(), wear);
        });
        let levels = place.levels();
        levels.iter().filter(|id| *id == "weaving").count()
    };
    // One field's 20 lb of flax give one weaver 15 whole pounds of linen and two 17.
    assert_eq!(place(4, u128::MAX), 2);
    assert_eq!(place(2, 1), 1);
    let opening = opening(&rules, "farm", 9);
    let quality = FarmlandQuality::uniform(1000);
    let site = opening.site(&rules, &quality);
    let mut held = None;
    let made = |weavers: usize| {
        let placing = placed(&site, &[&[FIELD][..], &vec!["weaving"; weavers]].concat());
        let crafts = Crafts::of(&site);
        let none = |_: &Opening, _: &BuildingAssignment| Ok(vec![0; rules.herd_species.len()]);
        let supply = crafts.supply(&opening, &placing, &none, &mut held).unwrap();
        crafts.wear(supply, &placing).unwrap()
    };
    let linen = u128::from(rules.goods[good(&rules, "linen")].clothing_person_days) * 10;
    assert_eq!(
        [0, 1, 2, 3].map(made),
        [0, 15 * linen, 17 * linen, 17 * linen]
    );
}

#[test]
fn a_craft_goes_before_an_order_only_where_its_goods_are_worth_more() {
    let rules = rules(&[("honey", 1)]);
    let opening = opening(&rules, "farm", 9);
    let quality = FarmlandQuality::uniform(1000);
    let site = opening.site(&rules, &quality);
    let sold = |price: u64, sale: u128| {
        let mut rules = rules.clone();
        let honey = good(&rules, "honey");
        rules.goods[honey].base_price = price;
        let mut demand = StartDemand::fixture(&rules, 0, 0);
        demand.order_more(honey, 1);
        let placing = placed(&site, &[]);
        let mut land = LandCounts::default();
        let mut budget = land_claims::LandBudget::new(&land);
        let ground = Ground {
            sea: 0,
            land: &mut land,
            budget: Some(&mut budget),
            free: None,
            hands: None,
        };
        let (candidates, shares) = placing.options(&site, 9, &ground, &demand, None).unwrap();
        matches!(
            next(&rules, &site, &mut demand, (&candidates, &shares), sale),
            Next::Sale
        )
    };
    assert_eq!(
        [549, 550, 551].map(|price| sold(price, 550)),
        [true, false, false]
    );
}

#[test]
fn a_sale_takes_the_dearer_goods_and_not_the_longer_wear() {
    // Six skins give 480 days of wear worth 150, three pounds of wool 450 days worth 420.
    let place = Place::farm(&[("wool", 3), ("sheepskins", 6)], 2);
    assert_eq!(place.levels(), [FIELD, "tanning"]);
    assert_eq!(
        place.with(|place| place.wear = 0).levels(),
        [FIELD, "weaving"]
    );
}

#[test]
fn a_pan_for_the_table_goes_before_the_weavers() {
    // One pan makes 6,120 lb. The pan has two units and two boilers, and the rest weave.
    let place = |salt: u128, fuel: u128| {
        Place::farm(&[("flax", 1_000)], 5)
            .with(|place| {
                (place.orders, place.fuel) = (vec![("sea_salt", salt)], fuel);
                place.people = Some(vec![("peasant", 5)]);
                place.wood = 400;
            })
            .levels()
    };
    let burnt = 388_620 + 3_060;
    let with_pan = [FIELD, SALT, "weaving", "weaving"];
    let without = [FIELD, "weaving", "weaving", "weaving", "weaving"];
    assert_eq!(place(6_120, 400_000 - burnt), with_pan);
    assert_eq!(place(6_120, 400_000 - burnt + 1), without);
    assert_eq!(place(0, 1_000), without);
}

fn opening<'a>(rules: &'a Rules, kind: &'a str, units: u32) -> Opening<'a> {
    Opening {
        kind,
        units,
        building: rules.buildings.iter().find(|item| item.id == kind).unwrap(),
        culture: Some("ulaid".to_owned()),
        calendar: (768, 1),
        reserved_horse: None,
        excluded_species: BTreeSet::new(),
    }
}

/// A building with these levels, each of them a pick with all its people.
fn placed(site: &Site, methods: &[&str]) -> Placing {
    let mut land = LandCounts::default();
    let mut ground = Ground {
        land: &mut land,
        sea: 0,
        budget: None,
        free: None,
        hands: None,
    };
    let mut placing = Placing::new(site, 99, &mut ground, None).unwrap();
    let mut free = Some(hands(site.rules, &[("peasant", 100)]));
    for (number, id) in methods.iter().enumerate() {
        let methods = &site.building.methods;
        let index = methods.iter().position(|method| method.id == *id).unwrap();
        placing.picks.push(number);
        placing.assigned[index] += 1;
        let record = opening_level(number, index, None, BTreeMap::new()).unwrap();
        placing
            .levels
            .push(record, crew(&mut free, &methods[index], None));
    }
    placing
}

#[test]
fn a_camp_can_take_the_last_weaver_and_the_level_stays() {
    let rules = rules(&[]);
    let opening = opening(&rules, "farm", 9);
    let quality = FarmlandQuality::uniform(1000);
    let site = opening.site(&rules, &quality);
    let mut placing = placed(&site, &[FIELD, "weaving"]);
    let empty = |placing: &Placing| {
        let assignment = placing.clone().finish(&site).unwrap();
        let crafts = empty_crafts(&site, &assignment);
        crafts
            .iter()
            .map(|method| method.id.clone())
            .collect::<Vec<_>>()
    };
    assert!(empty(&placing).is_empty());
    assert!(placing.give_one(site.building, &["peasant".to_owned()]));
    assert_eq!(empty(&placing), ["weaving"]);
}

#[test]
fn a_demesnes_craft_takes_nobody_from_the_place() {
    let place = Place::farm(&[("wool", 3)], 2).with(|place| {
        place.buildings = vec![("demesne", 2), ("farm", 1)];
        place.people = Some(vec![("peasant", 1)]);
    });
    assert_eq!(
        place.divide().unwrap(),
        [vec![FIELD, "weaving"], vec![FIELD]]
    );
}

#[test]
fn a_flock_gives_the_wool_that_its_shearers_take() {
    let rules = shipped_rules();
    let opening = opening(&rules, "farm", 9);
    let shearing = opening.building.methods.iter();
    let shearing = shearing
        .clone()
        .position(|method| method.id == "shearing")
        .unwrap();
    let species = |animal: &str| {
        let mut all = rules.herd_species.iter();
        all.position(|species| species.animal == animal).unwrap()
    };
    let mut heads = vec![0; rules.herd_species.len()];
    heads[species("sheep")] = 8;
    let records = [opening_level(0, shearing, None, BTreeMap::new()).unwrap()];
    let clip = |peasants: u64| {
        let mut free = Some(hands(&rules, &[("peasant", peasants)]));
        let shearers = [crew(&mut free, &opening.building.methods[shearing], None)];
        let levels = (&records[..], Some(&shearers[..]));
        let clip = year_clip(
            &rules,
            opening.building,
            levels,
            &heads,
            Some("ulaid"),
            (768, 1),
        );
        clip.unwrap()[good(&rules, "wool")]
    };
    assert_eq!([0, 1, 2].map(clip), [0, 11, 11]);
}

#[test]
fn the_wardrobe_is_reckoned_from_every_age() {
    let rules = shipped_rules();
    let pop = make_pop(&rules, "peasant", "ulaid", "christianity", 40).unwrap();
    let day = u128::from(crate::clothing::daily_need(&pop.cells).unwrap());
    assert_eq!(year_of_wear(&[pop.clone(), pop]).unwrap(), 2 * 365 * day);
}
