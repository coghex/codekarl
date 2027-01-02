//! CK-834: two homes seeing one short lot keep identical pre-bid wishes regardless of preparation
//! order, make no second search after losing the sale, and preserve CK-799's controls.

use super::*;
use crate::budget::Destination;
use crate::culture_goods::CultureGood;
use crate::fixtures::{place, rules};
use crate::food_energy::FULL_STORE;
use crate::market::repair_orders::{Floors, Purse, extra_demand, repair_orders, tool_orders};
use crate::swap::PlaceMarketSnapshot;
use crate::swap_tests::{account, capacity, own, storehouse};
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, target};
use ck_economy_consumption::fixtures::{spare, want};

fn ck834_buyer(rules: &mut Rules, status_pm: u16, hungry: bool) -> PlaceState {
    let oats = good(rules, "oats");
    let mut p = place(rules, 1);
    crate::swap_tests::small(&mut p, 5);
    p.pops[PEASANT].consumption.status_pm = status_pm;
    p.pops[PEASANT].stock.fill(0);
    settle_the_rest(rules, &mut p, &[]);
    crate::fixtures::set_price(rules, &mut p, "oats", 10);
    if hungry {
        for (g, item) in rules.goods.iter().enumerate() {
            if item.kcal > 0 {
                p.pops[PEASANT].stock[g] = 0;
            }
        }
        p.pops[PEASANT].stock[oats] = (5_u64 * 12_000).div_ceil(rules.goods[oats].kcal);
    } else {
        p.pops[PEASANT].stock[oats] = (240_u64 * 12_000).div_ceil(rules.goods[oats].kcal);
        spare(rules, &mut p, PEASANT, "oats", 500);
    }
    p.pops[PEASANT].consumption.nutrients.units[0] = FULL_STORE / 2;
    capacity(rules, &mut p, PEASANT, 1_000_000_000);
    p
}

fn ck834_seller(rules: &mut Rules) -> PlaceState {
    let mut p = place(rules, 1);
    crate::swap_tests::small(&mut p, 100);
    p.pops[PEASANT].stock.fill(0);
    settle_the_rest(rules, &mut p, &[]);
    crate::fixtures::set_price(rules, &mut p, "oats", 10);
    spare(rules, &mut p, PEASANT, "apples", 1);
    spare(rules, &mut p, PEASANT, "cow_cheese", 20);
    want(rules, &mut p, PEASANT, "oats", 500);
    capacity(rules, &mut p, PEASANT, 1_000_000_000);
    p
}

fn ck834_check_controls(
    rules: &mut Rules,
    culture: &[CultureGood],
    present: &[bool],
    hungry: bool,
    with_taste: bool,
    lat: Option<i32>,
) {
    let apples = good(rules, "apples");
    let buyer = ck834_buyer(rules, 100, hungry);
    let control_seller = ck834_seller(rules);
    let cultures = BTreeMap::from([(buyer.pops[PEASANT].culture.clone(), culture.to_vec())]);
    let places = vec![buyer, control_seller];
    let days = places
        .iter()
        .map(|p| {
            let taste = with_taste.then_some(TasteSnapshot {
                cultures: &cultures,
                present,
                latitude_e4: lat,
            });
            PlaceDay::new_with_locks(
                rules,
                p,
                &p.prices_milli,
                Vec::new(),
                taste.as_ref(),
                PlaceEstateLocks::default(),
                None,
            )
            .unwrap()
        })
        .collect();
    let joined = vec![vec![false, true], vec![true, false]];
    let mut group = GroupMarket::new(rules, 0, &[0, 1], places, days, joined);
    group.share_out_again().unwrap();
    let has_mend = group.days[0].book.funded.as_ref().unwrap()[PEASANT]
        .iter()
        .any(|r| matches!(r.destination, Destination::Mend { .. }));
    assert!(!has_mend);
    group.run().unwrap();
    assert_eq!(group.places[0].pops[PEASANT].stock[apples], 0);
}

type WishRow = (usize, u128, u128, Destination);

fn ck834_run_with_order(
    rules: &Rules,
    culture: &[CultureGood],
    present: &[bool],
    places: Vec<PlaceState>,
    first_high_status: bool,
) -> (Vec<WishRow>, Vec<WishRow>) {
    let apples = good(rules, "apples");
    let joined = vec![vec![true; 3]; 3];
    let cultures = BTreeMap::from([(places[0].pops[PEASANT].culture.clone(), culture.to_vec())]);
    let days = places
        .iter()
        .map(|p| {
            let taste = TasteSnapshot {
                cultures: &cultures,
                present,
                latitude_e4: Some(530_000),
            };
            PlaceDay::new_with_locks(
                rules,
                p,
                &p.prices_milli,
                Vec::new(),
                Some(&taste),
                PlaceEstateLocks::default(),
                None,
            )
            .unwrap()
        })
        .collect();
    let mut group = GroupMarket::new(rules, 0, &[0, 1, 2], places, days, joined);
    group.share_out_again().unwrap();

    let (winner_lp, loser_lp) = if first_high_status { (0, 1) } else { (1, 0) };
    let wishes = |lp: usize| -> Vec<WishRow> {
        group.days[lp].book.funded.as_ref().unwrap()[PEASANT]
            .iter()
            .map(|r| (r.tier, r.units, r.funded, r.destination))
            .collect()
    };
    let winner_wishes = wishes(winner_lp);
    let loser_wishes = wishes(loser_lp);
    assert!(winner_wishes.iter().any(|(_, _, funded, d)| {
        *funded > 0 && matches!(d, Destination::Mend { good, .. } if *good == apples)
    }));
    assert!(loser_wishes.iter().any(|(_, _, funded, d)| {
        *funded > 0 && matches!(d, Destination::Mend { good, .. } if *good == apples)
    }));

    let loser_before = group.places[loser_lp].pops[PEASANT].stock.clone();
    let mut wished_food = vec![0_u128; rules.goods.len()];
    for &(_, _, funded, dest) in &loser_wishes {
        if let Destination::Household(g) | Destination::Mend { good: g, .. } = dest
            && rules.goods[g].kcal > 0
        {
            wished_food[g] += funded;
        }
    }
    group.run().unwrap();
    assert_eq!(group.places[winner_lp].pops[PEASANT].stock[apples], 1);
    assert_eq!(group.places[loser_lp].pops[PEASANT].stock[apples], 0);
    for (g, item) in rules.goods.iter().enumerate() {
        if item.kcal > 0 {
            let bought =
                group.places[loser_lp].pops[PEASANT].stock[g].saturating_sub(loser_before[g]);
            assert!(
                u128::from(bought) <= wished_food[g],
                "loser bought more {} ({bought}) than wished before bidding ({})",
                item.id,
                wished_food[g]
            );
        }
    }
    (winner_wishes, loser_wishes)
}

#[test]
fn ck834_order_independent_prebid_no_retry_after_loss_and_controls() {
    let mut rules = rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].base_price = 10;
    rules.goods[oats].volume_ml = 100;

    let known_good = CultureGood {
        known: true,
        factor_pm: 1000,
        used_year: 0,
        wanted_year: 0,
        arrival: None,
        comparison: None,
        skipped_year: None,
    };
    let culture = vec![known_good; rules.goods.len()];
    let present = vec![true; rules.goods.len()];

    let winner_home = ck834_buyer(&mut rules, 100, false);
    let loser_home = ck834_buyer(&mut rules, 200, false);
    let seller = ck834_seller(&mut rules);

    let (win_a, lose_a) = ck834_run_with_order(
        &rules,
        &culture,
        &present,
        vec![winner_home.clone(), loser_home.clone(), seller.clone()],
        true,
    );
    let (win_b, lose_b) = ck834_run_with_order(
        &rules,
        &culture,
        &present,
        vec![loser_home, winner_home, seller],
        false,
    );
    // Reversing preparation order leaves both homes' wishes identical before bidding.
    assert_eq!(win_a, win_b);
    assert_eq!(lose_a, lose_b);

    // Controls: hungry home, absent culture (`taste = None`), and opening (`latitude_e4 = None`).
    ck834_check_controls(&mut rules, &culture, &present, true, true, Some(530_000));
    ck834_check_controls(&mut rules, &culture, &present, false, false, Some(530_000));
    ck834_check_controls(&mut rules, &culture, &present, false, true, None);
}

fn ck834_section4_rules() -> Rules {
    let mut r = rules();
    let [oats, apples, beam, tool] =
        ["oats", "apples", "hewn_timber_hard", "iron_tools"].map(|id| good(&r, id));
    r.goods[oats].base_price = 10;
    r.goods[oats].volume_ml = 100;
    r.goods[apples].base_price = 200;
    r.goods[beam].base_price = 200;
    r.goods[tool].base_price = 200;
    let farm = r
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = &mut farm.methods[0];
    method.gear_annual_milli.clear();
    for job in &mut method.jobs {
        job.places = 0;
    }
    method.jobs[0].places = 150;
    r
}

fn ck834_taste_data(
    rules: &Rules,
    buyer: &PlaceState,
) -> (BTreeMap<String, Vec<CultureGood>>, Vec<bool>) {
    let known_good = CultureGood {
        known: true,
        factor_pm: 1000,
        used_year: 0,
        wanted_year: 0,
        arrival: None,
        comparison: None,
        skipped_year: None,
    };
    let cultures = BTreeMap::from([(
        buyer.pops[PEASANT].culture.clone(),
        vec![known_good; rules.goods.len()],
    )]);
    (cultures, vec![true; rules.goods.len()])
}

fn ck834_floor_stores(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    food_days: u128,
    opened_food: bool,
) {
    let oats = good(rules, "oats");
    let hardwood = good(rules, "hardwood");
    place.pops[pop].stock.fill(0);
    place.pops[pop].consumption.pantry_kcal.fill(0);
    let mut burn = crate::food_energy::household_burn(rules, place, pop)
        .unwrap()
        .total;
    if burn == 0 {
        burn = crate::food_energy::all_home_burn(rules, place, pop).unwrap();
    }
    let burn = u128::from(burn);
    let fuel_floor = mul_div_floor(
        fuel::fuel_year_target(rules, place, &place.pops[pop]).unwrap(),
        u128::from(rules.fuel_near_pm),
        1000,
    )
    .unwrap();
    let oats_kcal = u128::from(rules.goods[oats].kcal);
    let wood_milli = rules.goods[hardwood].category_supplied("fuel", 1);
    let cloth = crate::clothing::daily_need(&place.pops[pop].cells).unwrap();
    if opened_food {
        place.pops[pop].consumption.pantry_kcal[oats] = u64::try_from(burn * food_days).unwrap();
    } else {
        place.pops[pop].stock[oats] = u64::try_from((burn * food_days) / oats_kcal).unwrap();
        place.pops[pop].consumption.pantry_kcal[oats] =
            u64::try_from((burn * food_days) % oats_kcal).unwrap();
    }
    place.pops[pop].stock[hardwood] = u64::try_from(fuel_floor / wood_milli).unwrap();
    place.pops[pop].consumption.hearth_milli = u64::try_from(fuel_floor % wood_milli).unwrap();
    place.pops[pop].clothing_state.balance_tenths = cloth * 60;
}

fn ck834_section4_place(
    rules: &mut Rules,
    with_lack: bool,
    local_apples: bool,
    orig_mend: Option<usize>,
) -> PlaceState {
    let apples = good(rules, "apples");
    if let Some(veg) = orig_mend {
        let veg_id = rules.goods[veg].id.clone();
        for (name, diet) in &mut rules.diet_profiles {
            if name != "peasant" {
                *diet = BTreeMap::from([
                    ("oats".to_owned(), 600),
                    ("apples".to_owned(), 200),
                    (veg_id.clone(), 200),
                ]);
            }
        }
    }
    let mut p = place(rules, 3);
    p.dh_months = vec![2000; 12];
    for pop in [PEASANT, CLERGY, THIRD] {
        p.pops[pop].stock.fill(0);
    }
    settle_the_rest(rules, &mut p, &[]);
    for pop in [PEASANT, CLERGY, THIRD] {
        capacity(rules, &mut p, pop, 1_000_000_000);
    }
    p.buildings[0].stock.fill(0);
    p.buildings[0].units = 100;
    p.buildings[0].method_levels[0] = 1;
    p.buildings[0].level_records = vec![crate::tests::level(0, 0, Some("pasture"), 13)].into();
    ck834_floor_stores(rules, &mut p, PEASANT, 366, true);
    p.pops[PEASANT].stock[apples] = 10;
    if let Some(veg) = orig_mend {
        let house = storehouse(rules, &mut p);
        account(&mut p, house, PEASANT, veg, 10);
        let veg_id = rules.goods[veg].id.clone();
        let veg_want = target(rules, &p, CLERGY, &veg_id);
        assert!(veg_want > 0);
        want(rules, &mut p, CLERGY, &veg_id, veg_want);
        let apple_want = target(rules, &p, CLERGY, "apples");
        assert!(apple_want > 0);
        want(rules, &mut p, CLERGY, "apples", apple_want);
    }
    if with_lack {
        p.pops[PEASANT].consumption.nutrients.units[0] = FULL_STORE / 2;
    }
    if local_apples {
        spare(rules, &mut p, THIRD, "apples", 1);
    }
    spare(rules, &mut p, CLERGY, "hewn_timber_hard", 5);
    spare(rules, &mut p, CLERGY, "iron_tools", 5);
    p
}

fn ck834_first_veg_mend(rules: &mut Rules) -> usize {
    let probe = ck834_section4_place(rules, true, false, None);
    let (cultures, present) = ck834_taste_data(rules, &probe);
    let taste = TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: Some(530_000),
    };
    let day = PlaceDay::new_with_locks(
        rules,
        &probe,
        &probe.prices_milli,
        Vec::new(),
        Some(&taste),
        PlaceEstateLocks::default(),
        None,
    )
    .unwrap();
    let orig = day.parts.food.home(PEASANT).unwrap().mends[0].good;
    assert_ne!(orig, good(rules, "apples"));
    orig
}

fn ck834_build_section4_places(
    rules: &mut Rules,
    with_lack: bool,
    local_apples: bool,
    with_seller: bool,
    orig_mend: usize,
) -> (
    Vec<PlaceState>,
    BTreeMap<String, Vec<CultureGood>>,
    Vec<bool>,
) {
    let [apples, oats] = ["apples", "oats"].map(|id| good(rules, id));
    let buyer = ck834_section4_place(
        rules,
        with_lack,
        local_apples,
        (!local_apples).then_some(orig_mend),
    );
    let (cultures, mut present) = ck834_taste_data(rules, &buyer);
    if local_apples {
        present.fill(false);
        present[oats] = true;
        present[apples] = true;
    }
    let mut seller = place(rules, 1);
    crate::swap_tests::small(&mut seller, 100);
    seller.pops[PEASANT].stock.fill(0);
    settle_the_rest(rules, &mut seller, &[]);
    if with_seller {
        spare(rules, &mut seller, PEASANT, "apples", 1);
        want(rules, &mut seller, PEASANT, "oats", 500);
    }
    capacity(rules, &mut seller, PEASANT, 1_000_000_000);
    (vec![buyer, seller], cultures, present)
}

fn ck834_run_section4_case(
    rules: &mut Rules,
    with_lack: bool,
    local_apples: bool,
    with_seller: bool,
    orig_mend: usize,
) {
    let [apples, beam, tool] =
        ["apples", "hewn_timber_hard", "iron_tools"].map(|id| good(rules, id));
    let (places, cultures, present) =
        ck834_build_section4_places(rules, with_lack, local_apples, with_seller, orig_mend);
    let days: Vec<_> = places
        .iter()
        .map(|p| {
            let taste = TasteSnapshot {
                cultures: &cultures,
                present: &present,
                latitude_e4: Some(530_000),
            };
            PlaceDay::new_with_locks(
                rules,
                p,
                &p.prices_milli,
                Vec::new(),
                Some(&taste),
                PlaceEstateLocks::default(),
                None,
            )
            .unwrap()
        })
        .collect();
    let joined = vec![vec![false, true], vec![true, false]];
    let mut group = GroupMarket::new(rules, 0, &[0, 1], places, days, joined);
    group.share_out_again().unwrap();
    let (p0, d0) = (&group.places[0], &group.days[0]);
    let orig_mends = &d0.parts.food.home(PEASANT).unwrap().mends;
    assert_eq!(
        orig_mends.iter().any(|m| m.good == apples),
        with_lack && local_apples
    );
    assert_eq!(
        d0.parts.revised_mends[PEASANT].contains(&apples),
        with_lack && !local_apples
    );
    let locks = PlaceEstateLocks::default();
    let floors_rep = Floors::new(rules, p0, PEASANT).unwrap();
    let harvest_days = crate::food_energy::days_to_harvest(rules, p0.now.date().unwrap()).unwrap();
    let floors_tool = Floors::for_tool(rules, p0, PEASANT, (tool, harvest_days)).unwrap();
    let purse_rep =
        Purse::new(rules, p0, &d0.estate_locks, &d0.parts, PEASANT, floors_rep).unwrap();
    let purse_tool =
        Purse::new(rules, p0, &d0.estate_locks, &d0.parts, PEASANT, floors_tool).unwrap();
    let funded = vec![Vec::new(); p0.pops.len()];
    assert!(extra_demand(rules, p0, &locks, &d0.parts, &funded, &[0; 3]).unwrap()[beam] > 0);
    let rep_orders = repair_orders(rules, p0, &locks, &d0.parts, |_| true).unwrap();
    let t_orders = tool_orders(rules, p0, &locks, &d0.parts, |_| true).unwrap();
    if with_lack {
        for p in [purse_rep, purse_tool].into_iter().flatten() {
            assert_eq!((p.own[apples], p.all[apples]), (0, 0));
            if !local_apples {
                assert_eq!((p.own[orig_mend], p.all[orig_mend]), (0, 0));
            }
        }
        assert!(rep_orders.iter().all(|o| o.building != 0 || o.worth == 0));
        assert!(t_orders.iter().all(|o| o.building != 0 || o.worth == 0));
        group.run().unwrap();
        group.run_repair_step().unwrap();
        assert_eq!(
            (
                group.places[0].buildings[0].stock[beam],
                group.places[0].buildings[0].stock[tool]
            ),
            (0, 0)
        );
    } else {
        assert!(
            purse_rep
                .as_ref()
                .is_some_and(|p| p.own[apples] > 0 && p.all[apples] > 0)
        );
        assert!(purse_tool.as_ref().is_some_and(|p| p.all[apples] > 0));
        assert!(rep_orders.iter().any(|o| o.building == 0 && o.worth > 0));
        assert!(
            t_orders.iter().any(|o| o.building == 0 && o.worth > 0),
            "t_orders={t_orders:?}"
        );
        group.run().unwrap();
        group.run_repair_step().unwrap();
        let b_stock = group.places[0].buildings[0].stock[beam];
        let t_stock = group.places[0].buildings[0].stock[tool];
        assert!(b_stock > 0 && t_stock > 0, "beam={b_stock}, tool={t_stock}");
    }
}

#[test]
fn ck834_section4_first_foods_cannot_pay_repairs_or_tools_and_control_can() {
    let mut rules = ck834_section4_rules();
    let orig_mend = ck834_first_veg_mend(&mut rules);
    // 1. Apples first from the start (no replacement needed): neither repairs nor tools may use apples.
    ck834_run_section4_case(&mut rules, true, true, false, orig_mend);
    // 2. Apples replace the original vegetable mend: neither apples nor storehouse-account vegetables pay.
    ck834_run_section4_case(&mut rules, true, false, true, orig_mend);
    // 3. Control with full nutrients: spare apples pay for both repairs and tools.
    ck834_run_section4_case(&mut rules, false, false, true, orig_mend);
}

#[test]
fn ck834_section4_exact_free_kcal_and_coowner_payer_switch() {
    let mut rules = ck834_section4_rules();
    let [oats, apples, tool] = ["oats", "apples", "iron_tools"].map(|id| good(&rules, id));
    let mut p = ck834_section4_place(&mut rules, false, false, None);
    let floors = Floors::new(&rules, &p, PEASANT).unwrap();
    let oats_kcal = u128::from(rules.goods[oats].kcal);
    let apples_kcal = u128::from(rules.goods[apples].kcal);
    // Excess equals exactly 1 * oats.kcal, with apples priced dearer per calorie than oats.
    assert!(
        u128::from(rules.goods[apples].base_price) * oats_kcal
            > u128::from(rules.goods[oats].base_price) * apples_kcal
    );
    let need_kcal = floors.food_kcal + oats_kcal - apples_kcal;
    p.pops[PEASANT].stock[oats] = u64::try_from(need_kcal / oats_kcal).unwrap();
    p.pops[PEASANT].consumption.pantry_kcal.fill(0);
    p.pops[PEASANT].consumption.pantry_kcal[oats] = u64::try_from(need_kcal % oats_kcal).unwrap();
    p.pops[PEASANT].stock[apples] = 1;
    p.buildings[0].stock[oats] = 60_000;

    // (a) Apples in original food.home(PEASANT).mends (only oats and apples present, so rule 4d picks apples first).
    let mut p_orig = p.clone();
    p_orig.pops[PEASANT].consumption.nutrients.units[0] = FULL_STORE / 2;
    spare(&rules, &mut p_orig, CLERGY, "apples", 1);
    let (cultures, mut present) = ck834_taste_data(&rules, &p_orig);
    present.fill(false);
    present[oats] = true;
    present[apples] = true;
    let taste = TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: Some(530_000),
    };
    let mut day_orig = PlaceDay::new_with_locks(
        &rules,
        &p_orig,
        &p_orig.prices_milli,
        Vec::new(),
        Some(&taste),
        PlaceEstateLocks::default(),
        None,
    )
    .unwrap();
    day_orig.parts.spare[0][PEASANT][apples] = 5;
    assert!(
        day_orig
            .parts
            .food
            .home(PEASANT)
            .unwrap()
            .mends
            .iter()
            .any(|m| m.good == apples)
    );
    let purse_orig = Purse::new(
        &rules,
        &p_orig,
        &day_orig.estate_locks,
        &day_orig.parts,
        PEASANT,
        floors,
    )
    .unwrap()
    .unwrap();
    assert_eq!((purse_orig.own[apples], purse_orig.all[apples]), (0, 0));
    assert_eq!(purse_orig.own[oats], 1);
    assert!(purse_orig.all[oats] > 1);

    // (b) Apples only in revised_mends[PEASANT], including barn apples.
    p.buildings[0].stock[apples] = 60_000;
    let mut day = PlaceDay::new_with(&rules, &p, &p.prices_milli, Vec::new()).unwrap();
    day.parts.revised_mends[PEASANT] = vec![apples];
    let purse_rev = Purse::new(&rules, &p, &day.estate_locks, &day.parts, PEASANT, floors)
        .unwrap()
        .unwrap();
    assert_eq!((purse_rev.own[apples], purse_rev.all[apples]), (0, 0));
    assert_eq!(purse_rev.own[oats], 1);
    assert!(purse_rev.all[oats] > 1);

    // Co-owner switch: PEASANT holds high-worth excluded apples, CLERGY holds lower-worth oats.
    ck834_assert_coowner_payer_switch(&mut rules, &p);
    let _ = tool;
}

fn ck834_assert_coowner_payer_switch(rules: &mut Rules, base: &PlaceState) {
    let apples = good(rules, "apples");
    let mut p = base.clone();
    p.buildings[0].stock.fill(0);
    ck834_floor_stores(rules, &mut p, CLERGY, 400, false);
    ck834_floor_stores(rules, &mut p, PEASANT, 20, true);
    p.pops[PEASANT].stock[apples] = 10_000;
    own(&mut p, 0, PEASANT, 1);
    own(&mut p, 0, CLERGY, 1);
    let mut day = PlaceDay::new_with(rules, &p, &p.prices_milli, Vec::new()).unwrap();
    day.parts.revised_mends[PEASANT] = vec![apples];
    let locks = PlaceEstateLocks::default();
    let rep = repair_orders(rules, &p, &locks, &day.parts, |_| true).unwrap();
    let t_ord = tool_orders(rules, &p, &locks, &day.parts, |_| true).unwrap();
    assert_eq!(rep.iter().find(|o| o.building == 0).unwrap().payer, CLERGY);
    assert_eq!(
        t_ord.iter().find(|o| o.building == 0).unwrap().payer,
        CLERGY
    );
    let funded = vec![Vec::new(); 3];
    let extra = extra_demand(rules, &p, &locks, &day.parts, &funded, &[0; 3]).unwrap();
    assert!(extra[good(rules, "hewn_timber_hard")] > 0);
}

fn ck834_add_brewing_monastery(rules: &Rules, buyer: &mut PlaceState) -> usize {
    let monastery = crate::swap_tests::add_building(rules, buyer, "monastery", 10);
    own(buyer, monastery, CLERGY, 1);
    buyer.buildings[monastery].opening_owner = Some(u32::try_from(CLERGY).unwrap());
    let brewing = rules
        .buildings
        .iter()
        .find(|item| item.id == "monastery")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "brewing")
        .unwrap();
    buyer.buildings[monastery].method_levels[brewing] = 1;
    buyer.buildings[monastery].level_records = vec![crate::tests::level(
        0,
        u32::try_from(brewing).unwrap(),
        None,
        13,
    )]
    .into();
    monastery
}

#[test]
fn ck834_own_supply_noon_keeps_mend_plan_for_unchanged_and_changed_homes() {
    let mut rules = rules();
    let [oats, barley, apples] = ["oats", "barley", "apples"].map(|id| good(&rules, id));
    rules.goods[oats].base_price = 10;
    rules.goods[oats].volume_ml = 100;
    rules.goods[barley].base_price = 10;
    rules.goods[barley].volume_ml = 100;
    rules.goods[apples].base_price = 20;
    rules.goods[apples].pop_limit_milli = 2_000;

    let mut buyer = place(&rules, 2);
    crate::swap_tests::small(&mut buyer, 5);
    let monastery = ck834_add_brewing_monastery(&rules, &mut buyer);

    settle_the_rest(&rules, &mut buyer, &[]);
    for pop in [PEASANT, CLERGY] {
        crate::fixtures::set_price(&rules, &mut buyer, "oats", 10);
        buyer.pops[pop].consumption.nutrients.units[0] = FULL_STORE / 2;
        buyer.pops[pop].stock[apples] = 0;
        spare(&rules, &mut buyer, pop, "oats", 500);
        capacity(&mut rules, &mut buyer, pop, 1_000_000_000);
    }
    spare(&rules, &mut buyer, CLERGY, "barley", 500);
    let clergy_barley_before = buyer.pops[CLERGY].stock[barley];

    let mut seller = place(&rules, 1);
    crate::swap_tests::small(&mut seller, 500);
    seller.pops[PEASANT].stock.fill(0);
    settle_the_rest(&rules, &mut seller, &[]);
    crate::fixtures::set_price(&rules, &mut seller, "oats", 10);
    spare(&rules, &mut seller, PEASANT, "apples", 100);
    want(&rules, &mut seller, PEASANT, "oats", 2000);
    capacity(&mut rules, &mut seller, PEASANT, 1_000_000_000);

    let (mut cultures, present) = ck834_taste_data(&rules, &buyer);
    let template = cultures.values().next().unwrap().clone();
    cultures.insert(buyer.pops[CLERGY].culture.clone(), template);
    let taste = TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: Some(530_000),
    };
    let prices = buyer.prices_milli.clone();
    let locks = PlaceEstateLocks::default();
    let look = PlaceMarketSnapshot::new(&rules, &buyer, Some(&taste), &locks).unwrap();
    assert!(look.food().home(PEASANT).unwrap().mend_plan.is_none());
    let parts =
        supply_own_buildings(&rules, &mut buyer, &prices, &locks, Some(&taste), None).unwrap();
    // Own supply moved barley for CLERGY (forcing `again` to re-read) while leaving PEASANT's food untouched.
    assert!(buyer.pops[CLERGY].stock[barley] < clergy_barley_before);
    assert!(buyer.buildings[monastery].stock[barley] > 0);
    assert!(parts.food.home(PEASANT).unwrap().mend_plan.is_some());
    assert!(parts.food.home(CLERGY).unwrap().mend_plan.is_some());

    let day0 = PlaceDay::new_with_locks(
        &rules,
        &buyer,
        &prices,
        Vec::new(),
        Some(&taste),
        locks,
        Some(parts),
    )
    .unwrap();
    let day1 = PlaceDay::new_with_locks(
        &rules,
        &seller,
        &seller.prices_milli,
        Vec::new(),
        Some(&taste),
        PlaceEstateLocks::default(),
        None,
    )
    .unwrap();
    let joined = vec![vec![false, true], vec![true, false]];
    let mut group = GroupMarket::new(
        &rules,
        0,
        &[0, 1],
        vec![buyer, seller],
        vec![day0, day1],
        joined,
    );
    group.share_out_again().unwrap();
    group.run().unwrap();

    assert!(
        group.places[0].pops[PEASANT].stock[apples] > 0,
        "PEASANT (unchanged in PlaceFood::again) must buy next offered apples"
    );
    assert!(
        group.places[0].pops[CLERGY].stock[apples] > 0,
        "CLERGY (re-read in PlaceFood::again) must buy next offered apples"
    );
}
