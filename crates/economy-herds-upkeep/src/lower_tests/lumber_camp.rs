//! Raw production and tools input accounting, including ore and water.

use crate::fixtures as tests;
use crate::{Rules, tools_goods, upkeep};
use std::collections::BTreeMap;
use std::path::Path;

fn shipped() -> Rules {
    let mut rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    tests::flatten_pasture(&mut rules);
    rules
}

/// The farm's woodcutting method renamed `name`, its annual output set to `annual` (the good it makes) and the rules' goods left as given:
/// returns the rules and the index of the new method.
fn farm_with_method(mut rules: Rules, name: &str, annual: &str) -> (Rules, usize) {
    if !rules
        .buildings
        .iter()
        .any(|b| b.id == "farm" && b.methods.iter().any(|m| m.id == "woodcutting"))
    {
        tests::with_farm_wood(&mut rules);
    }
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let source = farm
        .methods
        .iter()
        .position(|m| m.id == "woodcutting")
        .unwrap();
    let mut method = farm.methods[source].clone();
    method.id = name.to_owned();
    method.annual_output = BTreeMap::from([(annual.to_owned(), 3000)]);
    method.score_share_pm = BTreeMap::from([(annual.to_owned(), 1000)]);
    method.made_by = BTreeMap::from([(annual.to_owned(), method.jobs[0].id.clone())]);
    method.byproducts = BTreeMap::new();
    // A tools need large enough to be seen in whole loads.
    method.gear_annual_milli.insert("tools".to_owned(), 200_000);
    farm.methods.push(method);
    let index = farm.methods.len() - 1;
    (rules, index)
}
/// A synthetic method makes two tool-class goods, peat and hemp, in the same season.
fn rules_with_two_tools_goods() -> (Rules, usize) {
    let (mut rules, method) = farm_with_method(shipped(), "both", "peat");
    let supplied = 1000;
    let peat = rules.goods.iter_mut().find(|g| g.id == "peat").unwrap();
    peat.tags.push("tools".to_owned());
    peat.supplies.insert("tools".to_owned(), supplied);
    let good = rules.goods.iter_mut().find(|g| g.id == "hemp").unwrap();
    good.tags.push("tools".to_owned());
    good.supplies.insert("tools".to_owned(), supplied);
    let season = rules.seasons["hardwood"].clone();
    rules.seasons.insert("hemp".to_owned(), season.clone());
    rules.seasons.insert("peat".to_owned(), season);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let both = &mut farm.methods[method];
    both.annual_output.insert("hemp".to_owned(), 3000);
    both.score_share_pm = BTreeMap::from([("peat".to_owned(), 500), ("hemp".to_owned(), 500)]);
    both.made_by
        .insert("hemp".to_owned(), both.jobs[0].id.clone());
    (rules, method)
}

/// The order of the draw (CK-498 review 2): a level meets its tools need from its own tools goods in the rules' good order, each up to
/// its nominal output, the need falling by what each supplies; what it draws is returned per level and good.
#[test]
fn a_level_draws_its_tools_goods_in_good_order_each_up_to_its_nominal_output() {
    use ck_sim::exact_ratio::ExactRatio;
    let (rules, method) = rules_with_two_tools_goods();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let goods = tools_goods(&rules, &farm.methods[method]);
    let (first, second) = (goods[0], goods[1]);
    assert!(first < second);
    let mut state = tests::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    let eff = |good: usize| {
        ExactRatio::new(
            rules.goods[good].category_supplied("tools", 1).into(),
            1000.into(),
        )
    };
    let milli = |n: i64| ExactRatio::from_signed(i128::from(n), 1000);
    let mut nominal = vec![vec![milli(0); rules.goods.len()]];
    nominal[0][first] = milli(2000);
    nominal[0][second] = milli(3000);
    let draw = |need: ExactRatio| {
        let mut needs = vec![upkeep::Need {
            level: 0,
            class: "tools".to_owned(),
            amount: need,
        }];
        let used = upkeep::forestry_own_wood(&rules, farm, building, &nominal, &mut needs).unwrap();
        (used, needs.remove(0).amount)
    };
    // Less than the first good's output: only the first is drawn.
    let (used, left) = draw(&eff(first) * milli(1500));
    assert_eq!(used[0][first], milli(1500));
    assert_eq!(used[0][second], milli(0));
    assert_eq!(left, milli(0));
    // More: the first in full, then the second for the rest.
    let need = &eff(first) * milli(2000) + &eff(second) * milli(1000);
    let (used, left) = draw(need);
    assert_eq!(used[0][first], milli(2000));
    assert_eq!(used[0][second], milli(1000));
    assert_eq!(left, milli(0));
    // Far more: both in full, and the rest of the need stands.
    let (used, left) = draw(&eff(first) * ExactRatio::from(100));
    assert_eq!(used[0][first], milli(2000));
    assert_eq!(used[0][second], milli(3000));
    assert_eq!(
        left,
        &eff(first) * ExactRatio::from(100)
            - &eff(first) * milli(2000)
            - &eff(second) * milli(3000)
    );
}
