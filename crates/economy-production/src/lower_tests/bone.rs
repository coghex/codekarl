//! Bone and sheepskins from the butcher, and the class of handle material (CK-802).

use crate::fixtures::{shipped_rules, sync_levels};
use crate::live_caps::building_good_cap;
use crate::{Rules, fixtures, fixtures as swap_tests};
use std::collections::BTreeMap;

/// A building of each kind with one level of each of its methods, and what it wants and has room for of every good.
fn wants_and_room(rules: &Rules) -> BTreeMap<(String, String), (u64, u64)> {
    let mut found = BTreeMap::new();
    for kind in &rules.buildings {
        let mut place = fixtures::place(rules, 1);
        place.supply_year = 769;
        let index = swap_tests::add_building(rules, &mut place, &kind.id, 1);
        place.buildings[index].method_levels = vec![1; kind.methods.len()];
        sync_levels(rules, &mut place.buildings[index]);
        let wants = fixtures::building_wants(rules, &place, index).wants;
        for (at, good) in rules.goods.iter().enumerate() {
            let room = building_good_cap(rules, &place.buildings[index], at).unwrap();
            found.insert((kind.id.clone(), good.id.clone()), (wants[at], room));
        }
    }
    found
}

#[test]
fn ck802_only_the_smithys_room_for_bone_differs_by_the_mark() {
    let mut rules = shipped_rules();
    let marked = wants_and_room(&rules);
    rules.goods_class.get_mut("handle").unwrap().alternatives = false;
    let plain = wants_and_room(&rules);
    let changed = marked.iter().filter(|&(key, value)| plain[key] != *value);
    let changed: Vec<_> = changed.map(|(key, _)| key.clone()).collect();
    assert_eq!(changed, [("smithy".to_owned(), "bone".to_owned())]);
    let key = &changed[0];
    assert_eq!(
        marked[key].0, plain[key].0,
        "the first list asks for no bone"
    );
    assert!(marked[key].1 >= 80, "{}", marked[key].1);
}
