//! Tests for tallow in a household: light and its class (CK-728), the comfort set-aside, the hearth's order and the start's forecast
//! (CK-724).

use super::*;

#[test]
fn ck728_a_good_burned_by_two_rows_is_refused() {
    let mut rules = shipped_rules();
    let light = rules.ticking_rates_million["light"].clone();
    rules
        .ticking_rates_million
        .insert("tallow".to_owned(), light);
    assert_eq!(
        rules.validate("economy rules").unwrap_err().entry,
        "ticking_rates_million.tallow"
    );
}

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

#[test]
fn ck729_a_class_of_comforts_with_unlike_members_or_a_member_listed_itself_is_refused() {
    let entry = |change: &dyn Fn(&mut Rules)| {
        let mut rules = shipped_rules();
        change(&mut rules);
        rules.validate("economy rules").unwrap_err().entry
    };
    let light = "comfort_profiles.clergy.niceties.light";
    let unlike = |rules: &mut Rules| {
        let wax = good_at(rules, "beeswax");
        rules.goods[wax].niceties_centi = 501;
    };
    assert_eq!(entry(&unlike), light);
    let twice = |rules: &mut Rules| {
        let list = rules.comfort_profiles.get_mut("clergy").unwrap();
        let list = list.get_mut("niceties").unwrap();
        list.insert("ale".into(), 676);
        list.insert("beeswax".into(), 1);
    };
    assert_eq!(entry(&twice), light);
}
