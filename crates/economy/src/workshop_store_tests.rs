//! CK-657: a workshop keeps its goods and its owner.

use std::collections::BTreeMap;

use ck_sim::Canonical;

use crate::{
    DataError, Date, EconomyState, Employment, ForgottenOwner, PlaceState, Rules,
    building_good_cap, building_target_cap, contracts, craft_workshop, daily_capacity,
    daily_production, daily_recipe, daily_stage, fixtures, fractions::Fraction, place_deaths,
    population, receipt_capacity_ml, receive_building, record_workshop_owners,
    resolve_owner_shares, swap_tests::add_building, tests::prepare_test_people,
    validate_level_records, volume_used, workshop_earnings,
};

/// A workshop of `kind` with a full crew from the first pop.
fn workshop(kind: &str, pops: usize, levels: u32) -> (Rules, PlaceState) {
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, pops);
    let job = &rules
        .buildings
        .iter()
        .find(|definition| definition.id == kind)
        .unwrap()
        .methods[0]
        .jobs[0];
    let mut building = craft_workshop(&rules, pops, kind, levels, Some("isles".into())).unwrap();
    let places = u64::from(job.places) * u64::from(levels);
    building.employment[0] = Employment {
        workers: places,
        jobs: BTreeMap::from([(job.id.clone(), places)]),
        ..Employment::default()
    };
    for (pop, employment) in place.pops.iter_mut().zip(&building.employment) {
        pop.employment.push(employment.clone());
    }
    place.buildings.push(building);
    (rules, place)
}

struct Day {
    rules: Rules,
    place: PlaceState,
    morning: Vec<daily_stage::BuildingMorning>,
    locks: contracts::PlaceEstateLocks,
    tools: Vec<Fraction>,
}

impl Day {
    /// The morning up to noon, with the crew's whole work and every level at `tools`.
    fn begin(rules: Rules, mut place: PlaceState, tools: &Fraction) -> Self {
        let building = &place.buildings[0];
        let (job, workers) = building.employment[0].jobs.iter().next().unwrap();
        let today = BTreeMap::from([((0, 0, job.clone()), workers * 1_000_000)]);
        let date = Date {
            year: 769,
            month: 4,
            day: 1,
            hour: 12,
        };
        let book = contracts::ContractBook::default();
        let crews = daily_production::PresentCrews::new();
        let prices = place.prices_milli.clone();
        let mut morning = daily_stage::plan_place_morning_at(
            &rules, &place, &book, &prices, date, &today, &crews,
        )
        .unwrap();
        let tools = vec![tools.clone(); place.buildings[0].level_records.len()];
        morning[0]
            .slow_to_tools(&rules, &mut place.buildings[0], &prices, date.month, &tools)
            .unwrap();
        let stock = morning
            .iter()
            .map(|plan| plan.recipes.reservation.stock.clone())
            .collect::<Vec<_>>();
        let pantry = morning
            .iter()
            .map(|plan| plan.recipes.reservation.pantry_milli.clone())
            .collect::<Vec<_>>();
        let locks = daily_stage::RawPlaceDay {
            rules: &rules,
            contracts: &book,
            waters: &crate::PlaceWaters::default(),
            seed: 42,
            date,
            quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            prices: &prices,
            today: &today,
            crews: &crews,
            reserved_stock: &stock,
            reserved_pantry_milli: &pantry,
        }
        .noon_locks(&place)
        .unwrap();
        Self {
            rules,
            place,
            morning,
            locks,
            tools,
        }
    }

    fn good(&self, id: &str) -> usize {
        fixtures::good(&self.rules, id)
    }

    /// The units of a good that are free to use or sell at noon.
    fn free(&self, id: &str) -> u64 {
        let good = self.good(id);
        let split = self
            .locks
            .building_good_split(0, u32::try_from(good).unwrap())
            .unwrap();
        self.place.buildings[0].stock[good] - split.old - split.made
    }

    /// The part of a noon delivery that the workshop refuses.
    fn refused(&mut self, id: &str, units: u64) -> Result<u64, DataError> {
        let good = self.good(id);
        receive_building(&self.rules, &mut self.place.buildings[0], good, units)
    }

    /// Work the day out, and return the units made of `output` and the thousandths used of `input`.
    fn finish(&mut self, output: &str, input: &str) -> (u64, u64) {
        let (output, used) = (self.good(output), self.good(input));
        let wood = |place: &PlaceState| {
            place.buildings[0].stock[used] * 1000
                + place.buildings[0]
                    .recipe_state
                    .pantry_milli
                    .get(input)
                    .copied()
                    .unwrap_or(0)
        };
        let before = wood(&self.place);
        let definition = self
            .rules
            .buildings
            .iter()
            .find(|definition| definition.id == self.place.buildings[0].kind)
            .unwrap();
        let rates = daily_recipe::recipe_credit_rates(&self.rules, definition).unwrap();
        let prices = self.place.prices_milli.clone();
        let ledger = self.morning[0]
            .process_reserved_with_exact_tools(
                &self.rules,
                &mut self.place,
                0,
                &prices,
                4,
                &vec![1000; self.tools.len()],
                &self.tools,
                &rates,
            )
            .unwrap();
        assert!(
            self.place.buildings[0].recipe_state.held_room.is_empty(),
            "no room is held into the next day"
        );
        (ledger.produced[output], before - wood(&self.place))
    }
}

fn wright(wood: u64, room: u64, tools: &Fraction) -> Day {
    let (rules, mut place) = workshop("wright", 1, 1);
    let beams = fixtures::good(&rules, "hewn_timber_hard");
    place.buildings[0].stock[fixtures::good(&rules, "hardwood")] = wood;
    let cap = daily_capacity::good_cap(&rules, &place.buildings[0], beams).unwrap();
    assert_eq!(cap, 610, "sixty-one days of ten beams");
    place.buildings[0].stock[beams] = cap - room;
    // This farm has room for beams, but the wright's own store decides.
    let farm = add_building(&rules, &mut place, "farm", 1);
    assert!(building_good_cap(&rules, &place.buildings[farm], beams).unwrap() > 0);
    Day::begin(rules, place, tools)
}

#[test]
fn a_workshop_stops_at_its_room_and_slows_without_tools() {
    let (whole, half) = (Fraction::integer(1), Fraction::ratio(1, 2));
    let beams = "hewn_timber_hard";
    let wood = "hardwood";

    // Half speed still allows five beams, but there is room for three: 7.5 loads, opened as eight.
    let mut day = wright(25, 3, &half);
    assert_eq!(day.free(wood), 17);
    assert_eq!(day.finish(beams, wood), (3, 7500));
    // With room for more, the tools decide. The five beams that were not made leave their wood free.
    let mut day = wright(25, 20, &half);
    assert_eq!(day.free(wood), 12);
    assert_eq!(day.finish(beams, wood), (5, 12_500));
    // With tools, the whole day's work is done.
    let mut day = wright(25, 20, &whole);
    assert_eq!(day.free(wood), 0);
    assert_eq!(day.finish(beams, wood), (10, 25_000));

    // A full wright makes nothing and uses nothing.
    let mut day = wright(25, 0, &whole);
    assert_eq!(day.free(wood), 25);
    assert_eq!(day.finish(beams, wood), (0, 0));

    // A full store of brushwood does not stop the beams.
    let mut day = wright(25, 20, &whole);
    let brushwood = day.good("brushwood");
    let cap = daily_capacity::good_cap(&day.rules, &day.place.buildings[0], brushwood).unwrap();
    day.place.buildings[0].stock[brushwood] = cap;
    assert_eq!(day.finish(beams, wood), (10, 25_000));

    // Two beams sold at noon make room for two more after noon, but only the day's slowed work is left for them.
    for (room, made) in [(3, 5), (4, 5)] {
        let mut day = wright(25, room, &half);
        let good = day.good(beams);
        day.place.buildings[0].stock[good] -= 2;
        assert_eq!(day.finish(beams, wood), (made, made * 2500));
    }

    // Beams that arrive at noon cannot take the room of the three that are planned.
    let mut day = wright(25, 3, &whole);
    assert_eq!(day.refused(beams, 2).unwrap(), 2);
    assert_eq!(day.finish(beams, wood), (3, 7500));
    let good = day.good(beams);
    assert_eq!(day.place.buildings[0].stock[good], 610);

    // A kiln's lime needs indoor volume, which other goods cannot take at noon either.
    let (rules, mut place) = workshop("lime_kiln", 1, 1);
    for id in ["limestone", "hardwood"] {
        place.buildings[0].stock[fixtures::good(&rules, id)] = 20;
    }
    let (lime, iron) = (
        fixtures::good(&rules, "lime"),
        fixtures::good(&rules, "wrought_iron"),
    );
    let capacity = receipt_capacity_ml(&rules, &place.buildings[0]).unwrap();
    let free = 3 * u128::from(rules.goods[lime].volume_ml);
    place.buildings[0].stock[iron] =
        u64::try_from((capacity - free) / u128::from(rules.goods[iron].volume_ml)).unwrap();
    let mut without_plan = place.buildings[0].clone();
    let tools = fixtures::good(&rules, "iron_tools");
    assert_eq!(
        receive_building(&rules, &mut without_plan, tools, 1).unwrap(),
        0
    );
    let mut day = Day::begin(rules, place, &whole);
    assert_eq!(day.refused("iron_tools", 1).unwrap(), 1);
    assert_eq!(day.finish("lime", "limestone"), (3, 6000));
    assert_eq!(
        volume_used(&day.rules, &day.place.buildings[0].stock, None).unwrap(),
        capacity
    );

    two_levels_hold_room_for_what_they_deliver();
    filling_a_store_is_not_a_loss();
}

fn two_levels_hold_room_for_what_they_deliver() {
    let (beams, wood) = ("hewn_timber_hard", "hardwood");
    let (rules, mut place) = workshop("wright", 1, 2);
    let good = fixtures::good(&rules, beams);
    let building = &mut place.buildings[0];
    let cap = daily_capacity::good_cap(&rules, building, good).unwrap();
    building.stock[good] = cap - 21;
    building.stock[fixtures::good(&rules, wood)] = 60;
    // Each level has half a thousandth saved, and today makes half a thousandth less than ten beams. Together that is 19.999
    // beams, but each level's own rounding delivers ten.
    for record in building.level_records.iter().cloned() {
        building
            .recipe_state
            .post_daily_output_fraction(
                record.number,
                u32::try_from(good).unwrap(),
                &Fraction::ratio(10_001, 2),
            )
            .unwrap();
    }
    let mut day = Day::begin(rules, place, &Fraction::ratio(19_999, 20_000));
    assert_eq!(day.refused(beams, 2).unwrap(), 1);
    assert_eq!(day.finish(beams, wood).0, 20);
    assert_eq!(day.place.buildings[0].stock[good], cap);
}

/// The first day of a quarter: count the one that ended.
fn quarter_day(rules: &Rules, place: &mut PlaceState, month: u8) {
    let date = Date {
        year: 769,
        month,
        day: 1,
        hour: 12,
    };
    workshop_earnings::close_quarters(rules, place, date).unwrap();
}

fn filling_a_store_is_not_a_loss() {
    const COST: i64 = 25_000; // 2.5 loads at the base price of 10
    let whole = Fraction::integer(1);
    let (beams, wood) = ("hewn_timber_hard", "hardwood");
    let figures = |place: &PlaceState| place.buildings[0].earnings.figures();

    // The end of the opening counts the store, and so does the end of a quarter that was not full. Neither adds anything.
    let Day {
        rules, mut place, ..
    } = wright(25, 3, &whole);
    place.buildings[0].recipe_state.held_room.clear();
    let begun = workshop_earnings::WorkshopEarnings::begin(&rules, &place.buildings[0]).unwrap();
    assert_eq!(begun.figures(), (0, [0; 4], 0, 607));
    quarter_day(&rules, &mut place, 1);
    assert_eq!(figures(&place), (0, [0; 4], 0, 607));

    // It fills its store in one quarter: three beams of 7.5 loads, for which it opens eight.
    let (good, load) = (fixtures::good(&rules, beams), fixtures::good(&rules, wood));
    place.prices_milli[load] = 9_000;
    let mut day = Day::begin(rules, place, &whole);
    assert_eq!(day.finish(beams, wood), (3, 7500));
    let building = &mut day.place.buildings[0];
    workshop_earnings::wages(building, 700).unwrap();
    workshop_earnings::upkeep(building, &ck_sim::exact_ratio::ExactRatio::from(300)).unwrap();
    quarter_day(&day.rules, &mut day.place, 4);
    let spring = -8 * 9_000 - 700 - 300;
    assert_eq!(
        figures(&day.place),
        (0, [spring + 3 * COST, 0, 0, 0], 1, 610)
    );

    // In the next it sells them, and makes and sells three more of dearer wood, of which the half load left over is not
    // charged again.
    let Day {
        rules, mut place, ..
    } = day;
    let sell = |place: &mut PlaceState| {
        place.buildings[0].stock[good] -= 3;
        workshop_earnings::income(&rules, &mut place.buildings[0], good, 3, 40_000).unwrap();
    };
    sell(&mut place);
    place.prices_milli[load] = 14_000;
    let mut day = Day::begin(rules.clone(), place, &whole);
    assert_eq!(day.finish(beams, wood), (3, 7500));
    let mut place = day.place;
    sell(&mut place);
    quarter_day(&rules, &mut place, 7);
    let summer = 6 * 40_000 - 7 * 14_000;
    let (_, quarters, filled, store) = figures(&place);
    assert_eq!(
        (quarters, filled, store),
        ([summer - 3 * COST, spring + 3 * COST, 0, 0], 2, 607)
    );
    assert_eq!(quarters.iter().sum::<i64>(), spring + summer);

    // A lost beam costs the fixed amount, whatever wood costs that day.
    place.buildings[0].stock[good] -= 1;
    quarter_day(&rules, &mut place, 10);
    assert_eq!(figures(&place).1[0], -COST);
}

/// Give `pop` this many of the wright's places.
fn hire(place: &mut PlaceState, pop: usize, workers: u64) {
    let jobs = if workers == 0 {
        BTreeMap::new()
    } else {
        BTreeMap::from([("wrights".into(), workers)])
    };
    let employment = Employment {
        jobs,
        workers,
        ..Employment::default()
    };
    place.buildings[0].employment[pop] = employment.clone();
    place.pops[pop].employment[0] = employment;
}

fn owners(place: &PlaceState) -> Vec<u64> {
    let mut place = place.clone();
    let shares = resolve_owner_shares(&mut place, 0).unwrap();
    assert_eq!(
        place.buildings[0].abandoned,
        shares.iter().all(|share| *share == 0)
    );
    shares
}

#[test]
fn an_empty_wright_keeps_its_last_owner() {
    let (rules, mut place) = workshop("wright", 3, 1);
    let wood = fixtures::good(&rules, "hardwood");
    hire(&mut place, 0, 1);
    hire(&mut place, 1, 3);
    record_workshop_owners(&mut place).unwrap();
    assert_eq!(owners(&place), [250, 750, 0]);
    quarter_day(&rules, &mut place, 1);
    workshop_earnings::wages(&mut place.buildings[0], 700).unwrap();
    quarter_day(&rules, &mut place, 4);
    let earned = place.buildings[0].earnings;
    assert_eq!(earned.figures(), (0, [-700, 0, 0, 0], 1, 0));

    // The first owner's last worker dies on an ordinary day, and a week later the second's leaves.
    hire(&mut place, 0, 0);
    record_workshop_owners(&mut place).unwrap();
    hire(&mut place, 1, 0);
    record_workshop_owners(&mut place).unwrap();
    assert_eq!(owners(&place), [0, 1000, 0]);
    assert!(
        building_target_cap(&rules, &place.buildings[0], wood).unwrap() > 0,
        "the empty wright still orders wood"
    );
    let saved = fixtures::world(vec![place]);
    let loaded = EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[0].buildings, saved.places[0].buildings);
    let mut place = loaded.places.into_iter().next().unwrap();
    assert_eq!(owners(&place), [0, 1000, 0]);

    // It keeps its earnings record, and its quarters go on counting.
    resolve_owner_shares(&mut place, 0).unwrap();
    assert_eq!(place.buildings[0].earnings, earned);
    quarter_day(&rules, &mut place, 7);
    assert_eq!(
        place.buildings[0].earnings.figures(),
        (0, [0, -700, 0, 0], 2, 0)
    );

    // Hired workers decide again, and the record follows the next morning.
    hire(&mut place, 2, 1);
    assert_eq!(owners(&place), [0, 0, 1000]);
    record_workshop_owners(&mut place).unwrap();
    hire(&mut place, 2, 0);
    assert_eq!(owners(&place), [0, 0, 1000]);

    // If both owners' workers go on one day, both keep their part, until one of the pops is gone.
    hire(&mut place, 0, 1);
    hire(&mut place, 1, 3);
    record_workshop_owners(&mut place).unwrap();
    hire(&mut place, 0, 0);
    hire(&mut place, 1, 0);
    assert_eq!(owners(&place), [250, 750, 0]);
    place.pops[1].workers = 0;
    place.pops[1].dependents = 1;
    let mut state = fixtures::world(vec![place]);
    state.begin_provisional_opening();
    let undo = state.remove_character_head("fixture", 1, true).unwrap();
    assert_eq!(owners(&state.places[0]), [1000, 0, 0]);
    let mut back = state.clone();
    back.restore_character_head(&undo);
    assert_eq!(owners(&back.places[0]), [250, 750, 0]);

    // The new pop in a lost owner's slot does not own the workshop, which is abandoned if nobody else does.
    let mut place = state.places.remove(0);
    place.pops[1].dependents = 10;
    assert_eq!(owners(&place), [1000, 0, 0]);
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    ForgottenOwner::clear(&mut place, 0);
    assert_eq!(owners(&place), [0, 0, 0]);
    a_pop_that_dies_out_leaves_the_record_at_once();
}

/// The last anonymous person of an owner pop dies during the day. A save made before the next morning must still load.
fn a_pop_that_dies_out_leaves_the_record_at_once() {
    let (rules, mut place) = workshop("wright", 2, 1);
    let people = |place: &mut PlaceState, workers: [u64; 2], hired: [u64; 2]| {
        for (pop, id) in [(0, 1), (1, 2)] {
            place.pops[pop].id = id;
            place.pops[pop].workers = workers[pop];
            place.pops[pop].dependents = 0;
            hire(place, pop, hired[pop]);
        }
        prepare_test_people(place);
    };
    let die = |state: &mut EconomyState, pop: usize| {
        place_deaths::remove_with_estates(
            &rules,
            &mut state.places[0],
            pop,
            &population::Population::default(),
            population::Sex::Man,
            population::Stage::Adult,
            None,
            &mut state.contracts,
        )
        .unwrap();
        assert_eq!(state.places[0].pops[pop].workers, 0);
        let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        validate_level_records(&rules, &loaded).unwrap();
        loaded.places[0].buildings[0].paused_owners.clone()
    };
    // The other owner's three people still work there.
    people(&mut place, [1, 3], [1, 3]);
    record_workshop_owners(&mut place).unwrap();
    assert_eq!(
        place.buildings[0].paused_owners,
        BTreeMap::from([(0, 250), (1, 750)])
    );
    let mut state = fixtures::world(vec![place]);
    assert_eq!(die(&mut state, 0), BTreeMap::from([(1, 1000)]));

    // The last owner of an empty wright.
    people(&mut state.places[0], [0, 1], [0, 0]);
    assert_eq!(owners(&state.places[0]), [0, 1000]);
    assert_eq!(die(&mut state, 1), BTreeMap::new());
    assert_eq!(owners(&state.places[0]), [0, 0]);
}
