//! Tests for tallow in a household: light and its class (CK-728), the comfort set-aside, the hearth's order and the start's forecast

use crate::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use crate::{Method, opening_recipes};

#[test]
fn ck724_the_forecast_of_a_herd_and_a_butcher_gives_beef_hides_and_tallow() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let mut herd = state.places[0].buildings[0].level_records[0].clone();
    let mut butcher = herd.clone();
    let method = |wanted: &dyn Fn(&Method) -> bool| {
        u32::try_from(farm.methods.iter().position(wanted).unwrap()).unwrap()
    };
    herd.method = method(&|method| method.herding.as_deref() == Some("cattle"));
    butcher.method = method(&|method| method.id == "butchering");
    butcher.ground = None;
    let made =
        opening_recipes::project(&rules, farm, &[herd, butcher], "connachta", 768, 10).unwrap();
    for id in ["beef", "hides", "tallow"] {
        assert!(
            made[good_at(&rules, id)] > ck_sim::exact_ratio::ExactRatio::ZERO,
            "{id}"
        );
    }
}
