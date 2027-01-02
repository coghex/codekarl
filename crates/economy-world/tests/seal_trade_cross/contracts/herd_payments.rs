//! Contract and estate transfers of animals and herd losses.

use ck_economy_contracts::internal::testing::SettlementHost as _;
use ck_economy_herds_upkeep::internal::testing::day_number;
use ck_sim::GameTime;

use crate::contracts::{ContractBook, Resource, WorldAssets};
use crate::fixtures::noon as date;

#[test]
fn ck886_a_payment_from_two_farms_keeps_every_point_and_counts_its_dead() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::herd_rules();
    let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
    let herds = &mut farm.unwrap().herds;
    herds.insert("cattle".into(), crate::HerdCapacity { maximum: 25 });
    let [cattle, beef] = ["cattle", "beef"].map(|id| crate::fixtures::good(&rules, id));
    let now = GameTime::from_date(date(768, 3, 10)).unwrap().hours();
    let yesterday = day_number(date(768, 3, 9));
    let owner = |id: &str, pop, farms: &[(u64, u32, u32)]| {
        let mut place = crate::fixtures::place(&rules, 1);
        place.id = id.into();
        place.pops[0].id = pop;
        for &(heads, points, starving) in farms {
            let farm = crate::swap_tests::cattle_farm(&rules, &mut place, heads, &[(0, 1)]);
            let condition = crate::herd_condition::Condition {
                points,
                starving,
                fed_on: yesterday,
                ..Default::default()
            };
            let conditions = &mut place.buildings[farm].recipe_state.conditions;
            conditions.set(0, condition);
        }
        place
    };
    let settle = |from: &[(u64, u32, u32)], to| {
        let paid = from.iter().map(|farm| farm.0).sum();
        let (source, destination) = (owner("source", 11, from), owner("destination", 22, &[to]));
        let state = crate::fixtures::world(vec![source, destination]);
        let book = ContractBook::default();
        let mut world = WorldAssets::new(&rules, &state, &book, now).unwrap();
        assert_eq!(world.transfer(11, 22, Resource::Herd(0), paid), Ok(paid));
        world.state
    };
    // One of the three fills the herd to its standard and two go past it: 9,500,000 over 19 is 500 points each.
    let filled = settle(&[(2, 553_333, 0), (1, 553_334, 0)], (16, 490_000, 0));
    let herd = filled.places[1].buildings.last().unwrap();
    assert_eq!(herd.herds[0], 19);
    assert_eq!(herd.recipe_state.conditions.of(0).points, 500_000);
    // Without room both are held together, and the two parts of a death that they owe make one.
    let owing = (1, 200_000, 1_300_000);
    let paid = settle(&[owing, owing], (25, 1_000_000, 0));
    let place = &paid.places[1];
    let job = &place.trade.jobs[0];
    let condition = job.conditions.of(0);
    assert_eq!((job.animals[0], condition.starving), (1, 100_000));
    assert_eq!(condition.starved, 1);
    assert_eq!(place.counters.current.lost[cattle], 1);
    assert_eq!(place.pops[0].counters.current.losses, 1);
    assert_eq!((job.stock[beef], place.pops[0].stock[beef]), (0, 0));
    let loaded = crate::EconomyState::from_bytes(&paid.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[1].trade.jobs[0], *job);
    crate::validate_trade_state_at(&rules, &loaded, now).unwrap();
}
