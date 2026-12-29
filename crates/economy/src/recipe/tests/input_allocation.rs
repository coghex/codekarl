//! Recipe work allocation, inputs, and authored seasons.

use super::*;

fn q(n: i64, d: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(n), i128::from(d))
}

#[test]
fn different_pooled_recipes_fill_the_first_level_before_the_second() {
    let mut allocation = OutputAttribution::new(1, 2, None);
    allocation.remaining[0] = vec![(0, q(1, 1)), (1, q(1, 1))];
    let empty = BTreeMap::new();
    let first = BTreeMap::from([("cow_cheese".into(), q(1000, 1))]);
    allocation.assign(0, &q(1, 2), &empty, &first).unwrap();
    let both = BTreeMap::from([
        ("cow_cheese".into(), q(1000, 1)),
        ("sheep_cheese".into(), q(3000, 1)),
    ]);
    allocation.assign(0, &q(3, 2), &first, &both).unwrap();
    assert_eq!(allocation.outputs[0]["cow_cheese"], q(1, 1));
    assert_eq!(allocation.outputs[0]["sheep_cheese"], q(1, 1));
    assert_eq!(allocation.outputs[1]["sheep_cheese"], q(2, 1));
}

#[test]
fn class_draw_uses_quality_and_then_the_next_member() {
    let rules = Rules::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
    )
    .unwrap();
    let index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let cow = index("cow_milk");
    let sheep = index("sheep_milk");
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut stock = vec![q(0, 1); rules.goods.len()];
    stock[cow] = q(2, 1);
    stock[sheep] = q(1, 1);
    let quality = BTreeMap::from([("sheep_milk".to_owned(), 1700)]);
    let drawn = draw_class(&rules, &prices, &mut stock, "milk", &quality, &q(5, 2)).unwrap();
    assert_eq!(drawn[sheep], q(1, 1));
    assert_eq!(drawn[cow], q(4, 5));
    assert_eq!(stock[cow], q(6, 5));
    assert_eq!(stock[sheep], q(0, 1));
}

#[test]
fn pooled_butter_settlement_opens_salt_once_and_keeps_the_remainder() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let method = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .find(|method| method.id == "butter_making")
        .unwrap()
        .clone();
    let building = &mut state.places[0].buildings[0];
    let cow = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let salt = rules
        .goods
        .iter()
        .position(|good| good.id == "sea_salt")
        .unwrap();
    building.stock[cow] = 300;
    building.stock[salt] = 8;
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut made = BTreeMap::new();
    let mut opened = vec![0; rules.goods.len()];
    let mut capacity = q(30, 1);
    settle_batch_method(
        &rules,
        &method,
        0,
        building,
        6,
        &prices,
        &mut capacity,
        &mut made,
        &mut opened,
        None,
        None,
        &mut vec![zero(); rules.herd_species.len()],
        None,
        &mut vec![0; rules.herd_species.len()],
        &vec![None; rules.herd_species.len()],
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!((opened[cow], opened[salt]), (300, 8));
    assert_eq!(building.recipe_state.pantry_milli["sea_salt"], 500);
    assert_eq!(made["butter"], q(120_000, 1));
    assert_eq!(made["buttermilk"], q(240_000, 1));
    assert_eq!(capacity, q(102, 5));
}

#[test]
fn a_butter_level_can_store_its_year_of_salt_and_draw_it_in_winter() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let definition = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method_index = definition
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let method = &definition.methods[method_index];
    let cow = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let salt = rules
        .goods
        .iter()
        .position(|good| good.id == "sea_salt")
        .unwrap();
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    let targets =
        crate::supply::annual_targets(&rules, definition, building, 769, &prices).unwrap();
    let target = targets.iter().find(|purpose| matches!(&purpose.input, crate::supply::Input::Class { id, .. } if id == "salt")).unwrap();
    assert_eq!(target.target, q(365, 1) * q(25, 32));
    let year_stock = u64::try_from(target.target.ceil().to_integer()).unwrap();
    assert_eq!(year_stock, 286);
    let cap = crate::building_good_cap(&rules, building, salt).unwrap();
    assert!(cap >= year_stock);
    building.stock.fill(0);
    assert_eq!(
        crate::room_by_cap_and_volume(
            &rules,
            &building.stock,
            salt,
            cap,
            crate::store_capacity_ml(&rules, building).unwrap(),
            None,
            60
        )
        .unwrap(),
        60
    );
    building.stock[salt] = 60;
    for month in [11, 12] {
        building.stock[cow] = 300;
        let mut made = BTreeMap::new();
        let mut opened = vec![0; rules.goods.len()];
        let mut capacity = q(30, 1);
        settle_batch_method(
            &rules,
            method,
            0,
            building,
            month,
            &prices,
            &mut capacity,
            &mut made,
            &mut opened,
            None,
            None,
            &mut vec![zero(); rules.herd_species.len()],
            None,
            &mut vec![0; rules.herd_species.len()],
            &vec![None; rules.herd_species.len()],
            None,
            None,
            None,
        )
        .unwrap();
        assert_eq!(made["butter"], q(120_000, 1));
    }
    assert_eq!(
        building.stock[salt] * 1000
            + building
                .recipe_state
                .pantry_milli
                .get("sea_salt")
                .copied()
                .unwrap_or(0),
        45_000
    );
}

#[test]
fn salt_boiling_runs_only_during_the_authored_season() {
    let mut rules = Rules::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
    )
    .unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let method = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .find(|method| method.id == "salt_boiling")
        .unwrap()
        .clone();
    let wood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let building = &mut state.places[0].buildings[0];
    building.stock.fill(0);
    building.stock[wood] = 1;
    let mut made = BTreeMap::new();
    let mut opened = vec![0; rules.goods.len()];
    let mut capacity = q(100, 1);
    settle_batch_method(
        &rules,
        &method,
        0,
        building,
        1,
        &prices,
        &mut capacity,
        &mut made,
        &mut opened,
        None,
        None,
        &mut vec![zero(); rules.herd_species.len()],
        None,
        &mut vec![0; rules.herd_species.len()],
        &vec![None; rules.herd_species.len()],
        None,
        None,
        None,
    )
    .unwrap();
    assert!(made.is_empty());
    assert_eq!(opened[wood], 0);
    settle_batch_method(
        &rules,
        &method,
        0,
        building,
        6,
        &prices,
        &mut capacity,
        &mut made,
        &mut opened,
        None,
        None,
        &mut vec![zero(); rules.herd_species.len()],
        None,
        &mut vec![0; rules.herd_species.len()],
        &vec![None; rules.herd_species.len()],
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(made["sea_salt"], q(2_000_000, 127));
    assert_eq!(opened[wood], 1);
}

#[test]
fn saved_fraction_requires_a_reduced_proper_value() {
    let (whole, fraction) = split_fraction(&q(10, 3)).unwrap();
    assert_eq!(whole, 3);
    assert_eq!(fraction_value(fraction.as_ref()).unwrap(), q(1, 3));
    for (numerator, denominator) in [
        (vec![], vec![1]),
        (vec![1], vec![]),
        (vec![2], vec![2]),
        (vec![2], vec![4]),
        (vec![1, 0], vec![2]),
    ] {
        assert!(
            fraction_value(Some(&RecipeFraction {
                numerator,
                denominator
            }))
            .is_err()
        );
    }
}

#[test]
fn ranks_by_value_per_day_and_passes_unused_work_to_the_next() {
    let recipes = [
        Candidate {
            input: None,
            limit: q(25, 1),
            work_per_unit: q(12, 5),
            output_value: q(936, 1),
        },
        Candidate {
            input: None,
            limit: q(20, 1),
            work_per_unit: q(3, 4),
            output_value: q(360, 1),
        },
    ];
    let used = allocate(q(60, 1), &recipes, &mut []).unwrap();
    assert_eq!(used, vec![q(75, 4), q(20, 1)]);
    let mut reversed = recipes;
    reversed[0].output_value = q(1200, 1);
    let used = allocate(q(60, 1), &reversed, &mut []).unwrap();
    assert_eq!(used, vec![q(25, 1), q(0, 1)]);
}

#[test]
fn shared_input_is_spent_once_and_ties_keep_data_order() {
    let recipe = Candidate {
        input: Some(0),
        limit: q(1, 1),
        work_per_unit: q(1, 1),
        output_value: q(10, 1),
    };
    let mut inputs = vec![q(1, 1)];
    let used = allocate(q(2, 1), &[recipe.clone(), recipe], &mut inputs).unwrap();
    assert_eq!(used, vec![q(1, 1), q(0, 1)]);
    assert_eq!(inputs, vec![q(0, 1)]);
}

#[test]
fn newly_opened_input_is_debited_across_records_and_sunk_work_is_free() {
    let batch = ValuedWork {
        total_work: q(2, 1),
        worked: q(2, 1),
        output_value: q(150, 1),
        input_value: q(100, 1),
    };
    assert_eq!(
        attribute_level_values(&[q(1, 1), q(1, 1)], std::slice::from_ref(&batch)).unwrap(),
        vec![q(25, 1), q(25, 1)]
    );
    let partial = ValuedWork {
        worked: q(1, 1),
        ..batch
    };
    assert_eq!(
        attribute_level_values(&[q(1, 1), q(1, 1)], &[partial]).unwrap(),
        vec![q(-25, 1), q(0, 1)]
    );
    let sunk = ValuedWork {
        total_work: q(1, 1),
        worked: q(1, 1),
        output_value: q(75, 1),
        input_value: q(0, 1),
    };
    assert_eq!(
        attribute_level_values(&[q(1, 1)], &[sunk]).unwrap(),
        vec![q(75, 1)]
    );
    let one_head = ValuedWork {
        total_work: q(2, 1),
        worked: q(2, 1),
        output_value: q(115, 1),
        input_value: q(100, 1),
    };
    assert_eq!(
        attribute_level_values(&[q(60, 1), q(60, 1)], &[one_head]).unwrap(),
        vec![q(15, 1), q(0, 1)]
    );
}
