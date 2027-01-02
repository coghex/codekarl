//! What works to order is judged by no forecast: it only takes its room, and its worker and his pay are real (CK-877).

use super::*;
use crate::fixtures::{good, place, shipped};
use crate::swap_tests::{add_building, own};

const MONTH: u8 = 9;
const FARM: &[&str] = &["mixed_farming", "brewing", "beekeeping", "hand_milling"];

/// A farm with a field, a brewer and bees, some grain, and one unit more that a mill takes or a closed room of the same size.
struct Farm {
    rules: Rules,
    place: PlaceState,
}

impl Farm {
    /// With a mill. One of the owners is the miller.
    fn with_mill() -> Self {
        Self::with_miller_of(0)
    }

    /// With a mill and a miller of this pop: the owners' or the labourers'.
    fn with_miller_of(pop: usize) -> Self {
        let mut farm = Self::of(shipped(), FARM);
        farm.employ(pop, "miller", 1);
        farm
    }

    /// Two farms with these levels: one with the mill among them, and one with a closed room in its place.
    fn pair(levels: &[&str]) -> [Self; 2] {
        let mut mill = Self::of(shipped(), levels);
        mill.employ(0, "miller", 1);
        [mill, Self::with_room_in(levels)]
    }

    /// Wool up to the room for so many bushels of barley, and no grain.
    fn fill_but(&mut self, bushels: u128) {
        let [wool, oats, barley] = ["wool", "oats", "barley"].map(|id| good(&self.rules, id));
        let building = &self.place.buildings[0];
        let capacity = crate::storage_capacity::store_capacity_ml(&self.rules, building).unwrap();
        let volume = |good: usize| u128::from(self.rules.goods[good].volume_ml);
        let units = (capacity - bushels * volume(barley)) / volume(wool);
        let stock = &mut self.place.buildings[0].stock;
        (stock[oats], stock[barley]) = (0, 0);
        stock[wool] = u64::try_from(units).unwrap();
    }

    /// With a closed level in place of the mill, which makes and takes nothing. Its place counts for the store as a mill's does, and
    /// there is one worker fewer, for a real miller cannot do other work.
    fn with_closed_room() -> Self {
        Self::with_room_in(FARM)
    }

    fn with_room_in(levels: &[&str]) -> Self {
        let mut farm = Self::closed(shipped(), levels);
        farm.place.pops[0].workers -= 1;
        farm.place.pops[0].dependents += 1;
        crate::tests::prepare_test_people(&mut farm.place);
        farm
    }

    fn closed(mut rules: Rules, levels: &[&str]) -> Self {
        for kind in &mut rules.buildings {
            for method in &mut kind.methods {
                if method.made_to_order.take().is_some() {
                    method.producer = None;
                    method.recipes.clear();
                }
            }
        }
        let mut farm = Self::of(rules, levels);
        let mill = farm.mill();
        farm.place.buildings[0].level_records[mill].paused = true;
        farm
    }

    /// Give a pop so many workers more in a job.
    fn employ(&mut self, pop: usize, job: &str, count: u64) {
        let mut entry = self.place.buildings[0].employment[pop].clone();
        entry.sex_jobs.clear();
        *entry.jobs.entry(job.into()).or_default() += count;
        entry.workers += count;
        self.place.buildings[0].employment[pop] = entry.clone();
        self.place.pops[pop].employment[0] = entry;
        crate::tests::prepare_test_people(&mut self.place);
    }

    fn of(rules: Rules, levels: &[&str]) -> Self {
        let mut place = place(&rules, 2);
        for pop in &mut place.pops {
            pop.disease_state = crate::disease::DiseaseStates::default();
        }
        place.pops[1].kind = "labourer".into();
        let at = add_building(&rules, &mut place, "farm", 1);
        assert_eq!(at, 0);
        let def = rules.building_def("farm").unwrap();
        let building = &mut place.buildings[at];
        building.method_levels = vec![0; def.methods.len()];
        for id in levels {
            building.method_levels[index(&rules, id)] += 1;
        }
        // One unit is free, so that the looks try new levels beside swaps.
        let sizes = def.methods.iter().zip(&building.method_levels);
        building.units = 1 + sizes.map(|(it, count)| it.size_units * count).sum::<u32>();
        building.herds = vec![0; rules.herd_species.len()];
        building.herd_birth_carries = vec![0; rules.herd_species.len()];
        building.herd_death_carries = vec![0; rules.herd_species.len()];
        for id in ["barley", "oats"] {
            building.stock[good(&rules, id)] = 20;
        }
        for method in &def.methods {
            let offers = method.jobs.iter().map(|job| (job.id.clone(), 1000));
            building.wage_offers.extend(offers);
        }
        crate::tests::sync_levels(&rules, building);
        own(&mut place, at, 0, 12);
        place.prices_milli = rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect();
        crate::tests::prepare_test_people(&mut place);
        Self { rules, place }
    }

    fn building(&self) -> &BuildingState {
        &self.place.buildings[0]
    }

    fn def(&self) -> &BuildingType {
        self.rules.building_def("farm").unwrap()
    }

    fn mill(&self) -> usize {
        let method = index(&self.rules, "hand_milling");
        let mut records = self.building().level_records.iter();
        records
            .position(|record| record.method as usize == method)
            .unwrap()
    }

    fn quality(&self) -> crate::FarmlandQuality {
        crate::FarmlandQuality::uniform(self.rules.fertility_reference_pm)
    }

    fn land() -> LandCounts {
        LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 40)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 40_000)]),
            fertile_cells: 40,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 40)]),
            ..LandCounts::default()
        }
    }

    fn month(&self) -> Vec<ExactRatio> {
        let (def, quality) = (self.def(), self.quality());
        monthly_forecast_values(&self.rules, &self.place, 0, def, MONTH, 30, &quality).unwrap()
    }

    fn look(&self) -> Look {
        let (land, prices) = (Self::land(), &self.place.prices_milli);
        look(
            &self.rules,
            &self.place,
            &land,
            0,
            MONTH,
            prices,
            &BTreeMap::new(),
        )
        .unwrap()
    }

    /// The offers of every job after the month's pay is set, without the miller's.
    fn offers(&self) -> BTreeMap<String, u64> {
        let mut place = self.place.clone();
        let land = Self::land();
        commit_wage_offers(&self.rules, &mut place, Some(&land), MONTH, &self.quality()).unwrap();
        let mut offers = place.buildings[0].wage_offers.clone();
        offers.remove("miller");
        offers
    }

    /// How the farm stands in the yearly look: what it earns, and by which level.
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

    /// The moves of the look that have nothing to do with the mill or the room in its place.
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

    /// The jobs by their rank in the month.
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

    /// Which levels stand idle after the month's decision.
    fn pauses(&self) -> Vec<bool> {
        let mut place = self.place.clone();
        monthly_pause(&self.rules, &mut place, MONTH, &self.quality()).unwrap();
        let records = place.buildings[0].level_records.iter();
        records.map(|record| record.paused).collect()
    }
}

fn index(rules: &Rules, id: &str) -> usize {
    let farm = rules.building_def("farm").unwrap();
    farm.methods.iter().position(|item| item.id == id).unwrap()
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

/// Review 8, finding 3: the oats of the coming month take no room from the brewer's barley.
#[test]
fn a_mill_primes_no_grain_for_itself() {
    let (mut mill, mut bare) = (Farm::with_mill(), Farm::with_closed_room());
    for farm in [&mut mill, &mut bare] {
        farm.fill_but(2);
    }
    assert_eq!(mill.building().stock, bare.building().stock);
    let needed = |farm: &Farm| {
        let def = crate::to_order::judging_type(&farm.rules, farm.def());
        crate::forecast::monthly_forecasts::needed_raw_goods(&farm.rules, def, farm.building())
    };
    assert_eq!(needed(&mill), needed(&bare));
    assert!(!needed(&mill)[good(&mill.rules, "oats")]);
    let month = mill.month();
    assert_eq!(month, bare.month());
    // The two bushels are the brewer's.
    let brewing = index(&mill.rules, "brewing");
    let mut records = mill.building().level_records.iter();
    let brewer = records.position(|it| it.method as usize == brewing);
    assert!(month[brewer.unwrap()] > ExactRatio::ZERO);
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

/// An idle farm offers what its best work would bring. A field of five units has no room beside a mill on a farm of five.
#[test]
fn the_room_of_a_mill_is_not_free_for_the_best_work_of_an_idle_farm() {
    let offers = |with_mill: bool| {
        let levels: &[&str] = if with_mill { &["hand_milling"] } else { &[] };
        let mut farm = Farm::of(shipped(), levels);
        farm.place.buildings[0].units = 4 + u32::from(with_mill);
        // Nothing but oats is worth anything, so that the field would be the best work.
        let oats = good(&farm.rules, "oats");
        farm.place.prices_milli.fill(0);
        farm.place.prices_milli[oats] = 1_000_000;
        farm.offers()
    };
    assert_eq!(offers(true), offers(false));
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

/// Who loses his work in the building may take an open place at the mill, but only if there is no other.
#[test]
fn a_released_worker_takes_an_open_mill_last() {
    for (open, paid, takes) in [
        (true, 1_000_000_000, "peasant_labour"),
        (false, 1_000_000_000, "miller"),
        (false, 0, ""),
    ] {
        let mut farm = Farm::of(shipped(), FARM);
        own(&mut farm.place, 0, 0, 0);
        for pool in building_job_pools(farm.def(), farm.building()).unwrap() {
            let kept_open = u64::from(open && pool.job.id == "peasant_labour");
            if pool.job.id != "miller" {
                farm.employ(0, &pool.job.id, pool.places - kept_open);
            }
        }
        let offers = &mut farm.place.buildings[0].wage_offers;
        for offer in offers.values_mut() {
            *offer = 1_000_000_000;
        }
        offers.insert("miller".into(), paid);
        let freed = Freed::worker(0, crate::population::Sex::Man, None);
        let mut buildings = farm.place.buildings.clone();
        offer_released(
            &farm.rules,
            &farm.place.prices_milli,
            &farm.place.pops,
            &mut buildings,
            0,
            farm.def(),
            MONTH,
            30,
            &farm.quality(),
            vec![freed],
            &[false, false],
            None,
            &farm.place.waters,
        )
        .unwrap();
        let before = &farm.building().employment[0].jobs;
        let mut jobs = buildings[0].employment[0].jobs.iter();
        let taken = jobs.find(|(id, count)| before.get(*id) != Some(count));
        let taken = taken.map_or("", |(id, _)| id.as_str());
        assert_eq!(taken, takes, "{open} {paid}");
    }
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

/// A year of months with half a load of stones open at the mill: no forecast spoils or uses it.
#[test]
fn a_forecast_keeps_the_stone_that_a_mill_has_opened() {
    let mut farm = Farm::with_mill();
    let stone = u32::try_from(good(&farm.rules, "stone")).unwrap();
    let mill = &mut farm.place.buildings[0];
    mill.recipe_state.pantry_milli.insert("stone".into(), 500);
    ck_economy::internal::testing::set_pantry_age(mill, stone, 7);
    let paid = crate::daily_rounding::MonthlyRound::default();
    ck_economy::internal::testing::set_opened_share(mill, stone, paid);
    let before = mill.clone();
    for offset in 0..12 {
        let month = (MONTH - 1 + offset) % 12 + 1;
        let prices = &farm.place.prices_milli;
        let projection = crate::recipe::monthly_recipe_projection(
            crate::to_order::judging(&farm.rules),
            crate::to_order::judging_type(&farm.rules, farm.def()),
            farm.building(),
            month,
            30,
            prices,
            None,
        );
        farm.place.buildings[0] = projection.unwrap().projected;
        let after = &farm.building().recipe_state;
        assert_eq!(after.pantry_milli["stone"], 500, "{month}");
        assert_eq!(
            ck_economy::internal::testing::pantry_ages(farm.building()),
            ck_economy::internal::testing::pantry_ages(&before)
        );
        assert_eq!(after.to_order, before.recipe_state.to_order);
        assert!(!after.spoiled_milli.contains_key("stone"));
    }
}

/// On a farm where nothing but the mill stands, the miller is offered what an idle farm pays.
#[test]
fn a_farm_with_nothing_but_a_mill_still_offers_pay() {
    let farm = Farm::of(shipped(), &["hand_milling"]);
    let mut place = farm.place.clone();
    let land = Farm::land();
    commit_wage_offers(&farm.rules, &mut place, Some(&land), MONTH, &farm.quality()).unwrap();
    assert!(place.buildings[0].wage_offers["miller"] > 0);
    assert_eq!(farm.pauses(), [false]);
    assert!(
        farm.look()
            .moves
            .iter()
            .all(|entry| entry.plan.as_ref().unwrap().sources.is_empty())
    );
}
