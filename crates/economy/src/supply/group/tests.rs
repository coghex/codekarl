//! CK-576 (opening stocks, slice 1): the grouped planner takes three or more disjoint requirements.
//!
//! Both cases use the shipped rules. One `fish_curing` batch needs 1 effective unit of `fresh_fish` (a `white_fish` supplies
//! 37/100), 1/4 of `salt` (a `sea_salt` supplies 1) and 5/1000 of `fuel` (a `hardwood` supplies 1).

use super::*;
use crate::Method;

fn q(numerator: i128, denominator: i128) -> ExactRatio {
    ExactRatio::from_signed(numerator, denominator)
}

fn curing(rules: &Rules) -> &Method {
    rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .find(|method| method.id == "fish_curing")
        .unwrap()
}

fn base_prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}

/// A balance of zero but for the named goods, in thousandths of a unit.
fn held(rules: &Rules, goods: &[(&str, i128)]) -> Vec<ExactRatio> {
    let mut balance = vec![ExactRatio::ZERO; rules.goods.len()];
    for (id, milli) in goods {
        balance[crate::fixtures::good(rules, id)] = q(*milli, 1000);
    }
    balance
}

#[test]
fn three_disjoint_requirements_are_limited_by_the_scarcest() {
    let rules = crate::fixtures::shipped();
    let prices = base_prices(&rules);
    let method = curing(&rules);
    let requirements = recipe_batch::requirements(&rules, method, &method.recipes[0]).unwrap();
    assert_eq!(requirements.len(), 3);
    let all = vec![true; requirements.len()];
    let batches = |balance: &[ExactRatio], maximum: ExactRatio| {
        complete_batches(&rules, &prices, balance, &requirements, &all, &maximum).unwrap()
    };

    let enough = held(
        &rules,
        &[("white_fish", 3000), ("sea_salt", 1000), ("hardwood", 5)],
    );
    // The three limits are 111/100 (fish), 4 (salt) and 1 (fuel).
    assert_eq!(batches(&enough, q(100, 1)), q(1, 1));
    assert_eq!(batches(&enough, q(1, 2)), q(1, 2));
    let short_fuel = held(
        &rules,
        &[("white_fish", 3000), ("sea_salt", 1000), ("hardwood", 2)],
    );
    assert_eq!(batches(&short_fuel, q(100, 1)), q(2, 5));
    let no_salt = held(&rules, &[("white_fish", 3000), ("hardwood", 5)]);
    assert_eq!(batches(&no_salt, q(100, 1)), q(0, 1));

    // Two of three requirements asking the same fuel class share every member: refused whatever is held.
    let shared = [
        requirements[2].clone(),
        requirements[1].clone(),
        requirements[2].clone(),
    ];
    for balance in [&enough, &no_salt] {
        let error = complete_batches(
            &rules,
            &prices,
            balance,
            &shared,
            &[true, true, true],
            &q(100, 1),
        )
        .unwrap_err();
        assert_eq!(error.entry, "supply.group");
        assert_eq!(error.problem, "three or more requirements share a good");
    }
    let error = complete_batches(&rules, &prices, &enough, &[], &[], &q(100, 1)).unwrap_err();
    assert_eq!(error.problem, "unsupported requirements");
}
