//! Whole-day security modifier tests (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy_world::security;

use super::security_support::{
    basic_world, clientship_kind, date, make_contract, set_pop_people, shipped_rules, status_sample,
};
use super::*;

use ck_sim::exact_ratio::ExactRatio;
use deaths::{DayPlan, Ledger as DeathLedger};
use population::{PersonCell, Population, Sex, Stage};
use security::{PlaceRecord, sample_world, violence_modifier_pm};

#[test]
fn default_value_clamping_and_same_day_invariance() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .retain(|kind| kind.id != "base_clientship");
    rules
        .contract_kinds
        .push(clientship_kind("base_clientship", 250, None, None));
    let mut state = basic_world(&rules, 1);
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.consumption.security_pm, 500);
    let snap = pop.consumption.security.as_ref().unwrap();
    assert_eq!(snap.security_pm, 500);
    assert_eq!(snap.wanted_pm, 600);
    assert!(snap.modifiers.is_empty());

    // Clamping at 0 and 100 (1000‰).
    let low = security::Snapshot::from_modifiers(
        600,
        vec![
            security::Modifier {
                source: security::ModifierSource::Violence,
                amount_pm: -250,
            },
            security::Modifier {
                source: security::ModifierSource::Violence,
                amount_pm: -400,
            },
        ],
    );
    assert_eq!(low.security_pm, 0);
    assert!(low.valid());
    let high = security::Snapshot::from_modifiers(
        600,
        vec![
            security::Modifier {
                source: security::ModifierSource::Retinue,
                amount_pm: 400,
            },
            security::Modifier {
                source: security::ModifierSource::HomeStrength,
                amount_pm: 300,
            },
        ],
    );
    assert_eq!(high.security_pm, 1000);
    assert!(high.valid());

    // Computed on the 1st's snapshot and unchanged by events later that day (e.g. a homicide or
    // adding a protector or growing above 1,000 people on day 1 after the snapshot).
    let mut daily_state = basic_world(&rules, 2);
    daily_state.places[0].pops[1].kind = "noble".to_owned();
    daily_state.places[0].pops[1].consumption.status = Some(status_sample(800, 900));
    daily_state.places[0].pops[1].consumption.status_pm = 800;
    run_daily_economy(&rules, &mut daily_state, date(768, 11, 1)).unwrap();
    let after_day_1 = daily_state.places[0].pops[0].consumption.security.clone();
    assert_eq!(daily_state.places[0].pops[0].consumption.security_pm, 500);

    // Events later on the 1st (or on day 2) do not rewrite the month's snapshot until the next 1st.
    let lord_id = daily_state.places[0].pops[1].id;
    let client_id = daily_state.places[0].pops[0].id;
    let contract = make_contract(1, "base_clientship", lord_id, client_id, date(768, 11, 1));
    daily_state.contracts.records.insert(1, contract);
    assert!(daily_state.places[0].security.violence.record_homicide());
    run_daily_economy(&rules, &mut daily_state, date(768, 11, 2)).unwrap();
    assert_eq!(
        daily_state.places[0].pops[0].consumption.security, after_day_1,
        "protection or violence changes after the 1st's snapshot do not alter that month's value"
    );
}

#[test]
fn violence_record_place_persistence_timing_expiry_exclusions_cap_and_reload() {
    let rules = shipped_rules();
    let mut state = basic_world(&rules, 2);
    set_pop_people(&mut state.places[0].pops[0], 300, 200);
    set_pop_people(&mut state.places[0].pops[1], 300, 200);
    state.places[0].security = PlaceRecord::for_month(768, 10);

    // Anonymous homicide via place_death_plan::hour_in_place, plus suicide and abandonment ignored.
    place_death_plan::opening(&rules, &mut state.places[0], 12).unwrap();
    let cause_idx = |id: &str| rules.causes.cause.iter().position(|c| c.id == id).unwrap();
    let mut expected = vec![ExactRatio::ZERO; rules.causes.cause.len()];
    expected[cause_idx("homicide")] = ExactRatio::from(30_000_000);
    expected[cause_idx("suicide")] = ExactRatio::from(30_000_000);
    expected[cause_idx("abandonment")] = ExactRatio::from(30_000_000);
    let adult_men = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    state.places[0].pops[0].death_plans.cells[adult_men] = Some(
        DayPlan::new(
            DeathLedger::new(rules.causes.cause.len()),
            expected,
            &rules.causes,
        )
        .unwrap(),
    );
    let named = vec![Population::default(); 2];
    let zero_cold = vec![std::array::from_fn(|_| ExactRatio::ZERO); 2];
    place_death_plan::hour(&rules, &mut state.places[0], &named, &zero_cold).unwrap();
    assert_eq!(
        state.places[0].security.violence.current, 1,
        "only homicide counts; suicide and abandonment do not"
    );

    // Named homicide counts too; named suicide/abandonment do not; undo rolls back cleanly.
    let victim = PersonCell {
        sex: Sex::Man,
        stage: Stage::Adult,
        childhood_mark: false,
    };
    let undo = state
        .remove_character_head_named("fixture", 0, victim, "homicide")
        .unwrap();
    assert_eq!(state.places[0].security.violence.current, 2);
    state.restore_character_head(&undo);
    assert_eq!(state.places[0].security.violence.current, 1);
    state
        .remove_character_head_named("fixture", 0, victim, "suicide")
        .unwrap();
    state
        .remove_character_head_named("fixture", 0, victim, "abandonment")
        .unwrap();
    assert_eq!(state.places[0].security.violence.current, 1);

    // Victim's pop dying out leaves the count in the place's record.
    set_pop_people(&mut state.places[0].pops[0], 0, 0);
    assert_eq!(state.places[0].security.violence.current, 1);

    // Homicide at 01:00 on 1 November (before the 12:00 snapshot) goes into November's bucket
    // and counts only from 1 December's snapshot.
    place_hour::prepare_counters(
        &mut state,
        Date {
            year: 768,
            month: 11,
            day: 1,
            hour: 1,
        },
    );
    assert_eq!(state.places[0].security.violence.completed[11], 1);
    assert_eq!(state.places[0].security.violence.current, 0);
    state
        .remove_character_head_named("fixture", 1, victim, "homicide")
        .unwrap();
    assert_eq!(state.places[0].security.violence.current, 1);

    // 1 November snapshot: only October's 1 homicide counts (place has 499 people => floor(1000/499)=2 -> -20‰).
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[1].consumption.security_pm, 480);

    // 1 December snapshot: both October and November count (2 homicides / 499 => floor(2000/499)=4 -> -40‰).
    sample_world(&rules, &mut state, (768, 12), &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[1].consumption.security_pm, 460);

    // Reload preserves the violence record (completed buckets, current bucket, open_month).
    let bytes = state.to_bytes().unwrap();
    let reloaded = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(reloaded.places[0].security, state.places[0].security);

    // Month 13 back drops out: on 1 October 769 October 768 is still in the 12-month window
    // (completed[0]), and on 1 November 769 October 768 drops out leaving only November 768.
    let mut expiry = reloaded;
    sample_world(&rules, &mut expiry, (769, 10), &BTreeMap::new()).unwrap();
    assert_eq!(
        expiry.places[0].security.violence.completed_total(),
        Some(2)
    );
    sample_world(&rules, &mut expiry, (769, 11), &BTreeMap::new()).unwrap();
    assert_eq!(
        expiry.places[0].security.violence.completed_total(),
        Some(1)
    );
    sample_world(&rules, &mut expiry, (769, 12), &BTreeMap::new()).unwrap();
    assert_eq!(
        expiry.places[0].security.violence.completed_total(),
        Some(0)
    );

    // Debuff caps at -25 (-250‰).
    assert_eq!(violence_modifier_pm(100, 1000), -250);
    assert_eq!(violence_modifier_pm(50, 0), 0);
}
