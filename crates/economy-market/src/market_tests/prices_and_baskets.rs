//! Own-price clearing formulas, step-by-step worked examples, and two-buyer baskets.

use super::*;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, target, want};

#[test]
fn own_price_formulas_match_worked_example_and_boundaries() {
    // Worked example prices (in thousandths: 100 = 100_000, 50 = 50_000, 20 = 20_000).
    assert_eq!(asking_price(100_000, 100, 50), 75_000);
    assert_eq!(asking_price(50_000, 20, 30), 25_000);
    assert_eq!(asking_price(20_000, 0, 40), 10_000);
    assert_eq!(asking_price(100_000, 100, 0), 100_000);

    assert_eq!(willing_price(100_000, 40, 40), 150_000);
    assert_eq!(willing_price(100_000, 40, 20), 125_000);
    assert_eq!(willing_price(50_000, 20, 10), 62_500);
    assert_eq!(willing_price(20_000, 0, 0), 0);
    assert_eq!(willing_price(20_000, 0, 10), 30_000);
}

#[test]
fn worked_example_step_by_step() {
    // Spec §Worked example:
    // One place, day prices oats(grain)=100, white_fish(salt)=50, wool=20; pool large.
    // L (status 0): wants 40 grain (target 40, holds 0), spares 40 wool (no target).
    // P (status 300): holds 150 grain (target 100, spare 50), wants 10 salt (target 20, holds 10).
    // N (status 600): wants 20 grain (target 40, holds 20), holds 50 salt (target 20, spare 30).
    let mut r = clean_market_rules();
    let grain = good(&r, "oats");
    let salt = good(&r, "white_fish");
    let wool = good(&r, "wool");
    r.goods[grain].base_price = 100;
    r.goods[salt].base_price = 50;
    r.goods[wool].base_price = 200; // ensures L's 40 wool funds its 40 grain buy order (40*200 >= 40*100)
    // Make oats and white_fish the only diet goods with exact targets:
    // Use per-pop-type diets so L (labourer: T_grain=40, T_salt=0), P (peasant: T_grain=100, T_salt=20),
    // N (noble: T_grain=40, T_salt=20)!
    r.food_energy.basal_pm = 1000;
    r.food_energy.basal[1][0] = [0, 999];
    r.food_energy.nonjob_activity_half_met[1] = 2; // 1 adult man burns 1000 kcal/day -> 365_000 kcal/yr
    // Set kcal so 1000 kcal/day * 365 = 365_000 kcal/yr per adult:
    // Actually let's set kcal directly and check exact targets!
    r.goods[grain].kcal = 36_500; // 10 units per adult-year at 100% share
    r.goods[salt].kcal = 36_500;
    for kind in ["labourer", "peasant", "noble"] {
        r.comfort_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([
                ("niceties".to_owned(), BTreeMap::new()),
                ("luxuries".to_owned(), BTreeMap::new()),
            ]),
        );
    }
    // Labourer: 4 adults, 100% oats -> T_grain = 40, T_salt = 0.
    r.diet_profiles.insert(
        "labourer".to_owned(),
        BTreeMap::from([("oats".into(), 1000)]),
    );
    // Peasant: 12 adults, 833‰ oats (100) + 167‰ salt (20) -> check exact integer targets below!
    // Even cleaner: 1000 = 5/6 oats? 1000 doesn't divide by 6 cleanly; use 120 units ->
    // 100 / 120 = 5/6; or give grain kcal=36500, salt kcal=36500*2?
    // Wait: if grain kcal = 36_500 and salt kcal = 18_250:
    // At 500‰/500‰ for N (6 adults -> 60 total @ 36_500 -> wait: 300k/36.5k):
    // Let's compute cleanly with 1 adult = 365_000 kcal/yr:
    // If grain kcal = 36_500 (10/adult), salt kcal = 36_500 (10/adult):
    // L: 4 adults, 1000‰ grain -> T_grain = 40, T_salt = 0!
    // P: 12 adults -> wait: 1000 doesn't split into 100:20 (5:1). Make salt kcal = 73_000 (5/adult):
    // Then 800‰ grain + 200‰ salt for 25 adults -> grain = 25*8 = 200 (no, 12.5 adults!).
    // With grain kcal = 3_650 (100/adult) and salt kcal = 18_250 (20/adult):
    // Wait: P has 2 adults, 500‰ grain (100) + 500‰ salt (20)!
    // Check: 2 adults * 365_000 kcal/yr = 730_000 kcal/yr.
    //   500‰ = 365_000 kcal -> 365_000 / 3_650 = 100 grain!
    //   500‰ = 365_000 kcal -> 365_000 / 18_250 = 20 salt!
    // Check N: 1 adult? No, N wants T_grain=40 (146_000 kcal), T_salt=20 (365_000 kcal), total 511_000 kcal!
    // Or simpler: grain kcal = 18_250 (20/adult), salt kcal = 18_250 (20/adult):
    //   N (3 adults, 667‰/333‰ -> 40.02/19.98). No, make total = 1000 exact!
    //   If grain kcal = 18_250 (20/adult) and salt kcal = 36_500 (10/adult):
    //   N: 4 adults (1_460_000 kcal): 500‰ grain = 730_000 / 18_250 = 40 grain; 500‰ salt = 730_000 / 36_500 = 20 salt!
    //   P: 7 adults? 100 * 18_250 + 20 * 36_500 = 1_825_000 + 730_000 = 2_555_000 = 7 * 365_000!
    //   Wait: 1_825_000 / 2_555_000 = 5/7. Make salt kcal = 18_250 * 5 / 2 = 45_625!
    //   No, even simpler: P has 10 adults (3_650_000 kcal), grain kcal = 18_250, salt kcal = 91_250:
    //   P: 500‰ grain = 1_825_000 / 18_250 = 100 grain; 500‰ salt = 1_825_000 / 91_250 = 20 salt!!
    //   N: 7 adults? 40*18_250 = 730_000, 20*91_250 = 1_825_000 -> 2_555_000 = 7 * 365_000.
    //   We want BOTH P and N ratios to be exact thousandths (divisors of 1000)!
    //   Let grain kcal = 14_600 (25/adult), salt kcal = 73_000 (5/adult):
    //   P: 8 adults (2_920_000 kcal): 500‰ grain = 1_460_000/14_600 = 100; 500‰ salt = 1_460_000/73_000 = 20!
    //   N: 5 adults (1_825_000 kcal): 320‰ grain? 0.32 * 1_825_000 = 584_000 / 14_600 = 40!!
    //      and 680‰ salt -> no, 20*73_000 = 1_460_000 -> total = 2_044_000.
    //   Choose ratio for P = 500/500 (5*g = s), ratio for N = 200/800 (40*g / 20*s = 2*g/s = 2/5 = 200/500)!
    //   Wait: 2/5 = 400 / 1000? 40*g / (40*g + 20*s) = 2/(2+5) = 2/7.
    //   Instead choose P = 625/375 (100*g / 20*s = 5/3 => g/s = 1/3):
    //   Then N has 40*g / 20*s = 2/3 => N share = 2/(2+3) = 400‰ grain, 600‰ salt!! EXACT!!
    //   Let's check numbers with g = 3_650, s = 10_950 (s = 3*g):
    //   - L: 4 adults (1_460_000 kcal? No, 40 * 3_650 = 146_000 kcal -> use 2000 kcal/day or g = 36_500, s = 109_500!):
    //     - L: 4 adults (4 * 365_000 = 1_460_000 kcal): 1000‰ grain -> 1_460_000 / 36_500 = 40 grain!
    //     - P: 16 adults (16 * 365_000 = 5_840_000 kcal):
    //       625‰ grain = 3_650_000 / 36_500 = 100 grain!
    //       375‰ salt  = 2_190_000 / 109_500 = 20 salt!
    //     - N: 10 adults (10 * 365_000 = 3_650_000 kcal):
    //       400‰ grain = 1_460_000 / 36_500 = 40 grain!
    //       600‰ salt  = 2_190_000 / 109_500 = 20 salt!
    r.goods[grain].kcal = 36_500;
    r.goods[salt].kcal = 109_500;
    r.diet_profiles.insert(
        "labourer".to_owned(),
        BTreeMap::from([("oats".into(), 1000)]),
    );
    r.diet_profiles.insert(
        "peasant".to_owned(),
        BTreeMap::from([("oats".into(), 625), ("white_fish".into(), 375)]),
    );
    r.diet_profiles.insert(
        "noble".to_owned(),
        BTreeMap::from([("oats".into(), 400), ("white_fish".into(), 600)]),
    );
    r.validate("worked").unwrap();

    let mut p = place(&r, 3);
    let set_adults = |pop: &mut PopState, kind: &str, adults: u64, status_pm: u16| {
        pop.kind = kind.to_owned();
        pop.workers = adults;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = adults;
        pop.clothing_state.balance_tenths = adults * 10 * 365;
        pop.consumption.status_pm = status_pm;
        pop.stock.fill(0);
    };
    set_adults(&mut p.pops[0], "labourer", 4, 0);
    set_adults(&mut p.pops[1], "peasant", 16, 300);
    set_adults(&mut p.pops[2], "noble", 10, 600);
    // Satisfy fuel targets so fuel doesn't participate.
    for pop in &mut p.pops {
        pop.consumption.hearth_milli = 100_000_000;
    }

    assert_eq!(target(&r, &p, 0, "oats"), 40);
    assert_eq!(target(&r, &p, 0, "white_fish"), 0);
    assert_eq!(target(&r, &p, 1, "oats"), 100);
    assert_eq!(target(&r, &p, 1, "white_fish"), 20);
    assert_eq!(target(&r, &p, 2, "oats"), 40);
    assert_eq!(target(&r, &p, 2, "white_fish"), 20);

    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "white_fish", 50);
    set_price(&r, &mut p, "wool", 20);
    p.pops[0].stock[wool] = 40;
    p.pops[1].stock[grain] = 150;
    p.pops[1].stock[salt] = 10;
    p.pops[2].stock[grain] = 20;
    p.pops[2].stock[salt] = 50;
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert_eq!(
        fills.len(),
        1,
        "exactly one trade in Round 1, Round 2 empty"
    );
    let fill = &fills[0];
    assert_eq!(fill.round, 1);
    assert_eq!(fill.seller, ParticipantKind::Pop(1));
    assert_eq!(fill.buyer, ParticipantKind::Pop(2));
    assert_eq!(fill.good, grain);
    assert_eq!(fill.quantity, 8);
    assert_eq!(fill.price_milli, 75_000);
    assert_eq!(fill.payment, vec![(salt, 10)]);

    // Final holdings after unsold wool, 42 grain and 20 salt return.
    assert_eq!((p.pops[0].stock[grain], p.pops[0].stock[wool]), (0, 40));
    assert_eq!((p.pops[1].stock[grain], p.pops[1].stock[salt]), (142, 20));
    assert_eq!((p.pops[2].stock[grain], p.pops[2].stock[salt]), (28, 40));
}

#[test]
fn price_ladder_second_price_settlement() {
    // Sale of 30 grain asking 75; quotes A 150 for 10, B 125 for 25, C 110 for 10.
    // A takes 10 paying 125; B takes the other 20 paying 110; C gets none.
    let mut r = clean_market_rules();
    let grain = good(&r, "oats");
    let salt = good(&r, "white_fish");
    r.goods[grain].base_price = 100;
    r.goods[salt].base_price = 100;
    r.goods[grain].kcal = 36_500;
    r.goods[salt].kcal = 36_500;
    r.food_energy.basal_pm = 1000;
    r.food_energy.basal[1][0] = [0, 999];
    r.food_energy.nonjob_activity_half_met[1] = 2;
    for kind in ["labourer", "peasant", "clergy", "noble"] {
        r.comfort_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([
                ("niceties".to_owned(), BTreeMap::new()),
                ("luxuries".to_owned(), BTreeMap::new()),
            ]),
        );
    }
    // Seller (peasant, 12 adults, 500/500): T_grain = 60, T_salt = 60 -> holds 90 grain (S=30 -> ask=75), 0 salt (W=60 -> willing=150)
    // A (labourer, 1 adult, 1000 grain): T_grain = 10, holds 0 -> W=10 -> willing=150
    // B (clergy, 5 adults, 1000 grain): T_grain = 50, holds 25 -> W=25 -> willing=125
    // C (noble, 5 adults, 1000 grain): T_grain = 50, holds 40 -> W=10 -> willing=110
    r.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([("oats".into(), 500), ("white_fish".into(), 500)]),
    );
    for kind in ["labourer", "clergy", "noble"] {
        r.diet_profiles
            .insert(kind.into(), BTreeMap::from([("oats".into(), 1000)]));
    }
    r.validate("ladder").unwrap();

    let mut p = place_n(&r, 4);
    let setup = |pop: &mut PopState, kind: &str, adults: u64, status: u16| {
        pop.kind = kind.into();
        pop.workers = adults;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = adults;
        pop.clothing_state.balance_tenths = adults * 10 * 365;
        pop.consumption.hearth_milli = 100_000_000;
        pop.consumption.status_pm = status;
        pop.stock.fill(0);
    };
    // Seller goes first (status 0) so all three buyers bid on its sale in Round 1.
    setup(&mut p.pops[0], "peasant", 12, 0);
    setup(&mut p.pops[1], "labourer", 1, 100); // A
    setup(&mut p.pops[2], "clergy", 5, 200); // B
    setup(&mut p.pops[3], "noble", 5, 300); // C

    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "white_fish", 100);
    p.pops[0].stock[grain] = 90; // T=60, S=30 -> ask = 100*(1000-250)/1000 = 75
    p.pops[0].stock[salt] = 0; // T=60, W=60 -> willing = 150
    p.pops[1].stock[grain] = 0; // A: W=10, willing 150
    p.pops[1].stock[salt] = 40;
    p.pops[2].stock[grain] = 25; // B: W=25, willing 125
    p.pops[2].stock[salt] = 40;
    p.pops[3].stock[grain] = 40; // C: W=10, willing 110
    p.pops[3].stock[salt] = 40;
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert_eq!(fills.len(), 2);
    // A wins first: 10 grain @ 125_000 (B's quote), paying ceil(1_250_000 / 150_000) = 9 salt.
    assert_eq!(fills[0].buyer, ParticipantKind::Pop(1));
    assert_eq!(fills[0].quantity, 10);
    assert_eq!(fills[0].price_milli, 125_000);
    // B wins second: 20 grain @ 110_000 (C's quote).
    assert_eq!(fills[1].buyer, ParticipantKind::Pop(2));
    assert_eq!(fills[1].quantity, 20);
    assert_eq!(fills[1].price_milli, 110_000);
    // C gets none.
    assert_eq!(p.pops[3].stock[grain], 40);
}

#[test]
fn quotes_at_sellers_valuation_example() {
    // One unit asking 75. A is willing to pay 150 but its goods are worth 82.5 to the seller, a
    // fair payment at 75; B is willing to pay 125 and its goods, 10 each to the seller, are worth
    // 120. A quotes 82.5, B 120: B wins, pays A's 82.5, in 9 of its units.
    let mut r = clean_market_rules();
    let grain = good(&r, "oats");
    let salt = good(&r, "white_fish"); // B's good: seller values at 10_000 each, wants 12
    let honey = good(&r, "honey"); // A's good: seller values at 82_500 each, wants 1
    r.goods[grain].base_price = 1500;
    r.goods[salt].base_price = 50;
    r.goods[honey].base_price = 500;
    r.goods[grain].kcal = 182_500; // 2/adult
    r.goods[salt].kcal = 36_500; // 10/adult
    r.goods[honey].kcal = 365_000; // 1/adult
    r.food_energy.basal_pm = 1000;
    r.food_energy.basal[1][0] = [0, 999];
    r.food_energy.nonjob_activity_half_met[1] = 2;
    for kind in ["labourer", "peasant", "noble"] {
        r.comfort_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([
                ("niceties".to_owned(), BTreeMap::new()),
                ("luxuries".to_owned(), BTreeMap::new()),
            ]),
        );
    }
    // Seller (peasant, 4 adults -> 1_460_000 kcal):
    //   250‰ grain (365_000 / 182_500 = 2), 500‰ salt (730_000 / 36_500 = 20), 250‰ honey (365_000 / 365_000 = 1)
    //   Holds 3 grain (S=1, T=2 -> ask = 75_000), holds 8 salt (W=12, T=20 -> willing = D * 1.3; set D_salt so willing = 10_000? Wait: easier!)
    //   If seller holds 0 salt (W=T -> willing = 1.5 D), set D_salt = 6_667? No, 10_000 isn't 1.5*int!
    //   Make W=12, T=24 (holds 12) -> willing = D * (1000 + 250)/1000 = 1.25 * D! Set D_salt = 8_000 -> willing = 10_000 EXACT!!
    //   And for honey: W=1, T=1 (holds 0) -> willing = 1.5 * D! Set D_honey = 55_000 -> willing = 82_500 EXACT!!
    //   Let's check seller targets: T_grain=2 (365_000), T_salt=24 (876_000), T_honey=1 (365_000).
    //   Better: adjust kcal so shares are exact thousandths!
    //   With 10 adults (3_650_000 kcal):
    //   - 200‰ grain = 730_000 kcal -> kcal=365_000 => T_grain = 2!
    //   - 600‰ salt  = 2_190_000 kcal -> kcal=91_250 => T_salt = 24!
    //   - 200‰ honey = 730_000 kcal -> kcal=730_000 => T_honey = 1!
    r.goods[grain].kcal = 365_000;
    r.goods[salt].kcal = 91_250;
    r.goods[honey].kcal = 730_000;
    r.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([
            ("oats".into(), 200),
            ("white_fish".into(), 600),
            ("honey".into(), 200),
        ]),
    );
    // A (labourer, 1 adult, 1000‰ grain): T_grain=1, holds 0 -> W=1, willing = 150_000.
    r.diet_profiles
        .insert("labourer".into(), BTreeMap::from([("oats".into(), 1000)]));
    // B (noble, 2 adults, 1000‰ grain): T_grain=2, holds 1 -> W=1, willing = 125_000.
    r.diet_profiles
        .insert("noble".into(), BTreeMap::from([("oats".into(), 1000)]));
    r.validate("quotes").unwrap();

    let mut p = place(&r, 3);
    let setup = |pop: &mut PopState, kind: &str, adults: u64, status: u16| {
        pop.kind = kind.into();
        pop.workers = adults;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = adults;
        pop.clothing_state.balance_tenths = adults * 10 * 365;
        pop.consumption.hearth_milli = 100_000_000;
        pop.consumption.status_pm = status;
        pop.stock.fill(0);
    };
    setup(&mut p.pops[0], "peasant", 10, 0); // Seller
    setup(&mut p.pops[1], "labourer", 1, 100); // A
    setup(&mut p.pops[2], "noble", 2, 200); // B

    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "white_fish", 8); // seller willing = 8_000 * 1.25 = 10_000
    set_price(&r, &mut p, "honey", 55); // seller willing = 55_000 * 1.5 = 82_500
    p.pops[0].stock[grain] = 3; // S=1, T=2 -> ask = 75_000
    p.pops[0].stock[salt] = 12; // T=24, W=12 -> willing = 10_000
    p.pops[0].stock[honey] = 0; // T=1, W=1 -> willing = 82_500
    p.pops[1].stock[grain] = 0; // A: W=1, willing 150_000; seller only wants 1 honey -> B_A = 82_500
    p.pops[1].stock[honey] = 4; // budget 4*500 >= 1500 funds grain want; only 1 honey valued by seller
    p.pops[2].stock[grain] = 1; // B: W=1, willing 125_000; seller only wants 12 salt -> B_B = 120_000
    p.pops[2].stock[salt] = 40; // budget 40*50 >= 1500 funds grain want; only 12 salt valued by seller
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert_eq!(fills.len(), 1);
    assert_eq!(
        fills[0].buyer,
        ParticipantKind::Pop(2),
        "B outquotes A (120 > 82.5)"
    );
    assert_eq!(fills[0].quantity, 1);
    assert_eq!(fills[0].price_milli, 82_500, "B pays A's quote of 82.5");
    assert_eq!(
        fills[0].payment,
        vec![(salt, 9)],
        "9 units of salt at 10 each"
    );
}

#[test]
fn non_monotone_quantity_from_bid_turn_through_fill() {
    // Full seller offering five 1 L units at ask 1_000 (D=2_000, T=0), buyer's payment in 4 L units
    // worth 4_000 to seller: quantities 1..3 fail, 4 passes, 5 fails; bid placed because 4 is
    // feasible, and trade fills for 4!
    let mut r = clean_market_rules();
    let sold = good(&r, "wool"); // T=0 for seller -> ask = D/2 = 1_000; vol = 1_000 ml (1 L)
    let pay = good(&r, "oats"); // vol = 4_000 ml (4 L); seller willing = 4_000
    let filler = good(&r, "barley"); // vol = 1_000 ml (1 L) to fill seller's store to exact brim
    r.goods[sold].volume_ml = 1_000;
    r.goods[pay].volume_ml = 4_000;
    r.goods[filler].volume_ml = 1_000;
    r.goods[sold].base_price = 2;
    r.goods[pay].base_price = 2;
    r.goods[sold].stacked_outside = false;
    r.goods[pay].stacked_outside = false;
    r.goods[filler].stacked_outside = false;
    r.goods[pay].kcal = 182_500; // 2/adult
    r.food_energy.basal_pm = 1000;
    r.food_energy.basal[1][0] = [0, 999];
    r.food_energy.nonjob_activity_half_met[1] = 2;
    // Seller (peasant, 1 adult): T_oats = 2, holds 1 -> W=1, T=2 -> willing = 3_200 * 1.25 = 4_000!
    // Wait: make W=2 (holds 0) -> willing = 1.5 * D; with D = 2_667? Better: T=2, W=1 -> 1.25 * 3_200 = 4_000 EXACT!
    // Wait: for q=5, buyer needs ceil(5000 / 4000) = 2 units of pay, so seller must want >= 2 units of pay!
    // With T=4, W=4 (holds 0) -> willing = 1.5 * D; set D_pay = 2_666 -> 3_999 (not 4_000).
    // With T=4, W=2 (holds 2) -> willing = 1.25 * 3_200 = 4_000 EXACT, AND seller wants 2 units of pay!!
    r.diet_profiles
        .insert("peasant".into(), BTreeMap::from([("oats".into(), 1000)]));
    r.diet_profiles
        .insert("noble".into(), BTreeMap::from([("oats".into(), 1000)]));
    r.comfort_profiles.insert(
        "peasant".into(),
        BTreeMap::from([
            ("niceties".into(), BTreeMap::new()),
            ("luxuries".into(), BTreeMap::new()),
        ]),
    );
    // Buyer wants 5 wool (nicety/comfort or job!). Use a funded trade Job on buyer lacking 5 wool
    // so buyer wants 5 wool without needing wool in comfort profiles!
    r.comfort_profiles.insert(
        "noble".into(),
        BTreeMap::from([
            ("niceties".into(), BTreeMap::new()),
            ("luxuries".into(), BTreeMap::new()),
        ]),
    );
    r.validate("non_monotone").unwrap();

    let mut p = place(&r, 2);
    let setup = |pop: &mut PopState, kind: &str, adults: u64, status: u16| {
        pop.kind = kind.into();
        pop.workers = adults;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = adults;
        pop.clothing_state.balance_tenths = adults * 10 * 365;
        pop.consumption.hearth_milli = 100_000_000;
        pop.consumption.status_pm = status;
        pop.stock.fill(0);
    };
    setup(&mut p.pops[0], "peasant", 2, 0); // Seller: T_oats=4, cap = 2 * 720_000 = 1_440_000 ml
    setup(&mut p.pops[1], "noble", 2, 100); // Buyer: T_oats=4

    p.prices_milli[sold] = 2_000; // ask = 1_000
    p.prices_milli[pay] = 3_200; // seller willing = 3_200 * 1.25 = 4_000
    // Seller: holds 2 oats (8_000 ml, W=2), 5 wool (5_000 ml, S=5), plus filler to fill EXACTLY 1_440_000 ml!
    p.pops[0].stock[pay] = 2;
    p.pops[0].stock[sold] = 5;
    let used = volume_used(&r, &p.pops[0].stock, None).unwrap();
    let cap = 2_u128 * 720_000;
    p.pops[0].stock[filler] = u64::try_from((cap - used) / 1_000).unwrap();
    assert_eq!(volume_used(&r, &p.pops[0].stock, None).unwrap(), cap);

    // Buyer: holds 10 oats (T=4, S=6) and has a waiting job needing 5 wool.
    p.pops[1].stock[pay] = 10;
    let mut need = vec![0_u64; r.goods.len()];
    need[sold] = 5;
    p.trade.jobs.push(Job {
        number: 1,
        pop: 1,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: need,
        need_animals: vec![0; r.herd_species.len()],
        stock: vec![0; r.goods.len()],
        animals: vec![0; r.herd_species.len()],
        fleece: BTreeMap::new(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert_eq!(fills.len(), 1, "non-monotone q=4 must be bid on and filled");
    assert_eq!(
        fills[0].quantity, 4,
        "1..3 fail, 4 passes, 5 fails -> fill is 4"
    );
    assert_eq!(
        fills[0].payment,
        vec![(pay, 1)],
        "4 * 1000 paid by 1 unit worth 4000"
    );
    assert_eq!(p.pops[0].stock[sold], 1);
    assert_eq!(p.pops[0].stock[pay], 3);
    assert_eq!(p.trade.jobs[0].stock[sold], 4);
}

#[test]
fn infeasible_runner_up_dropped_before_setting_price() {
    // Seller offers 10 grain at ask 50. Buyer A (status 100) willing 150 can take 10.
    // Buyer B (status 200) willing 150 has a completely FULL store (0 free room) and pays in a
    // stacked_outside good (frees 0 inside room): B is infeasible for every positive quantity,
    // so B never bids and A pays ask 50 (not 150).
    let mut r = clean_market_rules();
    let grain = good(&r, "oats");
    let pay = good(&r, "wool");
    let filler = good(&r, "barley");
    r.goods[grain].volume_ml = 1_000;
    r.goods[pay].stacked_outside = true;
    r.goods[filler].volume_ml = 1_000;
    r.goods[grain].base_price = 100;
    r.goods[pay].base_price = 100;
    r.goods[grain].kcal = 36_500;
    r.food_energy.basal_pm = 1000;
    r.food_energy.basal[1][0] = [0, 999];
    r.food_energy.nonjob_activity_half_met[1] = 2;
    for kind in ["peasant", "labourer", "noble"] {
        r.diet_profiles
            .insert(kind.into(), BTreeMap::from([("oats".into(), 1000)]));
        r.comfort_profiles.insert(
            kind.into(),
            BTreeMap::from([
                ("niceties".into(), BTreeMap::new()),
                ("luxuries".into(), BTreeMap::new()),
            ]),
        );
    }
    r.validate("runner_up").unwrap();

    let mut p = place(&r, 3);
    for (idx, (kind, status)) in [("peasant", 0), ("labourer", 100), ("noble", 200)]
        .into_iter()
        .enumerate()
    {
        p.pops[idx].kind = kind.into();
        p.pops[idx].workers = 1;
        p.pops[idx].dependents = 0;
        p.pops[idx].cells = population::Population::default();
        p.pops[idx].cells.men.adults = 1;
        p.pops[idx].clothing_state.balance_tenths = 3650;
        p.pops[idx].consumption.hearth_milli = 100_000_000;
        p.pops[idx].consumption.status_pm = status;
        p.pops[idx].stock.fill(0);
    }
    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "wool", 67); // worth 100_500: 5 pay for all 10 grain
    // Seller: T_grain=10, holds 20 (S=10 -> ask=50_000), wants 20 wool via job.
    p.pops[0].stock[grain] = 20;
    let mut need = vec![0_u64; r.goods.len()];
    need[pay] = 20;
    p.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: need,
        need_animals: vec![0; r.herd_species.len()],
        stock: vec![0; r.goods.len()],
        animals: vec![0; r.herd_species.len()],
        fleece: BTreeMap::new(),
        conditions: herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    // Buyer A: wants 10 grain, has 20 wool, ample store room.
    p.pops[1].stock[pay] = 20;
    // Buyer B: wants 10 grain, has 20 wool (stacked_outside -> frees 0 inside room), store FULL.
    p.pops[2].stock[pay] = 20;
    p.pops[2].stock[filler] = 720; // 720 * 1_000 = 720_000 = full 1-adult store
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert_eq!(fills.len(), 1);
    assert_eq!(fills[0].buyer, ParticipantKind::Pop(1));
    assert_eq!(
        fills[0].price_milli, 50_000,
        "infeasible B never sets the price; A pays seller's ask"
    );
}

#[test]
fn earlier_winner_exhausting_seller_demand_drops_next_bid_and_uses_live_after_it() {
    // Seller offers 20 grain asking 50, wants 5 salt (for A & B) and 30 barley (for C & D).
    // A (quote 150, pays salt) takes 5 grain paying B's 130 (exhausting seller's 5 salt!).
    // Before winner #2, B (paying salt) is re-quoted -> 0 -> dropped!
    // C (quote 125, pays barley) wins next and pays D's 110 (not B's 130!).
    let mut r = clean_market_rules();
    let grain = good(&r, "oats");
    let salt = good(&r, "white_fish");
    let barley = good(&r, "barley");
    r.goods[grain].base_price = 1000;
    r.goods[salt].base_price = 100;
    r.goods[barley].base_price = 100;
    r.goods[grain].kcal = 36_500;
    r.goods[salt].kcal = 36_500;
    r.goods[barley].kcal = 36_500;
    r.food_energy.basal_pm = 1000;
    r.food_energy.basal[1][0] = [0, 999];
    r.food_energy.nonjob_activity_half_met[1] = 2;
    for kind in ["peasant", "labourer", "clergy", "noble"] {
        r.comfort_profiles.insert(
            kind.into(),
            BTreeMap::from([
                ("niceties".into(), BTreeMap::new()),
                ("luxuries".into(), BTreeMap::new()),
            ]),
        );
    }
    // Seller (peasant, 10 adults -> 100 total): 200‰ grain (20), 200‰ salt (20), 600‰ barley (60).
    r.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([
            ("oats".into(), 200),
            ("white_fish".into(), 200),
            ("barley".into(), 600),
        ]),
    );
    for kind in ["labourer", "clergy", "noble"] {
        r.diet_profiles
            .insert(kind.into(), BTreeMap::from([("oats".into(), 1000)]));
    }
    r.validate("exhaust").unwrap();

    let mut p = place_n(&r, 5);
    let setup = |pop: &mut PopState, kind: &str, adults: u64, status: u16| {
        pop.kind = kind.into();
        pop.workers = adults;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = adults;
        pop.clothing_state.balance_tenths = adults * 10 * 365;
        pop.consumption.hearth_milli = 100_000_000;
        pop.consumption.status_pm = status;
        pop.stock.fill(0);
    };
    // Pop 0: seller (status 0). Holds 40 grain (T=20, S=20 -> ask 50_000), 15 salt (T=20, W=5 -> willing 112_500), 0 barley (T=60, W=60 -> willing 150_000).
    setup(&mut p.pops[0], "peasant", 10, 0);
    // Pop 1 (A, status 400): T_grain=10, holds 5 -> W=5 (willing 125), wait: we want A > B > C > D!
    // Give A: 1 adult (T=10), holds 0 -> W=10? Make A want 4: 2 adults? No, A=1 adult (T=10), holds 5 -> W=5 (willing 125_000).
    //Wait: make A willing 150 (W=5, T=5? 1 adult T=10 -> holds 0 -> W=10! Make seller want 10 salt -> A takes 10!).
    // Even cleaner:
    //   Seller: holds 40 grain (T=20, S=20 -> ask 50_000), holds 10 salt (T=20, W=10 -> willing = 125_000, wait: 10*125 = 1250 pays 10 @ 125 -> 10 salt!).
    //   Pop 1 (A, status 100): T=10, holds 0 -> W=10, willing 150_000; pays salt (has 20 salt -> B=10*125=1250 -> quote 150_000).
    //   Pop 2 (B, status 200): T=20, holds 8 -> W=12, willing 130_000; pays salt (has 20 salt -> quote 130_000).
    //   Pop 3 (C, status 300): T=20, holds 10 -> W=10, willing 125_000; pays barley (has 30 barley -> quote 125_000).
    //   Pop 4 (D, status 400): T=50, holds 40 -> W=10, willing 110_000; pays barley (has 30 barley -> quote 110_000).
    //   Wait: A takes 10 grain paying B's 130_000 -> cost 1_300_000 -> ceil(1_300_000 / 125_000) = 11 > 10 salt! So A takes 9 grain (cost 1_170_000 -> 10 salt, exhausting ALL 10 salt!).
    //   Then before winner #2: B is re-quoted -> seller wants 0 salt -> B drops!
    //   C is ranked #1 (125_000) ahead of D (110_000) -> C takes 10 grain paying D's 110_000 (NOT B's 130_000)!!
    setup(&mut p.pops[1], "labourer", 1, 100); // A: T=10, W=10 -> 150_000
    setup(&mut p.pops[2], "clergy", 2, 200); // B: T=20, holds 8, W=12 -> 130_000
    setup(&mut p.pops[3], "noble", 2, 300); // C: T=20, holds 10, W=10 -> 125_000
    setup(&mut p.pops[4], "noble", 5, 400); // D: T=50, holds 40, W=10 -> 110_000

    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "white_fish", 100);
    set_price(&r, &mut p, "barley", 100);
    p.pops[0].stock[grain] = 40;
    p.pops[0].stock[salt] = 10; // W=10, T=20 -> willing = 125_000
    p.pops[0].stock[barley] = 0; // W=60, T=60 -> willing = 150_000
    p.pops[1].stock[salt] = 200;
    p.pops[2].stock[grain] = 8;
    p.pops[2].stock[salt] = 200;
    p.pops[3].stock[grain] = 10;
    p.pops[3].stock[barley] = 300;
    p.pops[4].stock[grain] = 40;
    p.pops[4].stock[barley] = 300;
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert!(fills.len() >= 2);
    // First winner: A takes 9 grain paying B's 130_000 (spending all 10 of seller's salt want).
    assert_eq!(fills[0].buyer, ParticipantKind::Pop(1));
    assert_eq!(fills[0].quantity, 9);
    assert_eq!(fills[0].price_milli, 130_000);
    assert_eq!(fills[0].payment, vec![(salt, 10)]);
    // Second winner: B dropped; C takes 10 grain paying D's 110_000 (not B's 130_000).
    assert_eq!(fills[1].buyer, ParticipantKind::Pop(3));
    assert_eq!(fills[1].quantity, 10);
    assert_eq!(fills[1].price_milli, 110_000);
    assert_eq!(p.pops[2].stock[grain], 8, "B got nothing after dropping");
}

#[test]
fn hardwood_for_funded_cart_job_beside_heat_order_in_tier_order() {
    // Seller has BOTH a survival heat order (1 load hardwood) AND a funded cart job needing 1
    // hardwood (tier 4 / 0-indexed tier 3). Each unit is assigned once in tier order:
    // - When buyer pays 1 hardwood, it goes to survival heat (household store), NOT the job.
    // - When buyer pays 2 hardwood, 1 goes to survival heat (household store) and 1 straight to
    //   the job's stock; a 3rd unit is not valued or taken!
    for buyer_wants in [1_u64, 3_u64] {
        let mut r = clean_market_rules();
        fixtures::without_brushwood_fuel(&mut r);
        let oats = good(&r, "oats");
        let wood = good(&r, "hardwood");
        let peat = good(&r, "peat");
        r.goods[oats].base_price = 100;
        r.goods[wood].base_price = 100;
        r.goods[peat].base_price = 100;
        // Manure's heat costs as much as hardwood's, as in the shipped rules.
        let manure = good(&r, "manure");
        r.goods[manure].base_price = 10;
        for kind in &mut r.pop_types {
            kind.fuel_need_milli_day = 2;
        }
        let mut p = place(&r, 2);
        small(&mut p, 10);
        settle_the_rest(&r, &mut p, &["oats", "hardwood", "peat"]);
        p.pops[0].stock[wood] = 0;
        p.pops[0].stock[good(&r, "peat")] = 0;
        set_price(&r, &mut p, "oats", 100);
        set_price(&r, &mut p, "hardwood", 95);
        p.pops[0].consumption.status_pm = 0;
        p.pops[1].consumption.status_pm = 100;
        // Seller (pop 0): large spare oats (ask 50_000), needs 1 load survival heat (1000 heat) + 1 cart job wood.
        let fuel_target = fuel::fuel_year_target(&r, &p, &p.pops[0]).unwrap();
        p.pops[0].consumption.hearth_milli = u64::try_from(fuel_target - 1_000).unwrap();
        p.pops[1].consumption.hearth_milli = u64::try_from(fuel_target).unwrap();
        spare(&r, &mut p, 0, "oats", 10_000);
        let mut need = vec![0_u64; r.goods.len()];
        need[wood] = 1;
        p.trade.jobs.push(Job {
            number: 1,
            pop: 0,
            kind: JobKind::Build {
                vehicle: 0,
                trip: None,
                parts: Vec::new(),
            },
            made: 0,
            need_goods: need,
            need_animals: vec![0; r.herd_species.len()],
            stock: vec![0; r.goods.len()],
            animals: vec![0; r.herd_species.len()],
            fleece: BTreeMap::new(),
            conditions: herd_condition::Conditions::default(),
            hands: None,
            given_up: None,
        });
        // Buyer (pop 1): wants `buyer_wants` oats (at ask 50_000, seller willing for wood ~112_500:
        // 1 unit wood covers 2 oats, 2 units wood covers 4 oats!).
        // Set price of oats = 200 (ask 100_000) and wood = 95 (willing ~107_000, a fair payment) so:
        // 1 oat costs 100_000 -> 1 wood; 3 oats cost 300_000 -> needs 3 wood, but seller ONLY wants 2 wood
        // (1 heat + 1 job), so q=3 is capped to q=2 (cost 200_000 -> 2 wood)!
        set_price(&r, &mut p, "oats", 200);
        want(&r, &mut p, 1, "oats", buyer_wants);
        p.pops[1].stock[wood] = 5; // 5 spare wood
        ample_pool(&mut r, &mut p);

        let fills = run_single(&r, &mut p);
        assert_eq!(fills.len(), 1);
        if buyer_wants == 1 {
            assert_eq!(fills[0].quantity, 1);
            assert_eq!(fills[0].payment, vec![(wood, 1)]);
            // Survival heat (tier 0/1) receives the 1 wood before the cart job (tier 3).
            assert_eq!(
                p.pops[0].stock[wood], 1,
                "survival heat took the first wood"
            );
            assert_eq!(
                p.trade.jobs[0].stock[wood], 0,
                "job waits behind survival heat"
            );
        } else {
            // Seller only wanted 2 wood (1 heat + 1 job); 3rd unit was never counted or taken.
            assert_eq!(fills[0].quantity, 2, "capped by 2 wood (1 heat + 1 job)");
            assert_eq!(fills[0].payment, vec![(wood, 2)]);
            assert_eq!(p.pops[0].stock[wood], 1, "1 wood to survival heat");
            assert_eq!(
                p.trade.jobs[0].stock[wood], 1,
                "1 wood straight to funded cart job"
            );
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Sets up a two-round multi-pop re-quoting scenario with explicit assertions."
)]
fn two_buyers_different_baskets_one_partly_used_earlier_and_requoted_lower() {
    // Round 1: Pop 4 posts barley (tier 0 for B & X), Pop 0 (Buyer A) posts 12 salt (Sale #1),
    // Pop 1 (Seller S) posts 1 grain (Sale #2). B and X satisfy tier-0 barley in Round 1.
    // Round 2: A quotes 120_000 (12 salt @ 10_000) and B quotes 82_500 (1 honey @ 82_500) on
    // Sale #2; X bids on Sale #1 (4 salt). Sale #1 settles first, cutting A to 8 salt; Sale #2
    // re-quotes A down to 80_000, so B wins at A's lowered quote of 80_000.
    let mut r = clean_market_rules();
    let grain = good(&r, "oats");
    let salt = good(&r, "white_fish");
    let honey = good(&r, "honey");
    let barley = good(&r, "barley");
    r.goods[grain].base_price = 100;
    r.goods[salt].base_price = 10;
    r.goods[honey].base_price = 100;
    r.goods[barley].base_price = 10;
    r.goods[grain].kcal = 365_000;
    r.goods[salt].kcal = 91_250;
    r.goods[honey].kcal = 365_000;
    r.goods[barley].kcal = 365_000;
    r.food_energy.basal_pm = 1000;
    r.food_energy.basal[1][0] = [0, 999];
    r.food_energy.nonjob_activity_half_met[1] = 2;
    r.food_near_pm = 500;
    for kind in ["labourer", "peasant", "clergy", "noble"] {
        r.comfort_profiles.insert(
            kind.into(),
            BTreeMap::from([
                ("niceties".into(), BTreeMap::new()),
                ("luxuries".into(), BTreeMap::new()),
            ]),
        );
    }
    // Pop 0 (barley seller, labourer, 1 adult): 1000‰ honey (T=1, wants honey? Give it wool want via job).
    // Pop 1 (Buyer A, labourer, 1 adult): 1000‰ grain (T=1, holds 0 -> W=1, willing 150_000).
    // Pop 2 (Seller S, peasant, 10 adults): 200‰ grain (T=2), 600‰ salt (T=24), 200‰ honey (T=2).
    // Pop 3 (Buyer B, clergy, 4 adults): 500‰ grain (T=2), 500‰ barley (T=2). Holds 1 grain (tier 1), 0 barley (tier 0).
    // Pop 4 (Salt-Buyer X, noble, 4 adults): 500‰ salt (T=8), 500‰ barley (T=2). Holds 4 salt (tier 1), 0 barley (tier 0).
    r.diet_profiles
        .insert("labourer".into(), BTreeMap::from([("oats".into(), 1000)]));
    r.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([
            ("oats".into(), 200),
            ("white_fish".into(), 600),
            ("honey".into(), 200),
        ]),
    );
    r.diet_profiles.insert(
        "clergy".into(),
        BTreeMap::from([("oats".into(), 500), ("barley".into(), 500)]),
    );
    r.diet_profiles.insert(
        "noble".into(),
        BTreeMap::from([("white_fish".into(), 500), ("barley".into(), 500)]),
    );
    r.validate("requote2").unwrap();

    // Pop 0 (barley seller, labourer, 1 adult, Place B): holds 1 grain, 10 barley (Sale #0), wants 20 wool via job.
    // Pop 1 (Buyer A, labourer, 1 adult, Place B): 12 salt (Sale #1 @ Place B, D_salt=100 -> ask=50_000!), wants 1 grain (tier 0) + 10 wool via job.
    // Pop 2 (Seller S, peasant, 10 adults, Place C - neighbour of Place B): D_salt=8 at Place C so Seller S's willing for salt = 10_000 < 50_000
    //   (thus Seller S never bids on Buyer A's salt, while Buyer A bids on Seller S's grain quoting 12*10_000 = 120_000!).
    // Pop 3 (Buyer B, clergy, 4 adults, Place B): holds 1 grain (tier 1), 0 barley (tier 0), 1 honey (worth 82_500 to S), 5 wool.
    // Pop 4 (Salt-Buyer X, noble, 4 adults, Place B): holds 4 salt (tier 1, willing 125_000 >= 50_000), 0 barley (tier 0), 10 wool.
    let mut pb = place_n(&r, 4);
    pb.id = "b".into();
    let mut pc = place(&r, 1);
    pc.id = "c".into();
    let setup = |pop: &mut PopState, kind: &str, adults: u64, status: u16| {
        pop.kind = kind.into();
        pop.workers = adults;
        pop.dependents = 0;
        pop.cells = population::Population::default();
        pop.cells.men.adults = adults;
        pop.clothing_state.balance_tenths = adults * 10 * 365;
        pop.consumption.hearth_milli = 100_000_000;
        pop.consumption.status_pm = status;
        pop.stock.fill(0);
    };
    setup(&mut pb.pops[0], "labourer", 1, 0); // Pop 0 @ B: Barley seller (Sale #0)
    setup(&mut pb.pops[1], "labourer", 1, 10); // Pop 1 @ B: Buyer A (Sale #1: 12 salt)
    setup(&mut pc.pops[0], "peasant", 10, 20); // Pop 0 @ C: Seller S (Sale #2: 1 grain)
    setup(&mut pb.pops[2], "clergy", 4, 30); // Pop 2 @ B: Buyer B
    setup(&mut pb.pops[3], "noble", 4, 40); // Pop 3 @ B: Salt-Buyer X

    let wool = good(&r, "wool");
    let herbs = good(&r, "herbs");
    r.goods[wool].base_price = 1;
    r.goods[herbs].base_price = 1000;
    // Place B prices: D_salt = 100 so Buyer A's ask = 50_000 (above Seller S's 10_000 willing, below X's 125_000!).
    set_price(&r, &mut pb, "oats", 100);
    set_price(&r, &mut pb, "white_fish", 100);
    set_price(&r, &mut pb, "honey", 80);
    set_price(&r, &mut pb, "barley", 100); // 2 barley at 50_000 are one wool
    set_price(&r, &mut pb, "wool", 67);
    set_price(&r, &mut pb, "herbs", 1);
    // Place C prices: D_salt = 8 (S willing = 10_000), D_honey = 66 (S willing = 82_500), D_oats = 100 (S ask = 75_000).
    set_price(&r, &mut pc, "oats", 100);
    set_price(&r, &mut pc, "white_fish", 8);
    set_price(&r, &mut pc, "honey", 66);
    set_price(&r, &mut pc, "barley", 10);
    set_price(&r, &mut pc, "wool", 10);
    set_price(&r, &mut pc, "herbs", 1);

    pb.pops[0].stock[grain] = 1;
    pb.pops[0].stock[barley] = 10;
    let push_job = |place: &mut PlaceState, num: u64, pop_idx: u32, g_idx: usize, amt: u64| {
        let mut need = vec![0_u64; r.goods.len()];
        need[g_idx] = amt;
        place.trade.jobs.push(Job {
            number: num,
            pop: pop_idx,
            kind: JobKind::Build {
                vehicle: 0,
                trip: None,
                parts: Vec::new(),
            },
            made: 0,
            need_goods: need,
            need_animals: vec![0; r.herd_species.len()],
            stock: vec![0; r.goods.len()],
            animals: vec![0; r.herd_species.len()],
            fleece: BTreeMap::new(),
            conditions: herd_condition::Conditions::default(),
            hands: None,
            given_up: None,
        });
    };
    push_job(&mut pb, 1, 0, wool, 20);

    // Buyer A (pb.pops[1]): 12 salt (Sale #1, ask 50_000), wants 1 grain (tier 0) + 100 wool via job (so X can pay in wool!).
    pb.pops[1].stock[salt] = 12;
    push_job(&mut pb, 2, 1, wool, 100);

    // Seller S (pc.pops[0]): 3 grain (T=2, S=1 -> ask 75_000), 12 salt (W=12 -> 10_000), 1 honey (W=1 -> 82_500),
    //   plus 1 herbs (base_price 1000 funds both salt & honey wants, day_price 1 so grain posts first).
    pc.pops[0].stock[grain] = 3;
    pc.pops[0].stock[salt] = 12;
    pc.pops[0].stock[honey] = 1;
    pc.pops[0].stock[herbs] = 1;

    // Buyer B (pb.pops[2]): holds 1 grain (tier 1 want=1, willing 125_000), 2 barley (tier 0 already
    //   met so B bids on grain in Round 1 alongside A and X), 1 honey (worth 82_500 to S -> quote 82_500),
    //   100 wool (funds budget).
    pb.pops[2].stock[grain] = 1;
    pb.pops[2].stock[barley] = 2;
    pb.pops[2].stock[honey] = 1;
    pb.pops[2].stock[wool] = 100;

    // Salt-Buyer X (pb.pops[3]): holds 4 salt (tier 1 want=4, willing 125_000), 2 barley (tier 0 already
    //   met so X bids on A's salt in Round 1), 100 wool (base_price 1 -> funds salt order).
    pb.pops[3].stock[salt] = 4;
    pb.pops[3].stock[barley] = 2;
    pb.pops[3].stock[wool] = 100;

    ample_pool(&mut r, &mut pb);
    ample_pool(&mut r, &mut pc);

    let neighbours = BTreeMap::from([
        (
            "b".into(),
            vec![NearbyPlace {
                id: "c".into(),
                distance_m: 1000,
            }],
        ),
        (
            "c".into(),
            vec![NearbyPlace {
                id: "b".into(),
                distance_m: 1000,
            }],
        ),
    ]);
    let mut state = fixtures::world(vec![pb, pc]);
    let prices = vec![
        state.places[0].prices_milli.clone(),
        state.places[1].prices_milli.clone(),
    ];
    let outcome = run_noon_market_traced(&r, &mut state, &prices, &neighbours, 0, None).unwrap();
    let fills = outcome.trace;
    // Find the grain fill on Sale #2 (Seller S at Place C selling grain).
    let grain_fill = fills
        .iter()
        .find(|f| f.seller_place == 1 && f.seller == ParticipantKind::Pop(0) && f.good == grain)
        .unwrap_or_else(|| panic!("grain sale settled in Round 1; fills={fills:?}"));
    assert_eq!(grain_fill.round, 1);
    // In Round 1 (all surplus posted up front): A quoted 120_000 (12 salt * 10_000), B quoted 82_500 (1 honey).
    // Sale #1 settled first: X bought 4 salt from A -> A left with 8 salt -> re-quoted DOWN to 80_000!
    // So B wins Sale #2 at A's re-quote of 80_000!
    assert_eq!(
        grain_fill.buyer,
        ParticipantKind::Pop(2),
        "B wins after A's basket shrank and was re-quoted lower"
    );
    assert_eq!(grain_fill.price_milli, 80_000);
    assert_eq!(grain_fill.quantity, 1);
}
