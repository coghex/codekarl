//! The pay of a miller where nothing else is made (CK-877).

use ck_economy_production::fixtures::mill_farms::{Farm, MONTH};
use ck_economy_production::internal::wage_offers::commit_wage_offers;
use ck_economy_switching::fixtures::mill_looks::Looked;
use ck_economy_world::fixtures::shipped;

/// On a farm where nothing but the mill stands, the miller is offered what an idle farm pays.
#[test]
fn a_farm_with_nothing_but_a_mill_still_offers_pay() {
    let farm = Farm::of(shipped(), &["hand_milling"]);
    let mut place = farm.place.clone();
    let land = Farm::land();
    commit_wage_offers(&farm.rules, &mut place, Some(&land), MONTH, &farm.quality()).unwrap();
    assert!(place.buildings[0].wage_offers["miller"] > 0);
    assert_eq!(farm.pauses(), [false]);
    assert!(
        farm.look()
            .moves
            .iter()
            .all(|entry| entry.plan.as_ref().unwrap().sources.is_empty())
    );
}
