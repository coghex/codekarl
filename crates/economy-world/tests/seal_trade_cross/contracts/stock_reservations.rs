//! Assets protected from draws, from cargo to repair earmarks.

use ck_economy_contracts::internal::testing::{CloseoutHost as _, SettlementHost as _};
use ck_sim::GameTime;

use crate::TradeOrders as _;
use crate::contracts::{ContractBook, Resource, WorldAssets};
use crate::fixtures::noon as date;

#[test]
fn contract_cannot_draw_an_expeditions_cargo() {
    let mut rules = crate::fixtures::herd_rules();
    let barley = crate::fixtures::good(&rules, "barley");
    let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    for (place_index, place) in state.places.iter_mut().enumerate() {
        for (pop_index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = u64::try_from(place_index * 10 + pop_index + 1).unwrap();
        }
    }
    let now = GameTime::from_date(date(768, 3, 10)).unwrap().hours();
    state
        .order_trade(
            &rules,
            0,
            0,
            crate::expedition_tests::the_plan(&rules, 6, 5),
            now,
        )
        .unwrap();
    crate::trade::start_ready(&rules, &mut state.places[0], &mut state.trade, now, true).unwrap();
    assert_eq!(state.places[0].trade.expeditions[0].cargo[barley], 10);
    state.places[0].pops[0].stock[barley] = 0;
    let mut world = WorldAssets::new(&rules, &state, &ContractBook::default(), now).unwrap();
    let resource = Resource::Good(u32::try_from(barley).unwrap());
    assert_eq!(world.available(1, resource), Ok(0));
    assert_eq!(world.transfer(1, 11, resource, 10), Ok(0));
    assert_eq!(world.state.places[0].trade.expeditions[0].cargo[barley], 10);
}
