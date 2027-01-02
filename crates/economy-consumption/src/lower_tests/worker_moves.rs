//! Tests for worker moves.

use crate::moved_workers::{move_open_positions, move_recruits, move_recruits_with_serial};
use crate::{
    EconomyState, Employment, PlaceProductionLedger, PopState, ProductionLedger, total_stored_goods,
};
use ck_economy::fixtures::daily_accounting_fixture;
use ck_economy::fixtures::recruitment::monastery_movement_fixture;
use ck_economy::internal::reconcile_intervening_stock;
use ck_economy::{
    NearbyPlace, OpeningPeasantReservations, PopGenetics, SupperState, TradeCounters, Waters,
    contracts, genetics,
};
use ck_sim::Canonical;
use std::collections::BTreeMap;

#[test]
fn labourer_movement_transfers_dependents_goods_accounts_and_averages_atomically() {
    let (rules, mut state) = daily_accounting_fixture();
    let mut source = state.places.remove(0);
    source.id = "source".to_owned();
    let source_pop = &mut source.pops[0];
    source_pop.workers = 100;
    source_pop.dependents = 40;
    source_pop.stock[0] = 100;
    source_pop.consumption.stock_spoilage.set(0, 1_000_000);
    source_pop.consumption.pantry_kcal = vec![0; rules.goods.len()];
    source_pop.consumption.pantry_kcal[0] = 140;
    source_pop.consumption.pantry_spoilage.set(0, 1_400_000);
    source_pop.consumption.salt_pantry_milli = 980;
    source_pop.consumption.necessities_centi = 1000;
    source_pop.consumption.necessities_pm = 800;
    source_pop.literacy_pm = 600;
    source_pop.employment.fill(Employment::default());
    source.buildings[1].wage_arrears.insert(0, 100);
    source.buildings[1].wage_current.insert(0, 50);
    source.buildings[0].stock[0] = 70;
    source.buildings[0]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[0][0] = 70;
    source.buildings[0]
        .recipe_state
        .account_spoilage
        .entry(0)
        .or_default()
        .set(0, 700_000);

    let mut destination = source.clone();
    destination.id = "destination".to_owned();
    destination.pops.clear();
    for building in &mut destination.buildings {
        building.employment.clear();
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.pops.clear();
        }
    }
    let mut places = vec![source, destination];
    let (moved, destination_pop) = move_recruits(
        &rules,
        &mut places,
        0,
        0,
        1,
        1,
        "labourer",
        "field_hands",
        10,
    )
    .unwrap();
    assert_eq!(moved, 14);
    let source = &places[0];
    let destination = &places[1];
    assert_eq!(source.buildings[1].wage_arrears.get(&0), Some(&90));
    assert_eq!(source.buildings[1].wage_current.get(&0), Some(&45));
    let source_pop = &source.pops[0];
    let moved_pop = &destination.pops[destination_pop];
    assert_eq!((source_pop.workers, source_pop.dependents), (90, 36));
    assert_eq!(
        (
            moved_pop.kind.as_str(),
            moved_pop.workers,
            moved_pop.dependents
        ),
        ("labourer", 10, 4)
    );
    assert_eq!(source_pop.stock[0], 90);
    assert_eq!(source_pop.consumption.stock_spoilage.get(0), 900_000);
    assert_eq!(moved_pop.consumption.stock_spoilage.get(0), 140_000);
    assert_eq!(
        moved_pop.stock[0], 14,
        "the destination pop cap accepts only four account units"
    );
    let source_account = source.buildings[0]
        .storehouse_accounts
        .as_ref()
        .unwrap()
        .pops[0][0];
    assert_eq!(source_account, 66);
    assert_eq!(
        source.buildings[0].recipe_state.account_spoilage[&0].get(0),
        660_000
    );
    assert_eq!(source.buildings[0].stock[0], 66);
    assert_eq!(
        source_pop.stock[0] + source.buildings[0].stock[0] + moved_pop.stock[0],
        170
    );
    assert_eq!(source_pop.consumption.pantry_kcal[0], 126);
    assert_eq!(moved_pop.consumption.pantry_kcal[0], 14);
    assert_eq!(source_pop.consumption.pantry_spoilage.get(0), 1_260_000);
    assert_eq!(moved_pop.consumption.pantry_spoilage.get(0), 140_000);
    assert_eq!(source_pop.consumption.salt_pantry_milli, 882);
    assert_eq!(moved_pop.consumption.salt_pantry_milli, 98);
    assert_eq!(moved_pop.consumption.necessities_centi, 100);
    assert_eq!(moved_pop.literacy_pm, 600);
}

#[test]
fn moved_fuel_carries_proportional_comfort_without_duplication() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.goods[0].tags.push("fuel".to_owned());
    rules.goods[0].supplies.insert("fuel".to_owned(), 1000);
    let mut source = state.places.remove(0);
    source.pops[0].workers = 2;
    source.pops[0].dependents = 0;
    source.pops[0].stock.fill(0);
    source.pops[0].stock[0] = 2;
    source.pops[0].consumption.hearth_milli = 0;
    source.pops[0].consumption.comfort_milli = 1000;
    source.pops[0].employment.fill(Employment::default());
    let mut destination = source.clone();
    destination.id = "fuel-destination".to_owned();
    destination.pops.clear();
    for building in &mut destination.buildings {
        building.employment.clear();
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.pops.clear();
        }
    }
    let mut places = vec![source, destination];
    let (_, index) = move_recruits(
        &rules,
        &mut places,
        0,
        0,
        1,
        1,
        "labourer",
        "field_hands",
        1,
    )
    .unwrap();
    assert_eq!(places[0].pops[0].stock[0], 1);
    assert_eq!(places[1].pops[index].stock[0], 1);
    assert_eq!(places[0].pops[0].consumption.comfort_milli, 500);
    assert_eq!(places[1].pops[index].consumption.comfort_milli, 500);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One fixture checks both new-cohort and existing-cohort movement, including identity and genetics."
)]
fn movement_gives_a_new_pop_the_movers_genetics_and_blends_into_an_existing_one() {
    let (rules, mut state) = daily_accounting_fixture();
    let mut source = state.places.remove(0);
    source.id = "source".to_owned();
    source.pops[0].workers = 100;
    source.pops[0].dependents = 40;
    let genes = |height: i64, shares: &[(&str, u32)], carrier: u32| {
        let paternal: BTreeMap<String, u32> = shares
            .iter()
            .map(|(name, share)| ((*name).to_owned(), *share))
            .collect();
        PopGenetics {
            mean: [height; genetics::ATTRIBUTE_COUNT],
            sd: [6000; genetics::ATTRIBUTE_COUNT],
            maternal: BTreeMap::from([("H".to_owned(), 1000)]),
            paternal,
            carrier: BTreeMap::from([("albino".to_owned(), carrier)]),
            founder: BTreeMap::new(),
        }
    };
    let first = genes(170_000, &[("R1b", 950), ("other", 50)], 10_000_000);
    source.pops[0].genetics = first.clone();
    source.pops[0].consumption.sick_share_millionths = 250_001;
    source.pops[0].employment.fill(Employment::default());
    let mut destination = source.clone();
    destination.id = "destination".to_owned();
    destination.pops.clear();
    for building in &mut destination.buildings {
        building.employment.clear();
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.pops.clear();
        }
    }
    let mut places = vec![source, destination];
    let mut next_serial = 42;
    let (_, index) = move_recruits_with_serial(
        &rules,
        &mut places,
        &mut next_serial,
        0,
        0,
        1,
        1,
        "labourer",
        "field_hands",
        10,
    )
    .unwrap();
    assert_eq!(
        (places[1].pops[index].id, next_serial),
        (ck_sim::pop_id(42), 43)
    );
    assert_eq!(
        places[1].pops[index].genetics, first,
        "a new pop takes the movers' state exactly"
    );
    assert_eq!(places[0].pops[0].genetics, first, "the source is unchanged");
    assert_eq!(
        places[1].pops[index].consumption.sick_share_millionths,
        250_001
    );

    // A different state moves into the now existing pop: both sides are 14 people, so the blend is an equal mix.
    let second = genes(
        180_000,
        &[("R1b", 750), ("I1", 200), ("other", 50)],
        30_000_000,
    );
    places[0].pops[0].genetics = second.clone();
    places[0].pops[0].consumption.sick_share_millionths = 750_000;
    let heads = |pop: &PopState| pop.workers + pop.dependents;
    let before = heads(&places[1].pops[index]);
    let (moved, again) = move_recruits_with_serial(
        &rules,
        &mut places,
        &mut next_serial,
        0,
        0,
        1,
        1,
        "labourer",
        "field_hands",
        10,
    )
    .unwrap();
    assert_eq!(
        (places[1].pops[index].id, next_serial),
        (ck_sim::pop_id(42), 43)
    );
    assert_eq!((again, moved, before), (index, 14, 14));
    assert_eq!(
        places[1].pops[index].consumption.sick_share_millionths,
        500_000
    );
    let blended = places[1].pops[index].genetics.clone();
    assert_eq!(blended.mean[0], 175_000);
    assert_eq!(blended.carrier["albino"], 20_000_000);
    assert_eq!(
        blended.paternal,
        BTreeMap::from([
            ("I1".to_owned(), 100),
            ("R1b".to_owned(), 850),
            ("other".to_owned(), 50)
        ])
    );
    assert_eq!(blended.maternal, BTreeMap::from([("H".to_owned(), 1000)]));
    assert_eq!(
        places[0].pops[0].genetics, second,
        "the source is unchanged"
    );

    // The state is saved with the pop.
    let saved = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places,
        trade: TradeCounters::default(),
    }
    .to_bytes()
    .unwrap();
    let loaded = EconomyState::from_bytes(&saved).unwrap();
    assert_eq!(loaded.places[1].pops[index].genetics, blended);
}

#[test]
fn ledger_reconciles_goods_carried_by_actual_recruitment() {
    let (mut rules, mut source) = monastery_movement_fixture();
    rules.leave_pm = 1000;
    source.id = "source".to_owned();
    let pop = source
        .pops
        .iter_mut()
        .find(|pop| pop.kind == "peasant")
        .unwrap();
    pop.employment[0] = Employment::default();
    pop.workers = 100;
    pop.stock[0] = 100;
    let mut destination = source.clone();
    destination.id = "destination".to_owned();
    destination.pops.clear();
    destination.buildings[0].employment.clear();
    let mut state = EconomyState {
        places: vec![destination, source],
        ..EconomyState::default()
    };
    let mut ledger = ProductionLedger::new(rules.goods.len(), rules.herd_species.len());
    for place in &state.places {
        let mut entry =
            PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
        entry.stock_before = total_stored_goods(&rules, place).unwrap();
        entry.stock_after.clone_from(&entry.stock_before);
        entry.production_stock_after.clone_from(&entry.stock_before);
        ledger.stock_before[0] += entry.stock_before[0];
        ledger.production_stock_after[0] += entry.stock_before[0];
        ledger.places.push(entry);
    }
    let nearby = BTreeMap::from([(
        "destination".to_owned(),
        vec![NearbyPlace {
            id: "source".to_owned(),
            distance_m: 29_959,
        }],
    )]);
    let moved = move_open_positions(
        &rules,
        &mut state.places,
        &nearby,
        &[vec![[0, 10]], Vec::new()],
    )
    .unwrap();
    assert!(moved[0].iter().sum::<u64>() > 0);
    reconcile_intervening_stock(&rules, &state, &mut ledger).unwrap();
    let incoming = ledger.places[0].intervening_stock_change[0];
    assert!(incoming > 0);
    assert_eq!(ledger.places[1].intervening_stock_change[0], -incoming);
    assert_eq!(ledger.intervening_stock_change[0], 0);
    for (place, entry) in state.places.iter().zip(&ledger.places) {
        assert_eq!(
            entry.stock_after,
            total_stored_goods(&rules, place).unwrap()
        );
        assert_eq!(
            i128::from(entry.production_stock_after[0])
                + entry.intervening_stock_change[0]
                + entry.settlement_stock_change[0],
            i128::from(entry.stock_after[0])
        );
    }
    assert_eq!(
        ledger.stock_after[0],
        ledger.places.iter().map(|p| p.stock_after[0]).sum()
    );
    assert_eq!(
        i128::from(ledger.production_stock_after[0])
            + ledger.intervening_stock_change[0]
            + ledger.settlement_stock_change[0],
        i128::from(ledger.stock_after[0])
    );
}
