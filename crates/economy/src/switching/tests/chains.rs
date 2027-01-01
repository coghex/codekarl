//! Work tried together with the work that feeds it (CK-776 slice 2).

use super::chain_support::{FarmOf, method_at, open, place_of};
use super::*;
use crate::tests::good_at;
use ck_sim::Canonical;

const YEAR: u16 = 769;

/// Land with field, bog and sea to spare.
pub(super) fn coast() -> LandCounts {
    let grounds = ["pasture", "bog"];
    LandCounts {
        land_cells: grounds.map(|ground| (ground.into(), 60)).into(),
        fertility_pm: grounds.map(|ground| (ground.into(), 60_000)).into(),
        fertile_cells: 120,
        fertile_cells_by_terrain: grounds.map(|ground| (ground.into(), 60)).into(),
        sea: 20,
        shore: 5,
        ..Default::default()
    }
}

fn inland() -> LandCounts {
    LandCounts {
        sea: 0,
        shore: 0,
        ..coast()
    }
}

fn farm(rules: &Rules) -> &BuildingType {
    rules.buildings.iter().find(|def| def.id == "farm").unwrap()
}

fn farm_mut(rules: &mut Rules) -> &mut BuildingType {
    rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap()
}

/// The methods and counts of a set's new levels, and the methods of the levels it gives up.
pub(super) type Named = (Vec<(String, usize)>, Vec<String>);

/// The sets of the first farm of a place, whose standing forecast makes `forecast`.
pub(super) struct Case<'a> {
    pub(super) rules: &'a Rules,
    pub(super) place: PlaceState,
    pub(super) land: LandCounts,
    pub(super) forecast: &'a [(&'a str, u64)],
}

impl Case<'_> {
    fn with<T>(&self, use_it: impl FnOnce(&mut Chains<'_>) -> T) -> T {
        let def = farm(self.rules);
        let building = &self.place.buildings[0];
        let quality = crate::FarmlandQuality::of(&self.land).unwrap();
        let prices = vec![1000; self.rules.goods.len()];
        let reserved = vec![0; self.rules.goods.len()];
        let jobs = BTreeMap::new();
        let base = wanted_base(
            self.rules,
            &self.place,
            &jobs,
            1,
            &quality,
            YEAR,
            &prices,
            None,
        )
        .unwrap();
        let spare = with_lots(to_spare(self.rules, &base, 0).unwrap(), building);
        let context = LookUpkeep {
            place: &self.place,
            quality: &quality,
            reserved: &reserved,
            spare: &spare,
            salting: None,
        };
        let mut standing =
            current_joint_projection(self.rules, building, def, YEAR, 1, &prices, &context)
                .unwrap();
        for (good, units) in self.forecast {
            standing.output[good_at(self.rules, good)] = Fraction::integer(u128::from(*units));
        }
        let usage = Usage::new(self.rules, &self.place).unwrap();
        let mut chains = Chains::new(
            self.rules,
            &self.place,
            &self.land,
            0,
            def,
            &quality,
            &usage,
            YEAR,
            1,
            free_capacity(def, building).unwrap(),
            &reserved,
            &spare,
            Some(&standing),
        )
        .unwrap();
        use_it(&mut chains)
    }

    fn of(&self, methods: &[&str]) -> Vec<&LevelRecord> {
        let mut found = Vec::<&LevelRecord>::new();
        for id in methods {
            let method = method_at(self.rules, id);
            let next = self.place.buildings[0].level_records.iter().find(|record| {
                record.method as usize == method
                    && !found.iter().any(|other| other.number == record.number)
            });
            found.push(next.unwrap());
        }
        found
    }

    /// The set for `count` levels of `target` when a level of each of `given_up` goes.
    pub(super) fn set(&self, given_up: &[&str], target: &str, count: u64) -> Option<Named> {
        let def = farm(self.rules);
        let free = free_capacity(def, &self.place.buildings[0]).unwrap();
        let start = self.of(given_up);
        let set = self
            .with(|chains| {
                chains.complete(
                    &start,
                    method_at(self.rules, target),
                    count,
                    |method, units| {
                        let size = u64::from(def.methods[method as usize].size_units);
                        let needed = usize::try_from((units - free).div_ceil(size)).unwrap();
                        let members = self.place.buildings[0]
                            .level_records
                            .iter()
                            .filter(|record| record.method == method)
                            .collect::<Vec<_>>();
                        Ok(members.get(..needed).map(<[_]>::to_vec))
                    },
                )
            })
            .unwrap()?;
        let id = |method: usize| def.methods[method].id.clone();
        Some((
            set.groups
                .iter()
                .map(|group| (id(group.method), group.grounds.len()))
                .collect(),
            set.sources
                .iter()
                .map(|record| id(record.method as usize))
                .collect(),
        ))
    }

    /// What the building has of a good once a level of each of `given_up` is gone.
    fn has(&self, given_up: &[&str], good: &str) -> Fraction {
        let start = self.of(given_up);
        self.with(|chains| chains.has(&start)[good_at(self.rules, good)].clone())
    }
}

fn case<'a>(rules: &'a Rules, land: LandCounts, farm: &FarmOf<'_>) -> Case<'a> {
    Case {
        rules,
        place: place_of(rules, std::slice::from_ref(farm)),
        land,
        forecast: &[],
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "It is compared with the set that may not be found."
)]
pub(super) fn named(groups: &[(&str, usize)], given_up: &[&str]) -> Option<Named> {
    let groups = groups.iter().map(|(id, count)| ((*id).into(), *count));
    Some((
        groups.collect(),
        given_up.iter().map(|id| (*id).into()).collect(),
    ))
}

/// A farm with cows and their milkers, a turf level and `free` units, without salt.
fn dairy(rules: &Rules, free: u32) -> PlaceState {
    let farm = FarmOf {
        levels: &[("cattle_herding", 1), ("milking", 1), ("turf_cutting", 1)],
        units: 7 + free,
        stock: &[],
    };
    with_cows(rules, place_of(rules, &[farm]))
}

/// The place with cows at its first farm, whose people milk.
pub(super) fn with_cows(rules: &Rules, mut place: PlaceState) -> PlaceState {
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle");
    place.buildings[0].herds[cattle.unwrap()] = 20;
    place.buildings[0].recipe_state.culture = Some("connachta".into());
    place
}

fn dairy_case(rules: &Rules, free: u32) -> Case<'_> {
    Case {
        rules,
        place: dairy(rules, free),
        land: coast(),
        forecast: &[],
    }
}

#[test]
fn a_dairy_farm_tries_cheese_with_the_salt_level_that_feeds_it() {
    let rules = crate::fixtures::shipped();
    assert_eq!(
        dairy_case(&rules, 3).set(&[], "cheese_making", 1),
        named(&[("salt_boiling", 1), ("cheese_making", 1)], &[])
    );
    // Two units take the pan or the cheese, not both.
    assert_eq!(dairy_case(&rules, 2).set(&[], "cheese_making", 1), None);
}

/// The dairy farm's winter look where the place asks for cheese and for nothing else.
fn dairy_look(rules: &Rules, place: &PlaceState) -> Look {
    let mut prices = vec![0; rules.goods.len()];
    prices[good_at(rules, "cow_cheese")] = 1000;
    let jobs = BTreeMap::from([("cow_cheese".to_owned(), 1_000_000)]);
    let land = coast();
    look_in_year(rules, place, &land, 0, 12, Some(YEAR), &prices, &jobs).unwrap()
}

#[test]
fn the_dairy_farm_chooses_the_set_and_places_all_of_it_or_none() {
    let rules = crate::fixtures::shipped();
    let place = dairy(&rules, 3);
    let look = dairy_look(&rules, &place);
    let answer = &look.moves[look.answer.expect("the set is worth it")];
    assert_eq!(answer.method, method_at(&rules, "cheese_making"));
    let plan = answer.plan.as_ref().unwrap();
    assert_eq!(plan.grounds, [None]);
    assert_eq!(plan.feeders.len(), 1);
    let salt = method_at(&rules, "salt_boiling");
    assert_eq!(plan.feeders[0].method as usize, salt);
    assert_eq!(plan.feeders[0].grounds, [None]);

    let building = &place.buildings[0];
    let saved = crate::PlannedMove {
        ore_claims: plan.ore_claims.clone(),
        records_version: building.records_version,
        sources: Vec::new(),
        target: u32::try_from(answer.method).unwrap(),
        grounds: plan.grounds.clone(),
        feeders: plan.feeders.clone(),
        downsize: None,
    };
    let bytes = saved.to_bytes().unwrap();
    let read = crate::PlannedMove::from_bytes(&bytes).unwrap();
    assert_eq!(read, saved);
    let settled = |land: &LandCounts| {
        let mut place = place.clone();
        place.buildings[0].planned_move = Some(saved.clone());
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        let date = Date {
            year: YEAR + 1,
            month: 1,
            day: 1,
            hour: 12,
        };
        let prices = vec![1; rules.goods.len()];
        run_place_switches(&rules, &mut place, land, date, &prices, &mut ledger, 0).unwrap();
        place.buildings.remove(0)
    };
    let after = settled(&coast());
    let stamps = after
        .level_records
        .iter()
        .filter(|record| [salt, answer.method].contains(&(record.method as usize)))
        .map(|record| record.last_switch)
        .collect::<Vec<_>>();
    assert_eq!(stamps, [Some((YEAR + 1, 1)); 2]);
    assert_eq!(after.level_records.len(), building.level_records.len() + 2);
    // The sea is gone by the first of the month, and with the pan the cheese level.
    let left = settled(&inland());
    assert_eq!(left.level_records, building.level_records);
    assert_eq!(left.planned_move, None);
}

#[test]
fn a_set_whose_target_makes_nothing_never_passes() {
    let rules = crate::fixtures::shipped();
    let mut place = dairy(&rules, 3);
    // People who do not milk: the cheese level stands without milk, and the pan that feeds it makes salt.
    place.buildings[0].recipe_state.culture = None;
    let mut prices = vec![0; rules.goods.len()];
    prices[good_at(&rules, "sea_salt")] = 1000;
    let jobs = BTreeMap::from([("sea_salt".to_owned(), 1_000_000)]);
    let land = coast();
    let look = look_in_year(&rules, &place, &land, 0, 12, Some(YEAR), &prices, &jobs).unwrap();
    let cheese = method_at(&rules, "cheese_making");
    let sets = look.moves.iter().filter(|entry| entry.method == cheese);
    let sets = sets.collect::<Vec<_>>();
    assert!(sets.iter().any(|entry| entry.surplus.positive()));
    assert!(sets.iter().all(|entry| !entry.passes()));
    let answer = &look.moves[look.answer.unwrap()];
    assert_eq!(answer.method, method_at(&rules, "salt_boiling"));
}

#[test]
fn cheese_is_tried_alone_with_one_milk_and_some_salt() {
    let rules = crate::fixtures::shipped();
    let milk = ("cow_milk", 200);
    let with = |stock: &[(&str, u64)]| {
        let farm = FarmOf {
            levels: &[],
            units: 1,
            stock,
        };
        case(&rules, inland(), &farm).set(&[], "cheese_making", 1)
    };
    let alone = named(&[("cheese_making", 1)], &[]);
    assert_eq!(with(&[milk, ("sea_salt", 115)]), alone);
    assert_eq!(with(&[milk, ("sea_salt", 11)]), alone);
    assert_eq!(with(&[milk]), None);
    assert_eq!(with(&[("sea_salt", 115)]), None);
}

#[test]
fn salt_that_lies_open_is_some_salt() {
    let rules = crate::fixtures::shipped();
    let farm = FarmOf {
        levels: &[],
        units: 1,
        stock: &[("cow_milk", 200)],
    };
    let with = |milli: u64, kept: bool| {
        let mut case = case(&rules, inland(), &farm);
        open(
            &mut case.place.buildings[0],
            &rules,
            "sea_salt",
            milli,
            kept,
        );
        (case.set(&[], "cheese_making", 1), case.has(&[], "sea_salt"))
    };
    let alone = named(&[("cheese_making", 1)], &[]);
    assert_eq!(with(500, false), (alone, Fraction::ratio(1, 2)));
    // What is kept for repairs is not the cheese's.
    assert_eq!(with(500, true), (None, Fraction::integer(0)));
    assert_eq!(with(0, false), (None, Fraction::integer(0)));
}

#[test]
fn a_feeder_too_large_gives_way_to_the_next() {
    let rules = crate::fixtures::shipped();
    let farm = FarmOf {
        levels: &[],
        units: 7,
        stock: &[("peat", 5)],
    };
    assert_eq!(
        case(&rules, coast(), &farm).set(&[], "salt_boiling", 1),
        named(&[("turf_cutting", 1), ("salt_boiling", 1)], &[])
    );
}

#[test]
fn a_second_recipe_is_fed_when_the_first_cannot_be() {
    let mut rules = crate::fixtures::shipped();
    let curing = method_at(&rules, "fish_curing");
    let recipes = &mut farm_mut(&mut rules).methods[curing].recipes;
    recipes[0].extra_inputs.clear();
    recipes[0].input_units = 1;
    recipes[0].input = crate::RecipeInput::Good("white_fish".into());
    let mut second = recipes[0].clone();
    second.input = crate::RecipeInput::Good("salmon".into());
    recipes.push(second);
    let farm = FarmOf {
        units: 20,
        ..FarmOf::default()
    };
    let land = LandCounts {
        river: true,
        ..inland()
    };
    let (groups, _) = case(&rules, land, &farm)
        .set(&[], "fish_curing", 1)
        .unwrap();
    // 12,166 batches a year of a pound of salmon, of which one level lands 1,152.
    assert_eq!(
        groups,
        [("river_fishing".into(), 11), ("fish_curing".into(), 1)]
    );
}

#[test]
fn only_the_share_of_the_makers_that_stay_is_credited() {
    let rules = crate::fixtures::shipped();
    let farm = FarmOf {
        levels: &[("salt_boiling", 2)],
        units: 7,
        stock: &[("peat", 1000), ("white_fish", 40_000)],
    };
    let two = Case {
        forecast: &[("sea_salt", 12_240)],
        ..case(&rules, coast(), &farm)
    };
    assert_eq!(
        two.has(&["salt_boiling"], "sea_salt"),
        Fraction::integer(6120)
    );
    // Three levels use 9,125 pounds: the pan that stays leaves 3,005 to one more, and with none credited it would be two.
    assert_eq!(
        two.set(&["salt_boiling"], "fish_curing", 3),
        named(
            &[("salt_boiling", 1), ("fish_curing", 3)],
            &["salt_boiling"]
        )
    );
    assert_eq!(
        two.has(&["salt_boiling", "salt_boiling"], "sea_salt"),
        Fraction::integer(0)
    );
}

#[test]
fn a_maker_without_its_fuel_is_credited_with_nothing() {
    let rules = crate::fixtures::shipped();
    let mut place = place_of(
        &rules,
        &[FarmOf {
            levels: &[
                ("cattle_herding", 1),
                ("milking", 1),
                ("turf_cutting", 1),
                ("salt_boiling", 1),
            ],
            units: 9,
            stock: &[],
        }],
    );
    place.buildings[0].herds = dairy(&rules, 0).buildings[0].herds.clone();
    let farm = Case {
        rules: &rules,
        place,
        land: coast(),
        forecast: &[("sea_salt", 6120)],
    };
    assert_eq!(
        farm.has(&["turf_cutting"], "sea_salt"),
        Fraction::integer(0)
    );
    assert_eq!(farm.set(&["turf_cutting"], "cheese_making", 1), None);
    assert_eq!(
        farm.has(&["salt_boiling"], "sea_salt"),
        Fraction::integer(0)
    );
    assert_eq!(farm.has(&["milking"], "sea_salt"), Fraction::integer(6120));
}

#[test]
fn what_no_longer_runs_is_followed_through_every_level() {
    let mut rules = crate::fixtures::shipped();
    let brewing = method_at(&rules, "brewing");
    farm_mut(&mut rules).methods[brewing].recipes[0].input =
        crate::RecipeInput::Good("mead".into());
    let farm = FarmOf {
        levels: &[("beekeeping", 1), ("mead_making", 1), ("brewing", 1)],
        units: 3,
        stock: &[],
    };
    let forecast = &[("ale", 80), ("mead", 40)];
    let chain = Case {
        forecast,
        ..case(&rules, inland(), &farm)
    };
    assert_eq!(chain.has(&[], "ale"), Fraction::integer(80));
    for good in ["mead", "ale"] {
        assert_eq!(chain.has(&["beekeeping"], good), Fraction::integer(0));
    }
    // Mead from ale and ale from mead, and nothing of either.
    let mead = method_at(&rules, "mead_making");
    farm_mut(&mut rules).methods[mead].recipes[0].input = crate::RecipeInput::Good("ale".into());
    rules.invalidate_derived_caches();
    let ring = Case {
        forecast,
        ..case(&rules, inland(), &farm)
    };
    for good in ["mead", "ale"] {
        assert_eq!(ring.has(&[], good), Fraction::integer(0));
    }
}

#[test]
fn the_levels_given_up_are_chosen_again_for_the_whole_set() {
    let rules = crate::fixtures::shipped();
    let mut place = place_of(
        &rules,
        &[FarmOf {
            levels: &[
                ("cattle_herding", 1),
                ("milking", 1),
                ("turf_cutting", 1),
                ("beekeeping", 4),
            ],
            units: 11,
            stock: &[],
        }],
    );
    place.buildings[0].herds = dairy(&rules, 0).buildings[0].herds.clone();
    let farm = Case {
        rules: &rules,
        place,
        land: coast(),
        forecast: &[],
    };
    assert_eq!(
        farm.set(&["beekeeping"], "cheese_making", 1),
        named(
            &[("salt_boiling", 1), ("cheese_making", 1)],
            &["beekeeping"; 3]
        )
    );
}
