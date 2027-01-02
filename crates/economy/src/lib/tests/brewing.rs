//! Tests for brewing.

use super::*;

#[test]
fn shipped_garden_bees_and_brewing_have_separate_methods() {
    let rules = shipped_rules();
    let monastery = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let garden = monastery
        .methods
        .iter()
        .find(|m| m.id == "monastic_garden")
        .unwrap();
    assert_eq!(
        (garden.size_units, garden.resource.as_str(), garden.grows),
        (1, "none", true)
    );
    assert_eq!(
        garden.annual_output,
        BTreeMap::from([("vegetables".into(), 60), ("herbs".into(), 30)])
    );
    assert_eq!(
        (garden.jobs[0].id.as_str(), garden.jobs[0].places),
        ("monks", 1)
    );
    for building in rules
        .buildings
        .iter()
        .filter(|b| ["farm", "monastery", "demesne"].contains(&b.id.as_str()))
    {
        let bees = building
            .methods
            .iter()
            .find(|m| m.id == "beekeeping")
            .unwrap();
        assert!(bees.grows);
        assert_eq!((bees.size_units, bees.resource.as_str()), (1, "none"));
        assert_eq!(
            bees.annual_output,
            BTreeMap::from([("honey".into(), 120), ("beeswax".into(), 30)])
        );
        let brewery = building.methods.iter().find(|m| m.id == "brewing").unwrap();
        assert_eq!(brewery.recipes[0].input, RecipeInput::Good("barley".into()));
        assert_eq!(brewery.recipes[0].outputs_milli["ale"], 8_000);
        assert_eq!(brewery.recipes[0].work_milli, 800);
        assert!(building.methods.iter().any(|m| m.id == "mead_making"));
    }
    for (building, crop) in [
        ("monastery", "monastic_farming"),
        ("demesne", "demesne_farming"),
    ] {
        let crop = rules
            .buildings
            .iter()
            .find(|b| b.id == building)
            .unwrap()
            .methods
            .iter()
            .find(|m| m.id == crop)
            .unwrap();
        for removed in ["honey", "beeswax", "ale", "mead"] {
            assert!(!crop.annual_output.contains_key(removed));
        }
    }
}
