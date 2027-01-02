//! Bone and sheepskins from the butcher, and the class of handle material (CK-802).

use super::*;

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
