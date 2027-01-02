//! Dairy inputs, spoilage, butter production and milk accounting tests.

use super::*;

#[test]
fn dairy_and_salt_goods_carry_their_authored_nutrients_and_classes() {
    let rules = shipped_rules();
    for (id, kcal, protein, nutrients, price, limit, class) in [
        (
            "butter",
            3250,
            4,
            [0, 3100, 0, 10, 7, 110],
            250,
            10_000,
            "dairy",
        ),
        (
            "buttermilk",
            1850,
            150,
            [47, 700, 1, 230, 0, 5400],
            20,
            10_000,
            "dairy",
        ),
        (
            "cow_cheese",
            1800,
            113,
            [0, 1180, 3, 135, 3, 3180],
            90,
            20_000,
            "dairy",
        ),
        (
            "sheep_cheese",
            1750,
            118,
            [0, 900, 3, 135, 2, 4800],
            130,
            20_000,
            "dairy",
        ),
        ("sea_salt", 0, 0, [0, 0, 0, 450, 0, 0], 15, 20_000, "salt"),
    ] {
        let good = rules.goods.iter().find(|good| good.id == id).unwrap();
        assert_eq!((good.kcal, good.protein_g), (kcal, protein));
        assert_eq!(
            [
                good.vitamin_c_mg,
                good.vitamin_a_ug,
                good.iron_mg,
                good.iodine_ug,
                good.vitamin_d_ug,
                good.calcium_mg
            ],
            nutrients
        );
        assert_eq!((good.base_price, good.pop_limit_milli), (price, limit));
        assert_eq!(good.category_supplied(class, 1), 1000);
        assert_eq!(good.category, class);
        assert_eq!(good.learn_pm, 50);
        assert!(
            rules.culture_goods["isles"]
                .known
                .iter()
                .any(|known| known == id)
        );
    }
}

#[test]
fn butter_uses_pooled_production_path_for_milk_salt_and_byproduct() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cow = good_at(&rules, "cow_milk");
    let salt = good_at(&rules, "sea_salt");
    let butter = good_at(&rules, "butter");
    let buttermilk = good_at(&rules, "buttermilk");
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method] = 1;
    building.stock.fill(0);
    building.stock[cow] = 300;
    building.stock[salt] = 8;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 1);
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = vec![ExactRatio::ONE];
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let mut nominal = vec![BTreeMap::new(); building.level_records.len()];
    recipe::settle_all_exact_with_nominal(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        30,
        1000,
        6,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
        Some(&mut nominal),
        None,
        None,
    )
    .unwrap();
    assert_eq!((output[butter], output[buttermilk]), (0, 0));
    assert_eq!(nominal[0]["butter"], ExactRatio::from(120));
    assert_eq!(nominal[0]["buttermilk"], ExactRatio::from(240));
    let reduced = upkeep::reduce_outputs(&nominal, &[ExactRatio::ONE]).unwrap();
    for (id, milli) in reduced {
        recipe::credit_output(&rules, building, &mut output, &id, milli).unwrap();
    }
    assert_eq!((output[butter], output[buttermilk]), (120, 240));
    assert_eq!((opened[cow], opened[salt]), (300, 8));
    assert_eq!(building.recipe_state.pantry_milli["sea_salt"], 500);
}

#[test]
fn constrained_butter_pool_fills_levels_in_record_order() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cow = good_at(&rules, "cow_milk");
    let salt = good_at(&rules, "sea_salt");
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    let mut second = building.level_records[0].clone();
    second.number = 1;
    building.level_records.push(second);
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method] = 2;
    building.stock.fill(0);
    building.stock[cow] = 50;
    building.stock[salt] = 2;
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = vec![ExactRatio::from(2)];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let mut nominal = vec![BTreeMap::new(); 2];
    recipe::settle_all_exact_with_nominal(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        1,
        1000,
        6,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
        Some(&mut nominal),
        None,
        None,
    )
    .unwrap();
    assert_eq!(nominal[0]["butter"], ExactRatio::from_signed(25, 2));
    assert_eq!(nominal[1]["butter"], ExactRatio::from_signed(15, 2));
    assert_eq!(nominal[0]["buttermilk"], ExactRatio::from(25));
    assert_eq!(nominal[1]["buttermilk"], ExactRatio::from(15));
}
