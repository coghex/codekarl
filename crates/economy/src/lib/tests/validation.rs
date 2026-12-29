//! Validation of malformed rules, scenarios and production recipes.

use super::*;

type RuleMutation = Box<dyn Fn(&mut Rules)>;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Keeping the refusal matrix together makes every named rule-validation branch auditable."
)]
fn rules_validation_refusals_are_table_driven_and_name_the_entry() {
    let cases: Vec<(&str, RuleMutation)> = vec![
        (
            "buildable_base_m2",
            Box::new(|rules| rules.buildable_base_m2 = 0),
        ),
        (
            "starting_development_pm",
            Box::new(|rules| rules.starting_development_pm = 0),
        ),
        (
            "fertility_reference_pm",
            Box::new(|rules| rules.fertility_reference_pm = 0),
        ),
        (
            "footprint_m2_per_unit.farm",
            Box::new(|rules| {
                rules.footprint_m2_per_unit.insert("farm".to_owned(), -1);
            }),
        ),
        (
            "footprint_m2_per_unit.farm",
            Box::new(|rules| {
                rules.footprint_m2_per_unit.remove("farm");
            }),
        ),
        (
            "buildable_per_cell_m2.pasture",
            Box::new(|rules| {
                rules.buildable_per_cell_m2.remove("pasture");
            }),
        ),
        ("price_k_pm", Box::new(|rules| rules.price_k_pm = 10_001)),
        (
            "opening_food_before_clothing_pm",
            Box::new(|rules| rules.opening_food_before_clothing_pm = 999),
        ),
        ("goods[0]", Box::new(|rules| rules.goods[0].base_price = 0)),
        (
            "goods[0].pop_limit_milli",
            Box::new(|rules| rules.goods[0].pop_limit_milli = 1_000_000_001),
        ),
        (
            "pop_types[0]",
            Box::new(|rules| rules.pop_types[0].dependent_pm = 1_001),
        ),
        (
            "diet_profiles.peasant",
            Box::new(|rules| {
                rules.diet_profiles.get_mut("peasant").unwrap().clear();
            }),
        ),
        (
            "pop_types[peasant].births_pm_year",
            Box::new(|rules| rules.pop_types[0].births_pm_year = 10_001),
        ),
        (
            "buildings[0].jobs.peasant_labour",
            Box::new(|rules| rules.buildings[0].methods[0].jobs[0].places = 0),
        ),
        (
            "buildings[0].jobs.peasant_labour",
            Box::new(|rules| rules.buildings[0].methods[0].jobs[0].wage_weight_pm = 0),
        ),
        (
            "buildings[farm].methods",
            Box::new(|rules| rules.buildings[0].methods[0].id.clear()),
        ),
        (
            "buildings[0].methods.mixed",
            Box::new(|rules| rules.buildings[0].methods[0].resource.clear()),
        ),
        (
            "buildings[0].methods.mixed.annual_output.missing",
            Box::new(|rules| {
                rules.buildings[0].methods[0]
                    .annual_output
                    .insert("missing".to_owned(), 1);
            }),
        ),
        (
            "buildings[0].methods.mixed.resource",
            Box::new(|rules| rules.buildings[0].methods[0].resource = "air".to_owned()),
        ),
        (
            "buildings[0].methods.mixed.score_share_pm",
            Box::new(|rules| rules.buildings[0].methods[0].score_share_pm.clear()),
        ),
        (
            "seasons.food",
            Box::new(|rules| {
                rules.seasons.insert("food".to_owned(), vec![1; 11]);
            }),
        ),
        (
            "seasons.missing",
            Box::new(|rules| {
                rules.seasons.insert(
                    "missing".to_owned(),
                    vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                );
            }),
        ),
        (
            "curves.bad",
            Box::new(|rules| {
                rules.curves.insert("bad".to_owned(), vec![[0, 1], [0, 2]]);
            }),
        ),
        (
            "curves.bad",
            Box::new(|rules| {
                rules.curves.insert("bad".to_owned(), vec![[0, 100_001]]);
            }),
        ),
        (
            "diet_profiles.peasant",
            Box::new(|rules| {
                rules
                    .diet_profiles
                    .insert("peasant".to_owned(), BTreeMap::new());
            }),
        ),
        (
            "diet_profiles.peasant.missing",
            Box::new(|rules| {
                rules.diet_profiles.get_mut("peasant").unwrap().clear();
                rules
                    .diet_profiles
                    .get_mut("peasant")
                    .unwrap()
                    .insert("missing".to_owned(), 1000);
            }),
        ),
        (
            "suitability.unknown",
            Box::new(|rules| {
                rules
                    .suitability
                    .insert("unknown".to_owned(), BTreeMap::new());
            }),
        ),
        (
            "suitability.pasture.crops",
            Box::new(|rules| {
                rules
                    .suitability
                    .get_mut("pasture")
                    .unwrap()
                    .insert("crops".to_owned(), 1001);
            }),
        ),
        (
            "suitability.pasture.missing",
            Box::new(|rules| {
                rules
                    .suitability
                    .get_mut("pasture")
                    .unwrap()
                    .insert("missing".to_owned(), 1);
            }),
        ),
        (
            "grazing.unknown",
            Box::new(|rules| {
                rules.grazing.insert("unknown".to_owned(), BTreeMap::new());
            }),
        ),
        (
            "grazing.pasture.cattle",
            Box::new(|rules| {
                rules
                    .grazing
                    .get_mut("pasture")
                    .unwrap()
                    .insert("cattle".to_owned(), 1001);
            }),
        ),
        (
            "grazing.pasture.goats",
            Box::new(|rules| {
                rules
                    .grazing
                    .get_mut("pasture")
                    .unwrap()
                    .insert("goats".to_owned(), 1);
            }),
        ),
    ];
    for (expected_entry, invalidate) in cases {
        let mut rules = tiny_rules();
        invalidate(&mut rules);
        let error = rules.validate("fixture/economy.toml").unwrap_err();
        assert_eq!(error.entry, expected_entry, "case {expected_entry}");
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The scenario refusal matrix ties each authored-data fault to its exact source entry."
)]
fn scenario_refusal_cases_name_the_invalid_entry() {
    #[derive(Clone, Copy)]
    enum Case {
        MissingCulture,
        MissingReligion,
        MissingMonkReligion,
        UnknownCulture,
        UnknownPeasantCulture,
        UnknownReligion,
        UnknownMonkCulture,
        UnknownMonkReligion,
        MissingKind,
        MissingSize,
        ZeroTemplateSize,
        NonnumericTemplateSize,
        EmptyPlaceId,
        PaganShareOverLimit,
        InvalidPeasantCultureShares,
    }
    let cases = [
        (Case::MissingCulture, "places.fort.culture"),
        (Case::MissingReligion, "places.fort.religion"),
        (Case::MissingMonkReligion, "places.fort.clergy_religion"),
        (Case::UnknownCulture, "places.fort.culture"),
        (
            Case::UnknownPeasantCulture,
            "places.fort.peasant_cultures_pm.missing",
        ),
        (Case::UnknownReligion, "places.fort.religion"),
        (Case::UnknownMonkCulture, "places.fort.clergy_culture"),
        (Case::UnknownMonkReligion, "places.fort.clergy_religion"),
        (Case::MissingKind, "defaults.monastery.1"),
        (Case::MissingSize, "defaults.ringfort.2"),
        (Case::ZeroTemplateSize, "defaults.ringfort.0"),
        (Case::NonnumericTemplateSize, "defaults.ringfort.large"),
        (Case::EmptyPlaceId, "places."),
        (Case::PaganShareOverLimit, "places.fort"),
        (
            Case::InvalidPeasantCultureShares,
            "places.fort.peasant_cultures_pm",
        ),
    ];
    for (case, expected_entry) in cases {
        let rules = tiny_rules();
        let mut data = tiny_start_data();
        let mut location = StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts::default(),
        };
        match case {
            Case::MissingCulture => {
                data.places.get_mut("fort").unwrap().culture = None;
            }
            Case::MissingReligion => {
                data.places.get_mut("fort").unwrap().religion = None;
            }
            Case::MissingMonkReligion => {
                data.places.get_mut("fort").unwrap().clergy_religion = None;
            }
            Case::UnknownCulture => {
                data.places.entry("fort".to_owned()).or_default().culture =
                    Some("missing".to_owned());
            }
            Case::UnknownPeasantCulture => {
                data.places.get_mut("fort").unwrap().peasant_cultures_pm =
                    Some(BTreeMap::from([("missing".to_owned(), 1000)]));
            }
            Case::UnknownReligion => {
                data.places.entry("fort".to_owned()).or_default().religion =
                    Some("missing".to_owned());
            }
            Case::UnknownMonkCulture => {
                data.places
                    .entry("fort".to_owned())
                    .or_default()
                    .clergy_culture = Some("missing".to_owned());
            }
            Case::UnknownMonkReligion => {
                data.places
                    .entry("fort".to_owned())
                    .or_default()
                    .clergy_religion = Some("missing".to_owned());
            }
            Case::MissingKind => location.kind = "monastery".to_owned(),
            Case::MissingSize => location.size = 2,
            Case::ZeroTemplateSize => {
                let template = data.defaults["ringfort"]["1"].clone();
                data.defaults
                    .get_mut("ringfort")
                    .unwrap()
                    .insert("0".to_owned(), template);
            }
            Case::NonnumericTemplateSize => {
                let template = data.defaults["ringfort"]["1"].clone();
                data.defaults
                    .get_mut("ringfort")
                    .unwrap()
                    .insert("large".to_owned(), template);
            }
            Case::EmptyPlaceId => {
                data.places.insert(String::new(), StartOverride::default());
            }
            Case::PaganShareOverLimit => {
                data.places
                    .entry("fort".to_owned())
                    .or_default()
                    .pagan_share_pm = Some(1001);
            }
            Case::InvalidPeasantCultureShares => {
                data.places.get_mut("fort").unwrap().peasant_cultures_pm =
                    Some(BTreeMap::from([("connachta".to_owned(), 600)]));
            }
        }
        let error = if matches!(
            case,
            Case::UnknownCulture | Case::UnknownMonkCulture | Case::UnknownPeasantCulture
        ) {
            data.validate_cultures(&rules.peoples, "fixture/scenario.toml")
                .unwrap_err()
        } else if matches!(
            case,
            Case::ZeroTemplateSize
                | Case::NonnumericTemplateSize
                | Case::EmptyPlaceId
                | Case::PaganShareOverLimit
                | Case::InvalidPeasantCultureShares
        ) {
            data.validate("fixture/scenario.toml").unwrap_err()
        } else {
            starting_state(&rules, &data, &[location], 10).unwrap_err()
        };
        assert_eq!(error.entry, expected_entry, "case {expected_entry}");
        if matches!(
            case,
            Case::UnknownCulture | Case::UnknownMonkCulture | Case::UnknownPeasantCulture
        ) {
            assert_eq!(error.file, "fixture/scenario.toml");
        }
    }
}

/// The shipped rules with a change to the farm's milking method.
fn with_milking(change: impl FnOnce(&mut Method)) -> Rules {
    let mut rules = shipped_rules();
    let method = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == "milking")
        .unwrap();
    change(method);
    rules
}

#[test]
fn rules_allow_one_head_recipe_per_operation_and_species_and_refuse_a_second() {
    // The shipped milking method works two species by one operation each: accepted.
    shipped_rules().validate("fixture").unwrap();
    // A butcher recipe for cattle beside the cow-milk recipe is a different operation on the same species: accepted.
    let mixed = with_milking(|method| {
        let mut butcher = method.recipes[0].clone();
        butcher.input = RecipeInput::Butcher("cattle".into());
        butcher.season = None;
        method.recipes.push(butcher);
    });
    mixed.validate("fixture").unwrap();
    // A second cow-milk recipe in one method is refused, naming it.
    let twice = with_milking(|method| {
        let again = method.recipes[0].clone();
        method.recipes.push(again);
    });
    let error = twice.validate("fixture").unwrap_err();
    assert!(
        error.entry.contains("methods.milking.recipes[2]"),
        "{error:?}"
    );
    assert!(error.problem.contains("second head recipe"), "{error:?}");
}

#[test]
fn rules_refuse_extra_inputs_and_by_products_on_a_head_recipe() {
    let with_extra = with_milking(|method| {
        method.recipes[0].extra_inputs.push(RecipeIngredient {
            input: RecipeInput::Class("salt".into()),
            quantity: ProductionRatio {
                numerator: 1,
                denominator: 1,
            },
        });
    });
    let error = with_extra.validate("fixture").unwrap_err();
    assert!(
        error.entry.contains("methods.milking.recipes[0]"),
        "{error:?}"
    );
    assert!(error.problem.contains("head recipe"), "{error:?}");
    // A class extra with a matching physical by-product was accepted before CK-541; a head recipe may not carry it either.
    let with_byproduct = with_milking(|method| {
        method.recipes[0].extra_inputs.push(RecipeIngredient {
            input: RecipeInput::Class("salt".into()),
            quantity: ProductionRatio {
                numerator: 1,
                denominator: 1,
            },
        });
        method.recipes[0]
            .physical_byproducts
            .push(PhysicalByproduct {
                input_class: "salt".into(),
                output_good: "buttermilk".into(),
                quantity: ProductionRatio {
                    numerator: 1,
                    denominator: 1,
                },
            });
    });
    let error = with_byproduct.validate("fixture").unwrap_err();
    assert!(error.problem.contains("head recipe"), "{error:?}");
    // The by-product alone (its input class missing) is refused by the older rule, not by this one.
    let alone = with_milking(|method| {
        method.recipes[0]
            .physical_byproducts
            .push(PhysicalByproduct {
                input_class: "salt".into(),
                output_good: "buttermilk".into(),
                quantity: ProductionRatio {
                    numerator: 1,
                    denominator: 1,
                },
            });
    });
    let error = alone.validate("fixture").unwrap_err();
    assert!(error.problem.contains("head recipe"), "{error:?}");
}

#[test]
fn rules_refuse_multiple_method_fuels_and_fuel_herd_products_and_large_margin() {
    let mut rules = shipped_rules();
    assert_eq!(rules.method_switch_margin_pm, 200);
    rules.method_switch_margin_pm = 1001;
    assert!(
        rules
            .validate("fixture")
            .unwrap_err()
            .entry
            .contains("method_switch_margin_pm")
    );
    rules.method_switch_margin_pm = 200;
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.methods.len() > 1)
        .unwrap()
        .methods[0];
    method.annual_output.insert("hardwood".into(), 1);
    method.annual_output.insert("peat".into(), 1);
    let method_id = method.id.clone();
    assert!(
        rules
            .validate("fixture")
            .unwrap_err()
            .entry
            .contains(&method_id)
    );
    let mut defaults = shipped_rules();
    defaults
        .goods
        .iter_mut()
        .find(|g| g.id == "peat")
        .unwrap()
        .supplies
        .remove("fuel");
    let method = &mut defaults
        .buildings
        .iter_mut()
        .find(|b| b.methods.len() > 1)
        .unwrap()
        .methods[0];
    method.annual_output.insert("hardwood".into(), 1);
    method.annual_output.insert("peat".into(), 1);
    let method_id = method.id.clone();
    assert!(
        defaults
            .validate("fixture")
            .unwrap_err()
            .entry
            .contains(&method_id)
    );
    let mut rules = shipped_rules();
    rules
        .goods
        .iter_mut()
        .find(|g| g.id == "peat")
        .unwrap()
        .supplies
        .remove("fuel");
    rules.herd_species[0].products.push(HerdProduct {
        good: "peat".into(),
        amount_milli: Some(1000),
        season: Some("cow_milk".into()),
        month: None,
    });
    let error = rules.validate("fixture").unwrap_err();
    assert!(
        error.entry.contains("cattle") && error.entry.contains("peat"),
        "{error}"
    );
}

#[test]
fn retired_scenario_stock_keys_are_rejected() {
    for key in ["pop_stock", "building_stock"] {
        let source = format!(
            "peasants=1\nclergy=0\nlabourers=0\nfarm_levels=0\nmonastery_levels=0\nstorehouse_levels=0\n{key}={{}}"
        );
        let error = toml::from_str::<StartDefaults>(&source).unwrap_err();
        assert!(error.to_string().contains(key), "{error}");
    }
}
