//! Payment settlement ordering, equal-status ties, unwanted goods, and pool volume/weight bounds.

use super::*;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, target, want};

#[test]
fn bidder_skips_cheapest_sale_whose_seller_wants_nothing_it_has() {
    // Cheap seller (ask 50) wants only salt; dear seller (ask 80) wants honey.
    // Buyer has only honey -> skips cheap seller, bids on dear seller and trades.
    let mut r = clean_market_rules();
    let grain = good(&r, "oats");
    let salt = good(&r, "white_fish");
    let honey = good(&r, "honey");
    r.goods[grain].base_price = 100;
    r.goods[salt].base_price = 100;
    r.goods[honey].base_price = 100;
    r.goods[grain].kcal = 36_500;
    r.goods[salt].kcal = 36_500;
    r.goods[honey].kcal = 36_500;
    r.food_energy.basal_pm = 1000;
    r.food_energy.basal[1][0] = [0, 999];
    r.food_energy.nonjob_activity_half_met[1] = 2;
    for kind in ["labourer", "peasant", "noble"] {
        r.comfort_profiles.insert(
            kind.into(),
            BTreeMap::from([
                ("niceties".into(), BTreeMap::new()),
                ("luxuries".into(), BTreeMap::new()),
            ]),
        );
    }
    r.diet_profiles.insert(
        "labourer".into(),
        BTreeMap::from([("oats".into(), 500), ("white_fish".into(), 500)]),
    );
    r.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([("oats".into(), 500), ("honey".into(), 500)]),
    );
    r.diet_profiles
        .insert("noble".into(), BTreeMap::from([("oats".into(), 1000)]));
    r.validate("skip_cheap").unwrap();

    let mut p = place(&r, 3);
    for (idx, (kind, adults, status)) in [
        ("labourer", 2_u64, 0_u16), // Cheap seller: T_grain=10, S=10 -> ask 50_000, wants only salt
        ("peasant", 10, 100),       // Dear seller: T_grain=50, S=20 -> ask 80_000, wants honey
        ("noble", 1, 200),          // Buyer: wants 10 grain, has honey
    ]
    .into_iter()
    .enumerate()
    {
        p.pops[idx].kind = kind.into();
        p.pops[idx].workers = adults;
        p.pops[idx].dependents = 0;
        p.pops[idx].cells = population::Population::default();
        p.pops[idx].cells.men.adults = adults;
        p.pops[idx].clothing_state.balance_tenths = adults * 10 * 365;
        p.pops[idx].consumption.hearth_milli = 100_000_000;
        p.pops[idx].consumption.status_pm = status;
        p.pops[idx].stock.fill(0);
    }
    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "white_fish", 100);
    set_price(&r, &mut p, "honey", 100);
    p.pops[0].stock[grain] = 20; // T=10, S=10 -> ask 50_000
    p.pops[1].stock[grain] = 70; // T=50, S=20 -> ask 80_000
    p.pops[2].stock[honey] = 20;
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert_eq!(fills.len(), 1);
    assert_eq!(
        fills[0].seller,
        ParticipantKind::Pop(1),
        "skipped cheap seller 0"
    );
    assert_eq!(fills[0].price_milli, 80_000);
    assert_eq!(fills[0].quantity, 10);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Builds a full caravan scenario with two-good payment and verifies exact pack-limit truncation."
)]
fn caravan_as_seller_full_paid_in_two_goods_cut_to_assigns_home() {
    // One person on foot (pack_g = 25_000 g, pack_ml = 50_000 ml) sells 10 wool (ask 45_000) and
    // wants 1 oats (35_000 ml, worth 93_000) and 30 white_fish (1_000 ml, worth 3_000 each).
    // The buyer's goods are worth 183_000, so the search starts at 4 wool: 180_000 is 1 oat and
    // 29 fish, 64 L, which does not go home. 2 wool are 1 oat. 3 wool are 1 oat and 14 fish, 49 L.
    let mut r = herd_rules();
    let wool = good(&r, "wool");
    let oats = good(&r, "oats");
    let fish = good(&r, "white_fish");
    r.goods[wool].base_price = 10;
    r.goods[oats].base_price = 100;
    r.goods[fish].base_price = 10;

    let mut home = place(&r, 2);
    home.id = "home".into();
    let mut dest = place(&r, 2);
    dest.id = "dest".into();
    for pl in [&mut home, &mut dest] {
        small(pl, 10);
        settle_the_rest(&r, pl, &[]);
        set_price(&r, pl, "wool", 90); // caravan ask = 45_000
        set_price(&r, pl, "oats", 62); // 1 oat surplus value 62_000 > 30 fish value 60_000; caravan willing = 93_000
        set_price(&r, pl, "white_fish", 2); // caravan willing = 3_000
    }
    ample_pool(&mut r, &mut dest);
    home.pops[0].consumption.status_pm = 0;
    dest.pops[0].consumption.status_pm = 100;
    // Resident pop 0 at dest: wants 10 wool via job, spares 1 oats + 30 white_fish.
    spare(&r, &mut dest, 0, "oats", 1);
    spare(&r, &mut dest, 0, "white_fish", 30);
    let mut need = vec![0_u64; r.goods.len()];
    need[wool] = 10;
    dest.trade.jobs.push(Job {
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
    // Build waiting caravan from home (pop 0, status 0) at dest (place 1), 1 walker on foot.
    let mut plan = the_plan(&r, 1, 1);
    plan.vehicles.clear();
    plan.people = vec![(0, 1)];
    plan.cargo = vec![0; r.goods.len()];
    plan.cargo[wool] = 10;
    plan.wanted = vec![0; r.goods.len()];
    plan.wanted[oats] = 1;
    plan.wanted[fish] = 30;
    plan.supplies = vec![0; r.goods.len()];
    let mut exp = Expedition {
        number: 1,
        trader: 0,
        plan,
        groups: vec![Group {
            pop: 0,
            count: 1,
            by_building: Vec::new(),
            rows: vec![away::AwayRow {
                building: None,
                job: None,
                sex: population::Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            paid: Vec::new(),
        }],
        vehicles: Vec::new(),
        cargo: {
            let mut c = vec![0; r.goods.len()];
            c[wool] = 10;
            c
        },
        fleece: BTreeMap::new(),
        conditions: herd_condition::Conditions::default(),
        supplies: vec![0; r.goods.len()],
        food: food_expedition::FoodRoster::default(),
        gone: false,
        fed: None,
        phase: Phase::Waiting,
        traded: false,
        received: vec![0; r.goods.len()],
        received_live: vec![0; r.goods.len()],
        received_spoilage: spoilage::Ages::default(),
        sold: vec![0; r.goods.len()],
        homeward_load: vec![0; r.goods.len()],
        market_packed_cargo: vec![0; r.goods.len()],
        market_packed_supplies: vec![0; r.goods.len()],
        market_appended: vec![0; r.goods.len()],
        market_departure_bought: vec![0; r.goods.len()],
        market_departure_supplies: vec![0; r.goods.len()],
        received_fleece: BTreeMap::new(),
        received_conditions: herd_condition::Conditions::default(),
        cargo_spoilage: spoilage::Ages::default(),
        leg: 0,
        done: ck_economy::internal::testing::ratio(0, 1),
        pace_pm: 1000,
        limiter: Limiter::Walkers,
        reckoned: vec![0; r.goods.len()],
        reckoned_cargo: vec![0; r.goods.len()],
        reckoned_mode: Mode::Land,
        left: 0,
        arrived: Some(11),
        daily: false,
        loaded: vec![0; r.goods.len()],
    };
    assert!(exp.assigns_home(&r, &vec![0; r.goods.len()]));
    // Verify 1 oats + 14 fish assigns, 1 oats + 17 fish does not.
    let mut ok_load = vec![0; r.goods.len()];
    ok_load[oats] = 1;
    ok_load[fish] = 14;
    assert!(exp.assigns_home(&r, &ok_load));
    let mut too_big = ok_load.clone();
    too_big[fish] = 17;
    assert!(!exp.assigns_home(&r, &too_big));

    home.trade.expeditions.push(exp);
    let mut state = fixtures::world(vec![home, dest]);
    let prices = vec![
        state.places[0].prices_milli.clone(),
        state.places[1].prices_milli.clone(),
    ];
    let outcome =
        run_noon_market_traced(&r, &mut state, &prices, &BTreeMap::new(), 12, None).unwrap();
    let fill = outcome
        .trace
        .iter()
        .find(|f| matches!(f.seller, ParticipantKind::Caravan { .. }) && f.good == wool)
        .expect("caravan sold wool");
    assert_eq!(
        fill.quantity, 3,
        "cut to an amount whose two-good payment assigns home"
    );
    assert_eq!(fill.payment, vec![(oats, 1), (fish, 14)]);
    exp = state.places[0].trade.expeditions[0].clone();
    assert_eq!(exp.phase, Phase::Waiting);
    assert_eq!(exp.received[oats], 1);
    assert!(exp.received[fish] >= 14);
    for now in [36, 60, 84, 108] {
        if state.places[0].trade.expeditions[0].phase == Phase::Homeward {
            break;
        }
        run_noon_market_traced(&r, &mut state, &prices, &BTreeMap::new(), now, None).unwrap();
    }
    exp = state.places[0].trade.expeditions[0].clone();
    assert_eq!(exp.phase, Phase::Homeward);
    assert!(exp.traded);
    assert!(exp.assigns_home(&r, &exp.cargo));
    assert_eq!(exp.cargo[oats], 1);
    assert!(exp.cargo[fish] >= 14);
}

#[test]
fn payment_of_two_goods_into_sellers_funded_routes_and_ck445_receipt_order() {
    // Buyer pays across two goods: food (oats, tier 0 household) + hardwood (tier 3 job).
    // Both deliver into their exact funded routes in CK-445 §5.1 tier order.
    let mut r = clean_market_rules();
    let fish = good(&r, "white_fish");
    let oats = good(&r, "oats");
    let wood = good(&r, "hardwood");
    r.goods[fish].base_price = 100;
    r.goods[oats].base_price = 100;
    r.goods[wood].base_price = 100;
    let mut p = place(&r, 2);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["white_fish", "oats", "hardwood", "peat"]);
    p.pops[0].stock[wood] = 0;
    p.pops[0].stock[good(&r, "peat")] = 0;
    p.pops[1].stock[good(&r, "peat")] = 0;
    let fuel_t = fuel::fuel_year_target(&r, &p, &p.pops[0]).unwrap();
    p.pops[0].consumption.hearth_milli = u64::try_from(fuel_t).unwrap();
    p.pops[1].consumption.hearth_milli = u64::try_from(fuel_t).unwrap();
    set_price(&r, &mut p, "white_fish", 100);
    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "hardwood", 100);
    p.pops[0].consumption.status_pm = 0;
    p.pops[1].consumption.status_pm = 100;

    // Seller (pop 0): spares 20 fish (ask ~50-90), wants 2 oats (household) + 4 hardwood (job).
    spare(&r, &mut p, 0, "white_fish", 20);
    want(&r, &mut p, 0, "oats", 2);
    let mut need = vec![0_u64; r.goods.len()];
    need[wood] = 4;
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

    // Buyer (pop 1): wants 8 fish, spares 2 oats + 4 hardwood.
    want(&r, &mut p, 1, "white_fish", 8);
    spare(&r, &mut p, 1, "oats", 2);
    p.pops[1].stock[wood] = 4;
    ample_pool(&mut r, &mut p);

    let oats_before = p.pops[0].stock[oats];
    let fills = run_single(&r, &mut p);
    assert!(!fills.is_empty());
    let fish_fill = fills
        .iter()
        .find(|f| f.seller == ParticipantKind::Pop(0) && f.good == fish)
        .expect("seller's fish sale filled");
    assert_eq!(
        fish_fill.payment.len(),
        2,
        "paid across two goods: {:?}",
        fish_fill.payment
    );
    assert_eq!(
        p.pops[0].stock[oats],
        oats_before + 2,
        "oats went to household store"
    );
    assert!(
        p.trade.jobs[0].stock[wood] > 0,
        "hardwood went straight to funded job"
    );
    assert_eq!(
        p.pops[0].stock[wood], 0,
        "hardwood did not spill into personal store"
    );
}

#[test]
fn two_alternative_fuels_in_one_basket_take_one_load_and_spend_order_for_next_trade() {
    // Seller has ONE survival fuel order for 1 load of either hardwood (1000 heat) or peat (700 heat).
    // Buyer 1 has surplus of BOTH hardwood and peat -> only 1 load total taken across both fuels.
    // Buyer 2 (also paying in peat) gets nothing because the shared fuel order is now spent!
    let mut r = clean_market_rules();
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
    let mut p = place(&r, 3);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats", "hardwood", "peat"]);
    p.pops[0].stock[wood] = 0;
    p.pops[0].stock[peat] = 0;
    let fuel_t = fuel::fuel_year_target(&r, &p, &p.pops[0]).unwrap();
    // Seller needs 1000 heat -> 1 load hardwood OR 1 load peat (with funded value 100_000 -> at most 1 load total!).
    p.pops[0].consumption.hearth_milli = u64::try_from(fuel_t - 1_000).unwrap();
    p.pops[1].consumption.hearth_milli = u64::try_from(fuel_t).unwrap();
    p.pops[2].consumption.hearth_milli = u64::try_from(fuel_t).unwrap();
    p.pops[0].consumption.status_pm = 0;
    p.pops[1].consumption.status_pm = 200; // Buyer 1 (higher status -> wins first)
    p.pops[2].consumption.status_pm = 100; // Buyer 2
    set_price(&r, &mut p, "oats", 200); // ask ~100_000
    set_price(&r, &mut p, "hardwood", 100);
    set_price(&r, &mut p, "peat", 100);
    spare(&r, &mut p, 0, "oats", 1_000);
    want(&r, &mut p, 1, "oats", 5);
    want(&r, &mut p, 2, "oats", 5);
    p.pops[1].stock[wood] = 5;
    p.pops[1].stock[peat] = 5;
    p.pops[2].stock[peat] = 5;
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert_eq!(
        fills.len(),
        1,
        "order spent by first trade so second buyer cannot trade"
    );
    assert_eq!(
        p.pops[0].stock[wood] + p.pops[0].stock[peat],
        1,
        "at most one load across both alternative fuels"
    );
}

#[test]
fn equal_bids_go_to_higher_status() {
    // Two buyers with identical wants and quotes; pop 1 has status 200, pop 2 has status 600.
    // Pop 2 wins the single unit despite taking its turn after pop 1.
    let mut r = clean_market_rules();
    let grain = good(&r, "oats");
    let salt = good(&r, "white_fish");
    r.goods[grain].base_price = 100;
    r.goods[salt].base_price = 100;
    let mut p = place(&r, 3);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats", "white_fish"]);
    p.pops[0].consumption.status_pm = 0;
    p.pops[1].consumption.status_pm = 200;
    p.pops[2].consumption.status_pm = 600;
    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "white_fish", 100);
    spare(&r, &mut p, 0, "oats", 1);
    want(&r, &mut p, 0, "white_fish", 10);
    want(&r, &mut p, 1, "oats", 5);
    spare(&r, &mut p, 1, "white_fish", 10);
    want(&r, &mut p, 2, "oats", 5);
    spare(&r, &mut p, 2, "white_fish", 10);
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert_eq!(fills.len(), 1);
    assert_eq!(
        fills[0].buyer,
        ParticipantKind::Pop(2),
        "higher status wins equal bid"
    );
}

#[test]
fn payment_skips_unwanted_spans_two_surplus_goods_and_rounds_up() {
    // Buyer's biggest surplus is wool (unwanted -> skipped), next is barley (exhausted),
    // spills into salt, and payment units round up (div_ceil).
    let mut r = clean_market_rules();
    let grain = good(&r, "oats");
    let wool = good(&r, "wool");
    let barley = good(&r, "barley");
    let salt = good(&r, "white_fish");
    r.goods[grain].base_price = 100;
    r.goods[barley].base_price = 100;
    r.goods[salt].base_price = 100;
    let mut p = place(&r, 2);
    small(&mut p, 10);
    settle_the_rest(&r, &mut p, &["oats", "barley", "white_fish"]);
    p.pops[0].consumption.status_pm = 0;
    p.pops[1].consumption.status_pm = 100;
    set_price(&r, &mut p, "oats", 100);
    set_price(&r, &mut p, "barley", 200);
    set_price(&r, &mut p, "white_fish", 20);
    set_price(&r, &mut p, "wool", 100);

    spare(&r, &mut p, 0, "oats", 100); // ask ~50_000..90_000
    want(&r, &mut p, 0, "barley", 2);
    want(&r, &mut p, 0, "white_fish", 10);

    want(&r, &mut p, 1, "oats", 10);
    p.pops[1].stock[wool] = 500; // biggest surplus by D, unwanted by seller -> skipped
    spare(&r, &mut p, 1, "barley", 2); // 2nd surplus (2*200=400 > 10*20=200) -> exhausted
    spare(&r, &mut p, 1, "white_fish", 10); // 3rd surplus -> covers remainder, rounded up!
    ample_pool(&mut r, &mut p);

    let fills = run_single(&r, &mut p);
    assert_eq!(fills.len(), 1);
    let pay = &fills[0].payment;
    assert_eq!(
        pay.len(),
        2,
        "skipped wool, paid in barley + white_fish: {pay:?}"
    );
    assert_eq!(pay[0], (barley, 2));
    assert_eq!(pay[1].0, salt);
    assert!(pay[1].1 >= 1);
    assert_eq!(p.pops[0].stock[wool], 0, "unwanted wool was skipped");
    // Verify rounding up: total paid value >= quantity * price_milli, and 1 less salt would be < cost.
    let cost = u128::from(fills[0].quantity) * fills[0].price_milli;
    let w_barley = willing_price(200_000, u128::from(target(&r, &p, 0, "barley")), 2);
    let w_salt = willing_price(20_000, u128::from(target(&r, &p, 0, "white_fish")), 10);
    let paid_val = 2 * w_barley + u128::from(pay[1].1) * w_salt;
    assert!(paid_val >= cost);
    assert!(2 * w_barley + u128::from(pay[1].1 - 1) * w_salt < cost);
}

#[test]
fn paying_from_own_open_sale_in_both_settle_orders() {
    // Order A (payment settles first, own sale settles second -> own sale shrinks):
    //   Pop 0 (status 0) posts grain (Sale #0); Pop 1 (status 100) posts 10 salt (Sale #1) and
    //   bids on Sale #0 paying in salt; Pop 2 (status 200) bids on Sale #1 for all 10 salt.
    //   Sale #0 settles first -> Pop 1 pays some salt -> Sale #1 shrinks so Pop 2 only gets what's left!
    // Order B (own sale settles first, payment settles second -> later payment refused):
    //   Pop 0 (status 0) posts 10 salt (Sale #0); Pop 1 (status 100) posts grain (Sale #1);
    //   Pop 2 (status 200) buys ALL 10 salt from Sale #0 -> Pop 0 has 0 salt left -> Pop 0's payment
    //   for grain is refused (Pop 0 gets 0 grain)!
    for own_sale_first in [false, true] {
        let mut r = clean_market_rules();
        let grain = good(&r, "oats");
        let salt = good(&r, "white_fish");
        let barley = good(&r, "barley");
        r.goods[grain].base_price = 100;
        r.goods[salt].base_price = 100;
        r.goods[barley].base_price = 50;
        let mut p = place(&r, 3);
        small(&mut p, 10);
        settle_the_rest(&r, &mut p, &["oats", "white_fish", "barley"]);
        set_price(&r, &mut p, "oats", 100);
        set_price(&r, &mut p, "white_fish", 100);
        // One barley is worth about one salt, so any amount of salt has a fair payment.
        set_price(&r, &mut p, "barley", 78);

        if own_sale_first {
            // Pop 0 (status 0) sells 10 salt & wants grain (and barley); Pop 1 (status 100) sells grain (wants salt);
            // Pop 2 (status 200) wants all 10 salt (pays barley).
            // Round 1: Pop 0 posts 10 salt (Sale #0); Pop 1 posts grain (Sale #1); Pop 2 bids on Sale #0 for 10 salt.
            // Settlement: Sale #0 sells all 10 salt to Pop 2 -> Pop 0 now has 0 salt left!
            // Round 2: Pop 0 tries to bid on Sale #1 (grain) -> Pop 1 wants only salt, Pop 0 has 0 salt -> refused!
            p.pops[0].consumption.status_pm = 0;
            p.pops[1].consumption.status_pm = 100;
            p.pops[2].consumption.status_pm = 200;
            spare(&r, &mut p, 0, "white_fish", 10);
            want(&r, &mut p, 0, "oats", 4);
            want(&r, &mut p, 0, "barley", 10);
            spare(&r, &mut p, 1, "oats", 100);
            spare(&r, &mut p, 1, "barley", 0);
            want(&r, &mut p, 1, "white_fish", 10);
            spare(&r, &mut p, 2, "oats", 0);
            want(&r, &mut p, 2, "white_fish", 10);
            spare(&r, &mut p, 2, "barley", 40);
            ample_pool(&mut r, &mut p);

            let fills = run_single(&r, &mut p);
            assert_eq!(
                fills.len(),
                1,
                "only Pop 0's salt sale filled; Pop 0's grain purchase refused"
            );
            assert_eq!(fills[0].seller, ParticipantKind::Pop(0));
            assert_eq!(fills[0].buyer, ParticipantKind::Pop(2));
            assert_eq!(fills[0].quantity, 10);
        } else {
            // Pop 0 (status 0) sells grain; Pop 1 (status 100) sells 10 salt & buys grain; Pop 2 (status 200) buys salt paying barley.
            p.pops[0].consumption.status_pm = 0;
            p.pops[1].consumption.status_pm = 100;
            p.pops[2].consumption.status_pm = 200;
            spare(&r, &mut p, 0, "oats", 100);
            spare(&r, &mut p, 0, "barley", 0);
            want(&r, &mut p, 0, "white_fish", 4);
            // Oats gap (10 * 100 = 1000) exceeds barley gap (12 * 78 = 936) so Pop 1 bids on
            // Pop 0's oats even with Pop 2's barley already posted in Round 1; give salt base_price 200
            // so Pop 1's budget (2000) fully funds both wants (1000 + 600) and Pop 2 buys all remaining salt.
            r.goods[salt].base_price = 200;
            spare(&r, &mut p, 1, "white_fish", 10);
            want(&r, &mut p, 1, "oats", 10);
            want(&r, &mut p, 1, "barley", 12);
            spare(&r, &mut p, 2, "oats", 0);
            want(&r, &mut p, 2, "white_fish", 10);
            spare(&r, &mut p, 2, "barley", 40);
            ample_pool(&mut r, &mut p);

            let fills = run_single(&r, &mut p);
            assert!(fills.len() >= 2);
            assert_eq!(
                fills[0].seller,
                ParticipantKind::Pop(0),
                "grain settled first"
            );
            let salt_paid = fills[0].payment[0].1;
            assert!(
                salt_paid > 0 && salt_paid < 10,
                "salt_paid={salt_paid}, fills={fills:?}"
            );
            assert_eq!(
                fills[1].seller,
                ParticipantKind::Pop(1),
                "own salt sale settled second"
            );
            assert_eq!(
                fills[1].quantity,
                10 - salt_paid,
                "own salt sale shrank by the payment already taken"
            );
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Tests volume cut, weight cut, and single-place pool exhaustion with active neighbour in one test."
)]
fn pool_cuts_by_volume_then_weight_and_full_pool_stops_only_that_place() {
    // 1. Cut by volume (weight huge).
    {
        let mut r = clean_market_rules();
        let oats = good(&r, "oats");
        let fish = good(&r, "white_fish");
        r.goods[oats].volume_ml = 10_000;
        r.goods[oats].weight_g = 100;
        r.goods[fish].volume_ml = 5_000;
        r.goods[fish].weight_g = 100;
        let mut p = place(&r, 2);
        small(&mut p, 10);
        settle_the_rest(&r, &mut p, &["oats", "white_fish"]);
        set_price(&r, &mut p, "oats", 100);
        set_price(&r, &mut p, "white_fish", 100);
        p.pops[0].consumption.status_pm = 0;
        p.pops[1].consumption.status_pm = 100;
        spare(&r, &mut p, 0, "oats", 20);
        want(&r, &mut p, 0, "white_fish", 20);
        want(&r, &mut p, 1, "oats", 20);
        spare(&r, &mut p, 1, "white_fish", 20);
        // Volume pool 30_000 ml (fits 2 oats [20 L] + 2 fish [10 L] = 30 L, NOT 3 oats [30 L] + fish).
        exact_pool(&mut r, &mut p, 30_000, 1_000_000_000);
        let fills = run_single(&r, &mut p);
        assert_eq!(fills.len(), 1);
        assert!(
            fills[0].quantity <= 2,
            "volume pool cut trade: {}",
            fills[0].quantity
        );
        assert!(fills[0].quantity >= 1);
    }
    // 2. Cut by weight (volume huge).
    {
        let mut r = clean_market_rules();
        let oats = good(&r, "oats");
        let fish = good(&r, "white_fish");
        r.goods[oats].volume_ml = 100;
        r.goods[oats].weight_g = 10_000;
        r.goods[fish].volume_ml = 100;
        r.goods[fish].weight_g = 5_000;
        let mut p = place(&r, 2);
        small(&mut p, 10);
        settle_the_rest(&r, &mut p, &["oats", "white_fish"]);
        set_price(&r, &mut p, "oats", 100);
        set_price(&r, &mut p, "white_fish", 100);
        p.pops[0].consumption.status_pm = 0;
        p.pops[1].consumption.status_pm = 100;
        spare(&r, &mut p, 0, "oats", 20);
        want(&r, &mut p, 0, "white_fish", 20);
        want(&r, &mut p, 1, "oats", 20);
        spare(&r, &mut p, 1, "white_fish", 20);
        exact_pool(&mut r, &mut p, 1_000_000_000, 30_000);
        let fills = run_single(&r, &mut p);
        assert_eq!(fills.len(), 1);
        assert!(
            fills[0].quantity <= 2,
            "weight pool cut trade: {}",
            fills[0].quantity
        );
        assert!(fills[0].quantity >= 1);
    }
    // 3. Full pool at Place A stops A's sales while neighbouring Place B's sales continue!
    {
        let mut r = clean_market_rules();
        let oats = good(&r, "oats");
        let fish = good(&r, "white_fish");
        r.goods[oats].base_price = 100;
        r.goods[fish].base_price = 100;
        r.goods[oats].volume_ml = 1_000;
        r.goods[oats].weight_g = 1_000;
        r.goods[fish].volume_ml = 1_000;
        r.goods[fish].weight_g = 1_000;
        let mut a = place(&r, 2);
        a.id = "a".into();
        let mut b = place(&r, 2);
        b.id = "b".into();
        for pl in [&mut a, &mut b] {
            small(pl, 10);
            settle_the_rest(&r, pl, &["oats", "white_fish"]);
            set_price(&r, pl, "oats", 100);
            set_price(&r, pl, "white_fish", 100);
            pl.pops[0].consumption.status_pm = 0;
            pl.pops[1].consumption.status_pm = 100;
            spare(pl_r(&r), pl, 0, "oats", 10);
            want(pl_r(&r), pl, 0, "white_fish", 10);
            want(pl_r(&r), pl, 1, "oats", 10);
            spare(pl_r(&r), pl, 1, "white_fish", 10);
        }
        // Place A has 0 pool (no buildings); Place B has ample pool.
        let farm = r.buildings.iter_mut().find(|x| x.id == "farm").unwrap();
        farm.market_capacity_ml_per_unit = 1_000_000;
        farm.market_capacity_g_per_unit = 1_000_000;
        let fb = add_building(&r, &mut b, "farm", 1);
        own(&mut b, fb, 0, 1);
        assert_eq!(
            PlacePool::for_place(&r, &a),
            PlacePool {
                volume_ml: 0,
                weight_g: 0
            }
        );

        let neighbours = BTreeMap::from([
            (
                "a".into(),
                vec![NearbyPlace {
                    id: "b".into(),
                    distance_m: 1000,
                }],
            ),
            (
                "b".into(),
                vec![NearbyPlace {
                    id: "a".into(),
                    distance_m: 1000,
                }],
            ),
        ]);
        let mut state = fixtures::world(vec![a, b]);
        let prices = vec![
            state.places[0].prices_milli.clone(),
            state.places[1].prices_milli.clone(),
        ];
        let outcome =
            run_noon_market_traced(&r, &mut state, &prices, &neighbours, 0, None).unwrap();
        assert!(
            outcome.trace.iter().all(|f| f.seller_place == 1),
            "Place A (0 pool) made no sales"
        );
        assert!(
            outcome.trace.iter().any(|f| f.seller_place == 1),
            "Place B's sales went on"
        );
    }
}
