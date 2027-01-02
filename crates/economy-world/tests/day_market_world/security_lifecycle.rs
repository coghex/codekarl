//! Whole-day security lifecycle tests (moved from `ck-economy` in CK-924).

use super::security_support::{
    basic_world, clientship_kind, date, make_contract, set_pop_people, shipped_rules,
};
use super::*;

use ck_economy::internal::contract_tests::satisfaction_adjusted;
use contracts::{ContractBook, Credit};
use population::{EmploymentChoice, Population, Sex};
use security::{Modifier, ModifierSource, PlaceRecord, sample_world};
use std::collections::BTreeMap;

#[test]
fn monthly_pass_samples_status_before_security_in_the_same_snapshot() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .retain(|kind| kind.id != "base_clientship");
    rules
        .contract_kinds
        .push(clientship_kind("base_clientship", 250, None, None));
    let mut state = basic_world(&rules, 2);
    state.places[0].pops[0].kind = "peasant".to_owned();
    state.places[0].pops[1].kind = "noble".to_owned();
    set_pop_people(&mut state.places[0].pops[0], 60, 40);
    set_pop_people(&mut state.places[0].pops[1], 10, 0);
    // Set stale status_pm = 0 on the noble, but give the noble 100% luxuries (1000‰ -> 10% share = 100‰ status -> +1 strength!).
    state.places[0].pops[1].consumption.status = None;
    state.places[0].pops[1].consumption.status_pm = 0;
    state.places[0].pops[1].consumption.luxuries_pm = 1000;
    let client = state.places[0].pops[0].id;
    let lord = state.places[0].pops[1].id;
    state
        .contracts
        .insert(make_contract(
            0,
            "base_clientship",
            lord,
            client,
            date(768, 10, 1),
        ))
        .unwrap();

    run_daily_economy(&rules, &mut state, date(768, 11, 1)).unwrap();
    // Gaelic noble with 100% luxuries gets status_pm = 100 in pass 1a -> protector strength = +10‰ -> security = 500 + 250 + 10 = 760‰!
    assert_eq!(state.places[0].pops[1].consumption.status_pm, 100);
    assert_eq!(state.places[0].pops[0].consumption.security_pm, 760);
}

fn open_farm_building(rules: &Rules) -> BuildingState {
    let farm_methods = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .len();
    let mut method_levels = vec![0; farm_methods];
    method_levels[0] = 1;
    BuildingState {
        form: BuildingForm::WattleClay,
        condition: building_condition::StructuralCondition::default(),
        kind: "farm".to_owned(),
        levels: 1,
        units: 5,
        method_levels,
        level_records: vec![LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: boat_wear::BoatWear::default(),
            paused: false,
            number: 0,
            method: 0,
            ground: Some("pasture".to_owned()),
            paydays: MATURE_PAYDAYS,
            paydays_at_pause: None,
            paused_month: None,
            unpaid_work: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
        }]
        .into(),
        herds: vec![0; rules.herd_species.len()],
        employment: vec![Employment::default()],
        stock: vec![0; rules.goods.len()],
        monthly_make: BTreeMap::new(),
        workers_part: WorkersPart::default(),
        digging: Digging::default(),
        storehouse_accounts: None,
        production_carries: Vec::new(),
        method_suitability: Vec::new(),
        herd_birth_carries: vec![0; rules.herd_species.len()],
        herd_death_carries: vec![0; rules.herd_species.len()],
        recipe_state: RecipeState::default(),
        herd_product_carries: vec![0; 2],
        herd_grazing_sums: vec![0; rules.herd_species.len()],
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        wage_offers: BTreeMap::from([("peasant_labour".to_owned(), 1_000)]),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),
        fee_pending: vec![0; rules.goods.len()],
        last_made: vec![0; rules.goods.len()],
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; 12],
        paid_years: vec![0; 12],
        storage: None,
        owner_type: None,
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: LocalTools::default(),
        heir: None,
        opening_owner: None,
        abandoned: false,
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "The end-to-end test verifies snapshot, movement creation, drift baseline, and reload together."
)]
#[test]
fn new_pop_created_after_snapshot_gets_place_modifiers_before_drift_and_survives_reload() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .retain(|kind| kind.id != "base_clientship");
    rules
        .contract_kinds
        .push(clientship_kind("base_clientship", 250, None, None));

    // Source place has a protected peasant pop; destination place has >1,000 people and 1 homicide
    // in its 12-month record, plus a farm with an open peasant_labour vacancy.
    let mut source = place(&rules, 2);
    source.id = "src".to_owned();
    source.pops[0].id = ck_sim::pop_id(1);
    source.pops[0].kind = "peasant".to_owned();
    source.pops[0].culture = "connachta".to_owned();
    source.pops[0].consumption.necessities_pm = 1000;
    source.pops[0].consumption.satisfaction = 9;
    set_pop_people(&mut source.pops[0], 60, 40);
    source.pops[1].id = ck_sim::pop_id(2);
    source.pops[1].kind = "noble".to_owned();
    source.pops[1].culture = "connachta".to_owned();
    set_pop_people(&mut source.pops[1], 12, 8);

    let mut dest = place(&rules, 1);
    dest.id = "dst".to_owned();
    dest.pops[0].id = ck_sim::pop_id(3);
    dest.pops[0].kind = "noble".to_owned();
    dest.pops[0].culture = "connachta".to_owned();
    set_pop_people(&mut dest.pops[0], 700, 500); // 1200 people -> +5 HomeStrength
    dest.security = PlaceRecord::for_month(768, 10);
    assert!(dest.security.violence.record_homicide()); // 1 homicide / 1200 -> 0 debuff; add 2nd -> 2*1000/1200 = 1 -> -10‰
    assert!(dest.security.violence.record_homicide());
    dest.pops[0].employment.push(Employment::default());
    dest.buildings.push(open_farm_building(&rules));

    let mut contracts = ContractBook::default();
    for id in [ck_sim::pop_id(1), ck_sim::pop_id(2), ck_sim::pop_id(3)] {
        contracts.credit.insert(id, Credit::new(500).unwrap());
    }
    contracts
        .insert(make_contract(
            0,
            "base_clientship",
            ck_sim::pop_id(2),
            ck_sim::pop_id(1),
            date(768, 10, 1),
        ))
        .unwrap();
    let mut state = EconomyState {
        places: vec![source, dest],
        next_pop_serial: 4,
        contracts,
        ..EconomyState::default()
    };

    // Take the 1st's snapshot (records dest's snapshot_people = 1200 and rolls violence).
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[0].consumption.security_pm, 750);
    let existing_dst_sec = state.places[1].pops[0].consumption.security.clone();

    // After the snapshot, movers from src's protected peasant pop form a new peasant pop at dst.
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &state).unwrap();
    let named_src = Population::default();
    let primaries = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Unemployed,
    }];
    let request = place_movement::RemoteMove {
        source_place: 0,
        source_pop: 0,
        destination_place: 1,
        destination_kind: "peasant",
        destination_building: 0,
        destination_job: "peasant_labour",
        named: &named_src,
        primaries: &primaries,
        alone: false,
        degree_hours: 0,
    };
    let (_, new_slot, created) =
        place_movement::move_remote_primary_deferred(&rules, &mut state, &request, &mut ledger)
            .unwrap();
    assert!(created);
    let named_all = vec![
        vec![Population::default(); state.places[0].pops.len()],
        vec![Population::default(); state.places[1].pops.len()],
    ];
    ledger.settle(&rules, &mut state, &named_all).unwrap();

    // New peasant pop has 500 + 50 (HomeStrength) - 10 (Violence: floor(2000/1200)=1) = 540‰,
    // NO protection, wanted 600‰! Existing pops keep their monthly snapshot.
    let new_pop = &state.places[1].pops[new_slot];
    assert_eq!(new_pop.consumption.security_pm, 540);
    let snap = new_pop.consumption.security.as_ref().unwrap();
    assert_eq!(snap.wanted_pm, 600);
    assert_eq!(
        snap.modifiers,
        vec![
            Modifier {
                source: ModifierSource::HomeStrength,
                amount_pm: 50,
            },
            Modifier {
                source: ModifierSource::Violence,
                amount_pm: -10,
            },
        ]
    );
    assert_eq!(
        state.places[1].pops[0].consumption.security,
        existing_dst_sec
    );

    // Its satisfaction cost uses the 60‰ gap: 30 * 60 / 1000 = 1 point.
    let kind = rules.pop_types.iter().find(|k| k.id == "peasant").unwrap();
    let needs = [
        new_pop.consumption.necessities_pm,
        new_pop.consumption.niceties_pm,
        new_pop.consumption.luxuries_pm,
    ];
    let expected_eq = satisfaction_adjusted(
        kind,
        needs,
        new_pop.consumption.status.as_ref(),
        rules.status_pts,
        Some(snap),
        rules.security_pts,
    );
    let plain_eq = satisfaction_adjusted(
        kind,
        needs,
        new_pop.consumption.status.as_ref(),
        rules.status_pts,
        None,
        rules.security_pts,
    );
    assert_eq!(expected_eq, plain_eq - 1);
    assert_eq!(satisfaction_equilibrium(&rules, new_pop), Some(expected_eq));

    // Run the actual production monthly drift on the 1st and verify satisfaction itself drops
    // from 9 to 8 (target -1 -> delta -10 * 100 = -1000 -> -1 point), whereas without security
    // (target 0 -> delta -9 * 100 = -900) satisfaction would stay at 9!
    let mut drifted = state.clone();
    let mut ledger_prod = ProductionLedger::new(rules.goods.len(), rules.herd_species.len());
    for p in &drifted.places {
        let mut place_ledger =
            PlaceProductionLedger::new(&p.id, rules.goods.len(), rules.herd_species.len());
        place_ledger.stock_after = ck_economy::internal::total_stored_goods(&rules, p).unwrap();
        ledger_prod.places.push(place_ledger);
        ledger_prod.intake_pm.push(vec![0; p.pops.len()]);
    }
    let named_map = BTreeMap::from([
        (
            "src".to_owned(),
            vec![Population::default(); drifted.places[0].pops.len()],
        ),
        (
            "dst".to_owned(),
            vec![Population::default(); drifted.places[1].pops.len()],
        ),
    ]);
    let prices: Vec<Vec<u64>> = drifted
        .places
        .iter()
        .map(|p| p.prices_milli.clone())
        .collect();
    let quality = BTreeMap::from([
        ("src".to_owned(), FarmlandQuality::uniform(550)),
        ("dst".to_owned(), FarmlandQuality::uniform(550)),
    ]);
    let shelter = BTreeMap::from([("src".to_owned(), 0), ("dst".to_owned(), 0)]);
    let degree_hours = BTreeMap::from([("src".to_owned(), 0), ("dst".to_owned(), 0)]);
    let nearby = BTreeMap::new();
    place_hiring::monthly_phase(
        &rules,
        &mut drifted,
        &mut ledger_prod,
        &place_hiring::MonthlyInputs {
            date: date(768, 11, 1),
            named: &named_map,
            shelter: &shelter,
            nearby: &nearby,
            prices: &prices,
            quality: &quality,
            degree_hours: &degree_hours,
        },
    )
    .unwrap();
    let drifted_new = &drifted.places[1].pops[new_slot];
    assert_eq!(
        drifted_new.consumption.satisfaction, 8,
        "production monthly drift must apply the new pop's -1 security cost (9 -> 8)"
    );
    assert_eq!(drifted_new.consumption.drift_carries[3], 0);

    // Reload preserves security, modifiers, drifted satisfaction, and equilibrium.
    let reloaded = EconomyState::from_bytes(&drifted.to_bytes().unwrap()).unwrap();
    assert_eq!(
        reloaded.places[1].pops[new_slot].consumption.security,
        drifted_new.consumption.security
    );
    assert_eq!(
        reloaded.places[1].pops[new_slot].consumption.satisfaction,
        8
    );
    assert_eq!(
        satisfaction_equilibrium(&rules, &reloaded.places[1].pops[new_slot]),
        Some(expected_eq)
    );
}

#[test]
fn monthly_phase_creates_new_pop_and_drifts_satisfaction_with_its_security() {
    let mut rules = shipped_rules();
    // Give labourers a wanted security of 600 so a newly hired labourer pop at a small place
    // (security 500, gap 100‰ -> -3 satisfaction cost) has a clear -3 drift target.
    rules
        .security_wanted
        .entry("connachta".to_owned())
        .or_default()
        .insert("labourer".to_owned(), 600);
    let mut place = place(&rules, 1);
    place.id = "fort".to_owned();
    place.pops[0].id = ck_sim::pop_id(1);
    place.pops[0].kind = "peasant".to_owned();
    place.pops[0].culture = "connachta".to_owned();
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.niceties_pm = 300;
    place.pops[0].consumption.satisfaction = 7;
    set_pop_people(&mut place.pops[0], 100, 60);
    // Require labourers for the lumber camp so monthly_phase must create a brand-new labourer pop.
    let camp_def = rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    camp_def.methods[0].jobs[0].pop_types = vec!["labourer".to_owned()];
    let mut method_levels = vec![0; camp_def.methods.len()];
    method_levels[0] = 1;
    let job_ids: Vec<String> = camp_def.methods[0]
        .jobs
        .iter()
        .map(|job| job.id.clone())
        .collect();
    let mut camp = open_farm_building(&rules);
    camp.kind = "lumber_camp".to_owned();
    camp.method_levels = method_levels;
    camp.level_records[0].ground = Some("forest".to_owned());
    camp.wage_offers.clear();
    for job_id in job_ids {
        camp.wage_offers.insert(job_id, 10_000_000);
    }
    place.pops[0].employment.push(Employment::default());
    place.buildings.push(camp);
    let mut state = EconomyState {
        places: vec![place],
        next_pop_serial: 2,
        contracts: ContractBook::default(),
        ..EconomyState::default()
    };
    state
        .contracts
        .credit
        .insert(ck_sim::pop_id(1), Credit::new(500).unwrap());

    // 1st snapshot samples the existing peasant pop and records snapshot_people = 160.
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops.len(), 1);

    // Run production monthly_phase on the 1st: hiring moves peasants into a newly created
    // labourer pop, sample_new_pop computes its security (500 vs wanted 600 -> -3 cost), and
    // production drift runs in the same call: satisfaction 7 -> 6 (delta -10 * 100 = -1000).
    let mut prod = ProductionLedger::new(rules.goods.len(), rules.herd_species.len());
    let mut pl = PlaceProductionLedger::new("fort", rules.goods.len(), rules.herd_species.len());
    pl.stock_after = ck_economy::internal::total_stored_goods(&rules, &state.places[0]).unwrap();
    prod.places.push(pl);
    prod.intake_pm.push(vec![0; state.places[0].pops.len()]);
    let named = BTreeMap::from([("fort".to_owned(), vec![Population::default()])]);
    let prices = vec![state.places[0].prices_milli.clone()];
    let quality = BTreeMap::from([("fort".to_owned(), FarmlandQuality::uniform(550))]);
    let shelter = BTreeMap::from([("fort".to_owned(), 0)]);
    let degree_hours = BTreeMap::from([("fort".to_owned(), 0)]);
    let nearby = BTreeMap::new();
    place_hiring::monthly_phase(
        &rules,
        &mut state,
        &mut prod,
        &place_hiring::MonthlyInputs {
            date: date(768, 11, 1),
            named: &named,
            shelter: &shelter,
            nearby: &nearby,
            prices: &prices,
            quality: &quality,
            degree_hours: &degree_hours,
        },
    )
    .unwrap();

    assert_eq!(
        state.places[0].pops.len(),
        2,
        "monthly_phase created the new labourer pop via movement"
    );
    let created = &state.places[0].pops[1];
    assert_eq!(created.kind, "labourer");
    assert_eq!(created.consumption.security_pm, 500);
    assert_eq!(
        created.consumption.security.as_ref().unwrap().wanted_pm,
        600
    );
    assert_eq!(
        created.consumption.satisfaction, 6,
        "production drift in monthly_phase must drop satisfaction 7 -> 6 using the -3 security cost"
    );
    assert_eq!(created.consumption.drift_carries[3], 0);
    let reloaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(
        satisfaction_equilibrium(&rules, &reloaded.places[0].pops[1]),
        Some(-3)
    );
}
