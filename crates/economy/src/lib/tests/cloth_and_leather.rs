//! CK-812: the goods, crops, methods and jobs of weavers and tanners as the rules have them.

use super::*;

/// The units of a material in a batch, its work and what it gives, both in thousandths.
type Batch = (&'static str, u64, u64, &'static str, u64);

#[test]
fn ck812_only_finished_cloth_and_leather_are_worn() {
    let rules = shipped_rules();
    let worn = rules.goods.iter().filter(|good| {
        let tagged = good.tags.iter().any(|tag| tag == "clothing");
        assert_eq!(tagged, good.clothing_person_days > 0, "{}", good.id);
        tagged
    });
    let worn: Vec<_> = worn
        .map(|good| (good.id.as_str(), good.clothing_person_days, good.base_price))
        .collect();
    let expected = [
        ("linen", 150, 275),
        ("woollen_cloth", 225, 210),
        ("leather", 80, 25),
    ];
    assert_eq!(worn, expected);
    let crops = |kind: &str, method: &str| {
        let mut buildings = rules.buildings.iter();
        let kind = buildings.find(|building| building.id == kind).unwrap();
        let method = kind.methods.iter().find(|item| item.id == method).unwrap();
        ["flax", "hemp", "linen"].map(|id| method.annual_output.get(id).copied())
    };
    assert_eq!(crops("farm", "mixed_farming"), [Some(57), Some(3), None]);
    let nuns = crops("nunnery", "nunnery_farming");
    assert_eq!(nuns, [Some(300), None, None]);
    assert_eq!(rules.seasons["flax"], rules.seasons["hemp"]);
    assert!(!rules.seasons.contains_key("linen"));
}

#[test]
fn ck812_weaving_and_tanning_are_the_same_work_everywhere_with_their_own_kinds() {
    let rules = shipped_rules();
    let kinds: [(&str, &[&str]); 4] = [
        ("farm", &["peasant", "labourer"]),
        ("demesne", &["labourer"]),
        ("monastery", &["labourer", "clergy"]),
        ("nunnery", &["labourer", "clergy"]),
    ];
    let recipes: [(&str, &str, u16, &[Batch]); 2] = [
        (
            "weaving",
            "weavers",
            2,
            &[
                ("wool", 3, 29_000, "woollen_cloth", 2000),
                ("flax", 4, 81_175, "linen", 3400),
                ("hemp", 1, 18_700, "linen", 850),
            ],
        ),
        (
            "tanning",
            "tanners",
            3,
            &[
                ("hides", 1, 2000, "leather", 10_000),
                ("sheepskins", 1, 500, "leather", 1000),
            ],
        ),
    ];
    for building in &rules.buildings {
        let hired = kinds.iter().find(|(id, _)| *id == building.id);
        for (id, job, activity, list) in recipes {
            let method = building.methods.iter().find(|method| method.id == id);
            assert_eq!(method.is_some(), hired.is_some(), "{} {id}", building.id);
            let (Some(method), Some((_, pop_types))) = (method, hired) else {
                continue;
            };
            let [only] = method.jobs.as_slice() else {
                panic!("{id} has one job");
            };
            assert_eq!((only.id.as_str(), only.places), (job, 1));
            assert_eq!(only.pop_types, *pop_types, "{} {id}", building.id);
            assert_eq!(only.activity, activity);
            assert!(only.sex_target.is_none() && only.sex_max.is_none());
            assert_eq!(method.producer.as_deref(), Some(job));
            assert!(method.size_units == 1 && !only.manager);
            assert!(method.annual_output.is_empty() && method.containers_per_output.is_empty());
            let found: Vec<_> = method
                .recipes
                .iter()
                .map(|recipe| {
                    let RecipeInput::Good(input) = &recipe.input else {
                        panic!("{id} takes goods");
                    };
                    assert!(recipe.extra_inputs.is_empty() && recipe.season.is_none());
                    assert_eq!(
                        (recipe.input_denominator, recipe.outputs_milli.len()),
                        (1, 1)
                    );
                    let (output, milli) = recipe.outputs_milli.iter().next().unwrap();
                    let input = (input.as_str(), recipe.input_units, recipe.work_milli);
                    (input.0, input.1, input.2, output.as_str(), *milli)
                })
                .collect();
            assert_eq!(found, list);
            let mut risks = rules.causes.work_risk.iter();
            assert!(risks.any(|row| row.method == id && row.job == job));
        }
    }
}
