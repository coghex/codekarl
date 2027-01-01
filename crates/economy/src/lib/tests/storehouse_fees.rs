//! Tests for storehouse fees.

use super::*;
use crate::fixtures::fee_state::daily_storehouse_fee_state;

#[test]
fn stale_recorded_closing_rejects_a_larger_fee_debit() {
    let mut ledger = PlaceProductionLedger::new("fixture", 1, 0);
    ledger.stock_after[0] = 2;
    let error = record_stock_change(&mut ledger, &[3], &[0], "fee").unwrap_err();
    assert_eq!(error.entry, "ledger.stock");
    assert_eq!(ledger.stock_after, [2]);
}

#[test]
fn payday_delivers_all_creditors_before_routing_overflow() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let early = 0;
    let later = rules.goods.iter().position(|g| g.id == "beef").unwrap();
    let filler = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    for good in [early, later, filler] {
        rules.goods[good].volume_ml = 720_000;
        rules.goods[good].pop_limit_milli = 1_000;
    }
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = 1;
        pop.dependents = 0;
        pop.stock.fill(0);
    }
    place.pops[0].stock[filler] = 1;
    let building = &mut place.buildings[1];
    building.employment.fill(Employment::default());
    building.stock.fill(0);
    building.wage_arrears = BTreeMap::from([(0, 1000), (1, 1000)]);
    let mut output = vec![0; rules.goods.len()];
    output[early] = 1;
    output[later] = 1;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pending = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        1,
        &output,
        &[],
        30,
        &[0, 0],
    )
    .unwrap();
    assert_eq!(place.pops[1].stock[later], 1);
    assert_eq!(place.pops[1].stock[early], 0);
    assert_eq!(pending.len(), 1);
    assert_eq!((pending[0].0, pending[0].1), (1, early));
    assert_eq!(pending[0].2.len(), 1);
    assert_eq!((pending[0].2[0].0, pending[0].2[0].1.units), (Some(0), 1));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same fixture checks the fee both directly and through the monthly step."
)]
fn fee_payday_settles_each_good_before_paying_the_next() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let early = 0; // Fixture food is not accepted by a storehouse.
    let later = rules.goods.iter().position(|g| g.id == "beef").unwrap();
    let filler = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    for good in [early, later, filler] {
        rules.goods[good].volume_ml = 720_000;
        rules.goods[good].pop_limit_milli = 1_000;
    }
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.kind = "peasant".to_owned();
        pop.workers = 1;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("keepers".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        }];
    }
    place.pops[0].stock[filler] = 1;
    let building = &mut place.buildings[0];
    building.method_levels = vec![0, 1, 0];
    building.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("keepers".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        };
        2
    ];
    building.stock.fill(0);
    let accounts = building.storehouse_accounts.as_mut().unwrap();
    for account in &mut accounts.pops {
        account.fill(0);
    }
    accounts.communal.fill(0);
    building.fee_carries = vec![vec![0; rules.goods.len()]; 3];
    building.fee_pending = vec![0; rules.goods.len()];
    building.fee_pending[early] = 1;
    building.fee_pending[later] = 2;
    let mut monthly = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place.clone()],
        trade: TradeCounters::default(),
    };
    let mut monthly_ledger = ProductionLedger::new(rules.goods.len(), rules.herd_species.len());
    monthly_ledger.places.push(PlaceProductionLedger::new(
        &monthly.places[0].id,
        rules.goods.len(),
        rules.herd_species.len(),
    ));
    monthly_ledger.places[0].stock_after = total_stored_goods(&rules, &monthly.places[0]).unwrap();
    monthly_ledger.stock_after = monthly_ledger.places[0].stock_after.clone();
    charge_storehouse_fees(&rules, &mut monthly, 0, 768, &mut monthly_ledger).unwrap();
    assert_eq!(monthly.places[0].pops[1].stock[early], 1);
    assert_eq!(
        monthly.places[0].buildings[0]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[1][later],
        1
    );
    let mut ledger = PlaceProductionLedger::new("fee", rules.goods.len(), rules.herd_species.len());
    pay_storehouse_fee(
        &rules,
        "fee",
        &place.prices_milli,
        0,
        768,
        &mut place.pops,
        &mut place.buildings,
        0,
        &mut place.counters,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        place.pops[1].stock[early], 1,
        "earlier good reaches B as alms"
    );
    assert_eq!(place.pops[1].stock[later], 0);
    let accounts = place.buildings[0].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops[0][later], 1);
    assert_eq!(
        accounts.pops[1][later], 1,
        "B's later wage goes to its account"
    );
    assert_eq!(
        place.buildings[0].stock,
        storehouse_physical_stock(&rules, accounts)
    );
    assert_eq!(ledger.lost.iter().sum::<u64>(), 0);
    assert_eq!(place.buildings[0].paid_history[0], 2);
    assert_eq!(
        place.buildings[0].wage_history[0], 0,
        "old carries are not new fee value"
    );
}

#[test]
fn storehouse_fee_uses_the_account_balance_after_a_mover_withdraws_their_share() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].pop_limit_milli = 1_000_000_000;
    rules.goods[oats].volume_ml = 1;
    let source = &mut state.places[0];
    source.pops.truncate(1);
    source.pops[0].workers = 10;
    source.pops[0].dependents = 0;
    source.pops[0].employment = vec![Employment::default(); source.buildings.len()];
    source.buildings[0].employment.truncate(1);
    source.buildings[0].employment[0].workers = 0;
    source.buildings[1].employment.truncate(1);
    source.buildings[2].employment.truncate(1);
    source.buildings[2].employment[0].workers = 1;
    source.pops[0].employment[2].workers = 1;
    let storehouse = &mut source.buildings[2];
    storehouse
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops
        .truncate(1);
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][oats] = 1_000;
    storehouse.storehouse_accounts.as_mut().unwrap().communal[oats] = 0;
    storehouse.fee_carries.truncate(2);
    storehouse.stock[oats] = 1_000;
    assert_eq!((source.pops[0].workers, source.pops[0].dependents), (10, 0));

    let mut destination = state.places[0].clone();
    destination.id = "destination".to_owned();
    destination.pops.clear();
    for building in &mut destination.buildings {
        building.employment.clear();
        building.wage_arrears.clear();
        building.wage_current.clear();
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.pops.clear();
        }
    }
    let mut places = vec![state.places.remove(0), destination];
    let (moved, _) = move_recruits(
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
    assert_eq!(moved, 1);
    let source = &mut places[0];
    assert_eq!(
        source.buildings[2]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        900
    );
    let mut ledger = PlaceProductionLedger::new(&source.id, rules.goods.len(), 3);
    pay_storehouse_fee(
        &rules,
        &source.id,
        &source.prices_milli,
        0,
        768,
        &mut source.pops,
        &mut source.buildings,
        2,
        &mut source.counters,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        source.buildings[2]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        891
    );
}
