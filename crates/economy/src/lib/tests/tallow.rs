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
