//! CK-497: authored stone and iron crafts and their work risks.

use super::*;
use std::path::Path;

#[test]
fn stone_iron_goods_and_workshops_have_the_authored_properties() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    for (id, category, unit, weight, volume, outside, price, cap) in [
        (
            "cut_stone",
            "building_materials",
            "block",
            100_000,
            40_000,
            true,
            19,
            500,
        ),
        (
            "lime",
            "building_materials",
            "load",
            50_000,
            50_000,
            false,
            22,
            500,
        ),
        ("charcoal", "fuel", "sack", 10_000, 40_000, true, 21, 1_000),
        ("wrought_iron", "metals", "bar", 1_000, 200, false, 261, 200),
        (
            "iron_tools",
            "metal_goods",
            "tool",
            1_000,
            1_000,
            false,
            353,
            500,
        ),
    ] {
        let good = rules.goods.iter().find(|good| good.id == id).unwrap();
        assert_eq!(
            (
                good.category.as_str(),
                good.unit.as_str(),
                good.weight_g,
                good.volume_ml,
                good.stacked_outside,
                good.base_price,
                good.pop_limit_milli
            ),
            (category, unit, weight, volume, outside, price, cap),
            "{id}"
        );
        for culture in rules.culture_goods.values() {
            assert!(culture.known.iter().any(|known| known == id), "{id}");
        }
    }
    let charcoal = rules.goods.iter().find(|g| g.id == "charcoal").unwrap();
    assert!(!charcoal.tags.iter().any(|tag| tag == "fuel"));
    let tools = rules.goods.iter().find(|g| g.id == "iron_tools").unwrap();
    assert_eq!(tools.category_supplied("tools", 1), 1000);
    for (id, method, job, places, activity, footprint) in [
        ("masons_yard", "dressing", "masons", 4, 4, 100),
        ("lime_kiln", "lime_burning", "lime_burners", 2, 3, 60),
        ("charcoal_pile", "charcoal_burning", "colliers", 4, 3, 60),
        ("bloomery", "smelting", "smelters", 4, 4, 60),
        ("smithy", "smithing", "smiths", 2, 4, 40),
    ] {
        let building = rules.buildings.iter().find(|b| b.id == id).unwrap();
        assert_eq!((building.land_per_level, building.methods.len()), (0, 1));
        let m = &building.methods[0];
        assert_eq!((m.id.as_str(), m.size_units, m.jobs.len()), (method, 5, 1));
        assert_eq!(
            (m.jobs[0].id.as_str(), m.jobs[0].places, m.jobs[0].activity),
            (job, places, activity)
        );
        assert_eq!(
            rules.footprint_m2_per_unit[id] * i64::from(m.size_units),
            footprint
        );
        assert_eq!(rules.housing_milli_per_unit[id], 0);
        let risk = rules
            .causes
            .work_risk
            .iter()
            .find(|r| r.method == method && r.job == job)
            .unwrap();
        let death = if matches!(method, "dressing" | "smithing") {
            [1500, 750]
        } else {
            [2000, 1000]
        };
        assert_eq!(risk.death_ppm_year, death);
        assert_eq!(risk.injury_ppm_year, [death[0] * 2, death[1] * 2]);
    }
}

#[test]
fn workshops_construct_as_farm_like_and_preserve_the_whole_stock_carry() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    for kind in [
        "masons_yard",
        "lime_kiln",
        "charcoal_pile",
        "bloomery",
        "smithy",
    ] {
        let mut building = craft_workshop(&rules, 1, kind, 1, Some("isles".into())).unwrap();
        assert!(is_farm_like(kind));
        assert_eq!(
            (building.kind.as_str(), building.levels, building.units),
            (kind, 1, 5)
        );
        assert!(store_capacity_ml(&rules, &building).unwrap() > 0);
        building
            .recipe_state
            .output_milli
            .insert("iron_tools".into(), 333);
        let mut bytes = Vec::new();
        building.recipe_state.encode(&mut bytes).unwrap();
        let restored = RecipeState::decode(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(restored.output_milli["iron_tools"], 333);
    }
}

#[test]
fn stock_recipes_have_exact_coefficients_and_the_wright_uses_roundwood() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    for (kind, input, numerator, denominator, work, product, extras) in [
        (
            "wright",
            RecipeInput::Class("roundwood".into()),
            2500,
            1,
            400,
            "hewn_timber_hard",
            0,
        ),
        (
            "masons_yard",
            RecipeInput::Class("freestone".into()),
            1200,
            1,
            333,
            "cut_stone",
            0,
        ),
        (
            "lime_kiln",
            RecipeInput::Class("lime_source".into()),
            2000,
            1,
            200,
            "lime",
            1,
        ),
        (
            "charcoal_pile",
            RecipeInput::Class("roundwood".into()),
            1330,
            1,
            250,
            "charcoal",
            0,
        ),
        (
            "bloomery",
            RecipeInput::Class("iron_ore".into()),
            300,
            1,
            4000,
            "wrought_iron",
            1,
        ),
        (
            "smithy",
            RecipeInput::Good("wrought_iron".into()),
            6,
            5,
            600,
            "iron_tools",
            2,
        ),
    ] {
        let building = rules.buildings.iter().find(|b| b.id == kind).unwrap();
        let recipe = &building.methods[0].recipes[0];
        assert_eq!(
            (
                &recipe.input,
                recipe.input_units,
                recipe.input_denominator,
                recipe.work_milli
            ),
            (&input, numerator, denominator, work),
            "{kind}"
        );
        assert_eq!(recipe.outputs_milli[product], 1000);
        assert_eq!(recipe.extra_inputs.len(), extras);
    }
}

/// What an amount of a recipe's material costs at base prices, in millionths rounded up; for a class, as its dearest member.
fn dearest_material_cost(
    rules: &Rules,
    input: &RecipeInput,
    numerator: u64,
    denominator: u64,
) -> u128 {
    rules
        .goods
        .iter()
        .filter_map(|good| {
            // Tallow is light first and by far the dearest heat: work burns it only where it has no other fuel (CK-724).
            if good.id == "tallow" {
                return None;
            }
            // A class amount is in thousandths, as a good's supply is. A good's own amount is in whole units.
            let supplied = match input {
                RecipeInput::Class(class) => good.category_supplied(class, 1),
                RecipeInput::Good(id) => u128::from(*id == good.id),
                other => panic!("a craft workshop has no input {other:?}"),
            };
            (supplied > 0).then(|| {
                (u128::from(numerator) * u128::from(good.base_price) * 1_000_000)
                    .div_ceil(u128::from(denominator) * supplied)
            })
        })
        .max()
        .expect("some good supplies the recipe")
}

#[test]
fn no_craft_workshop_makes_goods_worth_less_than_its_materials() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let mut workshops = 0;
    for building in rules.buildings.iter().filter(|b| is_craft_workshop(&b.id)) {
        workshops += 1;
        for recipe in building.methods.iter().flat_map(|method| &method.recipes) {
            let materials = dearest_material_cost(
                &rules,
                &recipe.input,
                recipe.input_units,
                recipe.input_denominator,
            ) + recipe
                .extra_inputs
                .iter()
                .map(|extra| {
                    dearest_material_cost(
                        &rules,
                        &extra.input,
                        extra.quantity.numerator,
                        extra.quantity.denominator,
                    )
                })
                .sum::<u128>();
            let made: u128 = recipe
                .outputs_milli
                .iter()
                .map(|(id, milli)| {
                    let good = rules.goods.iter().find(|good| good.id == *id).unwrap();
                    u128::from(*milli) * u128::from(good.base_price) * 1_000
                })
                .sum();
            assert!(
                made > materials,
                "{}: makes {made} from {materials}, in millionths",
                building.id
            );
        }
    }
    assert_eq!(workshops, 6);
}

#[test]
fn craft_recipes_have_their_extra_inputs_and_wright_byproduct() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let recipe = &rules
        .buildings
        .iter()
        .find(|b| b.id == "wright")
        .unwrap()
        .methods[0]
        .recipes[0];
    assert_eq!(recipe.outputs_milli["brushwood"], 2500);
    for (kind, at, input, quantity) in [
        ("lime_kiln", 0, RecipeInput::Class("fuel".into()), 750),
        ("bloomery", 0, RecipeInput::Good("charcoal".into()), 6),
        ("smithy", 0, RecipeInput::Good("charcoal".into()), 1),
        // CK-802: each tool takes a handle.
        ("smithy", 1, RecipeInput::Class("handle".into()), 1000),
    ] {
        let extra = &rules
            .buildings
            .iter()
            .find(|b| b.id == kind)
            .unwrap()
            .methods[0]
            .recipes[0]
            .extra_inputs[at];
        assert_eq!(
            (
                &extra.input,
                extra.quantity.numerator,
                extra.quantity.denominator
            ),
            (&input, quantity, 1)
        );
    }
}

#[test]
fn scenario_craft_workshops_are_editable_authored_data() {
    let authored: StartOverride =
        toml::from_str("craft_workshops = { smithy = 1, bloomery = 2 }").unwrap();
    assert_eq!(authored.craft_workshops["smithy"], 1);
    assert_eq!(authored.craft_workshops["bloomery"], 2);
    let edited: StartOverride = toml::from_str("craft_workshops = { masons_yard = 1 }").unwrap();
    assert_eq!(edited.craft_workshops.len(), 1);
    assert_eq!(edited.craft_workshops["masons_yard"], 1);
}

#[test]
fn opening_reads_edited_craft_workshops_without_reapplying_placement_rules() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    let mut data =
        ScenarioEconomy::load(assets.join("scenarios/ireland-768/economy.toml")).unwrap();
    data.horses_always.clear();
    data.stone_built.clear(); // This fixture supplies Armagh alone.
    data.opening_contracts.clear();
    let authored = &mut data.places.get_mut("armagh").unwrap().craft_workshops;
    *authored = BTreeMap::from([("masons_yard".to_owned(), 1), ("smithy".to_owned(), 1)]);
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 100), ("forest".to_owned(), 100)]),
        fertility_pm: BTreeMap::from([
            ("pasture".to_owned(), 100_000),
            ("forest".to_owned(), 100_000),
        ]),
        fertile_cells: 200,
        fertile_cells_by_terrain: BTreeMap::from([
            ("pasture".to_owned(), 100),
            ("forest".to_owned(), 100),
        ]),
        ..LandCounts::default()
    };
    let locations = [StartLocation {
        id: "armagh".to_owned(),
        kind: "monastery".to_owned(),
        size: 4,
        latitude_e4: 530_000,
        land,
    }];
    let (state, _) = build_structural_state(
        &rules,
        &data,
        &locations,
        Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 0,
        },
        0,
        &BTreeMap::new(),
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(
        place
            .buildings
            .iter()
            .filter(|b| b.kind == "masons_yard")
            .count(),
        1
    );
    assert!(place.buildings.iter().all(|b| b.kind != "bloomery"));
    assert!(
        place
            .buildings
            .iter()
            .any(|building| building.kind == "smithy")
    );
    data.places
        .get_mut("armagh")
        .unwrap()
        .craft_workshops
        .clear();
    let (edited, _) = build_structural_state(
        &rules,
        &data,
        &locations,
        Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 0,
        },
        0,
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(
        edited.places[0]
            .buildings
            .iter()
            .all(|b| b.kind != "masons_yard")
    );
}

#[test]
fn pooled_planner_handles_fractional_ore_overlapping_classes_and_peats_fuel_value() {
    use ck_sim::exact_ratio::ExactRatio;
    let q = |n: i64, d: i64| ExactRatio::from_signed(i128::from(n), i128::from(d));
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
    let method = |id: &str| &rules.buildings.iter().find(|b| b.id == id).unwrap().methods[0];
    let mut stock = vec![0; rules.goods.len()];
    stock[good("bog_ore")] = 9000;
    stock[good("charcoal")] = 3000;
    let smelting = method("bloomery");
    let plan = recipe_batch::plan_recipe(
        &rules,
        &prices,
        smelting,
        &smelting.recipes[0],
        &stock,
        &q(4, 1),
    )
    .unwrap();
    assert_eq!(plan.inputs.batches, q(1, 2));
    assert_eq!(plan.outputs["wrought_iron"], q(1, 2));
    assert_eq!(plan.inputs.debit_milli[good("bog_ore")], 150);
    assert_eq!(plan.inputs.debit_milli[good("charcoal")], 3000);
    stock[good("charcoal")] = 0;
    let empty = recipe_batch::plan_recipe(
        &rules,
        &prices,
        smelting,
        &smelting.recipes[0],
        &stock,
        &q(4, 1),
    )
    .unwrap();
    assert_eq!(empty.inputs.batches, q(0, 1));
    assert_eq!(empty.inputs.debit_milli[good("bog_ore")], 0);
    let inputs = ["roundwood", "fuel"].map(|id| recipe_batch::Requirement {
        input: supply::Input::Class {
            id: id.into(),
            quality: BTreeMap::new(),
        },
        per_batch: q(1, 1),
    });
    stock.fill(0);
    stock[good("hardwood")] = 1000;
    let shared = recipe_batch::plan(&rules, &prices, &stock, &inputs, &q(1, 1)).unwrap();
    assert_eq!(shared.batches, q(1, 2));
    assert_eq!(shared.debit_milli[good("hardwood")], 1000);
    stock.fill(0);
    stock[good("limestone")] = 2000;
    stock[good("peat")] = 2000;
    stock[good("hardwood")] = 1000;
    let kiln = method("lime_kiln");
    let lime = recipe_batch::plan_recipe(&rules, &prices, kiln, &kiln.recipes[0], &stock, &q(1, 5))
        .unwrap();
    assert_eq!(lime.inputs.batches, q(1, 1));
    assert_eq!(lime.inputs.physical[1][good("peat")], q(15, 14));
    assert_eq!(lime.inputs.debit_milli[good("peat")], 1072);
    assert_eq!(lime.inputs.debit_milli[good("hardwood")], 0);
}

#[test]
fn iron_tools_supply_upkeep_but_hardwood_alone_does_not() {
    use ck_sim::exact_ratio::ExactRatio;
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let index = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
    let (wood, tools) = (index("hardwood"), index("iron_tools"));
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let q = |value: i64| ExactRatio::from(value);
    let mut stock = vec![q(0); rules.goods.len()];
    stock[tools] = q(1);
    let draw = recipe::draw_class(
        &rules,
        &prices,
        &mut stock,
        "tools",
        &BTreeMap::new(),
        &q(1),
    )
    .unwrap();
    assert_eq!(draw[tools], q(1));
    stock[tools] = q(1);
    stock[wood] = q(1);
    let draw = recipe::draw_class(
        &rules,
        &prices,
        &mut stock,
        "tools",
        &BTreeMap::new(),
        &q(1),
    )
    .unwrap();
    assert_eq!(draw[wood], q(0));
    assert_eq!(draw[tools], q(1));
}

#[test]
fn shipped_scenario_authors_smiths_bloomeries_and_piles_but_not_kilns_or_yards() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/scenarios/ireland-768/economy.toml");
    let scenario = ScenarioEconomy::load(path).unwrap();
    for kind in ["smithy", "bloomery", "charcoal_pile"] {
        assert!(
            scenario.places.values().any(|place| place
                .craft_workshops
                .get(kind)
                .copied()
                .unwrap_or(0)
                > 0),
            "{kind}"
        );
    }
    for place in scenario.places.values() {
        assert!(!place.craft_workshops.contains_key("lime_kiln"));
        assert!(!place.craft_workshops.contains_key("masons_yard"));
    }
}
