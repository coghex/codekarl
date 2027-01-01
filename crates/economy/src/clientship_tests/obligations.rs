//! Clientship eligibility, renders, fiefs and ending obligations.

use super::*;

pub(super) fn clientship_world(
    rules: &Rules,
    client_culture: &str,
    lord_culture: &str,
    client_people: u64,
    lord_cattle: u64,
    client_credit: u16,
) -> EconomyState {
    let mut place = fixtures::place(rules, 2);
    place.id = "seat".to_owned();
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
    }
    place.pops[0].id = ck_sim::pop_id(1);
    place.pops[0].kind = "peasant".to_owned();
    place.pops[0].culture = client_culture.to_owned();
    let men = client_people / 2;
    set_pop_people(&mut place.pops[0], men, client_people - men);
    set_security(&mut place.pops[0], 490, 600);

    place.pops[1].id = ck_sim::pop_id(2);
    place.pops[1].kind = "noble".to_owned();
    place.pops[1].culture = lord_culture.to_owned();
    set_pop_people(&mut place.pops[1], 10, 10);

    let cattle = species_index(rules, "cattle");
    let demesne_def = rules
        .buildings
        .iter()
        .find(|b| b.id == "demesne")
        .expect("demesne exists");
    let cattle_method = demesne_def
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("cattle"))
        .expect("cattle herding exists");
    let mut demesne_levels = vec![0; demesne_def.methods.len()];
    demesne_levels[cattle_method] = 1;
    let mut lord_herds = vec![0; rules.herd_species.len()];
    lord_herds[cattle] = lord_cattle;
    let mut demesne = make_building(rules, "demesne", &demesne_levels, 2, lord_herds);
    assert!(demesne.employment[1].add_sex_job("herder", Sex::Man, 2));
    add_building(&mut place, demesne);

    // Client farm with plenty of room for cattle.
    let farm_def = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .expect("farm exists");
    let farm_cattle = farm_def
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("cattle"))
        .expect("farm cattle herding");
    let mut farm_levels = vec![0; farm_def.methods.len()];
    farm_levels[farm_cattle] = 2;
    let mut farm = make_building(
        rules,
        "farm",
        &farm_levels,
        2,
        vec![0; rules.herd_species.len()],
    );
    let men_herders = 4_u64.min(men);
    if men_herders > 0 {
        assert!(farm.employment[0].add_sex_job("peasant_labour", Sex::Man, men_herders));
    }
    if 4 > men_herders {
        assert!(farm.employment[0].add_sex_job("peasant_labour", Sex::Woman, 4 - men_herders));
    }
    add_building(&mut place, farm);

    let mut contracts = ContractBook::default();
    contracts
        .credit
        .insert(place.pops[0].id, Credit::new(client_credit).unwrap());
    contracts
        .credit
        .insert(place.pops[1].id, Credit::new(500).unwrap());

    EconomyState {
        places: vec![place],
        next_pop_serial: 3,
        contracts,
        ..EconomyState::default()
    }
}

#[test]
fn kinds_irish_and_dal_riatan_take_clientship_from_english_lord_while_english_peasant_seeks_none() {
    let rules = fixtures::shipped();
    let today = date(768, 11, 1);
    let now = GameTime::from_date(today).unwrap().hours();

    // Irish client takes free clientship from an English lord (gap 110 < 150).
    let mut state = clientship_world(&rules, "connachta", "northumbrian", 10, 40, 500);
    contracts::run_noon_stage(&rules, &mut state, today, &BTreeMap::new(), now).unwrap();
    assert_eq!(state.contracts.records.len(), 1);
    let record = state.contracts.records.values().next().unwrap();
    assert_eq!(record.kind, "free_clientship");
    assert_eq!(record.parties, [ck_sim::pop_id(2), ck_sim::pop_id(1)]);

    // Irish client takes base clientship from an English lord when gap >= 150.
    let mut state_base = clientship_world(&rules, "connachta", "northumbrian", 10, 40, 500);
    set_security(&mut state_base.places[0].pops[0], 450, 600);
    contracts::run_noon_stage(&rules, &mut state_base, today, &BTreeMap::new(), now).unwrap();
    assert_eq!(state_base.contracts.records.len(), 1);
    assert_eq!(
        state_base.contracts.records.values().next().unwrap().kind,
        "base_clientship"
    );

    // English peasant has no clientship kind to seek.
    let mut english = clientship_world(&rules, "northumbrian", "connachta", 10, 40, 500);
    contracts::run_noon_stage(&rules, &mut english, today, &BTreeMap::new(), now).unwrap();
    assert!(english.contracts.records.is_empty());

    // Dál Riatan client inherits the gaelic list.
    let mut dal_riata = clientship_world(&rules, "dal_riatan", "northumbrian", 10, 40, 500);
    contracts::run_noon_stage(&rules, &mut dal_riata, today, &BTreeMap::new(), now).unwrap();
    assert_eq!(dal_riata.contracts.records.len(), 1);
    assert_eq!(
        dal_riata.contracts.records.values().next().unwrap().kind,
        "free_clientship"
    );
}

#[test]
fn seeking_order_credit_active_limit_and_first_of_month_only() {
    let rules = fixtures::shipped();
    let first = date(768, 11, 1);
    let second = date(768, 11, 2);

    // Gap 110 (49 vs 60) -> free first.
    let mut state = clientship_world(&rules, "mumu", "mumu", 10, 40, 500);
    contracts::run_noon_stage(
        &rules,
        &mut state,
        first,
        &BTreeMap::new(),
        GameTime::from_date(first).unwrap().hours(),
    )
    .unwrap();
    assert_eq!(
        state.contracts.records.values().next().unwrap().kind,
        "free_clientship"
    );

    // Pop with an existing lord does not seek another on the next 1st.
    let next_first = date(768, 12, 1);
    contracts::run_noon_stage(
        &rules,
        &mut state,
        next_first,
        &BTreeMap::new(),
        GameTime::from_date(next_first).unwrap().hours(),
    )
    .unwrap();
    assert_eq!(state.contracts.records.len(), 1);

    // Gap >= 150 (45 vs 60) -> base first.
    let mut deep = clientship_world(&rules, "mumu", "mumu", 10, 40, 500);
    set_security(&mut deep.places[0].pops[0], 450, 600);
    contracts::run_noon_stage(
        &rules,
        &mut deep,
        first,
        &BTreeMap::new(),
        GameTime::from_date(first).unwrap().hours(),
    )
    .unwrap();
    assert_eq!(
        deep.contracts.records.values().next().unwrap().kind,
        "base_clientship"
    );

    // Credit 250 (< 300 free min) even at small gap -> can only ask for base.
    let mut low_credit = clientship_world(&rules, "mumu", "mumu", 10, 40, 250);
    contracts::run_noon_stage(
        &rules,
        &mut low_credit,
        first,
        &BTreeMap::new(),
        GameTime::from_date(first).unwrap().hours(),
    )
    .unwrap();
    assert_eq!(
        low_credit.contracts.records.values().next().unwrap().kind,
        "base_clientship"
    );

    // Seeking happens on the 1st only (2nd produces no match).
    let mut day_two = clientship_world(&rules, "mumu", "mumu", 10, 40, 500);
    contracts::run_noon_stage(
        &rules,
        &mut day_two,
        second,
        &BTreeMap::new(),
        GameTime::from_date(second).unwrap().hours(),
    )
    .unwrap();
    assert!(day_two.contracts.records.is_empty());
}

#[test]
fn acceptance_spare_cattle_minimum_credit_and_client_herd_room() {
    let rules = fixtures::shipped();
    let today = date(768, 11, 1);
    let now = GameTime::from_date(today).unwrap().hours();
    let cattle = species_index(&rules, "cattle");

    // 1 level of cattle_herding on demesne has maximum 25, ordinary line = 25 * 3 / 4 = 18 (or herd_standard_level).
    let probe = clientship_world(&rules, "mumu", "mumu", 10, 40, 500);
    let max = crate::herd_maximums(&rules, &probe.places[0].buildings[0]).unwrap()[cattle].unwrap();
    let line = crate::herd_standard_level(&rules, max);

    // Free clientship for 10 people needs 5 cows. A spare of line + 5 gives all five, line + 4 a fief of four (CK-708).
    let mut exact = clientship_world(&rules, "mumu", "mumu", 10, line + 5, 500);
    contracts::run_noon_stage(&rules, &mut exact, today, &BTreeMap::new(), now).unwrap();
    assert_eq!(exact.contracts.records.len(), 1);
    assert_eq!(exact.places[0].buildings[0].herds[cattle], line);
    assert_eq!(exact.places[0].buildings[1].herds[cattle], 5);

    let mut short = clientship_world(&rules, "mumu", "mumu", 10, line + 4, 500);
    contracts::run_noon_stage(&rules, &mut short, today, &BTreeMap::new(), now).unwrap();
    let part = short.contracts.records.values().next().unwrap();
    let herd = Resource::Herd(u32::try_from(cattle).unwrap());
    assert_eq!(part.directions[1].final_payment[&herd], 4);
    assert_eq!(short.places[0].buildings[0].herds[cattle], line);
    assert_eq!(short.places[0].buildings[1].herds[cattle], 4);

    // Client below minimum credit (190 < 200) is declined.
    let mut poor_credit = clientship_world(&rules, "mumu", "mumu", 10, line + 20, 190);
    contracts::run_noon_stage(&rules, &mut poor_credit, today, &BTreeMap::new(), now).unwrap();
    assert!(poor_credit.contracts.records.is_empty());

    // Client with no herd room takes nothing.
    let mut no_room = clientship_world(&rules, "mumu", "mumu", 10, line + 20, 500);
    let client_max =
        crate::herd_maximums(&rules, &no_room.places[0].buildings[1]).unwrap()[cattle].unwrap();
    no_room.places[0].buildings[1].herds[cattle] = client_max;
    contracts::run_noon_stage(&rules, &mut no_room, today, &BTreeMap::new(), now).unwrap();
    assert!(no_room.contracts.records.is_empty());
    assert_eq!(no_room.places[0].buildings[0].herds[cattle], line + 20);
}

#[test]
fn render_bundle_exact_value_carry_and_missing_good_redistribution() {
    let rules = fixtures::shipped();
    let base_kind = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "base_clientship")
        .unwrap();
    let mut place = fixtures::place(&rules, 1);
    let cattle = good_index(&rules, "cattle");
    let beef = good_index(&rules, "beef");
    let pork = good_index(&rules, "pork");
    let barley = good_index(&rules, "barley");
    let cow_milk = good_index(&rules, "cow_milk");

    // 100 cattle at price 7 (7_000 milli) = 700 value. Set clean prices for render goods.
    place.prices_milli[cattle] = 7_000;
    place.prices_milli[beef] = 1_000;
    place.prices_milli[pork] = 2_000;
    place.prices_milli[barley] = 3_000;
    place.prices_milli[cow_milk] = 1_000;
    for (idx, price) in [
        (cattle, 7_000),
        (beef, 1_000),
        (pork, 2_000),
        (barley, 3_000),
        (cow_milk, 1_000),
    ] {
        place.market.enter(u32::try_from(idx).unwrap(), price);
    }

    let bundle = build_render_bundle(&rules, &place, base_kind, 100, true).unwrap();
    // beef: 30% of 700 / 1 = 210 units -> 210_000_000 millionths
    // pork: 20% of 700 / 2 = 70 units -> 70_000_000 millionths
    // barley: 30% of 700 / 3 = 70 units -> 70_000_000 millionths
    // cow_milk: 20% of 700 / 1 = 140 units -> 140_000_000 millionths
    assert_eq!(
        bundle[&Resource::Good(u32::try_from(beef).unwrap())].base_millionths,
        210_000_000
    );
    assert_eq!(
        bundle[&Resource::Good(u32::try_from(pork).unwrap())].base_millionths,
        70_000_000
    );
    assert_eq!(
        bundle[&Resource::Good(u32::try_from(barley).unwrap())].base_millionths,
        70_000_000
    );
    assert_eq!(
        bundle[&Resource::Good(u32::try_from(cow_milk).unwrap())].base_millionths,
        140_000_000
    );

    // At 1% a month (10 pm): 210*0.01=2.1 beef, 70*0.01=0.7 pork, 70*0.01=0.7 barley, 140*0.01=1.4 milk
    // Total value/month = 2.1*1 + 0.7*2 + 0.7*3 + 1.4*1 = 2.1 + 1.4 + 2.1 + 1.4 = 7.0!
    // Over 10 months exact whole units (zero carry left): 21 beef, 7 pork, 7 barley, 14 cow_milk -> value 70 = 10 * 7!
    let rate_pm = u16::try_from(base_kind.rate_pm).unwrap();
    assert_eq!(rate_pm, 10, "a base client pays 1% of the fief a month");
    let mut carries = bundle.clone();
    let mut totals = [0_u64; 4];
    let goods = [beef, pork, barley, cow_milk];
    for _ in 0..10 {
        for (slot, &g) in goods.iter().enumerate() {
            let item = carries
                .get_mut(Resource::Good(u32::try_from(g).unwrap()))
                .unwrap();
            totals[slot] += item
                .carry
                .accrue(item.base_millionths, rate_pm, false)
                .unwrap();
        }
    }
    assert_eq!(totals, [21, 7, 7, 14]);
    for &g in &goods {
        assert_eq!(
            carries[&Resource::Good(u32::try_from(g).unwrap())]
                .carry
                .remainder_billionths(),
            0
        );
    }

    // Remove cow_milk from the place's market -> its 20% share spreads proportionally over beef(30), pork(20), barley(30) (sum=80).
    place.market.0.remove(&u32::try_from(cow_milk).unwrap());
    let spread = build_render_bundle(&rules, &place, base_kind, 100, true).unwrap();
    assert!(
        spread
            .get(Resource::Good(u32::try_from(cow_milk).unwrap()))
            .is_none()
    );
    // beef: 700 * 30 / 80 / 1 = 262.5 -> 262_500_000
    // pork: 700 * 20 / 80 / 2 = 87.5 -> 87_500_000
    // barley: 700 * 30 / 80 / 3 = 87.5 -> 87_500_000
    assert_eq!(
        spread[&Resource::Good(u32::try_from(beef).unwrap())].base_millionths,
        262_500_000
    );
    assert_eq!(
        spread[&Resource::Good(u32::try_from(pork).unwrap())].base_millionths,
        87_500_000
    );
    assert_eq!(
        spread[&Resource::Good(u32::try_from(barley).unwrap())].base_millionths,
        87_500_000
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercises fief spare caps, daily allowances, herd receipt and merge limits together."
)]
fn fiefs_live_spare_daily_allowance_after_due_payment_receipt_and_merge_limit() {
    let rules = fixtures::shipped();
    let cattle = species_index(&rules, "cattle");
    let today = date(768, 11, 1);
    let now = GameTime::from_date(today).unwrap().hours();

    // Set herd_standard_pm = 500 so max=10 -> line=5, max=20 -> line=10.
    let mut custom = rules.clone();
    custom.herd_standard_pm = 500;
    let farm_def = custom
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap();
    farm_def.herds.get_mut("cattle").unwrap().maximum = 10; // 1 level -> max 10, line 5; 2 levels -> max 20, line 10!
    let farm_cattle = farm_def
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("cattle"))
        .unwrap();
    let farm_methods_len = farm_def.methods.len();

    let mut place = fixtures::place(&custom, 3);
    place.id = "seat".to_owned();
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
    }
    place.pops[0].id = ck_sim::pop_id(1);
    place.pops[0].kind = "noble".to_owned();
    place.pops[0].culture = "mumu".to_owned();
    set_pop_people(&mut place.pops[0], 10, 10);

    // Two clients: each 10 people -> 10-head base fief (gap >= 150).
    for i in 1..=2 {
        place.pops[i].id = ck_sim::pop_id((1 + i) as u64);
        place.pops[i].kind = "peasant".to_owned();
        place.pops[i].culture = "mumu".to_owned();
        set_pop_people(&mut place.pops[i], 5, 5);
        set_security(&mut place.pops[i], 450, 600);
    }

    // Lord herd 0: 1 level (line 5), 20 heads -> 15 spare.
    let mut m1 = vec![0; farm_methods_len];
    m1[farm_cattle] = 1;
    let mut h1 = vec![0; custom.herd_species.len()];
    h1[cattle] = 20;
    let mut b0 = make_building(&custom, "farm", &m1, 3, h1);
    assert!(b0.employment[0].add_sex_job("peasant_labour", Sex::Man, 2));
    add_building(&mut place, b0);

    // Lord herd 1: 2 levels (line 10), 10 heads -> 0 spare.
    let mut m2 = vec![0; farm_methods_len];
    m2[farm_cattle] = 2;
    let mut h2 = vec![0; custom.herd_species.len()];
    h2[cattle] = 10;
    let mut b1 = make_building(&custom, "farm", &m2, 3, h2);
    assert!(b1.employment[0].add_sex_job("peasant_labour", Sex::Man, 4));
    add_building(&mut place, b1);

    // Client farms with room.
    for i in 1..=2 {
        let mut mc = vec![0; farm_methods_len];
        mc[farm_cattle] = 4;
        let mut bc = make_building(&custom, "farm", &mc, 3, vec![0; custom.herd_species.len()]);
        assert!(bc.employment[i].add_sex_job("peasant_labour", Sex::Man, 4));
        assert!(bc.employment[i].add_sex_job("peasant_labour", Sex::Woman, 4));
        add_building(&mut place, bc);
    }

    let mut contracts = ContractBook::default();
    for i in 0..3 {
        contracts
            .credit
            .insert(place.pops[i].id, Credit::new(500).unwrap());
    }
    let state = EconomyState {
        places: vec![place],
        next_pop_serial: 4,
        contracts: contracts.clone(),
        ..EconomyState::default()
    };

    let mut world = WorldAssets::new(&custom, &state, &contracts, now).unwrap();
    let caps = world
        .fief_caps(&contracts, ck_sim::pop_id(1), cattle)
        .unwrap();
    assert_eq!(caps[0], 15, "20 heads with line 5 gives 15 spare");
    assert_eq!(caps[1], 0, "10 heads with line 10 gives 0 spare");

    // 10-head fief draws only from herd 0 -> herd 0 drops to 10, herd 1 stays 10.
    let paid = world
        .transfer_fief_herd(&contracts, ck_sim::pop_id(1), ck_sim::pop_id(2), cattle, 10)
        .unwrap();
    assert_eq!(crate::animal_lots::heads(&paid), 10);
    assert_eq!(world.state.places[0].buildings[0].herds[cattle], 10);
    assert_eq!(world.state.places[0].buildings[1].herds[cattle], 10);

    // Second offer same day sees 5 spare.
    let caps_after = world
        .fief_caps(&contracts, ck_sim::pop_id(1), cattle)
        .unwrap();
    assert_eq!(caps_after[0], 5);
    assert_eq!(caps_after[1], 0);

    // Sole-owned herd of 20 with reserve 5 after due payment of 12 drawn earlier that day:
    // 8 heads left, 3 live spare, 8 allowance left -> cap is 3!
    let mut world2 = WorldAssets::new(&custom, &state, &contracts, now).unwrap();
    // Draw 12 heads via ordinary SettlementHost::transfer (a due payment earlier in the same stage).
    let due_paid = contracts::SettlementHost::transfer(
        &mut world2,
        ck_sim::pop_id(1),
        ck_sim::pop_id(2),
        Resource::Herd(u32::try_from(cattle).unwrap()),
        12,
    )
    .unwrap();
    assert_eq!(due_paid, 12);
    assert_eq!(world2.state.places[0].buildings[0].herds[cattle], 8);
    let caps2 = world2
        .fief_caps(&contracts, ck_sim::pop_id(1), cattle)
        .unwrap();
    assert_eq!(caps2[0], 3, "min(live spare 3, remaining allowance 8) == 3");
    let fief_ok = world2
        .transfer_fief_herd(&contracts, ck_sim::pop_id(1), ck_sim::pop_id(3), cattle, 3)
        .unwrap();
    assert_eq!(crate::animal_lots::heads(&fief_ok), 3);
    assert_eq!(world2.state.places[0].buildings[0].herds[cattle], 5);

    // Herd receiving 6 heads after stage opened: live spare rises, but cap stays at remaining allowance!
    let mut world3 = WorldAssets::new(&custom, &state, &contracts, now).unwrap();
    // Draw 12 from herd 0 (8 heads left, 8 allowance left), then receive 6 heads into herd 0 (14 heads, live spare 9, allowance 8).
    contracts::SettlementHost::transfer(
        &mut world3,
        ck_sim::pop_id(1),
        ck_sim::pop_id(2),
        Resource::Herd(u32::try_from(cattle).unwrap()),
        12,
    )
    .unwrap();
    world3.state.places[0].buildings[0].herds[cattle] += 6;
    let caps3 = world3
        .fief_caps(&contracts, ck_sim::pop_id(1), cattle)
        .unwrap();
    assert_eq!(
        caps3[0], 8,
        "live spare is 9 (14 - 5), but cap stays at remaining daily allowance 8"
    );

    // Merge giving a client one free and one base lord ends the newer!
    let mut merged_book = ContractBook::default();
    let older = merged_book
        .insert(Contract {
            kind: "free_clientship".to_owned(),
            parties: [ck_sim::pop_id(10), ck_sim::pop_id(1)],
            start: GameTime::from_date(date(768, 1, 1)).unwrap().hours(),
            number: 0,
            schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(84)).unwrap(),
            directions: Vec::new(),
        })
        .unwrap();
    let newer = merged_book
        .insert(Contract {
            kind: "base_clientship".to_owned(),
            parties: [ck_sim::pop_id(11), ck_sim::pop_id(1)],
            start: GameTime::from_date(date(768, 2, 1)).unwrap().hours(),
            number: 0,
            schedule: Schedule::new(date(768, 2, 1), Period::Monthly, Some(84)).unwrap(),
            directions: Vec::new(),
        })
        .unwrap();
    assert!(older < newer);
    let ends = merged_book
        .merge_limit_ends(ck_sim::pop_id(1), &rules.contract_kinds)
        .unwrap();
    assert_eq!(ends, vec![(newer, 1)]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercises client no-break rule and range-move forfeit vs close-out fixtures."
)]
fn breaking_client_cannot_break_and_range_moves_forfeit_vs_close_out() {
    let rules = fixtures::shipped();
    for id in ["free_clientship", "base_clientship"] {
        let kind = rules.contract_kinds.iter().find(|k| k.id == id).unwrap();
        assert_eq!(kind.breakable_sides, [false, false]);
    }

    let cattle = species_index(&rules, "cattle");
    let cattle_res = Resource::Herd(u32::try_from(cattle).unwrap());
    let first = date(768, 11, 1);

    // Build two places 40 km apart (beyond 30 km range).
    let make_pair = || {
        let mut p0 = fixtures::place(&rules, 2);
        p0.id = "home".to_owned();
        p0.buildings.clear();
        for pop in &mut p0.pops {
            pop.employment.clear();
        }
        p0.pops[0].id = ck_sim::pop_id(1);
        p0.pops[0].kind = "noble".to_owned();
        p0.pops[0].culture = "mumu".to_owned();
        set_pop_people(&mut p0.pops[0], 10, 10);
        p0.pops[1].id = ck_sim::pop_id(2);
        p0.pops[1].kind = "peasant".to_owned();
        p0.pops[1].culture = "mumu".to_owned();
        set_pop_people(&mut p0.pops[1], 5, 5);

        let farm_def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
        let farm_cattle = farm_def
            .methods
            .iter()
            .position(|m| m.herding.as_deref() == Some("cattle"))
            .unwrap();
        let mut ml = vec![0; farm_def.methods.len()];
        ml[farm_cattle] = 2;
        let mut lord_b = make_building(&rules, "farm", &ml, 2, vec![0; rules.herd_species.len()]);
        assert!(lord_b.employment[0].add_sex_job("peasant_labour", Sex::Man, 4));
        add_building(&mut p0, lord_b);
        let mut client_herds = vec![0; rules.herd_species.len()];
        client_herds[cattle] = 10;
        let mut client_b = make_building(&rules, "farm", &ml, 2, client_herds);
        assert!(client_b.employment[1].add_sex_job("peasant_labour", Sex::Man, 4));
        add_building(&mut p0, client_b);

        let mut p1 = fixtures::place(&rules, 0);
        p1.id = "far".to_owned();

        let mut contracts = ContractBook::default();
        contracts
            .credit
            .insert(ck_sim::pop_id(1), Credit::new(500).unwrap());
        contracts
            .credit
            .insert(ck_sim::pop_id(2), Credit::new(500).unwrap());
        let fief = OrderedBundle::new(vec![BundleItem {
            resource: cattle_res,
            value: 10,
        }])
        .unwrap();
        contracts
            .insert(Contract {
                kind: "base_clientship".to_owned(),
                parties: [ck_sim::pop_id(1), ck_sim::pop_id(2)],
                start: GameTime::from_date(date(768, 3, 1)).unwrap().hours(),
                number: 0,
                schedule: Schedule::new(date(768, 3, 1), Period::Monthly, Some(84)).unwrap(),
                directions: vec![
                    Direction {
                        given_value: 0,
                        value_ahead: 0,
                        payer: 0,
                        initial: fief.clone(),
                        final_payment: OrderedBundle::default(),
                        term: OrderedBundle::default(),
                        principal: OrderedBundle::default(),
                        rate_pm: 0,
                        term_due_once: false,
                    },
                    Direction {
                        given_value: 0,
                        value_ahead: 0,
                        payer: 1,
                        initial: OrderedBundle::default(),
                        final_payment: fief,
                        term: OrderedBundle::default(),
                        principal: OrderedBundle::default(),
                        rate_pm: 20,
                        term_due_once: false,
                    },
                ],
            })
            .unwrap();
        let nearby = BTreeMap::from([
            (
                "home".to_owned(),
                vec![NearbyPlace {
                    id: "far".to_owned(),
                    distance_m: 40_000,
                }],
            ),
            (
                "far".to_owned(),
                vec![NearbyPlace {
                    id: "home".to_owned(),
                    distance_m: 40_000,
                }],
            ),
        ]);
        (
            EconomyState {
                places: vec![p0, p1],
                next_pop_serial: 3,
                contracts,
                ..EconomyState::default()
            },
            nearby,
        )
    };

    // 1. Lord moving out of range forfeits the cattle (client keeps all 10).
    let (mut state_lord_move, nearby) = make_pair();
    let locs = BTreeMap::from([
        (ck_sim::pop_id(1), "home".to_owned()),
        (ck_sim::pop_id(2), "home".to_owned()),
    ]);
    state_lord_move
        .contracts
        .note_movement(ck_sim::pop_id(1), ck_sim::pop_id(99), "far", &locs)
        .unwrap();
    contracts::run_noon_stage(
        &rules,
        &mut state_lord_move,
        first,
        &nearby,
        GameTime::from_date(first).unwrap().hours(),
    )
    .unwrap();
    assert!(state_lord_move.contracts.records.is_empty());
    assert_eq!(state_lord_move.places[0].buildings[1].herds[cattle], 10);
    assert_eq!(state_lord_move.places[0].buildings[0].herds[cattle], 0);

    // 2. Client moving out of range closes out (cattle go back to lord).
    let (mut state_client_move, nearby) = make_pair();
    state_client_move
        .contracts
        .note_movement(ck_sim::pop_id(2), ck_sim::pop_id(99), "far", &locs)
        .unwrap();
    contracts::run_noon_stage(
        &rules,
        &mut state_client_move,
        first,
        &nearby,
        GameTime::from_date(first).unwrap().hours(),
    )
    .unwrap();
    assert!(state_client_move.contracts.records.is_empty());
    assert_eq!(state_client_move.places[0].buildings[0].herds[cattle], 10);
    assert_eq!(state_client_move.places[0].buildings[1].herds[cattle], 0);
}
