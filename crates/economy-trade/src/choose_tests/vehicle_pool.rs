//! Vehicle input pool and brute-force feasibility oracle.

use super::*;

#[test]
fn the_vehicles_a_plan_lacks_are_makeable_only_from_one_shared_pool() {
    use crate::choose::look_search::Available;
    let rules = fixtures::shipped();
    let kind = |id: &str| rules.vehicles.iter().find(|v| v.id == id).unwrap();
    let (hand_cart, currach, ox_cart) = (kind("hand_cart"), kind("currach"), kind("ox_cart"));
    let pool = |wood: u128, hides: u128, cattle: u64| {
        let mut goods = vec![0_u128; rules.goods.len()];
        goods[good(&rules, "hardwood")] = wood;
        goods[good(&rules, "hides")] = hides;
        let mut animals = vec![0_u64; rules.herd_species.len()];
        let species = rules
            .herd_species
            .iter()
            .position(|s| s.animal == "cattle")
            .unwrap();
        animals[species] = cattle;
        Available { goods, animals }
    };
    // A hand cart takes 2 hardwood and a currach 4 hardwood and 4 hides: either alone is makeable from 4 wood, both are not.
    let four = pool(4, 4, 0);
    assert!(four.makes_all(&rules, &[hand_cart]) && four.makes_all(&rules, &[currach]));
    assert!(
        !four.makes_all(&rules, &[hand_cart, currach]),
        "the same four wood is not counted twice"
    );
    // With six wood both are.
    assert!(pool(6, 4, 0).makes_all(&rules, &[hand_cart, currach]));
    // A covered wagon takes 6 wood, 8 fabric (a hide or 8 lb of linen supplies it) and a horse; the currach takes its 4 hides by name. With
    // 10 wood, 4 hides, 8 linen and a horse spare both are makeable in either order: the wagon's fabric is the linen, not a hide.
    let wagon = kind("covered_wagon");
    let mut goods = vec![0_u128; rules.goods.len()];
    goods[good(&rules, "hardwood")] = 10;
    goods[good(&rules, "hides")] = 4;
    goods[good(&rules, "linen")] = 8;
    let mut animals = vec![0_u64; rules.herd_species.len()];
    animals[rules
        .herd_species
        .iter()
        .position(|s| s.animal == "horses")
        .unwrap()] = 1;
    let flexible = Available { goods, animals };
    assert!(
        flexible.makes_all(&rules, &[wagon, currach]),
        "the wagon first"
    );
    assert!(
        flexible.makes_all(&rules, &[currach, wagon]),
        "the currach first"
    );
    // Where first-fit fails and another substitute is needed: two wagons need 16 fabric. Hides come before linen in the goods' order and each
    // supplies 8, so a first-fit that gives the first wagon a hide and the second the other hide works, but with one hide and 8 linen and
    // a second flexible consumer the search must still find hide plus linen (it tries each substitute first).
    let mut goods = vec![0_u128; rules.goods.len()];
    goods[good(&rules, "hardwood")] = 12;
    goods[good(&rules, "hides")] = 1;
    goods[good(&rules, "linen")] = 8;
    let mut animals = vec![0_u64; rules.herd_species.len()];
    animals[rules
        .herd_species
        .iter()
        .position(|s| s.animal == "horses")
        .unwrap()] = 2;
    let two_wagons = Available { goods, animals };
    assert!(
        two_wagons.makes_all(&rules, &[wagon, wagon]),
        "a hide for one wagon, linen for the other"
    );
    // And it is not made up: with the linen short by a pound the pair is refused.
    let mut short = two_wagons.goods.clone();
    short[good(&rules, "linen")] = 7;
    let short = Available {
        goods: short,
        animals: two_wagons.animals.clone(),
    };
    assert!(!short.makes_all(&rules, &[wagon, wagon]));
    // Greedy quantities fail where one of each substitute per vehicle fits: two vehicles of 9 fabric each from two hides (8 each) and two
    // linen (1 each) take a hide and a linen apiece.
    let mut nine = wagon.clone();
    for input in &mut nine.inputs {
        if input.category.as_deref() == Some("fabric") {
            input.amount = 9;
        }
    }
    let mut goods = vec![0_u128; rules.goods.len()];
    goods[good(&rules, "hardwood")] = 12;
    goods[good(&rules, "hides")] = 2;
    goods[good(&rules, "linen")] = 2;
    let mut animals = vec![0_u64; rules.herd_species.len()];
    animals[rules
        .herd_species
        .iter()
        .position(|s| s.animal == "horses")
        .unwrap()] = 2;
    let nines = Available { goods, animals };
    assert!(
        nines.makes_all(&rules, &[&nine, &nine]),
        "a hide and a linen for each"
    );
    let mut short = nines.goods.clone();
    short[good(&rules, "linen")] = 1;
    let short = Available {
        goods: short,
        animals: nines.animals.clone(),
    };
    assert!(
        !short.makes_all(&rules, &[&nine, &nine]),
        "18 fabric are needed and 17 are there"
    );
    // One head of cattle makes one ox-cart, not two.
    let one = pool(8, 0, 1);
    assert!(one.makes_all(&rules, &[ox_cart]));
    assert!(!one.makes_all(&rules, &[ox_cart, ox_cart]));
}

/// Whether every wanted `(category, per-mille)` can be given some whole units of each good that supplies it, by trying every number of
/// units of every good (no more of a good than the want needs), the pool shrinking as it goes.
fn give(rules: &Rules, wanted: &[(String, u128)], goods: &mut [u128]) -> bool {
    let Some(((category, need), rest)) = wanted.split_first() else {
        return true;
    };
    pick(rules, (category, *need), 0, goods, rest)
}

/// One want's units, choosing the goods from `from` on.
fn pick(
    rules: &Rules,
    (category, need): (&str, u128),
    from: usize,
    goods: &mut [u128],
    rest: &[(String, u128)],
) -> bool {
    if need == 0 {
        return give(rules, rest, goods);
    }
    for index in from..rules.goods.len() {
        let each = rules.goods[index].category_supplied(category, 1);
        if each == 0 {
            continue;
        }
        let most = goods[index].min(need.div_ceil(each));
        for units in 1..=most {
            goods[index] -= units;
            let left = need.saturating_sub(rules.goods[index].category_supplied(category, units));
            let found = pick(rules, (category, left), index + 1, goods, rest);
            goods[index] += units;
            if found {
                return true;
            }
        }
    }
    false
}

/// Whether the kinds could be made from the pool, by brute force and independent of `Available::makes_all`: the named inputs and animals
/// are deducted, then every number of units of every good for every category input is tried (no more of a good than the input needs).
fn oracle(rules: &Rules, goods: &[u128], animals: &[u64], kinds: &[&VehicleKind]) -> bool {
    let (mut goods, mut animals) = (goods.to_vec(), animals.to_vec());
    let mut wanted: Vec<(String, u128)> = Vec::new();
    for kind in kinds {
        for input in &kind.inputs {
            match (&input.category, &input.good) {
                (Some(category), _) => {
                    wanted.push((category.clone(), u128::from(input.amount) * 1000));
                }
                (None, Some(id)) => {
                    let index = rules.goods.iter().position(|g| g.id == *id).unwrap();
                    if goods[index] < u128::from(input.amount) {
                        return false;
                    }
                    goods[index] -= u128::from(input.amount);
                }
                (None, None) => return false,
            }
        }
        for animal in &kind.animals {
            let index = rules
                .herd_species
                .iter()
                .position(|s| s.animal == animal.species)
                .unwrap();
            if animals[index] < animal.count {
                return false;
            }
            animals[index] -= animal.count;
        }
    }
    give(rules, &wanted, &mut goods)
}

#[test]
fn the_joint_check_agrees_with_a_brute_force_oracle_over_a_grid_of_stocks_and_vehicle_sets() {
    use crate::choose::look_search::Available;
    let rules = fixtures::shipped();
    let kind = |id: &str| rules.vehicles.iter().find(|v| v.id == id).unwrap().clone();
    let (wagon, currach, hand_cart, ox_cart) = (
        kind("covered_wagon"),
        kind("currach"),
        kind("hand_cart"),
        kind("ox_cart"),
    );
    // A wagon whose fabric is 9: a hide (8) and a linen (1) make it, as the reviewer's case.
    let mut nine = wagon.clone();
    for input in &mut nine.inputs {
        if input.category.as_deref() == Some("fabric") {
            input.amount = 9;
        }
    }
    let sets: Vec<Vec<&VehicleKind>> = vec![
        vec![&wagon],
        vec![&wagon, &wagon],
        vec![&wagon, &currach],
        vec![&currach, &wagon],
        vec![&nine, &nine],
        vec![&nine, &wagon, &currach],
        vec![&hand_cart, &currach],
        vec![&ox_cart, &ox_cart],
    ];
    let species = |id: &str| {
        rules
            .herd_species
            .iter()
            .position(|s| s.animal == id)
            .unwrap()
    };
    let (mut agree, mut yes, mut no) = (0_u32, 0_u32, 0_u32);
    for hardwood in [0_u128, 6, 10, 12] {
        for hides in [0_u128, 1, 2, 3] {
            for linen in [0_u128, 2, 8, 9] {
                for hemp in [0_u128, 1, 8] {
                    for (horses, cattle) in [(0_u64, 0_u64), (1, 1), (2, 2)] {
                        let mut goods = vec![0_u128; rules.goods.len()];
                        goods[good(&rules, "hardwood")] = hardwood;
                        goods[good(&rules, "hides")] = hides;
                        goods[good(&rules, "linen")] = linen;
                        goods[good(&rules, "hemp")] = hemp;
                        let mut animals = vec![0_u64; rules.herd_species.len()];
                        animals[species("horses")] = horses;
                        animals[species("cattle")] = cattle;
                        let pool = Available {
                            goods: goods.clone(),
                            animals: animals.clone(),
                        };
                        for kinds in &sets {
                            let expected = oracle(&rules, &goods, &animals, kinds);
                            assert_eq!(
                                pool.makes_all(&rules, kinds),
                                expected,
                                "wood {hardwood}, hides {hides}, linen {linen}, hemp {hemp}, horses {horses}, cattle {cattle}, {} vehicles starting {}",
                                kinds.len(),
                                kinds[0].id
                            );
                            agree += 1;
                            if expected {
                                yes += 1;
                            } else {
                                no += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(
        yes > 100 && no > 100,
        "the grid has both answers: {yes} yes, {no} no of {agree}"
    );
}
