//! CK-681: a new game starts as if last summer's digging had been done.
use super::super::digging::DiggingYear;
use super::*;
use crate::fixtures::material_makers::staffed;
use ck_sim::exact_ratio::ExactRatio as Q;

const ORE_CELLS_PM: u64 = 2_200;

fn ground(material: &str) -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 100)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 100_000)]),
        fertile_cells: 100,
        material_pm: BTreeMap::from([(material.into(), ORE_CELLS_PM)]),
        ..LandCounts::default()
    }
}

fn place_of(rules: &Rules, buildings: Vec<BuildingState>) -> PlaceState {
    let mut buildings = buildings.into_iter();
    let mut place = empty_fixture(rules, buildings.next().unwrap());
    place.buildings.extend(buildings);
    place.pops[0].employment = place
        .buildings
        .iter()
        .map(|building| building.employment[0].clone())
        .collect();
    place
}

fn target(rules: &Rules, building: &BuildingState, g: usize) -> u64 {
    crate::building_target_cap(rules, building, g).unwrap()
}

/// One day's digging: what each building received of the good, and the share of its work each has left.
fn dig(
    rules: &Rules,
    digging: &mut DiggingYear,
    place: &PlaceState,
    land: &LandCounts,
    day: Date,
    g: usize,
) -> (Vec<u64>, Vec<Q>) {
    let mut receipts = Receipts::new(rules, place);
    let mut ledger = PlaceLedger::new(rules, place).unwrap();
    let shares = digging
        .day(rules, place, land, day, &mut receipts, &mut ledger)
        .unwrap();
    let got = (0..place.buildings.len())
        .map(|b| {
            receipts.building_projection(rules, place, b).unwrap().stock[g]
                - place.buildings[b].stock[g]
        })
        .collect::<Vec<_>>();
    let made = got.iter().sum::<u64>();
    assert_eq!(
        (ledger.gross_produced[g], ledger.gross_raw[g]),
        (made, made)
    );
    (got, shares)
}

#[test]
fn ore_is_dug_in_summer_up_to_the_bloomerys_year_or_the_farms_days() {
    let rules = shipped();
    let ore = good(&rules, "bog_ore");
    let land = ground("iron_ore");
    let start = date(769, 10, 9, 0);
    for (levels, bound_by_days) in [(1, true), (3, false)] {
        let new = || {
            place_of(
                &rules,
                vec![
                    farm(&rules, &[("mixed_farming", levels)], "pasture"),
                    staffed(&rules, "bloomery", None),
                ],
            )
        };
        let mut place = new();
        let wanted = target(&rules, &place.buildings[1], ore);
        // From 1 May less than a day is carried over, and 153 days each add a fiftieth of ten workers a level.
        let days = 999_999 + 153 * 200_000 * u64::from(levels);
        let expected = if bound_by_days {
            days * 3 / 1_000_000
        } else {
            wanted
        };
        assert_eq!(expected < wanted, bound_by_days);
        let ledger = replay_place(&rules, &mut place, &land, 530_000, start).unwrap();
        assert_eq!(ledger.gross_raw[ore], expected);
        // The bloomery had no charcoal, so it still holds all of it, and nobody else has any.
        assert_eq!(place.buildings[1].stock[ore], expected);
        assert_eq!(physical_stock(&rules, &place).unwrap()[ore], expected);
        assert_eq!(ledger.overflow_loss[ore], 0);

        // The same days by themselves: only the summer digs, and the game takes over what is left of allowance and ground.
        let mut alone = new();
        let mut digging = DiggingYear::new(&rules, &alone).unwrap();
        for day in calendar::window(start).unwrap() {
            let (got, shares) = dig(&rules, &mut digging, &alone, &land, day, ore);
            assert_eq!(got[0], 0);
            assert!(got[1] == 0 || (5..=9).contains(&day.month), "{day:?}");
            assert_eq!(shares[0] < Q::ONE, got[1] > 0);
            assert_eq!(shares[1], Q::ONE);
            alone.buildings[1].stock[ore] += got[1];
        }
        digging.hand_over(&mut alone);
        assert_eq!(place.dug_ground, alone.dug_ground);
        assert_eq!(place.buildings[0].digging, alone.buildings[0].digging);
        let index = rules
            .dug_goods
            .iter()
            .position(|dug| dug.good == ore)
            .unwrap();
        assert_eq!(
            crate::digging::dug_in_year(&place.dug_ground, index, 769),
            expected
        );
        let handed = place.buildings[0].digging;
        assert!(handed.allowance > 0);
        assert_eq!((handed.morning, handed.owed), (0, 0));
    }
}

#[test]
fn one_worker_digs_no_more_than_a_day_and_keeps_the_rest_of_the_allowance() {
    let rules = shipped();
    let stone = good(&rules, "quarry_stone");
    let land = ground("quality_stone");
    let mut small = farm(&rules, &[("mixed_farming", 1)], "pasture");
    small.employment[0].workers = 1;
    for workers in small.employment[0].jobs.values_mut() {
        *workers = 1;
    }
    let yard = || {
        let mut yard = staffed(&rules, "masons_yard", None);
        yard.stock[stone] = target(&rules, &yard, stone);
        yard
    };
    let mut place = place_of(&rules, vec![small, yard(), yard()]);
    let full = place.buildings[1].stock[stone];
    let mut digging = DiggingYear::new(&rules, &place).unwrap();
    for (month, day) in (1..=31)
        .map(|day| (12, day))
        .chain((1..=30).map(|day| (1, day)))
    {
        let year = if month == 12 { 768 } else { 769 };
        let (got, _) = dig(
            &rules,
            &mut digging,
            &place,
            &land,
            date(year, month, day, 0),
            stone,
        );
        assert_eq!(got, [0, 0, 0]);
    }
    // 62 mornings of a fiftieth of a day are 1.24 days, and a day digs five units.
    for b in [1, 2] {
        place.buildings[b].stock[stone] = full - 3;
    }
    let (got, shares) = dig(
        &rules,
        &mut digging,
        &place,
        &land,
        date(769, 1, 31, 0),
        stone,
    );
    assert_eq!(got, [0, 3, 2]);
    assert_eq!(shares, [Q::ZERO, Q::ONE, Q::ONE]);
    digging.hand_over(&mut place);
    assert_eq!(place.buildings[0].digging.allowance, 240_000);
}

#[test]
fn digging_leaves_the_same_share_of_direct_output_and_of_recipe_work() {
    let rules = shipped();
    let day = date(769, 9, 20, 0);
    let mixed = farm(&rules, &[("mixed_farming", 1), ("milking", 1)], "pasture");
    let place = place_of(&rules, vec![mixed]);
    let run = |share: Q| {
        let mut production = Production::new(&rules, &place, day).unwrap();
        production.work_left[0] = share;
        let output = production
            .day(&rules, &place.buildings[0], &ground("iron_ore"), 0, day)
            .unwrap();
        let mut made = production.carry[0].iter().flatten().cloned().sum::<Q>();
        made += Q::from(output.iter().sum::<u64>());
        (made, production.work[0].iter().cloned().sum::<Q>())
    };
    let (made, work) = run(Q::ONE);
    assert!(made > Q::ZERO && work > Q::ZERO);
    let quarter = Q::from_unsigned(1, 4);
    assert_eq!(run(quarter.clone()), (&made * &quarter, &work * &quarter));
    assert_eq!(run(Q::ZERO), (Q::ZERO, Q::ZERO));
}

#[test]
fn two_diggers_never_dig_the_same_order() {
    let rules = shipped();
    let ore = good(&rules, "bog_ore");
    let land = ground("iron_ore");
    let mut place = place_of(
        &rules,
        vec![
            farm(&rules, &[("mixed_farming", 2)], "pasture"),
            staffed(&rules, "bloomery", None),
            farm(&rules, &[("mixed_farming", 3)], "pasture"),
        ],
    );
    let full = target(&rules, &place.buildings[1], ore);
    let mut digging = DiggingYear::new(&rules, &place).unwrap();
    let mut both = false;
    for day in 1..=31 {
        // Four loads of room: more than either farm's share of the day, less than both have saved up after a few days.
        place.buildings[1].stock[ore] = full - 4;
        let (got, shares) = dig(
            &rules,
            &mut digging,
            &place,
            &land,
            date(769, 5, day, 0),
            ore,
        );
        assert!(got[1] <= 4 && got[0] + got[2] == 0, "{day}: {got:?}");
        both |= got[1] == 4 && shares[0] < Q::ONE && shares[2] < Q::ONE;
    }
    assert!(both, "on some day both farms dig for the four loads");
}

#[test]
fn a_place_with_nothing_to_dig_opens_as_before() {
    let rules = shipped();
    let mut without = rules.clone();
    without.digging_limit_pm = 0;
    let open = |rules: &Rules| {
        let mut place = place_of(
            rules,
            vec![
                farm(rules, &[("mixed_farming", 1)], "pasture"),
                staffed(rules, "lumber_camp", Some("forest")),
                staffed(rules, "wright", None),
            ],
        );
        let land = LandCounts {
            material_pm: BTreeMap::new(),
            ..ground("none")
        };
        replay_place(rules, &mut place, &land, 530_000, date(769, 10, 9, 0)).unwrap();
        assert!(place.dug_ground.is_empty());
        for building in &mut place.buildings {
            building.digging = crate::Digging::default();
        }
        place
    };
    assert_eq!(open(&rules), open(&without));
}
