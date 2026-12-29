//! Tests for pooled class-need selection, multi-level chains, and residual settlement.

use super::*;

/// A farm of `cheese` cheese-making levels and nothing else, with its owners' own labour and no gear.
fn cheese_farm(cheese: u32) -> (Rules, PlaceState, usize) {
    let (mut rules, mut place, farm) = farm(0, false, cheese);
    crate::fixtures::without_byproducts(&mut rules);
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let at = def
        .methods
        .iter()
        .position(|item| item.id == "cheese_making")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[at] = cheese;
    crate::tests::sync_levels(&rules, building);
    (rules, place, farm)
}

#[test]
fn a_pooled_purchase_is_rounded_once_and_both_parts_add_to_the_whole() {
    // Two cheese levels buy salt only (everything else costs nothing): 7,300 batches of 1/32 a class unit at an odd price.
    let (rules, place, farm) = cheese_farm(2);
    let want = ample(&rules);
    let owners = [1000, 1000];
    let mut prices = vec![0_u64; rules.goods.len()];
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("salt", 1) > 0 {
            prices[index] = 1001;
        }
    }
    let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    let frame = framed(&rules, &place, &prices, &want, &quality, &owners);
    let figures = earnings(&frame, &place.buildings[farm], &[])
        .unwrap()
        .figures;
    let (_, per_unit, _) = class_price(&rules, &prices, "salt", &BTreeMap::new())
        .unwrap()
        .unwrap();
    let bill =
        R::from_integer(7300.into()) * ratio(125, 4) / R::from_integer(1000.into()) * per_unit;
    let whole = round_half_away(&bill);
    // Each level's figure is minus its part; the parts differ by at most a milli and add to the one rounded whole.
    let parts = figures
        .iter()
        .map(|item| -item.earnings.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        parts.iter().fold(BigInt::from(0), |sum, item| sum + item),
        whole
    );
    assert!((parts[0].clone() - &parts[1]) * (parts[0].clone() - &parts[1]) <= BigInt::from(1));
    assert!(!bill.is_integer(), "the whole is a rounding of a fraction");
}

#[test]
fn equal_ranked_recipes_use_data_order_for_the_home_and_the_purchase() {
    // One cheese level, every cheese worthless so the two recipes tie: the first in data order (cow milk) takes the work
    // and buys cow milk at 1,000, not the dearer sheep milk at 3,000, whatever the order of their names.
    let (rules, place, farm) = cheese_farm(1);
    let want = ample(&rules);
    let owners = [1000, 1000];
    let prices = priced(&rules, &[("cow_milk", 1000), ("sheep_milk", 3000)]);
    let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    let frame = framed(&rules, &place, &prices, &want, &quality, &owners);
    let figures = earnings(&frame, &place.buildings[farm], &[])
        .unwrap()
        .figures;
    // 365 days of one place at a tenth of a day a batch is 3,650 units of milk.
    assert_eq!(figures[0].earnings, BigInt::from(-3_650_000));
}

fn figures_of(
    rules: &Rules,
    place: &PlaceState,
    farm: usize,
    prices: &[u64],
    want: &Wanted,
) -> Vec<BigInt> {
    let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    let frame = framed(rules, place, prices, want, &quality, &[1000, 1000]);
    let building = &place.buildings[farm];
    earnings(&frame, building, &building.herds)
        .unwrap()
        .figures
        .iter()
        .map(|item| item.earnings.clone())
        .collect()
}

#[test]
fn the_cow_farm_with_distinct_prices_gives_the_filed_figures() {
    // §5: milking works all 25 cows in 720 of 730 days and makes 3,000 milk; cheese uses it on 3,000 batches, buys 650 more
    // batches of milk (V_P 1,300,000) and 114.0625 salt (V_P 114,063), and sells 3,650 cheese (V_S 36,500,000).
    let (rules, place, farm) = cow_farm(&[], 1);
    let prices = salt_priced(
        &rules,
        &[
            ("cow_milk", 2000),
            ("sheep_milk", 3000),
            ("cow_cheese", 10_000),
            ("sheep_cheese", 12_000),
        ],
        1000,
    );
    let figures = figures_of(&rules, &place, farm, &prices, &ample(&rules));
    assert_eq!(figures[0], BigInt::from(0));
    assert_eq!(figures[1], BigInt::from(6_000_000));
    assert_eq!(figures[2], BigInt::from(29_085_937));
}

#[test]
fn short_work_splits_the_budget_by_the_work_each_species_needs() {
    // A sheep herd of 50 ewes joins the 25 cows: the heads need 720 + 150 = 870 days against 730, so each species works
    // 73/87 of its heads. Only the milks have a price.
    let (rules, mut place, farm) = cow_farm(&["sheep_herding"], 1);
    let ewes = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "sheep")
        .unwrap();
    place.buildings[farm].herds[ewes] = 50;
    // The sheep-herding level is the last record: ground it on pasture.
    let last = place.buildings[farm].level_records.len() - 1;
    place.buildings[farm].level_records[last].ground = Some("pasture".into());
    let prices = priced(&rules, &[("cow_milk", 1000), ("sheep_milk", 7000)]);
    let want = ample(&rules);
    let figures = figures_of(&rules, &place, farm, &prices, &want);
    let cows = R::new(BigInt::from(3000 * 73), BigInt::from(87)) * R::from_integer(1000.into());
    let milk = R::new(BigInt::from(600 * 73), BigInt::from(87)) * R::from_integer(7000.into());
    let milking = round_half_away(&cows) + round_half_away(&milk);
    // Cheese takes the home milks too, so read the milking level's makers' share before cheese uses: the sum of the milking and
    // cheese levels' figures is what the two milks fetch less nothing bought (the cheese and salt cost 0).
    assert_eq!(figures[1].clone() + &figures[2] + &figures[0], milking);
}

#[test]
fn the_salt_boiler_covers_the_cheese_so_the_chain_sums_to_zero() {
    // Review 4's farm: nothing but salt has a price, and the snapshot wants no salt. The boiler's 14,600 units cover the
    // cheese's 114.0625, so nothing is bought and the four levels sum to 0 before upkeep (r4 showed -93,750).
    let (rules, place, farm) = cow_farm(&["salt_boiling"], 1);
    let prices = salt_priced(&rules, &[], 1000);
    let mut want = ample(&rules);
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("salt", 1) > 0 {
            want.goods[index] = Fraction::integer(0);
        }
    }
    let figures = figures_of(&rules, &place, farm, &prices, &want);
    assert_eq!(figures.len(), 4);
    assert_eq!(
        figures.iter().fold(BigInt::from(0), |sum, item| sum + item),
        BigInt::from(0)
    );
    // The boiler is credited what the cheese is debited, at the same 1,000 milli.
    assert!(figures[3].is_pos());
    assert_eq!(figures[3].clone() + &figures[2], BigInt::from(0));
}

#[test]
fn two_cheese_levels_on_one_boiler_sum_to_zero() {
    // Each cheese level uses 114.0625 salt: I = 228.125, V_I = 228,125 goes to the boiler and the cheese debits are
    // 114,063 and 114,062.
    let (rules, place, farm) = cow_farm(&["salt_boiling"], 2);
    let prices = salt_priced(&rules, &[], 1000);
    let mut want = ample(&rules);
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("salt", 1) > 0 {
            want.goods[index] = Fraction::integer(0);
        }
    }
    let figures = figures_of(&rules, &place, farm, &prices, &want);
    assert_eq!(
        figures.iter().fold(BigInt::from(0), |sum, item| sum + item),
        BigInt::from(0)
    );
    let boiler = figures.last().unwrap();
    assert_eq!(*boiler, BigInt::from(228_125));
    let mut cheese = [figures[2].clone(), figures[3].clone()];
    cheese.sort();
    assert_eq!(cheese, [BigInt::from(-114_063), BigInt::from(-114_062)]);
}

#[test]
fn a_churn_shares_only_the_work_the_heads_leave() {
    // Milking works 25 cows in 720 of its 730 days; the churn recipe added to the milking method gets the 10 left: 125
    // batches at 0.08 a day, not 730 days' worth.
    let (mut rules, place, farm) = cow_farm(&[], 0);
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let churn = def
        .methods
        .iter()
        .find(|item| item.id == "butter_making")
        .unwrap()
        .recipes[0]
        .clone();
    def.methods
        .iter_mut()
        .find(|item| item.id == "milking")
        .unwrap()
        .recipes
        .push(churn);
    let prices = priced(&rules, &[("butter", 1000)]);
    let figures = figures_of(&rules, &place, farm, &prices, &ample(&rules));
    // 125 batches of a butter each, sold at 1,000 milli.
    assert_eq!(figures[1], BigInt::from(125_000));
}

#[test]
fn goods_recipes_over_the_remainder_are_scaled_by_one_common_factor() {
    // A level with two alternative goods recipes, a day and ten days a batch, equal home quantities of each main input and
    // 365 days: the supported work is 11 times the home quantity, so both counts scale by the same factor and the work used
    // is the 365 days. Each recipe then makes 365/11 batches.
    let (mut rules, mut place, farm) = cow_farm(&["mead_making"], 1);
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    // A single-recipe level makes the two home milks, 7,300 of each (the mead recipe's work, outputs changed).
    let maker = def
        .methods
        .iter_mut()
        .find(|method| method.id == "mead_making")
        .unwrap();
    maker.recipes[0].outputs_milli =
        BTreeMap::from([("cow_milk".into(), 1000), ("sheep_milk".into(), 1000)]);
    let cheese = def
        .methods
        .iter_mut()
        .find(|item| item.id == "cheese_making")
        .unwrap();
    cheese.recipes[0].work_milli = 1000;
    cheese.recipes[1].work_milli = 10_000;
    cheese.recipes[0].extra_inputs.clear();
    cheese.recipes[1].extra_inputs.clear();
    // Only the home level feeds cheese: no cows, so milking works nothing.
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    place.buildings[farm].herds[cattle] = 0;
    let prices = priced(&rules, &[("cow_cheese", 11_000), ("sheep_cheese", 11_000)]);
    let figures = figures_full(&rules, &place, farm, &prices, &ample(&rules));
    // Records follow the method order: cattle, milking, the mead maker, then cheese. Both alternatives make 365/11 batches.
    let cheese = by_number(&figures, 3);
    let batches = R::new(365.into(), 11.into());
    assert_eq!(cheese.made[&good_at(&rules, "cow_cheese")], batches);
    assert_eq!(cheese.made[&good_at(&rules, "sheep_cheese")], batches);
    assert_eq!(cheese.earnings, BigInt::from(730_000));
}

#[test]
fn half_used_and_half_sold_nets_the_rounded_sale() {
    let rules = crate::fixtures::shipped();
    let (cow, _, _) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 1;
    let mut made = flows(2);
    let mut used = flows(2);
    made[0].insert(cow, R::from_integer(1.into()));
    used[1].insert(cow, R::new(1.into(), 2.into()));
    let (credit, debit) = settle_values(
        &rules,
        &prices,
        &ample(&rules),
        &made,
        &[],
        &used,
        &ident(made.len()),
    );
    // V_I = round(0.5) = 1 and V_S = round(0.5) = 1: the maker gets 2, the user pays 1, and the net is the rounded sale.
    assert_eq!(credit[0], BigInt::from(2));
    assert_eq!(debit[1], BigInt::from(1));
}

#[test]
fn two_users_of_a_bought_good_split_its_rounded_bill() {
    let rules = crate::fixtures::shipped();
    let (cow, _, _) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 1001;
    let made = flows(3);
    let mut used = flows(3);
    let half = R::new(1.into(), 2.into());
    used[0].insert(cow, half.clone());
    used[1].insert(cow, half);
    let (_, debit) = settle_values(
        &rules,
        &prices,
        &ample(&rules),
        &made,
        &[],
        &used,
        &ident(made.len()),
    );
    // V_P = round(1,001) = 1,001 split 501 and 500.
    assert_eq!(debit[0].clone() + &debit[1], BigInt::from(1001));
    assert_eq!(debit[0], BigInt::from(501));
    assert_eq!(debit[1], BigInt::from(500));
}

#[test]
fn each_class_user_picks_by_its_own_map_and_draws_its_own_amount() {
    // Two users need 17 effective milk units each with no home milk: the butter level's map gives sheep milk 1.7, the churn's
    // gives 1. Cow 10, sheep 2. Each takes its own cheapest member and draws its own physical amount, in any order.
    let rules = crate::fixtures::shipped();
    let (cow, sheep, _) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 10;
    prices[sheep] = 2;
    let butter = need(17, &[("sheep_milk", 1700)], Vec::new());
    let churn = need(17, &[], Vec::new());
    for order in [[0, 1], [1, 0]] {
        let needs = [vec![butter.clone()], vec![churn.clone()]];
        let mut made = flows(2);
        let mut used = flows(2);
        let ordered = [needs[order[0]].clone(), needs[order[1]].clone()];
        pick_class_needs(&rules, &prices, &ordered, &mut made, &mut used);
        let drawn = |at: usize| used[at].get(&sheep).cloned().unwrap_or_else(zero);
        let (first, second) = (drawn(0), drawn(1));
        let mut got = [first, second];
        got.sort();
        assert_eq!(
            got,
            [R::from_integer(10.into()), R::from_integer(17.into())]
        );
    }
}

#[test]
fn a_direct_use_leaves_no_home_milk_for_the_class_user_who_then_buys_the_cheaper() {
    // One cow milk made; a level needs it directly; another needs one class unit. Cow 10, sheep 2: no surplus remains
    // after the direct use, so the class user picks the cheapest overall and buys 2; the debits are 10 and 2.
    let rules = crate::fixtures::shipped();
    let (cow, sheep, _) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 10;
    prices[sheep] = 2;
    let mut made = flows(3);
    let mut used = flows(3);
    made[0].insert(cow, R::from_integer(1.into()));
    used[1].insert(cow, R::from_integer(1.into()));
    let needs = vec![Vec::new(), Vec::new(), vec![need(1, &[], Vec::new())]];
    pick_class_needs(&rules, &prices, &needs, &mut made, &mut used);
    let (_, debit) = settle_values(
        &rules,
        &prices,
        &ample(&rules),
        &made,
        &[],
        &used,
        &ident(made.len()),
    );
    assert_eq!(debit[1], BigInt::from(10));
    assert_eq!(debit[2], BigInt::from(2));
}

#[test]
fn a_fixed_pick_that_loses_is_the_stated_one_sided_error() {
    // Two users each need 1 class unit; the building makes one cow milk (10); sheep is 2; the snapshot wants no cow milk.
    // Cow milk is the only home member in surplus, so both pick it: 1 used at home, 1 bought at 10, nothing sells: -10.
    let rules = crate::fixtures::shipped();
    let (cow, sheep, _) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 10;
    prices[sheep] = 2;
    let mut want = ample(&rules);
    want.goods[cow] = Fraction::integer(0);
    let mut made = flows(3);
    let mut used = flows(3);
    made[0].insert(cow, R::from_integer(1.into()));
    let needs = vec![
        Vec::new(),
        vec![need(1, &[], Vec::new())],
        vec![need(1, &[], Vec::new())],
    ];
    pick_class_needs(&rules, &prices, &needs, &mut made, &mut used);
    let (credit, debit) = settle_values(
        &rules,
        &prices,
        &want,
        &made,
        &[],
        &used,
        &ident(made.len()),
    );
    let net = credit.iter().fold(BigInt::from(0), |sum, item| sum + item)
        - debit.iter().fold(BigInt::from(0), |sum, item| sum + item);
    assert_eq!(net, BigInt::from(-10));
}

#[test]
fn a_zero_price_gap_still_follows_the_cheapest_member() {
    // One class user needs 1 milk unit; one cow milk (10) and one sheep milk (2) are made; the snapshot wants 1 sheep milk and
    // no cow milk. The rule picks sheep (cheapest per class unit), leaving the unwanted cow milk: the net is 0, so with an
    // upkeep of 1 the building earns -1 (using the cow milk and selling the sheep would give +1).
    let rules = crate::fixtures::shipped();
    let (cow, sheep, _) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 10;
    prices[sheep] = 2;
    let mut want = ample(&rules);
    want.goods[cow] = Fraction::integer(0);
    want.goods[sheep] = Fraction::integer(1);
    let mut made = flows(2);
    let mut used = flows(2);
    made[0].insert(cow, R::from_integer(1.into()));
    made[0].insert(sheep, R::from_integer(1.into()));
    let needs = vec![Vec::new(), vec![need(1, &[], Vec::new())]];
    pick_class_needs(&rules, &prices, &needs, &mut made, &mut used);
    assert_eq!(used[1].get(&sheep), Some(&R::from_integer(1.into())));
    assert!(!used[1].contains_key(&cow));
    let (credit, debit) = settle_values(
        &rules,
        &prices,
        &want,
        &made,
        &[],
        &used,
        &ident(made.len()),
    );
    let net = credit.iter().fold(BigInt::from(0), |sum, item| sum + item)
        - debit.iter().fold(BigInt::from(0), |sum, item| sum + item);
    assert_eq!(net, BigInt::from(0));
}

#[test]
fn a_by_product_follows_the_physical_draw_of_its_own_map() {
    // A butter level (sheep milk quality 1.7) needs 17 effective milk units with no home milk; sheep 10, cow 6, buttermilk 5,
    // ample wants. Sheep costs 100/17 an effective unit, below cow's 6, so it draws 10 gallons (100) and makes 8 buttermilk
    // worth 40: net -60.
    let rules = crate::fixtures::shipped();
    let (cow, sheep, buttermilk) = milks(&rules);
    let mut prices = vec![0_u64; rules.goods.len()];
    prices[cow] = 6;
    prices[sheep] = 10;
    prices[buttermilk] = 5;
    let mut made = flows(1);
    let mut used = flows(1);
    let butter = need(
        17,
        &[("sheep_milk", 1700)],
        vec![(buttermilk, R::new(4.into(), 5.into()))],
    );
    pick_class_needs(&rules, &prices, &[vec![butter]], &mut made, &mut used);
    assert_eq!(used[0].get(&sheep), Some(&R::from_integer(10.into())));
    let (credit, debit) = settle_values(
        &rules,
        &prices,
        &ample(&rules),
        &made,
        &[],
        &used,
        &ident(made.len()),
    );
    assert_eq!(credit[0].clone() - debit[0].clone(), BigInt::from(-60));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness builds the single-method farm, its land and the price search together."
)]
fn the_live_opening_is_valued_on_the_snapshot_of_fixed_place_wants() {
    // §5, the demand snapshot, live: a single-method farm of one mature level (560 oats a year) with room for one more, the
    // place wanting 700 oats, nothing else made. The real look builds the opening; the snapshot, the standing earnings and the
    // opening's earnings are asserted against the fixed wants, so a snapshot that counts the farm's own output as place
    // supply (wants of 140, not 700) fails here.
    let (mut rules, mut place, farm) = farm(0, false, 10);
    crate::fixtures::without_byproducts(&mut rules);
    let def = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    def.methods.retain(|item| item.id == "mixed_farming");
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 800)]);
    def.methods[0].gear_annual_milli.clear();
    rules.fertility_reference_pm = 1000;
    let building = &mut place.buildings[farm];
    building.method_levels = vec![1];
    crate::tests::sync_levels(&rules, building);
    building.units = 10;
    building.herds = vec![0; rules.herd_species.len()];
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    building.herd_product_carries = vec![0; rules.goods.len()];
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let land = crate::LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        ..Default::default()
    };
    let base = prices(&rules);
    let mut found = false;
    let mut price = 1_u64;
    while price < 10_u64.pow(9) && !found {
        let mut prices = base.clone();
        prices[oats] = price;
        let mut place = place.clone();
        place.month_opening_prices_milli.clone_from(&prices);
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
        // The place's wants for oats are fixed at 700, whatever the farm makes.
        context.base.goods[oats] = Fraction::integer(700);
        let standing = Standing::new(
            &rules,
            &place,
            &context.base,
            farm,
            12,
            &context.quality,
            &prices,
        )
        .unwrap();
        assert_eq!(
            as_rational(&standing.want_of(oats)),
            R::from_integer(700.into())
        );
        if standing.loses() {
            context.collect_after = true;
            let look = crate::switching::look_in_year_with_context(
                &rules,
                &place,
                &land,
                farm,
                12,
                Some(768),
                &prices,
                &BTreeMap::new(),
                0,
                Some(&context),
            )
            .unwrap();
            let frame = Frame {
                rules: &rules,
                place: &place,
                prices: &prices,
                want: &standing.want,
                month: 12,
                quality: &context.quality,
                owners: &standing.owners,
                salting: None,
            };
            let opened = look
                .after
                .iter()
                .map(|after| {
                    earnings(&frame, &after.building, &after.heads)
                        .unwrap()
                        .total
                })
                .max();
            if let Some(opened) = opened
                && opened.is_pos()
            {
                // E < 0 < E* on one snapshot: 560 sold standing, 700 (the cap) with the second level, 140 more.
                assert_eq!(
                    opened - &standing.earned.total,
                    BigInt::from(140) * BigInt::from(price)
                );
                let plan = standing
                    .plan(&rules, &place, farm, &context.quality, &prices, &look.after)
                    .unwrap();
                assert!(
                    plan.is_none(),
                    "the opening saves the building from a downsize"
                );
                found = true;
            }
        }
        price += price / 8 + 1;
    }
    assert!(found, "a price exists where only the look's opening pays");
}

/// Two farm levels that salt meat with their owners' hands, in a place that wants so many pounds beside theirs (CK-835).
#[test]
fn salters_earn_by_what_the_place_wants_and_cost_their_hands_without_it() {
    let (mut rules, mut place, farm) = farm(0, false, 2);
    crate::fixtures::without_byproducts(&mut rules);
    let def = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = def.unwrap().methods.iter();
    let salting = methods.position(crate::salting::salts).unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    building.method_levels[salting] = 2;
    crate::tests::sync_levels(&rules, building);
    let salted = crate::salting::good(&rules).unwrap();
    let want = ample(&rules);
    let prices = priced(&rules, &[(crate::salting::GOOD, 1000)]);
    let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
    // Two owners hold half of the farm each, or strangers work in it for pay.
    let year = |room: Option<u64>, owners: &[u64]| {
        let room = room.map(R::from);
        let mut frame = framed(&rules, &place, &prices, &want, &quality, owners);
        frame.salting = room.as_ref();
        let year = earnings(&frame, &place.buildings[farm], &[]).unwrap();
        let made = year.figures.iter().map(|level| {
            let made = level.made.get(&salted).cloned();
            made.unwrap_or_else(zero)
        });
        (made.collect::<Vec<_>>(), year.total)
    };
    let own = [1000, 1000];
    let level = 365 * 50;
    let (all, best) = year(None, &own);
    assert_eq!(all, [R::from(level), R::from(level)]);
    // The first level takes what there is room for, and the second what is left.
    for (room, made) in [
        (2 * level, [level, level]),
        (level + 100, [level, 100]),
        (100, [100, 0]),
        (0, [0, 0]),
    ] {
        let (all, total) = year(Some(room), &own);
        assert_eq!(all, made.map(R::from), "{room}");
        let lost = 2 * level - made[0] - made[1];
        assert_eq!(&best - total, BigInt::from(lost * 1000), "{room}");
    }
    // Hands that are paid cost as much without work, so the farm loses by them.
    let (_, paid) = year(Some(0), &[0, 0]);
    let (_, unpaid) = year(Some(0), &own);
    assert!(paid < unpaid && paid < BigInt::from(0));
}
