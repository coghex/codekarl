//! Tests for recipes.

use super::*;

#[test]
fn recipe_methods_load_their_producer_and_input() {
    let method: Method = toml::from_str(r#"
            id = "milking"
            size_units = 1
            resource = "none"
            suitability = "none"
            score_share_pm = {}
            producer = "milkers"
            input_quality_pm = { sheep_milk = 1700 }
            jobs = [{ id = "milkers", places = 2, pop_types = ["labourer"], wage_weight_pm = 1000, manager = false }]
            recipes = [{ input = { kind = "milk", id = "cattle" }, work_milli = 2400, outputs_milli = { cow_milk = 120000 }, season = "cow_milk" }]
        "#).unwrap();
    assert_eq!(method.producer.as_deref(), Some("milkers"));
    assert_eq!(method.input_quality_pm["sheep_milk"], 1700);
    assert_eq!(method.recipes[0].input, RecipeInput::Milk("cattle".into()));
    assert_eq!(method.recipes[0].work_milli, 2400);
    assert!(method.annual_output.is_empty());
}

#[test]
fn ale_and_mead_methods_store_the_exact_container_coefficient() {
    let rules = shipped_rules();
    let mut seen = 0;
    for method in rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
    {
        let good = match method.id.as_str() {
            "brewing" => "ale",
            "mead_making" => "mead",
            _ => continue,
        };
        assert_eq!(
            method.containers_per_output[good],
            ProductionRatio {
                numerator: 1,
                denominator: 500
            }
        );
        seen += 1;
    }
    assert_eq!(seen, 8);
}

#[test]
fn class_recipe_loads_exact_extra_inputs_and_a_physical_byproduct() {
    let method: Method = toml::from_str(r#"
            id = "butter_making"
            size_units = 1
            resource = "none"
            suitability = "none"
            score_share_pm = {}
            producer = "peasant_labour"
            jobs = [{ id = "peasant_labour", activity = 3, places = 1, pop_types = ["peasant"], wage_weight_pm = 1000, manager = false }]
            input_quality_pm = { sheep_milk = 1700 }
            recipes = [{ input = { kind = "class", id = "milk" }, input_units = 2500,
                extra_inputs = [{ input = { kind = "class", id = "salt" }, quantity = { numerator = 125, denominator = 2 } }],
                physical_byproducts = [{ input_class = "milk", output_good = "buttermilk", quantity = { numerator = 4, denominator = 5 } }],
                work_milli = 80, outputs_milli = { butter = 1000 } }]
        "#).unwrap();
    assert_eq!(method.recipes[0].input, RecipeInput::Class("milk".into()));
    assert_eq!(
        method.recipes[0].extra_inputs[0].quantity,
        ProductionRatio {
            numerator: 125,
            denominator: 2
        }
    );
    assert_eq!(
        method.recipes[0].physical_byproducts[0].output_good,
        "buttermilk"
    );
    let mut rules = shipped_rules();
    let existing = rules.buildings[0]
        .methods
        .iter()
        .position(|item| item.id == method.id)
        .unwrap();
    rules.buildings[0].methods[existing] = method;
    rules.validate("fixture").unwrap();
}

#[test]
fn input_quality_requires_a_known_good_and_positive_value() {
    let mut rules = shipped_rules();
    rules.buildings[0].methods[0]
        .input_quality_pm
        .insert("sheep_milk".into(), 1700);
    rules.validate("fixture").unwrap();
    rules.buildings[0].methods[0]
        .input_quality_pm
        .insert("sheep_milk".into(), 0);
    assert!(rules.validate("fixture").is_err());
    rules.buildings[0].methods[0].input_quality_pm.clear();
    rules.buildings[0].methods[0]
        .input_quality_pm
        .insert("missing".into(), 1000);
    assert!(rules.validate("fixture").is_err());
}

#[test]
fn recipe_method_validation_checks_inputs_and_producer() {
    let mut rules = shipped_rules();
    let method = &mut rules.buildings[0].methods[0];
    method.annual_output.clear();
    method.score_share_pm.clear();
    method.made_by.clear();
    method.producer = Some("peasant_labour".into());
    method.recipes = vec![Recipe {
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        input: RecipeInput::Milk("cattle".into()),
        work_milli: 2400,
        outputs_milli: BTreeMap::from([("cow_milk".into(), 120_000)]),
        season: Some("cow_milk".into()),
    }];
    rules.validate("fixture").unwrap();
    rules.buildings[0].methods[0].producer = Some("missing".into());
    assert!(rules.validate("fixture").is_err());
    rules.buildings[0].methods[0].producer = Some("peasant_labour".into());
    rules.buildings[0].methods[0].recipes[0].input = RecipeInput::Milk("missing".into());
    assert!(rules.validate("fixture").is_err());
}
