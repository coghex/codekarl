//! The forecasts read the quality of a level's own ground (CK-706).

use super::*;
use crate::tests::field_ground::{pasture_and_bog, two_fields};

/// A mature field at full staffing: 5,500 × 0.7 × 600 / 550 on pasture and 5,500 × 0.5 × 300 / 550 on bog.
const YEARS: [(&str, u128); 2] = [("pasture", 4_200), ("bog", 1_500)];

#[test]
fn every_forecast_uses_the_ground_of_the_level() {
    let (rules, state) = two_fields(5_500);
    let place = &state.places[0];
    let building = &place.buildings[0];
    let def = definition(&rules, building).unwrap();
    let field = &def.methods[0];
    let oats = crate::tests::good_at(&rules, "oats");
    let quality = crate::FarmlandQuality::of(&pasture_and_bog()).unwrap();
    let pools = building_job_pools(def, &crate::working_method_levels(building).unwrap()).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let mut prices = vec![0; rules.goods.len()];
    prices[oats] = 1000;
    let mut values = Vec::new();
    for (index, (ground, year)) in YEARS.into_iter().enumerate() {
        let units = |span| {
            let waters = &place.waters;
            method_units(&rules, def, field, Some(ground), &quality, waters, span).unwrap()[oats]
                .clone()
        };
        assert_eq!(units(Span::Year), Fraction::integer(year));
        // A growing method's month is a twelfth of its year.
        assert_eq!(units(Span::Month(4)), Fraction::ratio(year, 12));
        let normal = |quality: &crate::FarmlandQuality| {
            let (ground, waters) = (Some(ground), &place.waters);
            normal_forecast_value(&rules, def, &prices, field, ground, 4, quality, waters).unwrap()
        };
        values.push(normal(&quality));
        let same = quality.on(Some(ground));
        assert_eq!(
            values[index],
            normal(&crate::FarmlandQuality::uniform(same))
        );

        // October's harvest is the year's, for the changing of methods and for the look at the month to come.
        let forecast = output(
            &rules,
            place,
            building,
            def,
            field,
            Some(ground),
            13,
            10,
            &quality,
            true,
            None,
            None,
        )
        .unwrap();
        assert_eq!(forecast[oats], Fraction::integer(year), "{ground}");
        let record = &building.level_records[index];
        let month = look_month_output(
            &rules, place, def, record, &pools, &staffed, 1000, 10, &quality, 13,
        )
        .unwrap();
        assert_eq!(month[oats], Fraction::integer(year), "{ground}");
    }
    assert!(values[0] > ExactRatio::ZERO);
    let [pasture, bog] = [&values[0], &values[1]];
    assert_eq!(
        pasture.clone() * ExactRatio::from(1_500_u64),
        bog.clone() * ExactRatio::from(4_200_u64)
    );
    // The paused field makes nothing.
    let paused = &building.level_records[2];
    let month = look_month_output(
        &rules, place, def, paused, &pools, &staffed, 1000, 10, &quality, 13,
    )
    .unwrap();
    assert_eq!(month[oats], Fraction::integer(0));
}

#[test]
fn a_field_changing_ground_scores_the_map_and_not_the_room_left() {
    let (mut rules, state) = two_fields(5_500);
    for (ground, suitability) in [("pasture", 700), ("forest", 300)] {
        let table = rules.suitability.get_mut(ground).unwrap();
        table.insert("oats".into(), suitability);
    }
    let place = &state.places[0];
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let field = &def.methods[0];
    let cost = u64::from(def.land_per_level) * 1000;
    let usage = Usage::new(&rules, place).unwrap();
    // Two of the three levels' room on pasture is taken; the forest at 900 has room for three too.
    assert_eq!(usage.by_ground["pasture"], 2 * cost);
    let land = |pasture: u64| {
        let cells = |quality: u64| u32::try_from(3 * cost / quality).unwrap();
        LandCounts {
            land_cells: BTreeMap::from([
                ("pasture".into(), cells(pasture)),
                ("forest".into(), cells(900)),
            ]),
            fertility_pm: BTreeMap::from([
                ("pasture".into(), 3 * cost),
                ("forest".into(), 3 * cost),
            ]),
            fertile_cells: cells(pasture) + cells(900),
            fertile_cells_by_terrain: BTreeMap::from([
                ("pasture".into(), cells(pasture)),
                ("forest".into(), cells(900)),
            ]),
            ..LandCounts::default()
        }
    };
    for (pasture, expected) in [(300, "forest"), (600, "pasture")] {
        let land = land(pasture);
        let quality = crate::FarmlandQuality::of(&land).unwrap();
        let grounds = capacity_grounds(&rules, def, &land, &quality, &usage, &[], field, 1);
        assert_eq!(grounds, [Some(expected.to_owned())], "{pasture}");
    }
}
