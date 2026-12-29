//! CK-777, CK-794: a place that could boil salt has its camps by need before its buildings pick for good.

use super::super::camps_first::{Camps, Division};
use super::*;
use crate::opening_buildings::place_camp;
use crate::opening_level_selection::HerdLevel;
use crate::ore_claims::across_water::tests::{boat, currach_island};
use crate::{CampStart, Ground, KeptLevels, Opening, Site};

const SALT: &str = "salt_boiling";

/// The same rules without the pans, so that no place is divided twice: a pan that burns more than fuel is no level of
/// the start.
fn without_pans(rules: &Rules) -> Rules {
    let mut rules = rules.clone();
    for kind in &mut rules.buildings {
        for method in kind.methods.iter_mut().filter(|method| method.id == SALT) {
            for recipe in &mut method.recipes {
                recipe.extra_inputs = vec![RecipeIngredient {
                    input: recipe.input.clone(),
                    quantity: ProductionRatio {
                        numerator: 1,
                        denominator: 1,
                    },
                }];
            }
        }
    }
    rules
}

/// So many levels of a method at a place.
fn count(rules: &Rules, place: &PlaceState, method: &str) -> usize {
    let of = |building: &BuildingState| {
        let kind = rules.buildings.iter().find(|kind| kind.id == building.kind);
        let records = building.level_records.iter();
        records
            .filter(|record| kind.unwrap().methods[record.method as usize].id == method)
            .count()
    };
    place.buildings.iter().map(of).sum()
}

/// A place by the sea without forest of its own, on this free ground.
fn shore(own_bog: u32, free: &[(u32, CutGround, u32)]) -> LandCounts {
    LandCounts {
        sea: 1,
        ..land(0, own_bog, free)
    }
}

#[test]
fn a_place_whose_camp_leaves_too_little_for_a_pan_starts_as_it_did() {
    // One level across the water gives 4,824 loads; 40 people at 330 a day need 4,818.
    let rules = rules(330);
    let mut island = shore(0, &[]);
    island.ore_reach = Some(currach_island(&rules));
    let start = |rules: &Rules| begin(rules, 6, &[("abbey", few(), &island)]);
    let (now, before) = (start(&rules), start(&without_pans(&rules)));
    assert_eq!(
        cuts(&rules, &now.0.places[0]).0,
        [(vec![10, 11, 12, 13], 402)]
    );
    assert_eq!(boats(&now.0.places[0]), [boat(&rules, "currach")]);
    assert_eq!(now.0.places, before.0.places);
    assert_eq!(now.1, before.1);
}

#[test]
fn a_later_place_finds_the_ground_it_found() {
    // The first needs 8,760 loads and one level of wood. The second needs 14,965 and takes the last wood and the bog.
    let rules = rules(240);
    let coast = shore(0, &[(2_000, Forest, 8), (2_000, Bog, 2)]);
    let inland = LandCounts {
        sea: 0,
        ..coast.clone()
    };
    let start = |rules: &Rules| {
        let places = [
            ("first", people(100, 0, 0), &coast),
            ("later", people(171, 0, 0), &inland),
        ];
        begin(rules, 6, &places)
    };
    let (now, before) = (start(&rules).0, start(&without_pans(&rules)).0);
    assert_eq!(count(&rules, &now.places[0], SALT), 1);
    assert_eq!(count(&rules, &before.places[0], SALT), 0);
    assert_eq!(
        cuts(&rules, &now.places[0]),
        cuts(&rules, &before.places[0])
    );
    let (wood, turf) = cuts(&rules, &now.places[1]);
    assert_eq!((held(&wood), held(&turf)), (vec![(4, 833)], vec![(2, 833)]));
    assert_eq!(now.places[1], before.places[1]);
}

/// The place of `people` on `land` as the start divides it, with the farm of `units` as its only building.
struct Fort {
    rules: Rules,
    land: LandCounts,
    demand: StartDemand,
    units: u32,
}

impl Fort {
    fn new(milli: u64, land: LandCounts) -> Self {
        let rules = rules(milli);
        let pops = [make_pop(&rules, "peasant", "ulaid", "christianity", 100).unwrap()];
        let demand = StartDemand::new(&rules, &pops).unwrap();
        Self {
            rules,
            land,
            demand,
            units: 30,
        }
    }

    /// What `read` makes of the place before its farm has picked.
    fn read<T>(&self, read: impl FnOnce(&CampsByNeed, Division, &[Opening]) -> T) -> T {
        let quality = FarmlandQuality::of(&self.land).unwrap();
        let by_need = CampsByNeed {
            rules: &self.rules,
            quality_pm: &quality,
            calendar: (768, 9),
        };
        let kind = self.rules.buildings.iter().find(|kind| kind.id == "farm");
        let opening = Opening {
            kind: "farm",
            units: self.units,
            building: kind.unwrap(),
            culture: Some("ulaid".to_owned()),
            calendar: (768, 9),
            reserved_horse: None,
            excluded_species: BTreeSet::new(),
        };
        let mut land = self.land.clone();
        let mut budget = land_claims::LandBudget::new(&land);
        let mut free = FreeGround::of(&self.rules, &land, &BTreeSet::new());
        let lacking = self.demand.fuel_lacking();
        free.wood_in_reach = by_need.wood_in_reach(&free, &budget, lacking).unwrap();
        let ground = Ground {
            sea: land.sea,
            land: &mut land,
            budget: Some(&mut budget),
            free: Some(free),
        };
        let place = Division::before(&ground, &self.demand, Camps::new()).unwrap();
        read(&by_need, place, &[opening])
    }

    /// Whether the `second` division is the place's result.
    fn stands(&self, second: &Division) -> bool {
        self.read(|_, _, openings| second.is_the_result(openings))
    }

    /// The camp level more that the `first` division asks for.
    fn level_more(&self, first: &Division) -> Option<CutLevel> {
        self.read(|by_need, _, openings| by_need.level_more(first, openings, &self.land).unwrap())
    }

    /// The place as the start leaves it, and whether its camps by need stand in it.
    fn result(&self) -> (Division, bool) {
        self.read(|by_need, place, openings| {
            let (mut land, mut budget) = (self.land.clone(), place.budget);
            let mut ground = Ground {
                sea: land.sea,
                land: &mut land,
                budget: Some(&mut budget),
                free: Some(place.free),
            };
            let mut demand = place.demand;
            let kept = vec![KeptLevels::default()];
            let listed = (place.camps, Some("peasant"));
            let (placings, camps, stand) = by_need
                .divide(openings, kept, listed, &self.land, &mut ground, &mut demand)
                .unwrap();
            let sea = ground.sea;
            let free = ground.free.take().unwrap();
            let more = false;
            let result = Division {
                land,
                sea,
                budget,
                free,
                demand,
                placings,
                camps,
                more,
            };
            (result, stand)
        })
    }

    fn divided(&self) -> (Division, Division) {
        self.read(|by_need, place, openings| {
            let kept = vec![KeptLevels::default()];
            by_need
                .divide_twice(place, openings, kept, "peasant", &self.land)
                .unwrap()
                .expect("a camp by need stands")
        })
    }
}

/// The records of the camps' levels and the hands they may call.
fn camps(place: &Division) -> Vec<(&str, &[LevelRecord], &BTreeMap<String, u64>)> {
    place
        .camps
        .iter()
        .map(|(camp, owner)| (&**owner, &*camp.level_records, &camp.fuel_hands))
        .collect()
}

/// All that a division leaves to what comes after it.
fn whole(fort: &Fort, place: &Division) -> String {
    let quality = FarmlandQuality::uniform(1000);
    let kind = fort.rules.buildings.iter().find(|kind| kind.id == "farm");
    let site = Site {
        rules: &fort.rules,
        building: kind.unwrap(),
        quality_pm: &quality,
        culture: None,
        calendar: (768, 9),
    };
    let farm = place.placings[0].clone().finish(&site).unwrap();
    format!(
        "{:?} {} {:?} {:?} {:?} {:?} {:?} {:?}",
        place.land,
        place.sea,
        place.budget.terrains,
        place.free,
        place.demand,
        farm.level_records,
        farm.output,
        camps(place),
    )
}

#[test]
fn the_camps_stand_and_hold_their_cells_before_the_farm_picks() {
    let free = [(2_000, Forest, 4)];
    let fort = Fort::new(240, shore(0, &free));
    let (first, _) = fort.divided();
    assert_eq!(camps(&first)[0].1.len(), 1);
    fort.read(|by_need, place, _| {
        assert_eq!(place.free.left(), ["forest"]);
        let bare = place.demand.clone();
        let standing = by_need.stand(place, &first.camps, "peasant").unwrap();
        assert_eq!(camps(&standing), camps(&first));
        assert!(standing.placings.is_empty() && standing.free.left().is_empty());
        // The wood is no part of the count that the other picks read.
        assert_eq!(standing.demand.provided_need(), bare.provided_need());
        assert_eq!(standing.demand.fuel_lacking(), 8_760_000);
        assert_eq!(standing.demand.held_shares(by_need.rules)[0].1, 9_996_000);
    });
    // A place with forest of its own is divided twice too (CK-794). Away from the sea it is divided once, and its camp is not
    // among what that gives; and so where its year is met without a camp by need.
    let own = LandCounts {
        sea: 1,
        ..land(1, 0, &free)
    };
    for (land, twice) in [
        (shore(0, &free), true),
        (own, true),
        (land(0, 0, &free), false),
        (shore(8, &free), false),
    ] {
        let fort = Fort::new(240, land.clone());
        fort.read(|by_need, place, openings| {
            let (mut land, mut budget) = (land.clone(), place.budget);
            let mut ground = Ground {
                sea: land.sea,
                land: &mut land,
                budget: Some(&mut budget),
                free: Some(place.free),
            };
            let mut demand = place.demand;
            let kept = vec![KeptLevels::default()];
            let own = &fort.land;
            let camps = (Camps::new(), Some("peasant"));
            let (_, camps, stand) = by_need
                .divide(openings, kept, camps, own, &mut ground, &mut demand)
                .unwrap();
            assert_eq!((camps.len(), stand), (usize::from(twice), twice));
        });
    }
}

#[test]
fn the_second_division_stands_only_if_it_warms_the_homes() {
    let fort = Fort::new(240, shore(0, &[(2_000, Forest, 8), (2_000, Bog, 2)]));
    let (first, mut second) = fort.divided();
    let (one, two) = (whole(&fort, &first), whole(&fort, &second));
    assert_ne!(one, two);
    assert_eq!(camps(&first)[0].1, camps(&second)[0].1);
    let spare = |place: &Division| place.demand.provided_need().1 - place.demand.fuel_need();
    assert_eq!(
        (spare(&first), spare(&second)),
        (1_236_000, 1_236_000 - 391_680)
    );

    // The second gives the need to the unit, and then one unit less.
    let more = spare(&second);
    second.demand.burn(more);
    assert_eq!(spare(&second), 0);
    assert!(fort.stands(&second));
    second.demand.burn(1);
    assert!(!fort.stands(&second));
}

#[test]
fn salt_takes_only_what_the_homes_level_leaves() {
    // A level at 2,000 metres gives 9,996 loads, the homes burn 8,760, and a salt level takes 391.68.
    for (spare, pans) in [(390_000, 0), (391_679, 0), (391_680, 1), (400_000, 1)] {
        let mut fort = Fort::new(240, shore(0, &[(2_000, Forest, 4)]));
        fort.demand.burn(1_236_000 - spare);
        let (first, second) = fort.divided();
        let salt = |place: &Division| {
            let good = fort
                .rules
                .goods
                .iter()
                .position(|good| good.id == "sea_salt");
            place.demand.provided_goods()[good.unwrap()]
        };
        assert_eq!((salt(&first), salt(&second)), (0, 6_120 * pans), "{spare}");
        assert_eq!(camps(&first)[0].1.len(), 1, "{spare}");
        assert_eq!(camps(&first)[0].1, camps(&second)[0].1, "{spare}");
        let left = second.demand.provided_need().1 - second.demand.fuel_need();
        assert_eq!(left, spare - 391_680 * pans, "{spare}");
        assert!(fort.stands(&second) && !second.more, "{spare}");
        if pans == 0 {
            // Without a pan the two are the same, to the hands and the picks of the farm.
            let mut second = second;
            second.demand.forget_pans();
            assert_eq!(whole(&fort, &first), whole(&fort, &second), "{spare}");
        }
    }
}

/// The shipped rules where a monastery only boils salt, the farm's work has room for three times the hands, and wood and
/// turf are cut in every month.
fn turf_farmers(milli: u64) -> Rules {
    let mut rules = rules(milli);
    let even = rules.seasons["stone"].clone();
    for fuel in ["hardwood", "peat"] {
        rules.seasons.insert(fuel.to_owned(), even.clone());
    }
    for kind in &mut rules.buildings {
        if kind.id == "monastery" {
            kind.methods.retain(|method| method.id == SALT);
        }
        let farm = kind.methods.iter_mut().filter(|_| kind.id == "farm");
        for job in farm.flat_map(|method| &mut method.jobs) {
            job.places *= 3;
        }
    }
    rules
}

#[test]
fn the_camp_keeps_the_hands_that_cut_the_wood_of_the_salts_containers() {
    // 267 people at 115 a day need 11,207.33 loads; a level of turf gives 11,200 and one of wood 12,000.
    let rules = turf_farmers(115);
    let need = 267 * 115 * 365;
    let land = shore(20, &[(100, Forest, 8)]);
    let mut people = people(264, 0, 3);
    (people.levels, people.farm_units) = (Some([0, 1, 0]), Some(38));
    let start = |rules: &Rules| begin(rules, 0, &[("fort", people.clone(), &land)]).0;
    let levels = |state: &EconomyState| {
        [SALT, "turf_cutting", "woodcutting"].map(|method| count(&rules, &state.places[0], method))
    };
    // As the first division has it, the homes lack fuel beside the farm's turf, and a camp is placed.
    assert_eq!(levels(&start(&without_pans(&rules))), [0, 1, 1]);
    // The salt makes the farm cut one level of turf more, and then no fuel is lacking without the camp.
    let mut state = start(&rules);
    assert_eq!(levels(&state), [1, 2, 1]);
    assert!(2 * 11_200_000 >= need + 391_680);

    let place = &state.places[0];
    let camp = place.buildings.iter().position(|b| b.kind == "lumber_camp");
    let camp = camp.unwrap();
    assert_eq!(place.buildings[camp].fuel_hands, fellers(1));
    let hired = |place: &PlaceState| {
        let employed = place.buildings[camp].employment.iter();
        employed.map(|entry| entry.workers).sum::<u64>()
    };
    // The camp's one peasant is kept for it, and works there after the opening's last turn of hiring (CK-821).
    let kept = &state.opening_peasant_reservations.0[0];
    assert!(kept.len() == 1 && kept[0].building == camp);
    assert_eq!(hired(place), 0);
    // Nobody is left over for a camp that calls nobody.
    let mut idle = place.clone();
    idle.buildings[camp].fuel_hands = fellers(0);
    let kept = fill_starting_employment(&rules, &mut idle.pops, &mut idle.buildings);
    assert!(kept.is_empty());
    assert_eq!(hired(&idle), 0);

    let first = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 0,
    };
    let location = StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: land.clone(),
    };
    opening_house_places::fill_house_places(
        &rules,
        &start_data(None, 0, 0, 0),
        &[location],
        first,
        &OpeningPeople::unnamed(0),
        &mut state,
    )
    .unwrap();
    assert_eq!(hired(&state.places[0]), 1);
    let input = opening_replay::StageAInput {
        place_id: "fort",
        land: &land,
    };
    let (_, ledgers) = opening_replay::replay_world(&rules, &mut state, first, &[input]).unwrap();
    let made = |id: &str| {
        let good = rules.goods.iter().position(|good| good.id == id).unwrap();
        ledgers[0].gross_produced[good]
    };
    assert!(made("hardwood") > 4 && made("sea_salt") > 0);
}

/// The salt a division makes.
fn salt(fort: &Fort, place: &Division) -> u128 {
    let mut goods = fort.rules.goods.iter();
    let good = goods.position(|good| good.id == "sea_salt").unwrap();
    place.demand.provided_goods()[good]
}

#[test]
fn a_camp_that_leaves_a_little_less_than_a_pan_burns_has_one_level_more() {
    // As above, with ground for two levels more.
    for (spare, levels) in [
        (0, 2),
        (353_386, 2),
        (391_679, 2),
        (391_680, 1),
        (400_000, 1),
    ] {
        let mut fort = Fort::new(240, shore(0, &[(2_000, Forest, 12)]));
        fort.demand.burn(1_236_000 - spare);
        let (first, second) = fort.divided();
        assert_eq!(camps(&first)[0].1.len(), 1, "{spare}");
        assert_eq!(camps(&second)[0].1.len(), levels, "{spare}");
        assert_eq!(&camps(&second)[0].1[..1], camps(&first)[0].1, "{spare}");
        assert_eq!(
            (salt(&fort, &first), salt(&fort, &second)),
            (0, 6_120),
            "{spare}"
        );
        let left = second.demand.provided_need().1 - second.demand.fuel_need();
        let more = if levels == 2 { 9_996_000 } else { 0 };
        assert_eq!(left, spare + more - 391_680, "{spare}");
        assert!(fort.stands(&second), "{spare}");
    }
}

#[test]
fn no_level_more_is_sought_where_the_year_is_short_or_no_whole_level_is_free() {
    for (cells, short, more) in [(12, 0, true), (12, 1, false), (4, 0, false), (7, 0, false)] {
        let mut fort = Fort::new(240, shore(0, &[(2_000, Forest, cells)]));
        fort.demand.burn(1_236_000);
        let (mut first, _) = fort.divided();
        first.demand.burn(short);
        assert_eq!(
            fort.level_more(&first).is_some(),
            more,
            "{cells} cells, {short} short"
        );
    }
}

#[test]
fn both_parts_of_every_camp_level_are_booked_before_the_buildings_pick() {
    // Six own cells and six beyond: a level on own ground, one of both, and one across. 23,360,000 are needed.
    let own = LandCounts {
        sea: 1,
        ..land(6, 0, &[(2_000, Forest, 6)])
    };
    let fort = Fort::new(640, own);
    let (first, _) = fort.divided();
    let ground = |record: &LevelRecord| {
        let claim = record.ore_claim.as_ref();
        claim.map(|claim| (claim.local_pm, claim.cells.len()))
    };
    let of = camps(&first)[0].1.iter().map(ground).collect::<Vec<_>>();
    assert_eq!(of, [None, Some((2_000, 2)), Some((0, 4))]);
    fort.read(|by_need, place, _| {
        assert_eq!(place.budget.terrains["forest"].extraction_cells, 0);
        let standing = by_need.stand(place, &first.camps, "peasant").unwrap();
        let forest = |division: &Division| {
            let forest = &division.budget.terrains["forest"];
            (
                forest.extraction_cells,
                forest.fertility,
                forest.used_fertility,
            )
        };
        assert_eq!(forest(&standing), forest(&first));
        assert_eq!(forest(&standing).0, 6);
        assert!(standing.free.left().is_empty());
        assert_eq!(camps(&standing), camps(&first));
    });
}

#[test]
fn a_level_more_is_given_back_whole_where_no_pan_comes_of_it() {
    let mut fort = Fort::new(240, shore(0, &[(2_000, Forest, 8)]));
    fort.demand.burn(1_000_000);
    // The place has all the salt it orders.
    let good = fort
        .rules
        .goods
        .iter()
        .position(|good| good.id == "sea_salt");
    fort.demand
        .provide(&fort.rules, &vec![(good.unwrap(), 1_000_000)]);
    let (first, second) = fort.divided();
    assert!(second.more && second.demand.fuel_lacking() == 0);
    assert!(second.free.left().is_empty());
    assert!(!fort.stands(&second));
    // The four cells are free again for whoever comes later.
    let (result, stand) = fort.result();
    assert!(stand);
    assert_eq!(result.free.left(), ["forest"]);
    assert_eq!(whole(&fort, &result), whole(&fort, &first));
}

#[test]
fn a_place_with_forest_of_its_own_and_no_pan_starts_as_it_did() {
    // One level gives 12,000 loads and 100 people at 328 a day need 11,972.
    let rules = rules(328);
    let own = LandCounts {
        sea: 1,
        ..land(4, 0, &[])
    };
    let start = |rules: &Rules| begin(rules, 6, &[("fort", people(100, 0, 0), &own)]);
    let (now, before) = (start(&rules), start(&without_pans(&rules)));
    assert_eq!(held(&cuts(&rules, &now.0.places[0]).0), [(0, 1000)]);
    assert_eq!(now.0.places, before.0.places);
    assert_eq!(now.1, before.1);
}

#[test]
fn a_later_place_gets_the_next_cells_or_none_where_a_level_more_stands() {
    // The first needs 9,855 loads and one level gives 9,996. The later one needs 8,968.05, and one level too.
    let rules = rules(270);
    for farther in [4, 0] {
        let coast = shore(0, &[(2_000, Forest, 8), (2_500, Forest, farther)]);
        let inland = LandCounts {
            sea: 0,
            ..coast.clone()
        };
        let start = |rules: &Rules| {
            let places = [
                ("first", people(100, 0, 0), &coast),
                ("later", people(91, 0, 0), &inland),
            ];
            begin(rules, 6, &places).0
        };
        let (now, before) = (start(&rules), start(&without_pans(&rules)));
        assert_eq!(count(&rules, &now.places[0], SALT), 1);
        let reach = coast.ore_reach.as_ref().unwrap();
        let nearest = reach.free_cells(Forest, rules.outside_ground.forest.unwrap());
        let cells = |from: usize| {
            let four = nearest[from..from + 4].iter();
            let mut four: Vec<_> = four
                .map(|cell| u32::try_from(cell.index).unwrap())
                .collect();
            four.sort_unstable();
            four
        };
        let wood = |state: &EconomyState, place: usize| cuts(&rules, &state.places[place]).0;
        assert_eq!(wood(&before, 0), [(cells(0), 833)]);
        assert_eq!(wood(&now, 0), [(cells(0), 833), (cells(4), 833)]);

        // The later place's cells and their carriage, the loads they give and the hands they call.
        let quality = FarmlandQuality::of(&inland).unwrap();
        let by_need = CampsByNeed {
            rules: &rules,
            quality_pm: &quality,
            calendar: (768, 9),
        };
        let hardwood = rules.goods.iter().position(|good| good.id == "hardwood");
        let later = |state: &EconomyState| {
            let camps = state.places[1].buildings.iter();
            let camp = camps.filter(|building| building.kind == "lumber_camp");
            camp.map(|camp| {
                let [record] = camp.level_records.as_slice() else {
                    panic!("one level");
                };
                let cells = record.ore_claim.as_ref().unwrap().cells.clone();
                let output = by_need.output(record.ore_factor_pm).unwrap();
                assert_eq!(output.len(), 1);
                assert_eq!(Some(output[0].0), hardwood);
                (
                    cells,
                    record.weight_pm,
                    output[0].1,
                    camp.fuel_hands.clone(),
                )
            })
            .collect::<Vec<_>>()
        };
        assert_eq!(later(&before), [(cells(4), 833, 9_996, fellers(9))]);
        if farther == 4 {
            assert_eq!(later(&now), [(cells(8), 800, 9_600, fellers(10))]);
        } else {
            assert_eq!(later(&now), []);
        }
    }
}

#[test]
fn a_place_without_a_camp_by_need_is_divided_as_if_none_came_first() {
    // One level of turf leaves the first 140.5 loads, less than a pan burns, with forest in reach. A listed camp's level meets
    // the year of the second, which boils from what that leaves. No forest is in reach of the third, whose year stays short.
    let free = [(2_000, Forest, 12)];
    for (milli, land, listed, spare) in [
        (303, shore(2, &free), 0, Some(140_500)),
        (240, shore(0, &free), 12_000, Some(2_848_320)),
        (240, shore(0, &[]), 0, None),
    ] {
        let mut fort = Fort::new(milli, land);
        let mut goods = fort.rules.goods.iter();
        let hardwood = goods.position(|good| good.id == "hardwood").unwrap();
        fort.demand.provide(&fort.rules, &vec![(hardwood, listed)]);
        let once = fort.read(|by_need, mut place, openings| {
            let mut ground = Ground {
                sea: place.sea,
                land: &mut place.land,
                budget: Some(&mut place.budget),
                free: Some(std::mem::take(&mut place.free)),
            };
            place.demand.allow_salt_pans();
            let kept = vec![KeptLevels::default()];
            let quality = by_need.quality_pm;
            let demand = &mut place.demand;
            place.placings =
                divide_place(by_need.rules, openings, kept, &mut ground, demand, quality).unwrap();
            place.sea = ground.sea;
            place.free = ground.free.take().unwrap();
            place
        });
        let (result, stand) = fort.result();
        assert!(!stand && result.camps.is_empty());
        assert_eq!(result.demand.fuel_to_spare(), spare);
        assert_eq!(salt(&fort, &result) > 0, listed > 0);
        assert_eq!(whole(&fort, &result), whole(&fort, &once));
    }
}

#[test]
fn the_level_more_is_sought_on_what_the_first_division_left() {
    // Four own cells, one of them for the pigs that the farm keeps; the level by need takes three and one beyond, and gives
    // 11,496 loads. Before the farm has its pigs, the fourth is still free.
    let ground = |record: &LevelRecord| {
        let claim = record.ore_claim.as_ref().unwrap();
        (claim.local_pm, claim.cells.len())
    };
    for (free, expected) in [(4, vec![(3_000, 1)]), (5, vec![(3_000, 1), (0, 4)])] {
        let mut own = LandCounts {
            sea: 1,
            ..land(4, 0, &[(2_000, Forest, free)])
        };
        own.fertility_pm.insert("forest".into(), 4_000);
        let mut fort = Fort::new(240, own);
        fort.demand.burn(11_496_000 - 8_760_000 - 353_000);
        let farm = fort
            .rules
            .buildings
            .iter_mut()
            .find(|kind| kind.id == "farm");
        let methods = &mut farm.unwrap().methods;
        let pigs = methods.iter().position(|method| method.id == "pig_keeping");
        let pigs = pigs.unwrap();
        methods[pigs].herding_land_size = Some(1);
        let kept = KeptLevels {
            herds: vec![HerdLevel {
                method: pigs,
                ground: Some("forest".to_owned()),
                companions: Vec::new(),
            }],
            shearing: false,
        };
        let (first, second) = fort.read(|by_need, place, openings| {
            assert_eq!(place.budget.terrains["forest"].used_fertility, 0);
            by_need
                .divide_twice(place, openings, vec![kept], "peasant", &fort.land)
                .unwrap()
                .unwrap()
        });
        assert_eq!(first.demand.fuel_to_spare(), Some(353_000));
        let claims = camps(&second)[0].1.iter().map(ground).collect::<Vec<_>>();
        assert_eq!(claims, expected, "{free} free cells");
        assert_eq!(salt(&fort, &second) > 0, free == 5, "{free} free cells");
        for division in [&first, &second] {
            let forest = &division.budget.terrains["forest"];
            assert_eq!((forest.extraction_cells, forest.used_fertility), (3, 1_000));
        }
    }
}

#[test]
fn an_order_for_three_pans_brings_one_level_more_and_no_second() {
    // 1,500 people who have all their food and need 8,760 loads.
    for (spare, levels, pans) in [(353_386, 2, 3), (400_000, 1, 1)] {
        let mut fort = Fort::new(16, shore(0, &[(2_000, Forest, 12)]));
        let pops = [make_pop(&fort.rules, "peasant", "ulaid", "christianity", 1_500).unwrap()];
        fort.demand = StartDemand::new(&fort.rules, &pops).unwrap();
        let oats = fort.rules.goods.iter().position(|good| good.id == "oats");
        fort.demand
            .provide(&fort.rules, &vec![(oats.unwrap(), 10_000_000)]);
        fort.demand.burn(1_236_000 - spare);
        let (_, second) = fort.divided();
        assert_eq!(camps(&second)[0].1.len(), levels, "{spare}");
        assert_eq!(salt(&fort, &second), 6_120 * pans, "{spare}");
    }
}

#[test]
fn a_listed_camp_keeps_its_cells_and_its_hands_beside_both_levels() {
    // The listed level holds the four own cells and gives 12,000 loads. The homes need 21,642.614.
    let own = LandCounts {
        sea: 1,
        ..land(4, 0, &[(2_000, Forest, 12)])
    };
    let mut fort = Fort::new(240, own);
    fort.demand.burn(12_000_000 + 1_236_000 - 353_386);
    let (listed, second) = fort.read(|by_need, mut place, openings| {
        let authored = CampStart {
            levels: 1,
            owner_type: "peasant".to_owned(),
        };
        let camp = place_camp(
            by_need.rules,
            "fort",
            0,
            &authored,
            &mut place.land,
            &mut place.sea,
            &mut place.demand,
            by_need.quality_pm,
            Some(&mut place.budget),
            &mut place.free,
            by_need.calendar,
        );
        place.camps = vec![(camp.unwrap(), authored.owner_type)];
        assert_eq!(place.budget.terrains["forest"].extraction_cells, 4);
        assert_eq!(place.demand.fuel_lacking(), 9_642_614);
        let kept = vec![KeptLevels::default()];
        let divided = by_need.divide_twice(place.clone(), openings, kept, "peasant", &fort.land);
        (place, divided.unwrap().unwrap().1)
    });
    let of = camps(&second);
    let [(owner, records, called)] = of.as_slice() else {
        panic!("one camp");
    };
    // The listed level stands once, and the two others hold four cells each that nobody else has.
    assert_eq!((*owner, records.len()), ("peasant", 3));
    assert_eq!(&records[..1], camps(&listed)[0].1);
    assert_eq!(second.budget.terrains["forest"].extraction_cells, 4);
    let cells = records.iter().map(|record| {
        let claim = record.ore_claim.as_ref();
        claim.map_or((0, vec![]), |claim| (claim.local_pm, claim.cells.clone()))
    });
    let cells = cells.collect::<Vec<_>>();
    let reach = fort.land.ore_reach.as_ref().unwrap();
    let nearest = reach.free_cells(Forest, fort.rules.outside_ground.forest.unwrap());
    let four = |from: usize| {
        let four = nearest[from..from + 4].iter();
        let mut four: Vec<_> = four
            .map(|cell| u32::try_from(cell.index).unwrap())
            .collect();
        four.sort_unstable();
        (0, four)
    };
    assert_eq!(cells, [(0, vec![]), four(0), four(4)]);
    // The homes and the pan take 10,034.294 of the 19,992 loads that the two levels give, for which 11 of their 20 places
    // are called beside the ten of the listed one.
    let places = 10 + (2 * 10 * 10_034_294_u64).div_ceil(19_992_000);
    assert_eq!(places, 21);
    assert_eq!(**called, fellers(places));
}

#[test]
fn after_a_pan_a_later_pick_may_cut_free_bog() {
    // The wood in reach is reckoned as 9,996 loads; with a pan the place needs 10,034 and what stands is not yet counted.
    let mut fort = Fort::new(240, shore(0, &[(2_000, Forest, 12), (2_000, Bog, 2)]));
    fort.demand.burn(1_236_000 - 353_386);
    let (first, second) = fort.divided();
    assert!(fort.stands(&second));
    // With the pan the farm picks one level of turf on both cells of the bog, and without it none.
    let farm = fort.rules.buildings.iter().find(|kind| kind.id == "farm");
    let turf = |place: &Division| {
        let quality = FarmlandQuality::uniform(1000);
        let site = Site {
            rules: &fort.rules,
            building: farm.unwrap(),
            quality_pm: &quality,
            culture: None,
            calendar: (768, 9),
        };
        let records = place.placings[0].clone().finish(&site).unwrap();
        let records = records.level_records.into_iter();
        records
            .filter(|record| site.building.methods[record.method as usize].id == "turf_cutting")
            .map(|record| record.ore_claim.map_or(0, |claim| claim.cells.len()))
            .collect::<Vec<_>>()
    };
    assert_eq!((turf(&first), turf(&second)), (vec![], vec![2]));
    // Whoever comes later finds none of that bog.
    assert_eq!(first.free.left(), ["forest", "bog"]);
    assert_eq!(second.free.left(), ["forest"]);
}

#[test]
fn a_later_place_starts_as_it_did_where_it_shares_no_cell_or_the_level_is_given_back() {
    let rules = rules(270);
    for (farm_units, later, pans) in [(6, 2_500, 1), (2, 2_000, 0)] {
        let coast = shore(0, &[(2_000, Forest, 8)]);
        let inland = land(0, 0, &[(later, Forest, 8)]);
        let start = |rules: &Rules| {
            let places = [
                ("first", people(100, 0, 0), &coast),
                ("later", people(100, 0, 0), &inland),
            ];
            begin(rules, farm_units, &places).0
        };
        let (now, before) = (start(&rules), start(&without_pans(&rules)));
        assert_eq!(count(&rules, &now.places[0], SALT), pans, "{later} metres");
        assert!(!cuts(&rules, &now.places[1]).0.is_empty(), "{later} metres");
        assert_eq!(now.places[1], before.places[1], "{later} metres");
    }
}
