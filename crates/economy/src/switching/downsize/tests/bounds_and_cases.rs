//! Tests for natural decline, upper bounds, filed 15-unit farm, wright, and butchering cases.

use super::*;

#[test]
fn a_natural_decline_is_one_purchase_split_by_the_lower_record_number() {
    // Two equal herding levels, 50 cows declining by 20 per mille: one head lost a year, a head at 1,001. One purchase of
    // 1,001 splits 501 and 500, the lower record number taking the extra milli.
    let (mut rules, mut place, farm) = farm(0, false, 2);
    crate::fixtures::without_byproducts(&mut rules);
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 0;
    rules.herd_species[cattle].deaths_pm_year = 20;
    rules
        .grazing
        .entry("pasture".into())
        .or_default()
        .insert("cattle".into(), 1000);
    let at = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|item| item.id == "cattle_herding")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels = vec![
        0;
        rules
            .buildings
            .iter()
            .find(|kind| kind.id == "farm")
            .unwrap()
            .methods
            .len()
    ];
    building.method_levels[at] = 2;
    crate::tests::sync_levels(&rules, building);
    for record in &mut building.level_records {
        record.ground = Some("pasture".into());
    }
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 50;
    for entry in &mut building.employment {
        entry.jobs.insert("peasant_labour".into(), 50);
    }
    let prices = priced(&rules, &[("cattle", 1001)]);
    let figures = figures_full(&rules, &place, farm, &prices, &ample(&rules));
    let head = good_at(&rules, "cattle");
    assert_eq!(
        by_number(&figures, 0).used[&head],
        R::new(1.into(), 2.into())
    );
    assert_eq!(
        by_number(&figures, 1).used[&head],
        R::new(1.into(), 2.into())
    );
    assert_eq!(by_number(&figures, 0).earnings, BigInt::from(-501));
    assert_eq!(by_number(&figures, 1).earnings, BigInt::from(-500));
    // An exact loss of 0.98 milli (49 cows, a head at 1) rounds once to 1, not to 0 twice.
    place.buildings[farm].herds[cattle] = 49;
    let prices = priced(&rules, &[("cattle", 1)]);
    let figures = figures_full(&rules, &place, farm, &prices, &ample(&rules));
    assert_eq!(by_number(&figures, 0).earnings, BigInt::from(-1));
    assert_eq!(by_number(&figures, 1).earnings, BigInt::from(0));
}

#[test]
fn records_reordered_in_the_vector_keep_every_figure() {
    // The salt-boiler farm with two cheese levels: swapping them in the vector, numbers unchanged, moves no milli. The lower
    // record number carries the extra one either way.
    let (rules, mut place, farm) = cow_farm(&["salt_boiling"], 2);
    let prices = salt_priced(&rules, &[], 1000);
    let mut want = ample(&rules);
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("salt", 1) > 0 {
            want.goods[index] = Fraction::integer(0);
        }
    }
    let before = figures_full(&rules, &place, farm, &prices, &want);
    assert_eq!(by_number(&before, 2).earnings, BigInt::from(-114_063));
    assert_eq!(by_number(&before, 3).earnings, BigInt::from(-114_062));
    place.buildings[farm].level_records.swap(2, 3);
    let after = figures_full(&rules, &place, farm, &prices, &want);
    for number in 0..5 {
        assert_eq!(
            by_number(&after, number).earnings,
            by_number(&before, number).earnings
        );
    }
}

#[test]
fn a_class_alternative_has_no_home_support_and_leaves_its_milk_in_surplus() {
    // A cheese level whose first recipe is direct (honey, none at home) and whose second needs the milk class the farm makes:
    // the class alternative has home quantity 0, so all 365 days go to the first recipe, which buys its honey, and the
    // farm's 3,000 milk stays in surplus and is sold.
    let (mut rules, place, farm) = cow_farm(&[], 1);
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let mead = def
        .methods
        .iter()
        .find(|item| item.id == "mead_making")
        .unwrap()
        .recipes[0]
        .clone();
    let churn = def
        .methods
        .iter()
        .find(|item| item.id == "butter_making")
        .unwrap()
        .recipes[0]
        .clone();
    let cheese = def
        .methods
        .iter_mut()
        .find(|item| item.id == "cheese_making")
        .unwrap();
    let mut direct = mead;
    direct.work_milli = 100;
    direct.outputs_milli = BTreeMap::from([("cow_cheese".into(), 1000)]);
    cheese.recipes = vec![direct, churn];
    let prices = priced(
        &rules,
        &[("cow_milk", 2000), ("honey", 10), ("cow_cheese", 1000)],
    );
    let figures = figures_full(&rules, &place, farm, &prices, &ample(&rules));
    let (milk, honey, cow_cheese) = (
        good_at(&rules, "cow_milk"),
        good_at(&rules, "honey"),
        good_at(&rules, "cow_cheese"),
    );
    let milking = by_number(&figures, 1);
    let cheese = by_number(&figures, 2);
    assert_eq!(milking.made[&milk], whole(3000));
    assert!(!milking.used.contains_key(&milk));
    assert_eq!(milking.earnings, BigInt::from(6_000_000));
    // 3,650 batches of the first recipe, three honey each, bought; nothing of the class recipe.
    assert_eq!(cheese.made[&cow_cheese], whole(3650));
    assert_eq!(cheese.used[&honey], whole(10_950));
    assert!(!cheese.used.contains_key(&milk));
}

#[test]
fn the_short_work_case_gives_each_species_milk_and_the_cheese_levels_use_of_it() {
    // 50 ewes join the 25 cows: heads need 870 days against 730, so each works 73/87 of its heads: 73,000/29 cow milk and
    // 14,600/29 sheep milk. Cheese takes both at home, then its leftover work buys cow milk: 18,250/29.
    let (rules, mut place, farm) = cow_farm(&["sheep_herding"], 1);
    let ewes = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "sheep")
        .unwrap();
    place.buildings[farm].herds[ewes] = 50;
    let last = place.buildings[farm].level_records.len() - 1;
    place.buildings[farm].level_records[last].ground = Some("pasture".into());
    let figures = figures_full(
        &rules,
        &place,
        farm,
        &vec![0; rules.goods.len()],
        &ample(&rules),
    );
    let (cow, sheep) = (good_at(&rules, "cow_milk"), good_at(&rules, "sheep_milk"));
    // Records follow the method order: cattle 0, sheep herding 1, milking 2, cheese 3.
    let milking = by_number(&figures, 2);
    assert_eq!(milking.made[&cow], R::new(73_000.into(), 29.into()));
    assert_eq!(milking.made[&sheep], R::new(14_600.into(), 29.into()));
    let cheese = by_number(&figures, 3);
    assert_eq!(cheese.used[&sheep], R::new(14_600.into(), 29.into()));
    assert_eq!(
        cheese.used[&cow],
        R::new(73_000.into(), 29.into()) + R::new(18_250.into(), 29.into())
    );
}

#[test]
fn two_purchases_beside_a_sale_of_the_same_worth_net_to_zero() {
    let rules = crate::fixtures::shipped();
    let (cow, sheep, _) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 1001;
    prices[sheep] = 1001;
    let mut made = flows(3);
    let mut used = flows(3);
    made[2].insert(sheep, R::from_integer(1.into()));
    used[0].insert(cow, R::new(1.into(), 2.into()));
    used[1].insert(cow, R::new(1.into(), 2.into()));
    let (credit, debit) = settle_values(
        &rules,
        &prices,
        &ample(&rules),
        &made,
        &[],
        &used,
        &ident(3),
    );
    assert_eq!(
        (debit[0].clone(), debit[1].clone()),
        (BigInt::from(501), BigInt::from(500))
    );
    assert_eq!(credit[2], BigInt::from(1001));
    let net = credit.iter().fold(BigInt::from(0), |sum, item| sum + item)
        - debit.iter().fold(BigInt::from(0), |sum, item| sum + item);
    assert_eq!(net, BigInt::from(0));
}

#[test]
fn each_user_gets_its_own_physical_draw_not_a_sorted_pair() {
    let rules = crate::fixtures::shipped();
    let (cow, sheep, _) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 10;
    prices[sheep] = 2;
    for order in [false, true] {
        let mut needs = vec![
            vec![need(17, &[("sheep_milk", 1700)], Vec::new())],
            vec![need(17, &[], Vec::new())],
        ];
        if order {
            needs.reverse();
        }
        let mut made = flows(2);
        let mut used = flows(2);
        pick_class_needs(&rules, &prices, &needs, &mut made, &mut used);
        // The butter level (its map) draws 10 gallons, the churn 17, whichever position each holds.
        let (butter, churn) = if order { (1, 0) } else { (0, 1) };
        assert_eq!(used[butter][&sheep], whole(10));
        assert_eq!(used[churn][&sheep], whole(17));
    }
}

/// The upper value `H` of a state (CK-541 §3.0): every positive remainder at full price, every shortfall at full price, the
/// class inputs free; `most` is the most of each good the state can make and `direct` its unavoidable use.
fn upper(prices: &[u64], most: &[(usize, R)], direct: &[(usize, R)], upkeep: i64) -> BigInt {
    let mut total = BigInt::from(-upkeep);
    for (good, price) in prices.iter().enumerate() {
        let made = most
            .iter()
            .filter(|(g, _)| *g == good)
            .fold(zero(), |sum, (_, q)| sum + q);
        let used = direct
            .iter()
            .filter(|(g, _)| *g == good)
            .fold(zero(), |sum, (_, q)| sum + q);
        let price = R::from_integer((*price).into());
        if made > used {
            total += round_half_away(&(&price * (made - &used)));
        } else if used > made {
            total -= round_half_away(&(&price * (used - &made)));
        }
    }
    total
}

/// What a building of a few levels nets by these flows.
fn net_of(
    rules: &Rules,
    prices: &[u64],
    wants: &Wanted,
    made: &[BTreeMap<usize, R>],
    used: &[BTreeMap<usize, R>],
) -> BigInt {
    let (credit, debit) = settle_values(rules, prices, wants, made, &[], used, &ident(made.len()));
    net(&credit, &debit)
}

#[test]
fn the_stated_error_has_the_filed_figures_and_a_bound_that_holds() {
    let rules = crate::fixtures::shipped();
    let (cow, sheep, buttermilk) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 10;
    prices[sheep] = 2;
    // Fixed pick that loses: no wants for the home cow milk. The rule: -10. The best plan (one uses the home milk, the other
    // buys sheep): -2, so the rule loses 8. H = +10, H - E = 20.
    let mut unwanted = ample(&rules);
    unwanted.goods[cow] = Fraction::integer(0);
    let mut made = flows(3);
    made[0].insert(cow, whole(1));
    let mut used = flows(3);
    let needs = vec![
        Vec::new(),
        vec![need(1, &[], Vec::new())],
        vec![need(1, &[], Vec::new())],
    ];
    pick_class_needs(&rules, &prices, &needs, &mut made, &mut used);
    let rule = net_of(&rules, &prices, &unwanted, &made, &used);
    assert_eq!(rule, BigInt::from(-10));
    let mut best_used = flows(3);
    best_used[1].insert(cow, whole(1));
    best_used[2].insert(sheep, whole(1));
    let mut best_made = flows(3);
    best_made[0].insert(cow, whole(1));
    let best = net_of(&rules, &prices, &unwanted, &best_made, &best_used);
    assert_eq!(best, BigInt::from(-2));
    let bound = upper(&prices, &[(cow, whole(1))], &[], 0);
    assert_eq!(bound, BigInt::from(10));
    assert_eq!(bound.clone() - &rule, BigInt::from(20));
    assert!(best.clone() - &rule <= bound.clone() - &rule);
    // Zero price gap: one cow milk (10) and one sheep milk (2) made; the snapshot wants one sheep milk and no cow milk; one
    // class user needs a unit and the upkeep is 1. The rule picks sheep: E = -1; using the cow milk and selling the sheep gives
    // +1, so it loses 2 while the gap is 0. H = 10 + 2 - 1 = 11 and H - E = 12. With no candidate the building plans a downsize.
    let mut wants_sheep = ample(&rules);
    wants_sheep.goods[cow] = Fraction::integer(0);
    wants_sheep.goods[sheep] = Fraction::integer(1);
    let mut made = flows(2);
    made[0].insert(cow, whole(1));
    made[0].insert(sheep, whole(1));
    let mut used = flows(2);
    let needs = vec![Vec::new(), vec![need(1, &[], Vec::new())]];
    pick_class_needs(&rules, &prices, &needs, &mut made, &mut used);
    let rule = net_of(&rules, &prices, &wants_sheep, &made, &used) - BigInt::from(1);
    assert_eq!(rule, BigInt::from(-1));
    let mut better = flows(2);
    better[1].insert(cow, whole(1));
    assert_eq!(
        net_of(
            &rules,
            &prices,
            &wants_sheep,
            &made_without_picks(&made, &used),
            &better
        ) - BigInt::from(1),
        BigInt::from(1)
    );
    let bound = upper(&prices, &[(cow, whole(1)), (sheep, whole(1))], &[], 1);
    assert_eq!(bound, BigInt::from(11));
    assert_eq!(bound - &rule, BigInt::from(12));
    assert!(plans_downsize(&rule, None));
    // By-products: a butter level (sheep milk quality 1.7) needing 17 effective units, sheep 10, cow 6, buttermilk 5. The rule
    // (sheep: 10 gallons, 8 buttermilk) nets -60; cow (17 gallons, 13.6 buttermilk) nets -34, so it loses 26. H takes the
    // class input free and the most buttermilk, 13.6 worth 68: H - E = 128.
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 6;
    prices[sheep] = 10;
    prices[buttermilk] = 5;
    let milk_cow = R::new(4.into(), 5.into());
    let mut made = flows(1);
    let mut used = flows(1);
    let churned = need(
        17,
        &[("sheep_milk", 1700)],
        vec![(buttermilk, milk_cow.clone())],
    );
    pick_class_needs(&rules, &prices, &[vec![churned]], &mut made, &mut used);
    let rule = net_of(&rules, &prices, &ample(&rules), &made, &used);
    assert_eq!(rule, BigInt::from(-60));
    let mut cow_made = flows(1);
    cow_made[0].insert(buttermilk, whole(17) * milk_cow);
    let mut cow_used = flows(1);
    cow_used[0].insert(cow, whole(17));
    assert_eq!(
        net_of(&rules, &prices, &ample(&rules), &cow_made, &cow_used),
        BigInt::from(-34)
    );
    let bound = upper(
        &prices,
        &[(buttermilk, R::new(68.into(), 5.into()))],
        &[],
        0,
    );
    assert_eq!(bound, BigInt::from(68));
    assert_eq!(bound - &rule, BigInt::from(128));
}

/// The made flows before the picks added their by-products: for the zero-gap case the picks add none, so they are the same.
fn made_without_picks(
    made: &[BTreeMap<usize, R>],
    _used: &[BTreeMap<usize, R>],
) -> Vec<BTreeMap<usize, R>> {
    made.to_vec()
}

#[test]
fn the_filed_fifteen_unit_farm_decides_from_its_own_earnings() {
    // §5, the downsizing fixture: a 15-unit farm of one 5-unit mixed-farming level, six working beekeepers, one paused
    // beekeeper and 3 unused units. Only the oats earn here, so the farm's earnings rise with their price: below some price it
    // loses and is downsized (the 3 unused units, the paused level, then a working one); from the price where its earnings
    // reach nothing it is not, and the unused units stay.
    let (mut rules, place, farm) = farm(7, true, 15);
    crate::fixtures::without_byproducts(&mut rules);
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    for method in &mut def.methods {
        method.gear_annual_milli.clear();
        for output in method.annual_output.values_mut() {
            *output = 0;
        }
    }
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 800)]);
    let oats = good_at(&rules, "oats");
    let base = prices(&rules);
    let want = ample(&rules);
    let total = |price: u64| {
        let mut prices = base.clone();
        prices[oats] = price;
        let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let frame = framed(&rules, &place, &prices, &want, &quality, &[1000, 1000]);
        let building = &place.buildings[farm];
        earnings(&frame, building, &building.herds).unwrap()
    };
    let low = total(1);
    assert!(low.total.is_neg());
    assert!(plans_downsize(&low.total, None));
    let building = &place.buildings[farm];
    let def = crate::staffed_production::definition(&rules, building).unwrap();
    let order = removal_order(def, building, &low.figures);
    // 15 units, 12 used: 3 unused, then the paused level (record 7), then one working beekeeper.
    assert_eq!(order.len(), 2);
    assert_eq!(order[0], 7);
    // The smallest price at which the farm no longer loses.
    let mut price = 1_u64;
    while total(price).total.is_neg() {
        price += price / 4 + 1;
    }
    let mut below = price - 1;
    while below > 0 && !total(below).total.is_neg() {
        below -= 1;
    }
    let at = total(below + 1);
    assert!(!at.total.is_neg());
    assert!(!plans_downsize(&at.total, None));
    assert!(plans_downsize(&total(below).total, None) || below == 0);
    // The unused units still owe their upkeep: dropping them from the building lowers what it owes.
    assert!(at.upkeep.is_pos());
}

#[test]
fn a_full_wright_whose_forecast_loses_plans_no_downsize_without_a_record() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    let wright = crate::swap_tests::add_building(&rules, &mut place, "wright", 1);
    place.buildings[wright].method_levels = vec![1];
    crate::tests::sync_levels(&rules, &mut place.buildings[wright]);
    place.buildings[wright].units = 5;
    place.buildings[wright].condition.value = 90_000;
    place.buildings[wright]
        .wage_offers
        .insert("wrights".into(), 0);
    let land = crate::LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        ..Default::default()
    };
    let timber = good_at(&rules, "hewn_timber_hard");
    let decide = |roundwood: u64, hewn: u64| {
        let mut prices = vec![0_u64; rules.goods.len()];
        for (index, good) in rules.goods.iter().enumerate() {
            prices[index] = if good.category_supplied("roundwood", 1) > 0 {
                roundwood
            } else {
                // Everything the upkeep needs keeps a plain price.
                1000
            };
        }
        prices[timber] = hewn;
        let mut context = crate::switching::PlaceLookContext::new(
            &rules,
            &place,
            &land,
            &BTreeMap::new(),
            12,
            Some(768),
            &prices,
            None,
        )
        .unwrap();
        context.base.goods = vec![Fraction::integer(10_u128.pow(15)); rules.goods.len()];
        let standing = Standing::new(
            &rules,
            &place,
            &context.base,
            wright,
            12,
            &context.quality,
            &prices,
        );
        let mut looked = place.clone();
        looked.month_opening_prices_milli = prices;
        for month in 10..=12 {
            for day in 1..=crate::days_in_month(768, month).unwrap() {
                let date = Date {
                    year: 768,
                    month,
                    day,
                    hour: 12,
                };
                crate::switching::plan_place_switches(
                    &rules,
                    &mut looked,
                    &land,
                    date,
                    0,
                    None,
                    &crate::contracts::ContractBook::default(),
                )
                .unwrap();
            }
        }
        (
            standing.unwrap().loses(),
            looked.buildings[wright].planned_move.is_some(),
        )
    };
    // CK-655: the yearly figure no longer decides for a workshop. Dear wood and cheap timber lose, but it has no year behind it.
    assert_eq!(decide(1000, 1), (true, false));
    assert_eq!(decide(0, 1_000_000), (false, false));
}

#[test]
fn butchering_takes_only_the_natural_increase_never_a_fixed_by_product_of_the_animal() {
    // The review's fixture: births equal deaths (no natural increase), 25 cows, and a level whose fixed by-product is 20
    // cattle. The butchering level butchers nothing; the by-product stays an ordinary made good, valued per good.
    let (mut rules, mut place, farm) = cow_farm(&["butchering", "beekeeping"], 0);
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 100;
    rules.herd_species[cattle].deaths_pm_year = 100;
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let bees = def
        .methods
        .iter_mut()
        .find(|item| item.id == "beekeeping")
        .unwrap();
    bees.annual_output.clear();
    bees.made_by.clear();
    bees.byproducts = BTreeMap::from([("cattle".into(), 20)]);
    let head = good_at(&rules, "cattle");
    let meat = good_at(&rules, "beef");
    place.buildings[farm].level_records[0].ground = Some("pasture".into());
    let prices = priced(&rules, &[("cattle", 1000), ("beef", 5)]);
    let figures = figures_full(&rules, &place, farm, &prices, &ample(&rules));
    // Records follow the method order: cattle herding 0, butchering, beekeeping.
    let butchering = figures
        .iter()
        .find(|item| item.made.contains_key(&meat) || item.used.contains_key(&head));
    assert!(butchering.is_none(), "{butchering:?}");
    let bees = figures
        .iter()
        .find(|item| item.made.get(&head).is_some_and(Signs::is_pos))
        .unwrap();
    // The fixed by-product is sold as the ordinary good it is: its whole worth is the level's figure.
    assert_eq!(
        bees.earnings,
        round_half_away(&(bees.made[&head].clone() * R::from_integer(1000.into())))
    );
}

#[test]
fn a_cutter_is_credited_for_all_he_cuts_and_the_others_share_the_rest() {
    // Two units are cut and three are made in another way, each worth 10 (CK-783).
    let rules = crate::fixtures::shipped();
    let pork = good_at(&rules, "pork");
    let prices = priced(&rules, &[("pork", 10)]);
    let mut made = flows(3);
    made[0].insert(pork, whole(2));
    made[1].insert(pork, whole(3));
    let mut cut = flows(3);
    cut[0].insert(pork, whole(2));
    let figures = |cut: &[BTreeMap<usize, R>], orders, own: i64| {
        let mut want = ample(&rules);
        want.goods[pork] = Fraction::integer(orders);
        let mut used = flows(3);
        used[2].insert(pork, whole(own));
        let (credit, debit) = settle_values(&rules, &prices, &want, &made, cut, &used, &ident(3));
        assert_eq!(debit, [0, 0, 10 * own].map(BigInt::from));
        assert_eq!(credit[2], BigInt::from(0));
        [credit[0].clone(), credit[1].clone()]
    };
    let whole_money = |figures: [i64; 2]| figures.map(BigInt::from);
    for (orders, expected) in [(0, [20, 0]), (4, [20, 20]), (8, [20, 30])] {
        assert_eq!(figures(&cut, orders, 0), whole_money(expected), "{orders}");
    }
    // What the building uses comes off the cutting, and the orders take the rest.
    assert_eq!(figures(&cut, 0, 1), whole_money([20, 0]));
    assert_eq!(figures(&cut, 2, 2), whole_money([20, 20]));
    assert_eq!(figures(&cut, 0, 4), whole_money([20, 20]));
    // Without cutting the two makers share by what they make, as before.
    assert_eq!(figures(&[], 0, 0), whole_money([0, 0]));
    assert_eq!(figures(&[], 5, 0), whole_money([20, 30]));
}
