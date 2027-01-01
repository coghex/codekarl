//! Bone and sheepskins from the butcher, and the class of handle material (CK-802).

use super::*;

fn prices(rules: &Rules) -> Vec<u64> {
    rules.goods.iter().map(|g| g.base_price * 1000).collect()
}

/// The butchering recipes of an animal, one for each kind of building that butchers it.
fn butchering<'a>(rules: &'a Rules, animal: &str) -> Vec<&'a Recipe> {
    let methods = rules.buildings.iter().flat_map(|kind| &kind.methods);
    let recipes = methods.flat_map(|method| &method.recipes);
    recipes
        .filter(|recipe| matches!(&recipe.input, RecipeInput::Butcher(of) if of == animal))
        .collect()
}

#[test]
fn ck802_every_slaughter_gives_bone_and_a_sheep_its_skin() {
    let rules = shipped_rules();
    let known = &rules.culture_goods["isles"].known;
    assert!(
        ["bone", "sheepskins"]
            .iter()
            .all(|id| known.contains(&(*id).to_owned()))
    );
    for (animal, pounds, skins) in [("cattle", 100, 0), ("pigs", 15, 0), ("sheep", 12, 1)] {
        let species = rules.herd_species.iter().find(|s| s.animal == animal);
        let paid = |id: &str| {
            let mut yields = species.unwrap().yields.iter();
            yields
                .find(|made| made.good == id)
                .map_or(0, |made| made.units)
        };
        assert_eq!(
            (paid("bone"), paid("sheepskins")),
            (pounds, skins),
            "{animal}"
        );
        let recipes = butchering(&rules, animal);
        assert_eq!(recipes.len(), 4, "{animal}");
        for recipe in recipes {
            let made = |id: &str| recipe.outputs_milli.get(id).copied().unwrap_or(0);
            let expected = (pounds * 1000, skins * 1000);
            assert_eq!((made("bone"), made("sheepskins")), expected, "{animal}");
        }
    }
    let horses = rules.herd_species.iter().find(|s| s.animal == "horses");
    assert!(
        horses
            .unwrap()
            .yields
            .iter()
            .all(|made| made.good != "bone")
    );
}

#[test]
fn ck802_the_worth_of_a_butchered_animal() {
    let rules = shipped_rules();
    let price = |id: &str| rules.goods[good_at(&rules, id)].base_price;
    for (animal, by_recipe, by_head) in [
        ("cattle", 2_860_000, 2860),
        ("pigs", 836_331, 834),
        ("sheep", 366_560, 364),
    ] {
        for recipe in butchering(&rules, animal) {
            let made = recipe.outputs_milli.iter();
            let worth: u64 = made.map(|(id, amount)| amount * price(id)).sum();
            assert_eq!(worth, by_recipe, "{animal}");
        }
        let species = rules.herd_species.iter().find(|s| s.animal == animal);
        let paid = species.unwrap().yields.iter();
        let worth: u64 = paid.map(|made| made.units * price(&made.good)).sum();
        assert_eq!(worth, by_head, "{animal}");
    }
}

#[test]
fn ck802_an_emergency_slaughter_at_home_gives_bone_and_a_skin() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let [bone, skins] = ["bone", "sheepskins"].map(|id| good_at(&rules, id));
    for (species, pounds, given) in [(0, 100, 0), (1, 15, 0), (2, 12, 1)] {
        let mut state = shipped_production_fixture(&rules);
        let place = &mut state.places[0];
        place.buildings[0].herds = vec![0; rules.herd_species.len()];
        place.buildings[0].herds[species] = 1;
        place.pops[0].consumption.necessities_pm = 200;
        place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        let mut ledger = DailyConsumptionLedger {
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..DailyConsumptionLedger::default()
        };
        butcher_emergency(&rules, place, 0, 1, &mut ledger).unwrap();
        assert_eq!(ledger.herd_slaughter[species], 1);
        let made = (ledger.butchered[bone], ledger.butchered[skins]);
        assert_eq!(made, (pounds, given));
    }
}

#[test]
fn a_home_wears_a_pound_of_leather_eighty_days() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let leather = good_at(&rules, "leather");
    let pop = &mut state.places[0].pops[0];
    pop.cells = population::Population::default();
    pop.cells.men.adults = 8;
    pop.stock.fill(0);
    pop.stock[leather] = 3;
    pop.clothing_state = clothing::ClothingState::default();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    // Eight people wear a pound out in ten days.
    for day in 0..30 {
        clothing::consume(&rules, pop, &prices(&rules), &mut ledger).unwrap();
        assert_eq!(ledger.opened[leather], day / 10 + 1, "{day}");
    }
    assert_eq!(
        (pop.stock[leather], pop.clothing_state.balance_tenths),
        (0, 0)
    );
}

#[test]
fn ck802_no_vehicle_is_made_with_skins_or_bone() {
    let rules = shipped_rules();
    let [bone, skins] = ["bone", "sheepskins"].map(|id| &rules.goods[good_at(&rules, id)]);
    for input in rules.vehicles.iter().flat_map(|vehicle| &vehicle.inputs) {
        for good in [bone, skins] {
            let class = input.category.as_deref();
            assert!(class.is_none_or(|class| good.category_supplied(class, 1) == 0));
            assert_ne!(input.good.as_deref(), Some(good.id.as_str()));
        }
    }
}

/// A building of each kind with one level of each of its methods, and what it wants and has room for of every good.
fn wants_and_room(rules: &Rules) -> BTreeMap<(String, String), (u64, u64)> {
    let mut found = BTreeMap::new();
    for kind in &rules.buildings {
        let mut place = fixtures::place(rules, 1);
        place.supply_year = 769;
        let index = swap_tests::add_building(rules, &mut place, &kind.id, 1);
        place.buildings[index].method_levels = vec![1; kind.methods.len()];
        sync_levels(rules, &mut place.buildings[index]);
        let wants = fixtures::building_wants(rules, &place, index).wants;
        for (at, good) in rules.goods.iter().enumerate() {
            let room = building_good_cap(rules, &place.buildings[index], at).unwrap();
            found.insert((kind.id.clone(), good.id.clone()), (wants[at], room));
        }
    }
    found
}

#[test]
fn ck802_only_the_smithys_room_for_bone_differs_by_the_mark() {
    let mut rules = shipped_rules();
    let marked = wants_and_room(&rules);
    rules.goods_class.get_mut("handle").unwrap().alternatives = false;
    let plain = wants_and_room(&rules);
    let changed = marked.iter().filter(|&(key, value)| plain[key] != *value);
    let changed: Vec<_> = changed.map(|(key, _)| key.clone()).collect();
    assert_eq!(changed, [("smithy".to_owned(), "bone".to_owned())]);
    let key = &changed[0];
    assert_eq!(
        marked[key].0, plain[key].0,
        "the first list asks for no bone"
    );
    assert!(marked[key].1 >= 80, "{}", marked[key].1);
}

#[test]
fn ck802_a_marked_class_needs_goods_and_methods_of_one_recipe() {
    let mut rules = shipped_rules();
    let handle = rules.goods_class["handle"];
    rules.goods_class.insert("nothing".into(), handle);
    assert!(rules.validate("economy rules").is_err());
    rules.goods_class.remove("nothing");
    rules.validate("economy rules").unwrap();
    let smithy = rules.buildings.iter_mut().find(|kind| kind.id == "smithy");
    let recipes = &mut smithy.unwrap().methods[0].recipes;
    recipes.push(recipes[0].clone());
    assert!(rules.validate("economy rules").is_err());
}

#[test]
fn ck802_two_methods_of_a_building_cannot_share_a_marked_class() {
    let mut rules = shipped_rules();
    let smithy = rules.buildings.iter_mut().find(|kind| kind.id == "smithy");
    let methods = &mut smithy.unwrap().methods;
    let mut second = methods[0].clone();
    second.id = "second_smithing".into();
    methods.push(second);
    let error = rules.validate("economy rules").unwrap_err();
    assert_eq!(error.entry, "buildings.smithy");
    assert!(error.problem.contains("`bone`"), "{}", error.problem);
    // Without the mark both are ordered as the cheapest good, and the rules take them.
    rules.goods_class.get_mut("handle").unwrap().alternatives = false;
    rules.validate("economy rules").unwrap();
}

#[test]
fn ck886_an_emergency_slaughter_gives_a_thin_sheeps_whole_fleece() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let [mutton, wool] = ["mutton", "wool"].map(|id| good_at(&rules, id));
    for (points, pounds) in [(1_000_000, 34), (500_000, 25)] {
        let mut state = shipped_production_fixture(&rules);
        let place = &mut state.places[0];
        let farm = &mut place.buildings[0];
        farm.herds = vec![0; rules.herd_species.len()];
        farm.herds[2] = 1;
        farm.recipe_state.fleece.insert("sheep".into(), 12_000);
        let condition = herd_condition::Condition {
            points,
            ..Default::default()
        };
        farm.recipe_state.conditions.set(2, condition);
        place.pops[0].consumption.necessities_pm = 200;
        place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        let mut ledger = DailyConsumptionLedger {
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..DailyConsumptionLedger::default()
        };
        butcher_emergency(&rules, place, 0, 1, &mut ledger).unwrap();
        assert_eq!(
            (ledger.butchered[mutton], ledger.butchered[wool]),
            (pounds, 1)
        );
        assert!(
            place.buildings[0]
                .recipe_state
                .fleece
                .values()
                .all(|&left| left == 0)
        );
    }
}
