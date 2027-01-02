//! Whole-day budget funding tests (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy_market::internal::testing::budget_orders;

use super::*;

#[test]
fn daily_production_can_fund_the_exchange_but_not_opening_orders() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = Rules::load(path).unwrap();
    flatten_pasture(&mut rules);
    // The one-fish output must be saleable to demonstrate exchange
    // funding; otherwise the owner's 60-day fish reserve keeps it.
    rules
        .diet_profiles
        .insert("clergy".into(), BTreeMap::from([("oats".into(), 1000)]));
    let mut state = shipped_production_fixture(&rules);
    for pop in &mut state.places[0].pops {
        pop.stock.fill(0);
    }
    for building in &mut state.places[0].buildings {
        building.stock.fill(0);
        // Keep tools available without adding stock the owners can sell.
        building
            .recipe_state
            .pantry_milli
            .insert("iron_tools".into(), 1000);
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.communal.fill(0);
            for account in &mut accounts.pops {
                account.fill(0);
            }
        }
    }
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let prices = state.places[0].prices_milli.clone();
    let opening = budget_orders(&rules, &state.places[0], &prices).unwrap();
    assert!(opening.iter().flatten().all(|row| row.funded_value == 0));
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let exchange = budget_orders(&rules, &state.places[0], &prices).unwrap();
    assert!(exchange.iter().flatten().any(|row| row.funded > 0));
}
