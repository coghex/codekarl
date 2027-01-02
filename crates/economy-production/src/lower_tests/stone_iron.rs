//! CK-497: authored stone and iron crafts and their work risks.

use crate::{Rules, recipe, recipe_batch};
use ck_economy::internal::production_tests::state_records;
use std::collections::BTreeMap;
use std::path::Path;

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
    let inputs = ["roundwood", "fuel"].map(|id| state_records::Requirement {
        input: state_records::Input::Class {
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
