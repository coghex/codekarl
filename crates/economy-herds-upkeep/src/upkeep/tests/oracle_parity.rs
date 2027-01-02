//! Oracle parity, fallback, validation-order, and forestry own-wood tests.

use super::*;
use crate::tools_goods;

fn oracle_forestry_own_wood(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    nominal: &[Vec<ExactRatio>],
    needs: &mut [Need],
) -> Result<Vec<Vec<ExactRatio>>, DataError> {
    let zero = ExactRatio::ZERO;
    if nominal.len() != building.level_records.len()
        || nominal.iter().any(|goods| goods.len() != rules.goods.len())
    {
        return Err(missing_data(
            "upkeep.forestry".into(),
            "level dimensions differ",
        ));
    }
    let mut used = vec![vec![zero.clone(); rules.goods.len()]; nominal.len()];
    if nominal.iter().flatten().all(|amount| amount == &zero) {
        return Ok(used);
    }
    for need in needs.iter_mut().filter(|need| need.class == "tools") {
        let record = building
            .level_records
            .get(need.level)
            .ok_or_else(|| missing_data("upkeep.forestry".into(), "unknown level"))?;
        let method = definition
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("upkeep.forestry".into(), "unknown method"))?;
        if record.paused {
            continue;
        }
        for tools_good in tools_goods(rules, method) {
            if need.amount == zero {
                break;
            }
            let effective = ExactRatio::new(
                rules.goods[tools_good].category_supplied("tools", 1).into(),
                1000.into(),
            );
            let left = &nominal[need.level][tools_good] - &used[need.level][tools_good];
            let stock_milli = (left * BigInt::from(1000)).to_integer();
            let required_milli = (&need.amount / &effective * BigInt::from(1000))
                .ceil()
                .to_integer();
            let taken = ExactRatio::new(
                stock_milli.min(required_milli).max(BigInt::from(0)),
                1000.into(),
            );
            need.amount = (need.amount.clone() - &taken * &effective).max(zero.clone());
            used[need.level][tools_good] += taken;
        }
    }
    Ok(used)
}

#[test]
fn forestry_own_wood_and_factors_after_own_wood_match_oracle() {
    let mut rules = crate::fixtures::shipped();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let brush = crate::fixtures::good(&rules, "brushwood");
    if !rules.goods[wood].tags.iter().any(|tag| tag == "tools") {
        rules.goods[wood].tags.push("tools".into());
    }
    if !rules.goods[brush].tags.iter().any(|tag| tag == "tools") {
        rules.goods[brush].tags.push("tools".into());
    }
    rules.goods[wood].supplies.insert("tools".into(), 1700);
    rules.goods[brush].supplies.insert("tools".into(), 1300);
    let mut place = crate::fixtures::place(&rules, 1);
    let camp = crate::swap_tests::add_building(&rules, &mut place, "lumber_camp", 1);
    let mut def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "lumber_camp")
        .unwrap()
        .clone();
    let method = def
        .methods
        .iter()
        .position(|method| method.id == "woodcutting")
        .unwrap();
    def.methods[method]
        .annual_output
        .insert("brushwood".into(), 3000);
    let building = &mut place.buildings[camp];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    let building = building.clone();
    let eligible = tools_goods(&rules, &def.methods[method]);
    assert!(
        eligible.len() >= 2,
        "expected multiple eligible tools goods"
    );
    let first_good = eligible[0];
    let second_good = eligible[1];

    // All-zero nominal output takes the shortcut identically.
    let zero_nominal = vec![vec![q(0, 1); rules.goods.len()]; building.level_records.len()];
    let mut n1 = vec![Need {
        level: 0,
        class: "tools".into(),
        amount: q(1, 2),
    }];
    let mut n2 = n1.clone();
    assert_eq!(
        forestry_own_wood(&rules, &def, &building, &zero_nominal, &mut n1).unwrap(),
        oracle_forestry_own_wood(&rules, &def, &building, &zero_nominal, &mut n2).unwrap()
    );
    assert_eq!(n1[0].amount, n2[0].amount);

    // Multi-good eligible output order, ceiling of physical milli-units, partial exhaustion
    // spilling from first_good into second_good, non-micro fallback, and >u128 fallback.
    let mut nominal = vec![vec![q(0, 1); rules.goods.len()]; building.level_records.len()];
    nominal[0][first_good] = q(3, 2000); // 1.5 milli -> floor 1 milli (partially satisfies need 0)
    nominal[0][second_good] = q(7, 3); // non-milli nominal output (satisfies remainder & later needs)
    let orig = vec![
        Need {
            level: 0,
            class: "tools".into(),
            amount: q(3, 1000), // spans first_good and spills into second_good with ceiling
        },
        Need {
            level: 0,
            class: "tools".into(),
            amount: q(1, 7), // non-micro fallback
        },
        Need {
            level: 0,
            class: "tools".into(),
            amount: ExactRatio::new(BigInt::from(u128::MAX) * 2, BigInt::from(1000)), // >u128 fallback
        },
    ];
    let mut rem1 = orig.clone();
    let mut rem2 = orig.clone();
    let u1 = forestry_own_wood(&rules, &def, &building, &nominal, &mut rem1).unwrap();
    let u2 = oracle_forestry_own_wood(&rules, &def, &building, &nominal, &mut rem2).unwrap();
    assert_eq!(u1, u2);
    for (a, b) in rem1.iter().zip(&rem2) {
        assert_eq!(a.amount, b.amount);
    }

    // factors_after_own_wood parity for both micro and fallback needs.
    let allocs = vec![
        Allocation {
            drawn: vec![q(0, 1); rules.goods.len()],
            opened: vec![0; rules.goods.len()],
            supplied: q(0, 1),
            factor: q(1, 1),
        };
        orig.len()
    ];
    let f_fast =
        factors_after_own_wood(building.level_records.len(), &orig, &rem1, &allocs).unwrap();
    let mut f_ref = vec![q(1, 1); building.level_records.len()];
    for ((n, r), a) in orig.iter().zip(&rem2).zip(&allocs) {
        if n.amount > q(0, 1) {
            let sup = &n.amount - &r.amount + &a.supplied;
            let fac = (sup / &n.amount).max(q(4, 5));
            let fac = ExactRatio::new((fac * BigInt::from(1000)).to_integer(), 1000.into());
            f_ref[n.level] = f_ref[n.level].clone().min(fac);
        }
    }
    assert_eq!(f_fast, f_ref);
}
