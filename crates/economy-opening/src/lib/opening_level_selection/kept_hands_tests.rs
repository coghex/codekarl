//! CK-815: herds and shearers have their people first, and the camps are given theirs from the last picks.

use super::super::{
    BTreeMap, BTreeSet, Candidate, Ground, HerdLevel, LandCounts, Short, Site, StartDemand,
    divide_place, kept_levels, opening_level, salt_pans,
};
use super::*;
use crate::tests::opening_hands_tests::{each_their_own, hands, method};
use crate::{
    BuildingAssignment, FarmlandQuality, Rules, fixtures::shipped_rules, make_pop,
    opening_hands::Levels, trade_food_for_opening_shearing,
};

fn index(building: &BuildingType, id: &str) -> usize {
    building.methods.iter().position(|m| m.id == id).unwrap()
}

fn opening<'a>(rules: &'a Rules, kind: &'a str, units: u32) -> Opening<'a> {
    Opening {
        kind,
        units,
        building: rules.buildings.iter().find(|item| item.id == kind).unwrap(),
        culture: Some("ulaid".to_owned()),
        calendar: (768, 10),
        reserved_horse: None,
        excluded_species: BTreeSet::new(),
    }
}

/// A cattle herd with milkers or without, and shearers or none.
fn herd(opening: &Opening, milked: bool, shearing: bool) -> KeptLevels {
    let milking = index(opening.building, "milking");
    KeptLevels {
        herds: vec![HerdLevel {
            method: index(opening.building, "cattle_herding"),
            ground: Some("pasture".to_owned()),
            companions: milked.then_some(milking).into_iter().collect(),
        }],
        shearing,
        no_herders: false,
    }
}

fn filled(level: &LevelHands) -> u64 {
    level.jobs.iter().map(|job| job.filled).sum()
}

#[test]
fn one_monk_milks_beside_two_herders_and_nobody_without_him() {
    let rules = shipped_rules();
    let openings = [opening(&rules, "monastery", 5)];
    let kept = [herd(&openings[0], false, false)];
    let with = [herd(&openings[0], true, false)];
    let staffed = |people: &[(&str, u64)]| {
        let free = hands(&rules, people);
        can_staff(&openings, (&kept, &with), (0, 0), Some(&free))
            .map(|levels| levels.iter().map(filled).collect::<Vec<_>>())
    };
    assert_eq!(staffed(&[("labourer", 2), ("clergy", 1)]), Some(vec![2, 1]));
    assert_eq!(staffed(&[("labourer", 2)]), None);
}

#[test]
fn a_later_herd_that_takes_an_earlier_shearer_is_refused() {
    let rules = shipped_rules();
    let openings = [
        opening(&rules, "monastery", 5),
        opening(&rules, "nunnery", 5),
    ];
    let kept = [
        herd(&openings[0], false, true),
        herd(&openings[1], false, false),
    ];
    let with = [
        herd(&openings[0], false, true),
        herd(&openings[1], true, false),
    ];
    let staffed = |adults: u64| {
        let free = hands(&rules, &[("labourer", adults)]);
        can_staff(&openings, (&kept, &with), (1, 0), Some(&free)).is_some()
    };
    assert!(!staffed(7));
    assert!(staffed(8));
}

#[test]
fn a_later_herd_has_its_people_before_an_earlier_shearer() {
    let mut rules = shipped_rules();
    for kind in rules
        .buildings
        .iter_mut()
        .filter(|kind| kind.id == "nunnery")
    {
        for job in kind.methods.iter_mut().flat_map(|method| &mut method.jobs) {
            job.pop_types.retain(|kind| kind == "labourer");
        }
    }
    let openings = [
        opening(&rules, "monastery", 5),
        opening(&rules, "nunnery", 5),
    ];
    let kept = [
        herd(&openings[0], false, true),
        herd(&openings[1], false, false),
    ];
    let free = hands(&rules, &[("labourer", 4), ("clergy", 2)]);
    let staffed = staff_kept(&openings, &kept, Some(&free));
    assert_eq!(filled(&staffed[1].herds[0][0]), 2);
    let shearer = staffed[0].shearer.as_ref().unwrap();
    assert_eq!(filled(shearer), 2);
    assert!(shearer.jobs[0].has(&["clergy".to_owned()]));
}

#[test]
fn a_food_level_stands_whose_people_cannot_shear() {
    for (rules, traded) in [(each_their_own(), false), (shipped_rules(), true)] {
        let house = opening(&rules, "monastery", 2).building;
        let [cattle, bees, shearing] =
            ["cattle_herding", "beekeeping", "shearing"].map(|id| index(house, id));
        let mut free = Some(hands(&rules, &[("labourer", 2), ("clergy", 1)]));
        let mut levels = Levels::default();
        for (number, level) in [cattle, bees].into_iter().enumerate() {
            let record = opening_level(number, level, None, BTreeMap::new()).unwrap();
            let theirs = crew(&mut free, &house.methods[level], None);
            levels.push(record, theirs);
        }
        let mut method_levels = vec![0; house.methods.len()];
        (method_levels[cattle], method_levels[bees]) = (1, 1);
        let mut assignment = BuildingAssignment {
            method_levels,
            level_records: levels.records,
            method_suitability: Vec::new(),
            herd_grazing_sums: Vec::new(),
            used_land: 0,
            used_sea: 0,
            used_units: 2,
            output: BTreeMap::new(),
            hands: levels.hands,
            without: BTreeSet::new(),
            short: None,
            no_herders: false,
            fuel_hands: BTreeMap::new(),
        };
        let quality = FarmlandQuality::uniform(1000);
        let land = &mut LandCounts::default();
        let mut people = free.unwrap();
        let trade = &mut assignment;
        trade_food_for_opening_shearing(
            &rules,
            house,
            trade,
            land,
            None,
            &quality,
            Some(&mut people),
        )
        .unwrap();
        assert_eq!(assignment.method_levels[bees], u32::from(!traded));
        assert_eq!(assignment.hands.len(), assignment.level_records.len());
        assert_eq!(assignment.without.contains(&shearing), !traded);
        let monks = u64::from(traded);
        assert_eq!(people, hands(&rules, &[("labourer", 0), ("clergy", monks)]));
    }
}

/// A farm where a herd, then a field and then a pan were placed, all their people there.
fn herd_field_and_pan(rules: &Rules, picks: &[&str]) -> Placing {
    let farm = opening(rules, "farm", 20).building;
    let mut free = Some(hands(rules, &[("peasant", 100)]));
    let mut land = LandCounts::default();
    let mut ground = Ground {
        land: &mut land,
        sea: 0,
        budget: None,
        free: None,
        hands: None,
    };
    let site = Site {
        rules,
        building: farm,
        quality_pm: &FarmlandQuality::uniform(1000),
        culture: None,
        calendar: (768, 10),
    };
    let mut placing = Placing::new(&site, 20, &mut ground, None).unwrap();
    for id in std::iter::once(&"cattle_herding").chain(picks) {
        let number = placing.levels.records.len();
        if number > 0 {
            placing.picks.push(number);
        }
        let record = opening_level(number, index(farm, id), None, BTreeMap::new()).unwrap();
        let theirs = crew(&mut free, method(rules, "farm", id), None);
        placing.levels.push(record, theirs);
    }
    placing.kept = 1;
    placing
}

#[test]
fn a_camp_is_given_people_from_the_last_pick_without_a_pan() {
    let rules = shipped_rules();
    let peasants = ["peasant".to_owned()];
    let farm = opening(&rules, "farm", 20).building;
    let people = |placing: &Placing| placing.levels.hands.iter().map(filled).collect::<Vec<_>>();

    let mut placing = herd_field_and_pan(&rules, &["mixed_farming", "salt_boiling"]);
    assert!(placing.give_one(farm, &peasants));
    assert_eq!(people(&placing), [2, 9, 2]);
    // A curer picked with the pan stays with it; one picked on its own can go.
    let mut placing = herd_field_and_pan(&rules, &["mixed_farming", "salt_boiling", "fish_curing"]);
    assert!(placing.give_one(farm, &peasants));
    assert_eq!(people(&placing), [2, 10, 2, 0]);
    let mut placing = herd_field_and_pan(&rules, &["mixed_farming", "salt_boiling", "fish_curing"]);
    placing.picks.pop();
    assert!(placing.give_one(farm, &peasants));
    assert_eq!(people(&placing), [2, 9, 2, 1]);
    // The herders are asked for last, and by another question.
    let mut placing = herd_field_and_pan(&rules, &["salt_boiling"]);
    assert!(!placing.give_one(farm, &peasants) && placing.keeps_one(&peasants));
    assert!(!placing.give_one(farm, &["labourer".to_owned()]));
}

#[test]
fn a_pan_with_one_boiler_makes_and_burns_half() {
    let rules = shipped_rules();
    let farm = opening(&rules, "farm", 2).building;
    let coast = LandCounts {
        sea: 1,
        ..LandCounts::default()
    };
    let pan = |peasants: u64| -> Vec<Candidate> {
        let free = hands(&rules, &[("peasant", peasants)]);
        salt_pans::candidates(&rules, farm, &coast, Some(&free), 2).unwrap()
    };
    let (whole, half) = (&pan(2)[0], &pan(1)[0]);
    assert_eq!(whole.output[0].1 / 2, half.output[0].1);
    let (whole, half) = (whole.burnt.unwrap(), half.burnt.unwrap());
    assert!(whole.fuel.div_ceil(2).abs_diff(half.fuel) <= 1);
    assert!(whole.containers.div_ceil(2).abs_diff(half.containers) <= 1);
    assert!(pan(0).is_empty());
}

#[test]
fn a_place_gives_each_of_its_people_one_level_and_leaves_units_when_they_run_out() {
    let rules = shipped_rules();
    let openings = [
        opening(&rules, "monastery", 20),
        opening(&rules, "farm", 20),
    ];
    let people = [("peasant", 23), ("labourer", 9), ("clergy", 4)];
    let pops = people.map(|(kind, adults)| {
        let mut pop = make_pop(&rules, kind, "ulaid", "christianity", 1).unwrap();
        pop.workers = adults;
        pop
    });
    let mut land = LandCounts {
        land_cells: [("pasture".to_owned(), 1000)].into(),
        fertility_pm: [("pasture".to_owned(), 1_000_000)].into(),
        fertile_cells: 1000,
        fertile_cells_by_terrain: [("pasture".to_owned(), 1000)].into(),
        ..Default::default()
    };
    let mut budget = crate::land_claims::LandBudget::new(&land);
    let mut ground = Ground {
        land: &mut land,
        sea: 0,
        budget: Some(&mut budget),
        free: None,
        hands: Some(FreeHands::of(&pops)),
    };
    let mut demand = StartDemand::new(&rules, &pops).unwrap();
    let kept = vec![
        herd(&openings[0], true, false),
        herd(&openings[1], true, false),
    ];
    let quality = FarmlandQuality::uniform(1000);
    let placings =
        divide_place(&rules, &openings, kept, &mut ground, &mut demand, &quality).unwrap();
    let mut left = ground.hands.take().unwrap();
    for (placing, opening) in placings.into_iter().zip(&openings) {
        let placed = placing.finish(&opening.site(&rules, &quality)).unwrap();
        assert_eq!(placed.short, Some(Short::Hands));
        assert!(placed.used_units < opening.units);
        for (record, hands) in placed.level_records.iter().zip(placed.hands) {
            assert!(hands.works(&opening.building.methods[record.method as usize]));
            left.give_back(hands);
        }
    }
    assert_eq!(left, FreeHands::of(&pops));
}

#[test]
fn a_cut_keeps_its_own_reason_and_a_herd_without_herders_is_told_apart() {
    let quality = FarmlandQuality::uniform(1000);
    let pasture = LandCounts {
        land_cells: [("pasture".to_owned(), 1000)].into(),
        fertility_pm: [("pasture".to_owned(), 1_000_000)].into(),
        ..Default::default()
    };
    // Nobody is of age. The trial has land for these methods, and the place itself has none.
    let place = |wanted: &[&str]| {
        let mut rules = shipped_rules();
        let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
        let methods = &mut farm.unwrap().methods;
        methods.retain(|method| wanted.contains(&&*method.id));
        let openings = [opening(&rules, "farm", 5)];
        let pops = [make_pop(&rules, "peasant", "ulaid", "christianity", 100).unwrap()];
        let [mut land, mut none] = [pasture.clone(), LandCounts::default()];
        let mut budgets = [&land, &none].map(crate::land_claims::LandBudget::new);
        let [with, without] = &mut budgets;
        let nobody = || Some(hands(&rules, &[("peasant", 0)]));
        let ground = Ground {
            land: &mut land,
            sea: 0,
            budget: Some(with),
            free: None,
            hands: nobody(),
        };
        let mut demand = StartDemand::new(&rules, &pops).unwrap();
        let species = rules.herd_species.len();
        let no_herd = |_: &Opening, _: &BuildingAssignment| Ok(vec![0; species]);
        let kept = kept_levels(&rules, &openings, &ground, &demand, &quality, no_herd).unwrap();
        let mut ground = Ground {
            land: &mut none,
            sea: 0,
            budget: Some(without),
            free: None,
            hands: nobody(),
        };
        let placings =
            divide_place(&rules, &openings, kept, &mut ground, &mut demand, &quality).unwrap();
        let placing = placings.into_iter().next().unwrap();
        let placed = placing.finish(&openings[0].site(&rules, &quality)).unwrap();
        (placed.short, placed.no_herders)
    };
    assert_eq!(place(&["mixed_farming"]), (Some(Short::Room), false));
    let herd = ["cattle_herding", "butchering", "milking"];
    assert_eq!(place(&herd), (Some(Short::Room), true));
}

#[test]
fn the_last_resort_needs_hands_for_a_food_and_an_order_does_not() {
    let rules = shipped_rules();
    let openings = [opening(&rules, "nunnery", 5)];
    let nunnery = openings[0].building;
    let farming = index(nunnery, "nunnery_farming");
    let quality = FarmlandQuality::uniform(1000);
    let site = openings[0].site(&rules, &quality);
    let offered = |people: &[(&str, u64)]| {
        let mut land = LandCounts {
            land_cells: [("pasture".to_owned(), 1000)].into(),
            fertility_pm: [("pasture".to_owned(), 1_000_000)].into(),
            fertile_cells: 1000,
            fertile_cells_by_terrain: [("pasture".to_owned(), 1000)].into(),
            ..Default::default()
        };
        let mut budget = crate::land_claims::LandBudget::new(&land);
        let mut ground = Ground {
            land: &mut land,
            sea: 0,
            budget: Some(&mut budget),
            free: None,
            hands: Some(hands(&rules, people)),
        };
        let placing = Placing::new(&site, 5, &mut ground, None).unwrap();
        let (mut options, _) = placing.candidates(&site, 5, &ground, None).unwrap();
        options.retain(|option| option.index == farming);
        assert_eq!(options.len(), 1);
        StartDemand::fallback(&rules, nunnery, &options)
    };
    // The nuns alone make linen, which the level is still offered for.
    assert_eq!(offered(&[("clergy", 3)]), None);
    // A labourer beside one of them does the nuns' work first (CK-821).
    assert_eq!(offered(&[("clergy", 1), ("labourer", 1)]), None);
    assert_eq!(offered(&[("clergy", 3), ("labourer", 1)]), Some(0));
}

#[test]
fn straw_stays_with_a_religious_houses_field_beside_its_brewer() {
    let rules = shipped_rules();
    let quality = FarmlandQuality::uniform(1000);
    let brewing = |kind: &str| {
        let house = rules.buildings.iter().find(|item| item.id == kind);
        index(house.unwrap(), "brewing")
    };
    // What the field's candidate makes, and whether a brewer comes with it.
    let field = |kind: &str, units: u32, clergy: u64, labourers: u64| {
        let openings = [opening(&rules, kind, units)];
        let site = openings[0].site(&rules, &quality);
        let farming = index(
            openings[0].building,
            &format!(
                "{}_farming",
                match kind {
                    "monastery" => "monastic",
                    _ => kind,
                }
            ),
        );
        let mut land = LandCounts {
            land_cells: [("pasture".to_owned(), 1000)].into(),
            fertility_pm: [("pasture".to_owned(), 1_000_000)].into(),
            fertile_cells: 1000,
            fertile_cells_by_terrain: [("pasture".to_owned(), 1000)].into(),
            ..Default::default()
        };
        let mut budget = crate::land_claims::LandBudget::new(&land);
        let mut ground = Ground {
            land: &mut land,
            sea: 0,
            budget: Some(&mut budget),
            free: None,
            hands: Some(hands(
                &rules,
                &[("clergy", clergy), ("labourer", labourers)],
            )),
        };
        let placing = Placing::new(&site, units, &mut ground, None).unwrap();
        let (options, _) = placing.candidates(&site, units, &ground, None).unwrap();
        let option = options.into_iter().find(|option| option.index == farming)?;
        let made = ["oats", "barley", "straw", "ale"].map(|id| {
            let of_it = option
                .output
                .iter()
                .filter(|(good, _)| rules.goods[*good].id == id);
            of_it.map(|(_, units)| *units).collect::<Vec<_>>()
        });
        Some((made, option.accompanies.contains(&brewing(kind))))
    };
    // The clergy whose own work comes before the field: the prior, or the abbess and two nuns.
    for (kind, clergy) in [("monastery", 1), ("nunnery", 3)] {
        // Nobody harvests: a monastery has no level, and the nuns make linen alone.
        let idle = field(kind, 5, clergy, 0).map(|(made, _)| made);
        assert_eq!(
            idle,
            (kind == "nunnery").then_some([const { Vec::new() }; 4]),
            "{kind}"
        );
        for labourers in [3, 5] {
            let (alone, brewer) = field(kind, 5, clergy, labourers).unwrap();
            assert!(!brewer && alone[3].is_empty());
            let [[oats], [barley], [straw]] = [&alone[0][..], &alone[1], &alone[2]] else {
                panic!("{alone:?}");
            };
            assert!(*oats > 0 && *barley > 0);
            assert_eq!(*straw, (oats * 14_500 + barley * 21_800) * 3 / 50_000);
        }
        // With a brewer beside a full field the barley becomes ale, and the straw is that of the whole harvest, once.
        let (alone, _) = field(kind, 5, clergy + 1, 5).unwrap();
        let (with_ale, brewer) = field(kind, 6, clergy + 1, 5).unwrap();
        assert!(brewer && with_ale[3][0] > 0);
        assert!(with_ale[1].first().is_none_or(|left| *left < alone[1][0]));
        assert_eq!((&with_ale[0], &with_ale[2]), (&alone[0], &alone[2]));
    }
}
