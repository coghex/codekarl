//! Workshops that plan their day around the room in their stores.

use ck_economy::contracts::{ContractBook, PlaceEstateLocks};
use ck_economy::fractions::Fraction;
use ck_economy::internal::consumption::volume_used;
use ck_economy::internal::consumption_tests::daily_rounding::post_daily_output_fraction;
use ck_economy::internal::consumption_tests::workshop_earnings::upkeep;
use ck_economy::internal::hiring_tests;
use ck_economy::internal::hiring_tests::wages;
use ck_economy::workshop_earnings::{begin, income};
use ck_economy::{DataError, FarmlandQuality, PlaceState, PlaceWaters, Rules, receipt_capacity_ml};
use ck_economy_consumption::daily_stage::{BuildingMorning, RawPlaceDay};
use ck_economy_consumption::internal::testing::plan_place_morning_at;
use ck_economy_production::daily_capacity::good_cap;
use ck_economy_production::daily_recipe::recipe_credit_rates;
use ck_economy_production::internal::consumption::daily_production::PresentCrews;
use ck_economy_production::internal::market::{building_good_cap, receive_building};
use ck_economy_world::fixtures;
use ck_economy_world::fixtures::workshops::{quarter_day, workshop};
use ck_economy_world::fixtures::{add_building, good};
use ck_sim::Date;
use std::collections::BTreeMap;

struct Day {
    rules: Rules,
    place: PlaceState,
    morning: Vec<BuildingMorning>,
    locks: PlaceEstateLocks,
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
        let book = ContractBook::default();
        let crews = PresentCrews::new();
        let prices = place.prices_milli.clone();
        let mut morning =
            plan_place_morning_at(&rules, &place, &book, &prices, date, &today, &crews).unwrap();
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
        let locks = RawPlaceDay {
            rules: &rules,
            contracts: &book,
            waters: &PlaceWaters::default(),
            seed: 42,
            date,
            quality_pm: &FarmlandQuality::uniform(rules.fertility_reference_pm),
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
        good(&self.rules, id)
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
        let rates = recipe_credit_rates(&self.rules, definition).unwrap();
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
    let beams = good(&rules, "hewn_timber_hard");
    place.buildings[0].stock[good(&rules, "hardwood")] = wood;
    let cap = good_cap(&rules, &place.buildings[0], beams).unwrap();
    assert_eq!(cap, 610, "sixty-one days of ten beams");
    place.buildings[0].stock[beams] = cap - room;
    // This farm has room for beams, but the wright's own store decides.
    let farm = add_building(&rules, &mut place, "farm", 1);
    assert!(building_good_cap(&rules, &place.buildings[farm], beams).unwrap() > 0);
    Day::begin(rules, place, tools)
}

fn two_levels_hold_room_for_what_they_deliver() {
    let (beams, wood) = ("hewn_timber_hard", "hardwood");
    let (rules, mut place) = workshop("wright", 1, 2);
    let good = good(&rules, beams);
    let building = &mut place.buildings[0];
    let cap = good_cap(&rules, building, good).unwrap();
    building.stock[good] = cap - 21;
    building.stock[fixtures::good(&rules, wood)] = 60;
    // Each level has half a thousandth saved, and today makes half a thousandth less than ten beams. Together that is 19.999
    // beams, but each level's own rounding delivers ten.
    for record in building.level_records.iter().cloned() {
        post_daily_output_fraction(
            &mut building.recipe_state,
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

fn filling_a_store_is_not_a_loss() {
    const COST: i64 = 25_000; // 2.5 loads at the base price of 10
    let whole = Fraction::integer(1);
    let (beams, wood) = ("hewn_timber_hard", "hardwood");
    let figures = |place: &PlaceState| hiring_tests::figures(&place.buildings[0].earnings);

    // The end of the opening counts the store, and so does the end of a quarter that was not full. Neither adds anything.
    let Day {
        rules, mut place, ..
    } = wright(25, 3, &whole);
    place.buildings[0].recipe_state.held_room.clear();
    let begun = begin(&rules, &place.buildings[0]).unwrap();
    assert_eq!(hiring_tests::figures(&begun), (0, [0; 4], 0, 607));
    quarter_day(&rules, &mut place, 1);
    assert_eq!(figures(&place), (0, [0; 4], 0, 607));

    // It fills its store in one quarter: three beams of 7.5 loads, for which it opens eight.
    let (good, load) = (good(&rules, beams), good(&rules, wood));
    place.prices_milli[load] = 9_000;
    let mut day = Day::begin(rules, place, &whole);
    assert_eq!(day.finish(beams, wood), (3, 7500));
    let building = &mut day.place.buildings[0];
    wages(building, 700).unwrap();
    upkeep(building, &ck_sim::exact_ratio::ExactRatio::from(300)).unwrap();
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
        income(&rules, &mut place.buildings[0], good, 3, 40_000).unwrap();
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
    let cap = good_cap(&day.rules, &day.place.buildings[0], brushwood).unwrap();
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
