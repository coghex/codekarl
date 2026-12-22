use super::*;
use crate::{
    game::{economy::TRADE_LOOKS, setup::bench::new_game, tests::small_opening_scenario},
    testing::Dir,
};

fn table(rows: &[(&str, &str)]) -> BTreeMap<String, Vec<NearbyPlace>> {
    rows.iter()
        .map(|(id, other)| {
            let other = NearbyPlace {
                id: (*other).to_owned(),
                distance_m: 7,
            };
            ((*id).to_owned(), vec![other])
        })
        .collect()
}

#[test]
fn copies_must_have_the_same_places_and_no_neighbours_in_one_another() {
    let same = |ids: &[&str], copies, active| same_places(ids.iter().copied(), copies, active);
    same(&["cork", "mayo_abbey"], 1, 2).unwrap();
    same(&["cork", "tara", "cork_c2", "tara_c2"], 2, 2).unwrap();
    for (ids, copies, active, cause) in [
        (&["cork", "cork_c2"][..], 1, 1, "[1, 2], and 1"),
        (&["cork", "cork_c3"], 3, 1, "[1, 3], and 3"),
        (
            &["cork", "tara", "cork_c2"],
            2,
            2,
            "copy 2 has 1 active places, and 2",
        ),
        // Alike in every copy, but too few or too many.
        (&["cork"], 1, 2, "copy 1 has 1 active places, and 2"),
        (
            &["cork", "cork_c2"],
            2,
            2,
            "copy 1 has 1 active places, and 2",
        ),
        (
            &["cork", "tara", "cork_c2", "tara_c2"],
            2,
            1,
            "copy 1 has 2 active places, and 1",
        ),
        (&["cork", "cork"], 1, 1, "the active place cork twice"),
        (&["cork", "tara_c2"], 2, 1, "not the same ones"),
    ] {
        let refused = same(ids, copies, active).unwrap_err();
        assert!(refused.contains(cause), "{refused}");
    }

    apart("trades beside", &table(&[("cork_c2", "tara_c2")])).unwrap();
    for (id, other) in [
        ("cork", "tara_c2"),
        ("tara_c2", "cork"),
        ("cork_c2", "cork_c3"),
    ] {
        let refused = apart("trades beside", &table(&[(id, other)])).unwrap_err();
        assert!(
            refused.contains(&format!("{id} trades beside {other}")),
            "{refused}"
        );
    }
}

#[test]
fn a_game_is_one_copy_until_a_way_leads_to_a_place_of_another() {
    let dir = Dir::new();
    // A test build has the traders' looks, and with them the network's routes, off until a thread asks for them.
    TRADE_LOOKS.with(|flag| flag.set(true));
    let mut prepared = new_game(&small_opening_scenario(&dir), 42, &dir.0, &None).unwrap();
    let inputs = SchedulerInputs::new(&prepared);
    check(&prepared, &inputs, 1, 4).unwrap();
    let ireland = check(&prepared, &inputs, 1, IRELAND_PLACES).unwrap_err();
    assert!(
        ireland.contains("4 active places, and 123 were expected"),
        "{ireland}"
    );
    let two = check(&prepared, &inputs, 2, 4).unwrap_err();
    assert!(two.contains("and 2 were expected"), "{two}");

    let crop = prepared.scenario.map.data.crop;
    let network = prepared.scenario.network.as_mut().unwrap();
    let joined = network.stretches[0].from;
    let node = network
        .nodes
        .iter_mut()
        .find(|node| node.id == joined)
        .unwrap();
    node.place = Some("elsewhere_c2".to_owned());
    let way = routes_apart(network, [crop.width, crop.height]).unwrap_err();
    assert!(way.contains("a way leads from"), "{way}");
}
