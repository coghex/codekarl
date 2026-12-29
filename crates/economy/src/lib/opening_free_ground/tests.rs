//! Camps by need and turf on free bog at the start (CK-735). A level of woodcutting credits 12,000,000 on own forest
//! and 9,996,000 wholly at 2,000 metres; a level of turf 11,200,000 on own bog and 9,329,600 wholly at 2,000 metres.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::*;
use crate::noble_tests::{pasture, start_data};
use crate::ore_claims::free_ground::CutMap;
use crate::ore_claims::{OreGrid, OreHolders, OreReach, OreSite};
use crate::*;

/// The shipped rules with `milli` thousandths of a fuel unit for each person and day.
fn rules(milli: u64) -> Rules {
    let mut rules = crate::tests::shipped_rules();
    crate::tests::flatten_pasture(&mut rules);
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = milli;
    }
    rules
}

/// The same rules where every head of a peasant pop is an adult, so that a place has people for all its levels (CK-815).
fn all_adults(mut rules: Rules) -> Rules {
    for kind in &mut rules.pop_types {
        kind.dependent_pm = 0;
    }
    rules
}

/// A map of one metre a cell with a place at its corner, and so many free cells of a kind at each distance.
fn around(free: &[(u32, CutGround, u32)]) -> OreReach {
    const COLUMNS: u32 = 3_010;
    let rows = free.iter().map(|(_, _, cells)| cells).sum::<u32>().max(1);
    let mut ground = vec![None; (COLUMNS * rows) as usize];
    let mut row = 0;
    for &(metres, kind, cells) in free {
        // A cell is 0.99857 metres wide here, so the next column lies just past the metre.
        let column = (u64::from(metres) * 65_536).div_ceil(839 * 78);
        for _ in 0..cells {
            ground[usize::try_from(u64::from(row * COLUMNS) + column).unwrap()] = Some(kind);
            row += 1;
        }
    }
    let count = ground.len();
    let mut unowned_land = vec![true; count];
    unowned_land[0] = false;
    OreReach {
        grid: Arc::new(OreGrid {
            width: COLUMNS,
            height: rows,
            ore_pm: vec![0; count],
            unowned_land,
            cut: CutMap {
                ground,
                pieces: vec![1; count],
            },
        }),
        site: OreSite {
            x: 0,
            y: 0,
            row_scale: 78,
            catchment_metres: 0,
        },
        piece: Some(1),
        across: None,
        place: 0,
        holders: Arc::new(OreHolders::default()),
    }
}

/// Pasture for fields and herds, own forest and bog, and free ground beyond.
fn land(own_forest: u32, own_bog: u32, free: &[(u32, CutGround, u32)]) -> LandCounts {
    let mut land = pasture(400, 1000);
    land.land_cells.insert("forest".into(), own_forest);
    land.land_cells.insert("bog".into(), own_bog);
    land.ore_reach = Some(around(free));
    land
}

fn people(peasants: u64, clergy: u64, labourers: u64) -> StartOverride {
    StartOverride {
        culture: Some("ulaid".to_owned()),
        religion: Some("christianity".to_owned()),
        clergy_religion: Some("christianity".to_owned()),
        peasants: Some(peasants),
        clergy: Some(clergy),
        labourers: Some(labourers),
        ..StartOverride::default()
    }
}

fn listed(levels: u32) -> StartOverride {
    StartOverride {
        lumber_camps: vec![CampStart {
            levels,
            owner_type: "peasant".to_owned(),
        }],
        ..people(100, 0, 0)
    }
}

/// The same rules without weavers and tanners, who work only where the place has its heat (CK-816).
fn without_crafts(mut rules: Rules) -> Rules {
    for kind in &mut rules.buildings {
        kind.methods
            .retain(|method| !["weaving", "tanning"].contains(&&*method.id));
    }
    rules
}

/// The start of these places, in this order, each with a farm of so many levels.
fn begin(
    rules: &Rules,
    farm_levels: u32,
    places: &[(&str, StartOverride, &LandCounts)],
) -> (EconomyState, Vec<String>) {
    begin_with(rules, start_data(None, 0, 0, farm_levels), places, None)
}

/// The start of these places from `data`, with the routes between them where they are given.
fn begin_with(
    rules: &Rules,
    mut data: ScenarioEconomy,
    places: &[(&str, StartOverride, &LandCounts)],
    ways: Option<&mut dyn Ways>,
) -> (EconomyState, Vec<String>) {
    data.places = places
        .iter()
        .map(|(id, people, _)| ((*id).to_owned(), people.clone()))
        .collect();
    let locations = places
        .iter()
        .map(|(id, _, land)| StartLocation {
            id: (*id).to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: (*land).clone(),
        })
        .collect::<Vec<_>>();
    let first = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 0,
    };
    let climate = BTreeMap::new();
    match ways {
        Some(ways) => {
            build_structural_state_with_ways(rules, &data, &locations, first, 0, &climate, ways)
        }
        None => build_structural_state(rules, &data, &locations, first, 0, &climate),
    }
    .unwrap()
}

/// The free cells and the factor of each level that cuts, for the camps and for turf.
type Cuts = Vec<(Vec<u32>, u16)>;

fn cuts(rules: &Rules, place: &PlaceState) -> (Cuts, Cuts) {
    let (mut wood, mut turf) = (Cuts::new(), Cuts::new());
    for building in &place.buildings {
        let definition = rules.buildings.iter().find(|b| b.id == building.kind);
        for record in &building.level_records {
            let method = &definition.unwrap().methods[record.method as usize];
            let cells = record.ore_claim.as_ref();
            let level = (
                cells.map_or_else(Vec::new, |claim| claim.cells.clone()),
                record.ore_factor_pm,
            );
            match method.id.as_str() {
                "woodcutting" => wood.push(level),
                "turf_cutting" => turf.push(level),
                _ => {}
            }
        }
    }
    (wood, turf)
}

fn camp_owners(place: &PlaceState) -> Vec<&str> {
    place
        .buildings
        .iter()
        .filter(|building| building.kind == "lumber_camp")
        .filter_map(|building| building.owner_type.as_deref())
        .collect()
}

fn farm(place: &PlaceState) -> Vec<(u32, Option<String>)> {
    place
        .buildings
        .iter()
        .filter(|building| building.kind == "farm")
        .flat_map(|building| &building.level_records)
        .map(|record| (record.method, record.ground.clone()))
        .collect()
}

/// What each level holds: how many free cells, and its factor.
fn held(cuts: &Cuts) -> Vec<(usize, u16)> {
    cuts.iter()
        .map(|(cells, factor)| (cells.len(), *factor))
        .collect()
}

use CutGround::{Bog, Forest};

#[test]
fn a_cold_place_gets_camp_levels_on_the_nearest_free_forest_until_its_year_is_met() {
    // 100 people at 685 a day need 25,002,500 a year.
    let rules = without_crafts(rules(685));
    let with = land(0, 0, &[(2_000, Forest, 12), (2_500, Forest, 6)]);
    let (state, _) = begin(&rules, 4, &[("fort", people(100, 0, 0), &with)]);
    let place = &state.places[0];
    let (wood, turf) = cuts(&rules, place);
    assert_eq!(held(&wood), [(4, 833), (4, 833), (4, 833)]);
    assert!(turf.is_empty());
    assert_eq!(camp_owners(place), ["peasant"]);
    let nearest = with
        .ore_reach
        .as_ref()
        .unwrap()
        .free_cells(Forest, rules.outside_ground.forest.unwrap());
    let mut expected: Vec<_> = nearest[..12].iter().map(|cell| cell.index).collect();
    expected.sort_unstable();
    let taken: Vec<_> = wood
        .iter()
        .flat_map(|(cells, _)| cells.iter().map(|&cell| cell as usize))
        .collect();
    assert_eq!(taken, expected);
    let without = land(0, 0, &[]);
    let (bare, _) = begin(&rules, 4, &[("fort", people(100, 0, 0), &without)]);
    assert!(camp_owners(&bare.places[0]).is_empty());
    assert_eq!(farm(place), farm(&bare.places[0]));
}

#[test]
fn a_raise_opens_no_claim_and_leaves_the_cells_to_a_later_place() {
    // The first place needs 10,001,000 and its listed level gives 12,000,000; the second needs 9,000,900.
    let rules = without_crafts(rules(274));
    let forest = land(4, 0, &[(2_000, Forest, 4)]);
    let mut later = forest.clone();
    later.land_cells.insert("forest".into(), 0);
    let (state, _) = begin(
        &rules,
        30,
        &[
            ("fort", listed(1), &forest),
            ("later", people(90, 0, 0), &later),
        ],
    );
    let (wood, _) = cuts(&rules, &state.places[0]);
    assert_eq!(held(&wood), [(0, 1000)]);
    let (wood, _) = cuts(&rules, &state.places[1]);
    assert_eq!(held(&wood), [(4, 833)]);

    // On its own bog the same raise cuts turf, as before; on free bog it cuts none and gives it no unit.
    let bog = land(4, 0, &[(2_000, Bog, 8)]);
    let none = land(4, 0, &[]);
    let own = land(4, 8, &[]);
    let start =
        |land: &LandCounts| begin(&rules, 30, &[("fort", listed(1), land)]).0.places[0].clone();
    assert!(!cuts(&rules, &start(&own)).1.is_empty(), "the raise holds");
    assert!(cuts(&rules, &start(&bog)).1.is_empty());
    assert_eq!(farm(&start(&bog)), farm(&start(&none)));
}

#[test]
fn wood_goes_before_turf_on_free_ground_and_own_bog_before_both() {
    // 100 people at 240 a day need 8,760,000 a year, and at 410 a day 14,965,000.
    for (milli, own_bog, free, wood_levels, turf_levels) in [
        (240, 0, vec![(2_000, Bog, 8)], vec![], vec![(2, 833)]),
        (
            240,
            0,
            vec![(2_000, Bog, 8), (2_000, Forest, 4)],
            vec![(4, 833)],
            vec![],
        ),
        (
            410,
            0,
            vec![(2_000, Bog, 8), (2_000, Forest, 4)],
            vec![(4, 833)],
            vec![(2, 833)],
        ),
        (
            240,
            2,
            vec![(2_000, Bog, 8), (2_000, Forest, 4)],
            vec![],
            vec![(0, 1000)],
        ),
        (
            240,
            1,
            vec![(2_000, Bog, 8), (2_000, Forest, 4)],
            vec![(4, 833)],
            vec![],
        ),
    ] {
        let rules = rules(milli);
        let land = land(0, own_bog, &free);
        let (state, _) = begin(&rules, 4, &[("fort", people(100, 0, 0), &land)]);
        let (wood, turf) = cuts(&rules, &state.places[0]);
        let case = format!("{milli} a day, {own_bog} cells of own bog, free {free:?}");
        assert_eq!(held(&wood), wood_levels, "{case}");
        assert_eq!(held(&turf), turf_levels, "{case}");
    }
}

#[test]
fn a_look_ahead_holds_nothing_and_the_earlier_place_takes_the_cells() {
    let rules = rules(240);
    let land = land(0, 0, &[(2_000, Forest, 4)]);
    let quality = FarmlandQuality::of(&land).unwrap();
    let by_need = CampsByNeed {
        rules: &rules,
        quality_pm: &quality,
        calendar: (768, 9),
        people: None,
    };
    let budget = land_claims::LandBudget::new(&land);
    let free = FreeGround::of(&rules, &land, &BTreeSet::new());
    assert_eq!(
        by_need.wood_in_reach(&free, &budget, 8_760_000).unwrap(),
        9_996_000
    );
    assert_eq!(free.left(), ["forest"]);
    assert_eq!(budget.terrains["forest"].extraction_cells, 0);

    let (state, _) = begin(
        &rules,
        4,
        &[
            ("first", people(100, 0, 0), &land),
            ("second", people(100, 0, 0), &land),
        ],
    );
    assert_eq!(held(&cuts(&rules, &state.places[0]).0), [(4, 833)]);
    assert!(cuts(&rules, &state.places[1]).0.is_empty());
}

#[test]
fn the_camp_goes_to_who_is_there_and_needs_somebody_to_fell() {
    let rules = rules(240);
    let land = land(0, 0, &[(2_000, Forest, 4)]);
    let start =
        |people: StartOverride| begin(&rules, 4, &[("fort", people, &land)]).0.places[0].clone();
    let clergy = start(people(0, 60, 40));
    assert_eq!(camp_owners(&clergy), ["religious"]);
    assert_eq!(held(&cuts(&rules, &clergy).0), [(4, 833)]);
    assert_eq!(camp_owners(&start(people(0, 100, 0))), ["religious"]);

    let pop = |kind: &str, workers: u64| PopState {
        workers,
        dependents: 5,
        ..make_pop(&rules, kind, "ulaid", "christianity", 10).unwrap()
    };
    assert_eq!(camp_owner(&rules, &[pop("peasant", 0)], 0), None);
    assert_eq!(camp_owner(&rules, &[pop("labourer", 5)], 0), None);
    // Whom the camp's jobs name can fell (CK-818).
    assert_eq!(
        camp_owner(&rules, &[pop("clergy", 5)], 0),
        Some("religious")
    );
    let mut others = rules.clone();
    let mut camps = others.buildings.iter_mut();
    let camp = camps.find(|item| item.id == "lumber_camp").unwrap();
    camp.methods[0].jobs[0].pop_types = vec!["labourer".into()];
    assert_eq!(camp_owner(&others, &[pop("clergy", 5)], 0), None);
    assert_eq!(camp_owner(&rules, &[pop("labourer", 5)], 4), Some("noble"));
    assert_eq!(
        camp_owner(&rules, &[pop("clergy", 5), pop("labourer", 5)], 4),
        Some("religious")
    );
}

#[test]
fn a_tidal_place_cuts_as_the_mainland_does_and_its_camp_is_loaded_again() {
    let rules = rules(240);
    let shore = land(0, 0, &[(2_000, Forest, 4), (2_500, Forest, 4)]);
    let start = |second: &LandCounts| {
        begin(
            &rules,
            4,
            &[
                ("mainland", people(100, 0, 0), &shore),
                ("tidal", people(0, 60, 40), second),
            ],
        )
        .0
    };
    let state = start(&shore);
    let first = cuts(&rules, &state.places[0]).0;
    let second = cuts(&rules, &state.places[1]).0;
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_eq!(first[0].1, 833);
    assert_eq!(second[0].1, 800);
    assert!(first[0].0.iter().all(|cell| !second[0].0.contains(cell)));
    assert_eq!(camp_owners(&state.places[1]), ["religious"]);

    let mut bytes = Vec::new();
    Canonical::encode(&state, &mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let loaded = <EconomyState as Canonical>::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    let mut second_land = shore.clone();
    second_land.ore_reach.as_mut().unwrap().place = 1;
    let lands = BTreeMap::from([
        ("mainland".to_owned(), shore.clone()),
        ("tidal".to_owned(), second_land),
    ]);
    let holders = ore_claims::validate_saved_claims(&rules, &lands, &loaded).unwrap();
    assert_eq!(holders.cells.len(), 8);
}

#[test]
fn a_level_makes_its_factor_from_the_choice_to_the_projection_and_the_capacity() {
    let rules = rules(240);
    let quality = FarmlandQuality::uniform(1000);
    let by_need = CampsByNeed {
        rules: &rules,
        quality_pm: &quality,
        calendar: (768, 9),
        people: None,
    };
    let credit = |factor| StartDemand::fuel_credit(&rules, &by_need.output(factor).unwrap());
    assert_eq!((credit(1000), credit(500)), (12_000_000, 6_000_000));

    let project = |kind: &str, method: &str, ground: &str, good: &str, factor: u16| {
        let definition = rules.buildings.iter().find(|b| b.id == kind).unwrap();
        let index = definition
            .methods
            .iter()
            .position(|item| item.id == method)
            .unwrap();
        let mut record = opening_level(0, index, Some(ground.into()), BTreeMap::new()).unwrap();
        record.ore_factor_pm = factor;
        opening_output_for_records(&rules, definition, &[record], None, (768, 9), &quality).unwrap()
            [good]
    };
    let wood = |factor| project("lumber_camp", "woodcutting", "forest", "hardwood", factor);
    let peat = |factor| project("farm", "turf_cutting", "bog", "peat", factor);
    assert_eq!((wood(1000), wood(500)), (12_000, 6_000));
    assert_eq!((peat(1000), peat(833)), (16_000, 13_328));

    let state = begin(&rules, 4, &[("fort", listed(1), &land(4, 0, &[]))]).0;
    let mut place = state.places[0].clone();
    place
        .buildings
        .retain(|building| building.kind == "lumber_camp");
    assert_eq!(fuel::fuel_capacity(&rules, &place), 12_750_000);
    place.buildings[0].level_records[0].ore_factor_pm = 500;
    assert_eq!(fuel::fuel_capacity(&rules, &place), 6_375_000);
}

#[test]
fn herds_that_take_the_wood_counted_before_them_leave_the_place_short_and_named() {
    // 100 people at 240 a day need 8,760,000 a year; one level on the place's own forest would give 12,000,000.
    let mut rules = rules(240);
    rules.herd_opening.keep_pm = 1000;
    let mut land = land(4, 0, &[(2_000, Bog, 8)]);
    land.fertility_pm.insert("forest".into(), 4_000);
    let budget = land_claims::LandBudget::new(&land);
    let quality = FarmlandQuality::of(&land).unwrap();
    let by_need = CampsByNeed {
        rules: &rules,
        quality_pm: &quality,
        calendar: (768, 9),
        people: None,
    };
    let free = FreeGround::of(&rules, &land, &BTreeSet::new());
    let wood = by_need.wood_in_reach(&free, &budget, 8_760_000);
    assert_eq!(wood.unwrap(), 12_000_000);

    let (state, report) = begin(&rules, 4, &[("fort", people(100, 0, 0), &land)]);
    let place = &state.places[0];
    assert!(
        farm(place)
            .iter()
            .any(|(_, ground)| ground.as_deref() == Some("forest")),
        "a herd stands in the forest: {:?} {report:?}",
        farm(place)
    );
    assert_eq!(cuts(&rules, place), (Cuts::new(), Cuts::new()));
    assert!(
        report
            .iter()
            .any(|line| line.starts_with("fort fuel: ") && line.ends_with("free bog in reach")),
        "{report:?}"
    );
}

/// Peasants whose year of fuel is 4,000,400 at 274 a day.
fn few() -> StartOverride {
    people(40, 0, 0)
}

fn boats(place: &PlaceState) -> Vec<Option<u32>> {
    place
        .buildings
        .iter()
        .flat_map(|building| &building.level_records)
        .filter_map(|record| record.boat)
        .map(Some)
        .collect()
}

#[test]
fn an_island_place_starts_with_a_level_across_the_water_and_its_boat() {
    use crate::ore_claims::across_water::tests::{boat, currach_island};
    let rules = rules(274);
    let mut island = land(0, 0, &[]);
    island.ore_reach = Some(currach_island(&rules));
    let bare = land(0, 0, &[]);
    let start = |land: &LandCounts| begin(&rules, 4, &[("abbey", few(), land)]).0;
    let state = start(&island);
    let place = &state.places[0];
    assert_eq!(cuts(&rules, place).0, [(vec![10, 11, 12, 13], 402)]);
    assert_eq!(camp_owners(place), ["peasant"]);
    assert_eq!(boats(place), [boat(&rules, "currach")]);
    // Nine places, of which 4,000,400 of 4,824,000 take eight.
    let camp = place.buildings.iter().find(|b| b.kind == "lumber_camp");
    assert_eq!(camp.unwrap().fuel_hands, fellers(8));
    assert_eq!(place.trade.vehicles, start(&bare).places[0].trade.vehicles);

    // The look ahead credits the level and takes nothing.
    let quality = FarmlandQuality::of(&island).unwrap();
    let by_need = CampsByNeed {
        rules: &rules,
        quality_pm: &quality,
        calendar: (768, 9),
        people: None,
    };
    let budget = land_claims::LandBudget::new(&island);
    let free = FreeGround::of(&rules, &island, &BTreeSet::new());
    let wood = by_need.wood_in_reach(&free, &budget, 4_000_400);
    assert_eq!(wood.unwrap(), 4_824_000);
    assert_eq!(free.left(), ["forest"]);
}

#[test]
fn a_listed_camp_on_own_forest_across_the_water_has_a_boat() {
    use crate::ore_claims::across_water::tests::{boat, joined_island};
    let rules = rules(274);
    let mut island = land(4, 0, &[]);
    island.ore_reach = Some(joined_island(&rules, false));
    let few = StartOverride {
        lumber_camps: listed(1).lumber_camps,
        ..few()
    };
    let (state, _) = begin(&rules, 4, &[("abbey", few, &island)]);
    let place = &state.places[0];
    assert_eq!(cuts(&rules, place).0, [(vec![], 811)]);
    assert_eq!(boats(place), [boat(&rules, "barge")]);
    let quality = FarmlandQuality::of(&island).unwrap();
    let by_need = CampsByNeed {
        rules: &rules,
        quality_pm: &quality,
        calendar: (768, 9),
        people: None,
    };
    let made = by_need.output(811).unwrap();
    assert_eq!(StartDemand::fuel_credit(&rules, &made), 9_732_000);
}

fn fellers(people: u64) -> BTreeMap<String, u64> {
    BTreeMap::from([("fellers".to_owned(), people)])
}

#[test]
fn a_camp_by_need_calls_its_fuel_hands_and_then_only_people_without_work() {
    use crate::ore_claims::across_water::tests::currach_island;
    let rules = rules(274);
    let mut island = land(0, 0, &[]);
    island.ore_reach = Some(currach_island(&rules));
    let (state, _) = begin(&rules, 4, &[("abbey", few(), &island)]);
    let place = &state.places[0];
    let of = |kind: &str| place.buildings.iter().find(|b| b.kind == kind).unwrap();
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    // How many the camp and a farm with one job of so many places hold after the start's hiring, or have peasants kept for them
    // (CK-821), and how many are left.
    let hired = |method: &str, levels: u32| {
        let mut farm = of("farm").clone();
        farm.method_levels = definition
            .methods
            .iter()
            .map(|item| if item.id == method { levels } else { 0 })
            .collect();
        crate::tests::sync_levels(&rules, &mut farm);
        let mut buildings = [of("lumber_camp").clone(), farm];
        let mut pops = place.pops.clone();
        let kept = fill_starting_employment(&rules, &mut pops, &mut buildings);
        let held = [0, 1].map(|index| {
            let kept = kept.iter().map(|one| u64::from(one.building == index));
            let rows = buildings[index].employment.iter();
            rows.map(|entry| entry.workers).chain(kept).sum::<u64>()
        });
        let adults = pops
            .iter()
            .map(|pop| pop.cells.women.adults + pop.cells.men.adults);
        (held, adults.sum::<u64>() - held[0] - held[1])
    };
    let ([camp, farm], left) = hired("mixed_farming", 4);
    assert_eq!((camp, left), (8, 0));
    assert!(farm > 8);
    let (held, left) = hired("sea_fishing", 1);
    // The camp's other places wait for the opening's last turn of hiring.
    assert_eq!(held, [8, 6]);
    assert!(left > 0);
}

#[path = "tests/camps_first.rs"]
mod camps_first;
#[path = "tests/salt.rs"]
mod salt;
#[path = "tests/salt_asks.rs"]
mod salt_asks;
