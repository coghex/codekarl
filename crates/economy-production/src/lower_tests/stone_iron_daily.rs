//! CK-497: daily craft production on CK-519's live recipe stages.

use crate::fixtures::craft_shops::staffed_workshop;
use crate::{craft_workshop, fixtures, recipe};

#[test]
fn craft_forecasts_count_fractional_bloomery_and_wright_output() {
    use ck_sim::exact_ratio::ExactRatio;
    for (kind, workers, inputs, output, expected) in [
        (
            "bloomery",
            4,
            vec![("bog_ore", 9), ("charcoal", 3)],
            "wrought_iron",
            ExactRatio::from_signed(1, 2),
        ),
        (
            "wright",
            4,
            vec![("hardwood", 1)],
            "hewn_timber_hard",
            ExactRatio::from_signed(2, 5),
        ),
    ] {
        let (rules, mut place) = staffed_workshop(kind, workers);
        for (id, units) in inputs {
            place.buildings[0].stock[fixtures::good(&rules, id)] = units;
        }
        let definition = rules
            .buildings
            .iter()
            .find(|building| building.id == kind)
            .unwrap();
        let projection = recipe::monthly_recipe_projection(
            &rules,
            definition,
            &place.buildings[0],
            4,
            30,
            &place.prices_milli,
            None,
        )
        .unwrap();
        assert_eq!(
            projection.nominal[0].get(output),
            Some(&expected),
            "{kind} forecast"
        );
    }
    let (rules, mut place) = staffed_workshop("wright", 4);
    place.buildings[0] = craft_workshop(&rules, 1, "wright", 3, Some("isles".into())).unwrap();
    place.buildings[0].stock[fixtures::good(&rules, "hardwood")] = 3;
    let definition = rules
        .buildings
        .iter()
        .find(|building| building.id == "wright")
        .unwrap();
    let projection = recipe::monthly_recipe_projection(
        &rules,
        definition,
        &place.buildings[0],
        4,
        30,
        &place.prices_milli,
        None,
    )
    .unwrap();
    let total: ExactRatio = projection
        .nominal
        .iter()
        .filter_map(|level| level.get("hewn_timber_hard"))
        .cloned()
        .sum();
    assert_eq!(total, ExactRatio::from_signed(6, 5));
}
