//! Tests of common grazing (CK-880). A level of herding has 2,000 thousandths of fertility, for 25 cattle or 150 sheep.

use super::{month::Month, *};
use crate::{
    fixtures::islands::strip,
    fixtures::open_feed::{place_with, species},
};
use ck_economy::internal::herds_tests::{OreSite, SavedOreClaim};

const WEST: &str = "west";
const EAST: &str = "east";

/// The reach of a place at column `x` on the map of `reach`, whose own land ends at its cell.
fn at(reach: &OreReach, x: u32) -> OreReach {
    OreReach {
        site: OreSite { x, ..reach.site },
        piece: Some(reach.grid.cut.pieces[x as usize]),
        ..reach.clone()
    }
}

/// Pasture of this fertility in every cell of `row`, and the two places at `P` and at column `east`. A cell is 100 metres wide.
fn commons(rules: &Rules, row: &str, fertility: &[(usize, u16)], east: u32) -> Commons {
    let west = strip(row);
    let east = at(&west, east);
    let pasture = rules.terrain_order.iter().position(|id| id == "pasture");
    let pasture = u16::try_from(pasture.unwrap()).unwrap();
    let mut forage = vec![None; row.len()];
    for &(cell, pm) in fertility {
        forage[cell] = Some((pasture, pm));
    }
    commons_around(rules, &forage, &[(WEST, &west), (EAST, &east)]).unwrap()
}

fn named(id: &str, heads: &[(&str, u64)]) -> PlaceState {
    let (_, mut place) = place_with(&[], heads);
    place.id = id.to_owned();
    place
}

fn lands(commons: Commons) -> BTreeMap<String, LandCounts> {
    let land = LandCounts {
        commons: Some(std::sync::Arc::new(commons)),
        ..LandCounts::default()
    };
    BTreeMap::from([(WEST.to_owned(), land.clone()), (EAST.to_owned(), land)])
}

fn july() -> Date {
    crate::fixtures::noon(768, 7, 1)
}

fn heads(count: u64) -> ExactRatio {
    ExactRatio::from(count)
}

/// What the first building of each place finds on common ground in July, by place id.
fn found(
    rules: &Rules,
    places: &[PlaceState],
    lands: &BTreeMap<String, LandCounts>,
    access: &GrazingAccess,
) -> BTreeMap<String, Vec<ExactRatio>> {
    let grass = allot(rules, places, lands, july(), access).unwrap();
    let none = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let found = grass.into_iter().map(|grass| {
        let common = grass.into_common().into_iter().next();
        common.unwrap_or_else(|| none.clone())
    });
    places
        .iter()
        .map(|place| place.id.clone())
        .zip(found)
        .collect()
}

#[test]
fn ck880_a_cell_counts_once_within_a_thousand_metres_and_never_across_water() {
    let rules = crate::fixtures::shipped();
    // West stands at column 0 and east at column 14: the tenth cell from a place lies 1,000.1 metres away, so
    // cells 5 to 9 are near enough to both.
    let row = "P.......................";
    let every = (1..24).map(|cell| (cell, 100)).collect::<Vec<_>>();
    let found = commons(&rules, row, &every, 14);
    let pools = found.rows.iter().map(|row| {
        let places = row.places.iter().map(String::as_str).collect::<Vec<_>>();
        (places, &*row.weather, row.fertility_pm)
    });
    // Cell 7 lies as far from the one as from the other and has the weather of the first id.
    assert_eq!(
        pools.collect::<Vec<_>>(),
        [
            (vec![EAST], EAST, 1400),
            (vec![EAST, WEST], EAST, 300),
            (vec![EAST, WEST], WEST, 200),
            (vec![WEST], WEST, 400),
        ]
    );
    assert_eq!(found.cells.len(), 23);
    assert_eq!(found.cells[&9].0, found.cells[&7].0);

    // Water between them leaves each its own shore.
    let found = commons(&rules, "P....~..................", &every, 14);
    assert!(found.rows.iter().all(|row| row.places.len() == 1));
    assert!(!found.cells.contains_key(&5));
    let cells = |id: &str| {
        let number = found
            .rows
            .iter()
            .position(|row| row.places == [id])
            .unwrap();
        let of = |&(_, &(row, _)): &(&u32, &(u32, u16))| row as usize == number;
        found
            .cells
            .iter()
            .filter(of)
            .map(|(&cell, _)| cell)
            .collect::<Vec<_>>()
    };
    assert_eq!(cells(WEST), [1, 2, 3, 4]);
    assert_eq!(cells(EAST), (6..24).collect::<Vec<_>>());

    // Land of another place and a place named twice.
    let found = commons(&rules, "P.f.....................", &[(1, 100), (2, 0)], 14);
    assert_eq!(found.cells.keys().copied().collect::<Vec<_>>(), [1]);
    let west = strip("P.F");
    assert_eq!(free_land_at(&west, 1000), [(1, 100)]);
    assert!(commons_around(&rules, &[], &[(WEST, &west), (WEST, &west)]).is_err());
}

#[test]
fn ck880_neighbours_share_contested_ground_by_the_area_they_lack_in_any_order() {
    let (rules, _) = place_with(&[], &[]);
    let (cattle, sheep) = (species(&rules, "cattle"), species(&rules, "sheep"));
    // Ten cattle lack 800 thousandths of fertility, as sixty sheep do. 800 lie between them.
    let lands = lands(commons(&rules, "P.......", &[(3, 500), (4, 300)], 7));
    let mut places = vec![
        named(WEST, &[("cattle", 10)]),
        named(EAST, &[("sheep", 60)]),
    ];
    let open = GrazingAccess::all_open();
    let grass = found(&rules, &places, &lands, open);
    assert_eq!(grass[WEST][cattle], heads(5));
    assert_eq!(grass[EAST][sheep], heads(30));
    places.reverse();
    assert_eq!(found(&rules, &places, &lands, open), grass);

    // Snow at the place whose weather a cell has closes it, and the other cell still feeds both.
    let snow = GrazingAccess::new(&rules, &places, [(EAST, "pasture", 0)]).unwrap();
    let grass = found(&rules, &places, &lands, &snow);
    let share = ExactRatio::from_unsigned(25, 8);
    assert_eq!(grass[WEST][cattle], share);
    assert_eq!(grass[EAST][sheep], share * heads(6));
}

#[test]
fn ck880_the_ground_of_one_place_goes_before_the_ground_of_two() {
    let (rules, _) = place_with(&[], &[]);
    let cattle = species(&rules, "cattle");
    // Only west reaches cell 1, which feeds five of its ten cattle. The cell between them has room for ten.
    let ground = [(1, 400), (11, 800)];
    let lands = lands(commons(&rules, "..P.................", &ground, 20 - 1));
    let places = [
        named(WEST, &[("cattle", 10)]),
        named(EAST, &[("cattle", 5)]),
    ];
    let grass = found(&rules, &places, &lands, GrazingAccess::all_open());
    assert_eq!(
        (&grass[WEST][cattle], &grass[EAST][cattle]),
        (&heads(10), &heads(5))
    );
}

#[test]
fn ck880_claimed_cells_and_idle_private_ground_feed_nobody_else() {
    let (rules, _) = place_with(&[], &[]);
    let cattle = species(&rules, "cattle");
    let mut lands = lands(commons(&rules, "P.......", &[(3, 400), (4, 400)], 7));
    // East has a level of pasture of its own with 2,800 thousandths of fertility around it, and nothing to eat there.
    let (_, mut east) = place_with(&[("cattle_herding", "pasture")], &[]);
    east.id = EAST.to_owned();
    let land = lands.get_mut(EAST).unwrap();
    land.land_cells.insert("pasture".into(), 4);
    land.fertility_pm.insert("pasture".into(), 2800);
    let mut places = [named(WEST, &[("cattle", 30)]), east];
    let open = GrazingAccess::all_open();
    assert_eq!(
        found(&rules, &places, &lands, open)[WEST][cattle],
        heads(10)
    );

    // A level that stands on a cell, and a move that has set one aside, take it from the animals.
    let claim = |cell| SavedOreClaim {
        cells: vec![cell],
        local_pm: 0,
    };
    places[1].buildings[0].level_records[0].ore_claim = Some(claim(3));
    assert_eq!(found(&rules, &places, &lands, open)[WEST][cattle], heads(5));
    places[1].buildings[0].level_records[0].ore_claim = None;

    // East's own animals use its level first and then the 800 that it left unclaimed, before the ground between the two.
    places[1].buildings[0].herds[cattle] = 45;
    let grass = found(&rules, &places, &lands, open);
    let (west, east) = (&grass[WEST][cattle], &grass[EAST][cattle]);
    // Thirty and ten head ask for the room of ten.
    assert_eq!(*west, ExactRatio::from_unsigned(15, 2));
    assert_eq!(*east, ExactRatio::from_unsigned(25, 2));
}

#[test]
fn ck880_a_month_shared_again_after_a_change_is_as_if_shared_anew() {
    let (rules, _) = place_with(&[], &[]);
    let cattle = species(&rules, "cattle");
    let ground = [(1, 400), (11, 800)];
    let lands = lands(commons(&rules, "..P.................", &ground, 19));
    let places = [
        named(WEST, &[("cattle", 10)]),
        named(EAST, &[("cattle", 15)]),
    ];
    let month = Month::new(&rules, &places, &lands, july()).unwrap();
    let changed = [places[0].clone(), named(EAST, &[("cattle", 40)])];
    let groups = Month::new(&rules, &changed, &lands, july()).unwrap().asked;
    let again = month.with(1, groups[1].clone()).unwrap();
    let anew = found(&rules, &changed, &lands, GrazingAccess::all_open());
    assert_eq!(again[0][0].found, anew[WEST][cattle]);
    assert_eq!(again[1][0].found, anew[EAST][cattle]);
    // The same animals find the same, and trying has spent nothing.
    let same = month.with(1, month.asked[1].clone()).unwrap();
    let before = found(&rules, &places, &lands, GrazingAccess::all_open());
    assert_eq!(same[0][0].found, before[WEST][cattle]);
    assert_eq!(same[1][0].found, before[EAST][cattle]);
}

#[test]
fn ck880_the_year_before_shares_each_month_once_among_the_opening_herds() {
    let (rules, _) = place_with(&[], &[]);
    let (cattle, sheep) = (species(&rules, "cattle"), species(&rules, "sheep"));
    let lands = lands(commons(&rules, "P.......", &[(3, 800)], 7));
    let places = [
        named(WEST, &[("cattle", 10)]),
        named(EAST, &[("sheep", 60)]),
    ];
    let years = year_before(&rules, &places, &lands, july()).unwrap();
    assert_eq!((years.len(), years[0].len()), (2, 12));
    for (month, &season) in rules.grazing_pm.iter().enumerate() {
        let fed = |full| ExactRatio::from_unsigned(u128::from(season) * full, 1000);
        assert_eq!(years[0][month][0][cattle], fed(5), "month {month}");
        assert_eq!(years[1][month][0][sheep], fed(30), "month {month}");
    }
}

#[test]
fn ck880_the_part_found_on_common_ground_is_told_apart() {
    let (rules, _) = place_with(&[], &[]);
    let cattle = species(&rules, "cattle");
    let mut lands = lands(commons(&rules, "P.......", &[(3, 400)], 7));
    lands.remove(EAST);
    let (_, mut west) = place_with(&[("cattle_herding", "pasture")], &[("cattle", 50)]);
    west.id = WEST.to_owned();
    let grass = allot(
        &rules,
        std::slice::from_ref(&west),
        &lands,
        july(),
        GrazingAccess::all_open(),
    )
    .unwrap();
    grazing::feed(&rules, &mut west, &grass[0], july()).unwrap();
    let condition = west.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!((condition.fed_pm, condition.common_pm), (600, 100));
}

#[test]
fn ck880_among_equals_the_lower_owner_goes_before_the_lower_job() {
    let (rules, _) = place_with(&[], &[]);
    let mut west = named(WEST, &[]);
    // Three equal groups cannot share the ground evenly. The last of the jobs is the first household's.
    let job = |number, pop| crate::fixtures::held_job(&rules, number, pop, 20);
    west.trade.jobs = vec![job(1, 1), job(2, 1), job(3, 0)];
    let mut lands = lands(commons(&rules, "P.......", &[(3, 400)], 7));
    lands.remove(EAST);
    let places = std::slice::from_ref(&west);
    let grass = allot(&rules, places, &lands, july(), GrazingAccess::all_open()).unwrap();
    // Stored feed asks them in the same order.
    let eaters = grass[0].eaters(&west).into_iter();
    let found = eaters.map(|eater| match eater.home {
        crate::stored_feed::Home::Lot { job, .. } => (job, eater.grazed),
        other => unreachable!("{other:?}"),
    });
    let found = found.collect::<Vec<_>>();
    assert_eq!(found.iter().map(|row| row.0).collect::<Vec<_>>(), [2, 0, 1]);
    assert!(found[0].1 > found[2].1);
}

#[test]
fn ck882_teams_find_common_ground_before_the_herds_also_when_a_month_is_shared_again() {
    let (rules, _) = place_with(&[], &[]);
    let cattle = species(&rules, "cattle");
    let ground = [(1, 400), (11, 800)];
    let lands = lands(commons(&rules, "..P.................", &ground, 19));
    let kind = rules.vehicles.iter().position(|kind| kind.id == "ox_cart");
    let with_teams = |id, herd, carts: u64, held| {
        let mut place = named(id, &[("cattle", herd)]);
        let given = |number| crate::Vehicle::given(&rules, (number, kind.unwrap(), 0), |_| true);
        place.trade.vehicles = (1..=carts).map(|number| given(number).unwrap()).collect();
        place.trade.jobs = vec![crate::fixtures::held_job(&rules, 1, 0, held)];
        place
    };
    let places = [with_teams(WEST, 10, 2, 3), with_teams(EAST, 15, 1, 1)];
    let month = Month::new(&rules, &places, &lands, july()).unwrap();
    // The one place gets more animals in harness, and then only a larger herd. Nobody else's shares may be wrong by it.
    for (carts, held, herd) in [(3, 30, 15), (1, 1, 40), (1, 1, 15)] {
        let changed = [places[0].clone(), with_teams(EAST, herd, carts, held)];
        let groups = Month::new(&rules, &changed, &lands, july()).unwrap().asked;
        let again = month.with(1, groups[1].clone()).unwrap();
        let access = GrazingAccess::all_open();
        let anew = allot(&rules, &changed, &lands, july(), access).unwrap();
        for ((place, again), anew) in changed.iter().zip(&again).zip(&anew) {
            // None has ground of its own, so all that it grazed is common.
            let grazed = anew.eaters(place).into_iter();
            let grazed: BTreeMap<_, _> = grazed.map(|eater| (eater.home, eater.grazed)).collect();
            for group in again {
                let whole = &group.found + &group.unfed;
                assert_eq!(group.found, *grazed.get(&group.home).unwrap_or(&whole));
                let first = group.home != crate::stored_feed::Home::Building(0);
                let herd_found = &again.iter().find(|row| !row.first).unwrap().found;
                let hungry = group.unfed > ExactRatio::ZERO;
                assert!(!first || !hungry || *herd_found == ExactRatio::ZERO);
            }
            assert_eq!(again.len(), place.trade.vehicles.len() + 2);
        }
    }
    assert!(month.asked[0].iter().all(|group| group.species == cattle));
}
