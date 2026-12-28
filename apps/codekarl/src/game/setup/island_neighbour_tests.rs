//! Tests for offshore access-entry exclusion from trade neighbours (CK-492).

use super::trade_neighbours;
use std::path::Path;

/// CK-492 rule 1: a place with an access entry (offshore at all tides or at high tide) is no neighbour, even where the map shows its
/// cell sharing a side with the shore's. Inisfallen's cell does share a side with the shore's (an owner edit made it so): with its
/// entry taken away the pair is a neighbour pair again, so the access entry is what separates it.
#[test]
fn a_place_with_an_access_entry_is_no_neighbour_though_its_cell_shares_a_side_with_the_shore() {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
    let mut scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
    let has = |table: &std::collections::BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
        table["inisfallen"]
            .iter()
            .any(|other| other.id == "locha_lein")
    };
    assert!(!has(&trade_neighbours(&scenario, 2_000)));
    let network = scenario.network.as_mut().expect("the network");
    assert!(network.access.iter().any(|a| a.place == "inisfallen"));
    network.access.retain(|a| a.place != "inisfallen");
    assert!(
        has(&trade_neighbours(&scenario, 2_000)),
        "without the entry the map alone joins them"
    );
}
