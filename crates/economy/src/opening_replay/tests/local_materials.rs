//! CK-681: workshops start the game with a month of the materials made at their own place.
use super::recipes::stock;
use super::*;

pub(super) fn staffed(rules: &Rules, kind: &str, ground: Option<&str>) -> BuildingState {
    let mut building = building_state(rules, kind, 1, 1);
    building.method_levels[0] = 1;
    sync_levels(rules, &mut building);
    for record in &mut building.level_records {
        record.ground = ground.map(Into::into);
    }
    let def = rules.buildings.iter().find(|b| b.id == kind).unwrap();
    let jobs = crate::level_job_pools(def, &building.method_levels)
        .unwrap()
        .iter()
        .map(|pool| (pool.job.id.clone(), pool.places))
        .collect::<BTreeMap<_, _>>();
    building.employment[0] = Employment {
        workers: jobs.values().sum(),
        jobs,
        ..Employment::default()
    };
    building
}

const BLOOMERY: usize = 1;
const SMITHY: usize = 2;
const FARM: usize = 3;
const PILE: usize = 4;

fn iron_place(rules: &Rules, pile: bool) -> PlaceState {
    let mut place = empty_fixture(rules, staffed(rules, "lumber_camp", Some("forest")));
    place.buildings.push(staffed(rules, "bloomery", None));
    place.buildings.push(staffed(rules, "smithy", None));
    place
        .buildings
        .push(farm(rules, &[("mixed_farming", 1)], "pasture"));
    if pile {
        place.buildings.push(staffed(rules, "charcoal_pile", None));
    }
    place.pops[0].employment = place
        .buildings
        .iter()
        .map(|building| building.employment[0].clone())
        .collect();
    stock(rules, &mut place, BLOOMERY, &[("bog_ore", 150)]);
    // With its store full of tools the smithy hardly works, so the bloomery's own store fills with bars.
    let tools = good(rules, "iron_tools");
    let full = crate::daily_capacity::good_cap(rules, &place.buildings[SMITHY], tools).unwrap();
    place.buildings[SMITHY].stock[tools] = full;
    let land = LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 100), ("pasture".into(), 100)]),
        fertility_pm: BTreeMap::from([("forest".into(), 100_000), ("pasture".into(), 100_000)]),
        fertile_cells: 200,
        ..LandCounts::default()
    };
    replay_place(rules, &mut place, &land, 530_000, date(769, 10, 9, 0)).unwrap();
    place
}

fn month(rules: &Rules, building: &BuildingState, g: usize) -> u64 {
    let prices = rules.goods.iter().map(|g| g.base_price).collect::<Vec<_>>();
    let empty = vec![0; rules.goods.len()];
    crate::supply::reserve::workshop_month(rules, building, 769, &prices, &empty)
        .unwrap()
        .room(g)
        .unwrap()
}

#[test]
fn a_full_pile_goes_on_until_the_workshops_beside_it_have_their_month() {
    let rules = shipped();
    let (charcoal, iron) = (good(&rules, "charcoal"), good(&rules, "wrought_iron"));
    let place = iron_place(&rules, true);
    let held = |index: usize, g: usize| place.buildings[index].stock[g];
    assert_eq!(
        held(PILE, charcoal),
        crate::daily_capacity::good_cap(&rules, &place.buildings[PILE], charcoal).unwrap()
    );
    for (index, g) in [(BLOOMERY, charcoal), (SMITHY, charcoal), (SMITHY, iron)] {
        let month = month(&rules, &place.buildings[index], g);
        assert!(
            (1..=month).contains(&held(index, g)),
            "building {index} holds {} of {}, a month is {month}",
            held(index, g),
            rules.goods[g].id
        );
    }
    assert_eq!((held(0, charcoal), held(FARM, charcoal)), (0, 0));
    assert_eq!(place.pops[0].stock[charcoal], 0);

    let place = iron_place(&rules, false);
    for index in [BLOOMERY, SMITHY] {
        assert_eq!(place.buildings[index].stock[charcoal], 0);
    }
}
