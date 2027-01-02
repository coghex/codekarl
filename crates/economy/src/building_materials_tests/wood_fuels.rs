//! Brushwood, driftwood and shore gathering tests.

use super::*;

/// The three goods, their classes and their categories (CK-495 section 1): brushwood is of the raw-wood class and the fuel class and
/// in the fuel category, and supplies fuel only; hardwood stays in `wood` and is also in `roundwood`, which brushwood is not; straw and
/// hewn timber are in the new `building materials` category; every culture knows all three.
#[test]
fn the_new_goods_have_their_classes_and_categories() {
    let rules = shipped();
    let good = |id: &str| &rules.goods[good_at(&rules, id)];
    let (brushwood, hardwood, straw, timber) = (
        good("brushwood"),
        good("hardwood"),
        good("straw"),
        good("hewn_timber_hard"),
    );
    assert_eq!(brushwood.tags, ["wood", "fuel"]);
    assert_eq!(brushwood.category, "fuel");
    assert_eq!(
        brushwood.category_supplied("fuel", 4),
        1000,
        "four faggots are a load's worth of a quarter each"
    );
    assert_eq!(
        brushwood.category_supplied("wood", 100),
        0,
        "brushwood is raw wood but supplies none of the wood a vehicle's inputs read"
    );
    assert_eq!(
        hardwood.tags,
        ["wood", "fuel", "roundwood", "container", "handle"]
    );
    assert_eq!(hardwood.category, "fuel");
    assert_eq!(hardwood.category_supplied("wood", 1), 1000);
    assert!(!brushwood.tags.iter().any(|tag| tag == "roundwood"));
    assert_eq!(
        (straw.category.as_str(), &straw.tags[..]),
        (
            "building_materials",
            &["straw", "animal_feed"].map(str::to_owned)[..]
        )
    );
    assert_eq!(
        (timber.category.as_str(), &timber.tags[..]),
        ("building_materials", &["timber".to_owned()][..])
    );
    assert!(
        rules
            .categories
            .iter()
            .any(|category| category.id == "building_materials" && category.parent.is_none())
    );
    for (id, unit, weight, volume, price, cap) in [
        ("straw", "truss", 25_000, 250_000, 3, 4_000),
        ("brushwood", "faggot", 15_000, 100_000, 2, 20_000),
        ("hewn_timber_hard", "beam", 70_000, 100_000, 40, 2_000),
    ] {
        let item = good(id);
        assert_eq!(
            (
                item.unit.as_str(),
                item.weight_g,
                item.volume_ml,
                item.base_price,
                item.pop_limit_milli
            ),
            (unit, weight, volume, price, cap),
            "{id}"
        );
        assert!(item.stacked_outside, "{id} is stacked outside");
    }
    assert_eq!(
        rules.seasons["brushwood"], rules.seasons["hardwood"],
        "brushwood follows the hardwood season"
    );
    // Every culture knows all three at the start (CK-462).
    assert!(!rules.culture_goods.is_empty());
    for (culture, defaults) in &rules.culture_goods {
        for id in ["straw", "brushwood", "hewn_timber_hard"] {
            assert!(
                defaults.known.iter().any(|known| known == id),
                "the culture {culture} knows {id}"
            );
        }
    }
}

/// Brushwood is a fixed by-product of the methods that work land or shore (CK-495 section 3): 3,000 faggots a year a level from
/// woodcutting, 270 from the farming methods, 70 of driftwood from shore gathering, 35 from turf cutting, and none from herding, the
/// fisheries or the processors. CK-496's five material methods also make 35 faggots in their own season.
#[test]
fn brushwood_is_made_by_the_methods_of_land_and_shore_and_by_no_other() {
    let rules = shipped();
    for building in &rules.buildings {
        for method in &building.methods {
            let pit = [
                "clay_digging",
                "stone_gathering",
                "quarrying",
                "limestone_quarrying",
                "bog_ore_digging",
            ]
            .contains(&method.id.as_str());
            assert_eq!(
                method.annual_output.get("brushwood").copied(),
                pit.then_some(35),
                "{}.{}",
                building.id,
                method.id
            );
            let expected = match method.id.as_str() {
                "woodcutting" => Some(3000),
                "mixed_farming" | "monastic_farming" | "nunnery_farming" | "demesne_farming" => {
                    Some(270)
                }
                "shore_gathering" => Some(70),
                "turf_cutting" => Some(35),
                _ => None,
            };
            assert_eq!(
                method.byproducts.get("brushwood").copied(),
                expected,
                "{}.{}",
                building.id,
                method.id
            );
            // A method that names who makes each of its goods names who makes its faggots too, and never a manager.
            if expected.is_some() && !method.made_by.is_empty() {
                let job = method.made_by.get("brushwood").unwrap_or_else(|| {
                    panic!("{}.{} names no brushwood job", building.id, method.id)
                });
                assert!(
                    method
                        .jobs
                        .iter()
                        .any(|item| item.id == *job && !item.manager),
                    "{}.{}",
                    building.id,
                    method.id
                );
            }
            if method.herding.is_some() || !method.recipes.is_empty() && building.id != "wright" {
                assert!(
                    method.byproducts.is_empty(),
                    "{} makes no by-product",
                    method.id
                );
            }
        }
    }
}
