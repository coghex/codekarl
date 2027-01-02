//! A field yields by the quality of the ground it stands on (CK-706).

use super::*;
pub(crate) use crate::fixtures::oats_only;

#[test]
fn a_new_field_takes_the_ground_where_it_yields_most() {
    let mut rules = oats_only(5_500);
    for (ground, suitability) in [("pasture", 700), ("forest", 300)] {
        let table = rules.suitability.get_mut(ground).unwrap();
        table.insert("oats".into(), suitability);
    }
    let field = &rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0];
    let land = |pasture: u64| LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 30), ("forest".into(), 30)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 30 * pasture), ("forest".into(), 27_000)]),
        fertile_cells: 60,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 30), ("forest".into(), 30)]),
        ..LandCounts::default()
    };
    let chosen = |left: &LandCounts, map: &LandCounts| {
        let quality = FarmlandQuality::of(map).unwrap();
        choose_terrain(&rules, field, left, 5_000, &quality)
    };
    let poor = land(300);
    assert_eq!(chosen(&poor, &poor).as_deref(), Some("forest"));
    let good = land(600);
    assert_eq!(chosen(&good, &good).as_deref(), Some("pasture"));
    // Two thirds of the pasture's room taken: what is left still yields 600.
    let mut left = good.clone();
    left.fertility_pm.insert("pasture".into(), 6_000);
    assert_eq!(chosen(&left, &good).as_deref(), Some("pasture"));
}
