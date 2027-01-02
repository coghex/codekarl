//! What works to order is judged by no forecast: it only takes its room, and its worker and his pay are real (CK-877).

use super::*;
use crate::fixtures::mill_looks::Looked;
use crate::fixtures::{good, shipped};
use ck_economy_production::fixtures::mill_farms::{Farm, index};

const MONTH: u8 = 9;

const FARM: &[&str] = &["mixed_farming", "brewing", "beekeeping", "hand_milling"];

/// What the planner says of a farm.
trait Judged {
    /// How the farm stands in the yearly look: what it earns, and by which level.
    fn standing(&self) -> (BigInt, Vec<(u32, BigInt)>);

    /// The moves of the look that have nothing to do with the mill or the room in its place.
    fn other_moves(&self) -> Vec<MoveLook>;

    /// The jobs by their rank in the month.
    fn ranks(&self) -> Vec<String>;
}

impl Judged for Farm {
    fn standing(&self) -> (BigInt, Vec<(u32, BigInt)>) {
        let (rules, place, quality) = (&self.rules, &self.place, self.quality());
        let prices = &place.prices_milli;
        let jobs = BTreeMap::new();
        let base = wanted_base(rules, place, &jobs, MONTH, &quality, 768, prices, None).unwrap();
        let standing =
            downsize::Standing::new(rules, place, &base, 0, MONTH, &quality, prices).unwrap();
        let figures = standing.earned.figures.iter();
        let figures = figures.map(|figure| (figure.number, figure.earnings.clone()));
        (standing.total(), figures.collect())
    }

    fn other_moves(&self) -> Vec<MoveLook> {
        let room = self.building().level_records[self.mill()].number;
        let method = index(&self.rules, "hand_milling");
        let mut moves = self.look().moves;
        moves.retain(|entry| {
            let plan = entry.plan.as_ref().unwrap();
            let mut feeders = plan.feeders.iter();
            let feeds = feeders.any(|group| group.method as usize == method);
            entry.method != method && !feeds && !plan.sources.contains(&room)
        });
        moves
    }

    fn ranks(&self) -> Vec<String> {
        let (place, quality) = (&self.place, self.quality());
        ranked_jobs(
            &self.rules,
            &place.pops,
            &place.prices_milli,
            self.building(),
            self.def(),
            &[1000, 0],
            MONTH,
            30,
            &quality,
            None,
            &place.waters,
        )
        .unwrap()
    }
}

/// Review 8, finding 1.
#[test]
fn a_standing_mill_is_never_given_up_for_another_level() {
    let farm = Farm::with_mill();
    let mill = farm.building().level_records[farm.mill()].number;
    let look = farm.look();
    assert!(!look.moves.is_empty());
    for entry in &look.moves {
        let sources = entry.plan.as_ref().map(|plan| plan.sources.clone());
        assert!(!sources.unwrap_or(vec![entry.level]).contains(&mill));
    }
}

/// Review 8, finding 2, in the yearly figure.
#[test]
fn the_pay_of_a_miller_is_no_loss_of_the_farm() {
    let mut farm = Farm::with_miller_of(1);
    let standing = farm.standing();
    let mill = farm.building().level_records[farm.mill()].number;
    assert!(standing.1.iter().all(|(number, _)| *number != mill));
    farm.place.buildings[0]
        .wage_offers
        .insert("miller".into(), 500_000);
    assert_eq!(farm.standing(), standing);
}

/// Review 8, finding 2, in the month's decision.
#[test]
fn a_paid_miller_closes_no_mill() {
    for paused in [false, true] {
        let mut farm = Farm::with_miller_of(1);
        let mill = farm.mill();
        farm.place.buildings[0]
            .wage_offers
            .insert("miller".into(), 5000);
        farm.place.buildings[0].level_records[mill].paused = paused;
        assert_eq!(farm.pauses()[mill], paused);
    }
}

/// Two farms that differ in nothing but a mill get the same judgement everywhere.
#[test]
fn a_farm_with_a_mill_is_judged_as_one_with_a_closed_room() {
    let [mill, bare] = Farm::pair(FARM);
    assert!(mill.look().moves.iter().any(MoveLook::passes));
    assert_same_judgement(&mill, &bare);
}

/// Review 9: the same on a dairy farm, whose milk took the last of the store when a mill stood there, with and without other room.
#[test]
fn a_dairy_farm_with_a_mill_is_judged_as_one_with_a_closed_room() {
    let levels = ["cattle_herding", "milking", "beekeeping", "hand_milling"];
    for bushels in [0, 1, 3, 12] {
        let mut farms = Farm::pair(&levels);
        for farm in &mut farms {
            let cattle = farm.rules.herd_species.iter();
            let cattle = cattle.clone().position(|it| it.animal == "cattle").unwrap();
            farm.place.buildings[0].herds[cattle] = 12;
            farm.place.buildings[0].recipe_state.culture = Some("connachta".into());
            farm.fill_but(bushels);
        }
        let [mill, bare] = farms;
        let food = |farm: &Farm| {
            crate::recipe::projected_milk_food_cached(&farm.rules, &farm.place, 0, 768, MONTH)
                .unwrap()
        };
        assert!(food(&mill) > 0);
        assert_eq!(food(&mill), food(&bare));
        assert_same_judgement(&mill, &bare);
    }
}

/// The month, pay, pauses, ranks, year, worth and looks of two farms that differ in a mill and a closed room.
fn assert_same_judgement(mill: &Farm, bare: &Farm) {
    assert_eq!(mill.month(), bare.month());
    assert_eq!(mill.offers(), bare.offers());
    assert_eq!(mill.standing(), bare.standing());
    let at = mill.mill();
    let but_the_room = |mut pauses: Vec<bool>| {
        pauses.remove(at);
        pauses
    };
    assert_eq!(but_the_room(mill.pauses()), but_the_room(bare.pauses()));
    let worth = |farm: &Farm| {
        let (building, quality) = (farm.building(), farm.quality());
        business_value(&farm.rules, &farm.place, building, 0, &quality).unwrap()
    };
    assert_eq!(worth(mill), worth(bare));
    assert_eq!(mill.ranks(), bare.ranks());
    assert!(!mill.ranks().contains(&"miller".to_owned()));
    // The closed room may be given up and be opened anew. Nothing else differs, and no move at all touches the mill.
    let moves = mill.look().moves;
    assert!(!moves.is_empty());
    assert_eq!(moves, mill.other_moves());
    assert_eq!(moves, bare.other_moves());
}

/// A brewer who takes only barley flour, on a farm with barley and stone: the mill promises them nothing.
#[test]
fn a_mill_feeds_no_chain() {
    let mut rules = shipped();
    for kind in &mut rules.buildings {
        for method in kind.methods.iter_mut().filter(|it| it.id == "brewing") {
            method.recipes[0].input = crate::RecipeInput::Good("barley_flour".into());
        }
    }
    let levels = ["beekeeping", "hand_milling"];
    let mut farms = [
        Farm::of(rules.clone(), &levels),
        Farm::closed(rules, &levels),
    ];
    for farm in &mut farms {
        let stone = good(&farm.rules, "stone");
        farm.place.buildings[0].stock[stone] = 5;
    }
    let brewing = index(&farms[0].rules, "brewing");
    let moves = farms.each_ref().map(Farm::other_moves);
    assert!(moves[0].iter().all(|entry| entry.method != brewing));
    assert_eq!(moves[0], moves[1]);
    // With a bag in the store there is a brewer to weigh.
    let flour = good(&farms[0].rules, "barley_flour");
    farms[0].place.buildings[0].stock[flour] = 1;
    let moves = farms[0].other_moves();
    assert!(moves.iter().any(|entry| entry.method == brewing));
}

#[test]
fn a_miller_stays_at_work_when_another_level_changes() {
    let farm = Farm::with_miller_of(1);
    let brewer = index(&farm.rules, "brewing");
    let mut records = farm.building().level_records.iter();
    let brewer = records.find(|record| record.method as usize == brewer);
    let after = candidate_for_move(
        &farm.rules,
        &farm.place,
        farm.building(),
        farm.def(),
        0,
        &[brewer.unwrap().number],
        &[],
        768,
        MONTH,
        &farm.place.prices_milli,
        &farm.quality(),
        ck_sim::GameTime::from_hours(24),
        1,
    )
    .unwrap();
    assert_eq!(after.employment[1].jobs["miller"], 1);
}

#[test]
fn a_farm_that_shrinks_loses_its_mill_last() {
    // The mill is the newest level of the first farm, and the only one left over in the second.
    for (bees, left) in [(5, 1), (3, 0)] {
        let mut levels = vec!["beekeeping"; bees];
        levels.push("hand_milling");
        let mut farm = Farm::of(shipped(), &levels);
        let mill = farm.mill();
        let building = &mut farm.place.buildings[0];
        building.units -= 1;
        // The mill gets the highest number.
        let record = building.level_records.remove(mill);
        building.level_records.push(record);
        for (number, record) in (0..).zip(&mut building.level_records) {
            record.number = number;
        }
        let number = u32::try_from(bees).unwrap();
        let (_, figures) = farm.standing();
        let figures = figures
            .into_iter()
            .map(|(number, earnings)| downsize::RecordFigure {
                number,
                size: 1,
                earnings,
                made: BTreeMap::new(),
                used: BTreeMap::new(),
            });
        let order =
            downsize::removal_order(farm.def(), farm.building(), &figures.collect::<Vec<_>>());
        assert_eq!(order.len(), bees + 1 - left);
        assert_eq!(
            order.iter().position(|it| *it == number),
            (left == 0).then_some(bees)
        );
        farm.place.buildings[0].condition.value = 0;
        let geometry = crate::building_condition::prepare_collapse_geometry(
            &farm.rules,
            farm.building(),
            768,
            MONTH,
        );
        let after = geometry.unwrap().unwrap().building;
        let method = index(&farm.rules, "hand_milling");
        assert_eq!(after.method_levels[method] as usize, left);
        assert_eq!(after.levels as usize, left);
    }
}

#[test]
fn a_repair_is_priced_without_the_miller() {
    let date = Date {
        year: 768,
        month: MONTH,
        day: 1,
        hour: 12,
    };
    let price = |farm: &Farm, miller: u64| {
        let mut building = farm.building().clone();
        building.condition.value = 30_000;
        building.condition.production_value.months = vec![10_000; 12];
        building.wage_offers.insert("miller".into(), miller);
        let prices = &farm.place.prices_milli;
        let value = crate::building_condition::repair_economics_for_building(
            &farm.rules,
            &building,
            prices,
            date,
        );
        value
            .unwrap()
            .map(|value| (value.gain_milli, value.cost_milli))
    };
    let (mill, bare) = (Farm::with_mill(), Farm::with_closed_room());
    assert!(price(&mill, 1000).is_some());
    assert_eq!(price(&mill, 500_000), price(&bare, 1000));
    // Nobody but the miller works here, so no repair is begun.
    let alone = Farm::of(shipped(), &["hand_milling"]);
    assert_eq!(price(&alone, 1000), None);
}
