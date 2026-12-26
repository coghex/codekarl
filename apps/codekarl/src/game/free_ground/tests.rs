//! Pieces of land and the islands that nothing is fetched to.

use super::*;

fn map(rows: &[&str]) -> (Vec<Surface>, usize) {
    let cells = rows
        .iter()
        .flat_map(|row| row.bytes())
        .map(|byte| match byte {
            b'~' => Surface::Sea { depth: 1 },
            b'o' => Surface::Lake,
            _ => Surface::Land {
                terrain: 0,
                usable: true,
            },
        })
        .collect();
    (cells, rows[0].len())
}

fn access(place: &str, quality: LandAccessQuality) -> LandAccess {
    LandAccess {
        place: place.into(),
        quality,
        landing: 0,
    }
}

#[test]
fn a_piece_of_land_joins_eight_neighbours_and_stops_at_sea_and_lake() {
    let (cells, width) = map(&[
        "##~~#", //
        "~~#~#", //
        "~~~o~", //
        "#~~~#",
    ]);
    assert_eq!(
        land_pieces(&cells, width).unwrap(),
        [
            1, 1, 0, 0, 2, //
            0, 0, 1, 0, 2, //
            0, 0, 0, 0, 0, //
            3, 0, 0, 0, 4,
        ]
    );
    assert!(land_pieces(&cells, 3).is_err());
}

#[test]
fn an_island_place_beside_a_mainland_place_cuts_nothing_beyond_its_land() {
    let ids = ["island", "tidal", "mainland", "alone", "neighbour"];
    let list = [
        access("island", LandAccessQuality::Offshore),
        access("tidal", LandAccessQuality::OffshoreAtHighTide),
        access("alone", LandAccessQuality::Offshore),
        access("neighbour", LandAccessQuality::Offshore),
    ];
    let own = [Some(1), Some(1), Some(1), Some(2), Some(2)];
    assert_eq!(
        not_across_the_water(&own, &ids, &list),
        [None, Some(1), Some(1), Some(2), Some(2)]
    );
    // Without the mainland place the tidal place still stands on the island place's piece of land.
    let own = [Some(1), Some(1), None, Some(2), Some(2)];
    assert_eq!(
        not_across_the_water(&own, &ids, &list),
        [None, Some(1), None, Some(2), Some(2)]
    );
}
