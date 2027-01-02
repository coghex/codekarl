//! Butchers short of tools cut more slowly and take fewer animals, and every animal gives all its meat (CK-783).

use crate::Rules;
use crate::daily_stage::feeding::feed_place;
use crate::daily_stage::morning_planning::{BuildingMorning, PlaceMorning};
use ck_economy::fixtures::live_day::{Tools, butchers};
use ck_economy::fractions::Fraction;
use ck_sim::Canonical;

/// A farm whose butchers cut two cattle a day with iron tools and one without, and its cattle's number among the species.
fn cattle_farm(heads: u64) -> (Rules, crate::EconomyState, usize) {
    let (mut rules, mut state) = butchers(Tools::Iron, 4);
    let mut species = rules.herd_species.iter();
    let cattle = species.position(|item| item.animal == "cattle").unwrap();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    for recipe in farm
        .methods
        .iter_mut()
        .flat_map(|method| &mut method.recipes)
    {
        if matches!(&recipe.input, crate::RecipeInput::Butcher(animal) if animal == "cattle") {
            recipe.work_milli = 500;
        }
    }
    let building = &mut state.places[0].buildings[0];
    building.herds.fill(0);
    building.herds[cattle] = heads;
    (rules, state, cattle)
}

/// The morning of a place where the crews of its farms cut at these speeds, and which farms were planned again for it.
fn slowed(
    rules: &Rules,
    place: &mut crate::PlaceState,
    speeds: &[&Fraction],
) -> (PlaceMorning, Vec<bool>) {
    let today = ck_economy_production::internal::testing::sample_attendance(place, false).unwrap();
    let book = ck_economy::contracts::ContractBook::default();
    let prices = place.prices_milli.clone();
    let crews = ck_economy::internal::consumption::daily_production::PresentCrews::new();
    let date = ck_economy::fixtures::noon(768, 3, 2);
    let mut morning =
        PlaceMorning::plan(rules, place, &book, &prices, date, &today, &crews, None).unwrap();
    let locks = ck_economy::contracts::PlaceEstateLocks::snapshot(place, &book).unwrap();
    let speeds = place
        .buildings
        .iter()
        .zip(speeds)
        .map(|(building, speed)| vec![(*speed).clone(); building.level_records.len()])
        .collect::<Vec<_>>();
    let again = morning
        .slow_butchers(rules, place, &locks, &prices, &speeds)
        .unwrap();
    (morning, again)
}

#[test]
fn a_second_plan_takes_a_household_s_cattle_from_the_morning_s_herds() {
    let (rules, mut state, cattle) = cattle_farm(10);
    let place = &mut state.places[0];
    place.buildings.push(place.buildings[0].clone());
    let work = place.pops[0].employment[0].clone();
    place.pops[0].employment.push(work);
    let (one, bare) = (Fraction::integer(1), Fraction::ratio(1, 2));
    // The household keeps the cattle of its first farm before those of its second.
    for (keeps, speeds, taken, again) in [
        (8, [&one, &one], [2, 2], [false, false]),
        (8, [&bare, &one], [1, 2], [true, true]),
        (8, [&one, &bare], [2, 1], [false, true]),
        (8, [&bare, &bare], [1, 1], [true, true]),
        (17, [&one, &one], [0, 2], [false, false]),
        (17, [&one, &bare], [0, 1], [false, true]),
        (19, [&one, &bare], [0, 1], [false, true]),
    ] {
        place.pops[0].consumption.status = Some(ck_economy::status::Snapshot {
            status_pm: 0,
            wanted_pm: 900,
            culture: "connachta".into(),
            components: Vec::new(),
            targets: [Some(Fraction::integer(keeps)), None],
        });
        let (morning, planned) = slowed(&rules, place, &speeds);
        let plans = morning.plans.iter();
        let cut = plans
            .map(|plan| plan.slaughtered[cattle])
            .collect::<Vec<_>>();
        assert_eq!((cut, planned), (taken.to_vec(), again.to_vec()), "{keeps}");
    }
}

#[test]
fn a_second_plan_milks_the_morning_s_cows() {
    let (mut rules, mut state, cattle) = cattle_farm(10);
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let milking = farm
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    for recipe in &mut farm.methods[milking].recipes {
        recipe.season = None;
        recipe.work_milli = 1;
    }
    let place = &mut state.places[0];
    place.buildings[0].method_levels[milking] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[0]);
    let mut milk = |speed: &Fraction| {
        let (morning, _) = slowed(&rules, place, &[speed]);
        let made = morning.plans[0]
            .milk_nominal
            .iter()
            .flat_map(|levels| levels.values());
        let milk = made.filter_map(|goods| goods.get("cow_milk"));
        let milk = milk.fold(Fraction::integer(0), |sum, amount| sum.add(amount));
        (morning.plans[0].slaughtered[cattle], milk)
    };
    let (iron, bare) = (milk(&Fraction::integer(1)), milk(&Fraction::ratio(1, 2)));
    assert_eq!((iron.0, bare.0), (2, 1));
    assert!(iron.1.positive());
    assert_eq!(iron.1, bare.1);
}

#[test]
fn ck886_the_animals_left_after_the_final_cut_are_fed_once_and_milked_in_their_condition() {
    let (mut rules, mut state, cattle) = cattle_farm(10);
    let kind = rules.buildings.iter().position(|kind| kind.id == "farm");
    let farm = &mut rules.buildings[kind.unwrap()];
    let at = |id: &str| {
        farm.methods
            .iter()
            .position(|method| method.id == id)
            .unwrap()
    };
    let (milking, herding) = (at("milking"), at("cattle_herding"));
    for recipe in &mut farm.methods[milking].recipes {
        recipe.season = None;
        recipe.work_milli = 1;
    }
    state.places[0].buildings[0].method_levels[milking] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut state.places[0].buildings[0]);
    let half_well = ck_economy::herd_condition::Condition {
        points: 505_000,
        ..Default::default()
    };
    let conditions = &mut state.places[0].buildings[0].recipe_state.conditions;
    conditions.set(cattle, half_well);
    // The same farm with a level of pasture beside it.
    let mut grazed = state.places[0].clone();
    grazed.buildings[0].method_levels[herding] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut grazed.buildings[0]);
    for record in &mut grazed.buildings[0].level_records {
        record.ground = (record.method as usize == herding).then(|| "pasture".into());
    }
    let date = ck_economy::fixtures::noon(768, 3, 2);
    let book = ck_economy::contracts::ContractBook::default();
    let places = std::slice::from_ref(&grazed);
    let part = [(&*grazed.id, "pasture", 400)];
    let access =
        ck_economy_herds_upkeep::grazing::GrazingAccess::new(&rules, places, part).unwrap();
    let milk = |plan: &BuildingMorning| {
        let made = plan.milk_nominal.iter().flat_map(|levels| levels.values());
        made.filter_map(|goods| goods.get("cow_milk"))
            .fold(Fraction::integer(0), |sum, amount| sum.add(amount))
    };
    // In March the level feeds 18.75 cattle, and with 400 thousandths open 7.5. Nothing is open to the farm without it.
    for (speed, ground, left, points, gives) in [
        (Fraction::integer(1), &grazed, 8, 508_110, 516),
        (Fraction::ratio(1, 2), &grazed, 9, 504_990, 509),
        (Fraction::ratio(1, 2), &state.places[0], 9, 480_000, 460),
    ] {
        let mut place = state.places[0].clone();
        let (mut morning, _) = slowed(&rules, &mut place, &[&speed]);
        let healthy = milk(&morning.plans[0]);
        let room = ck_economy::herd_rooms(&rules, &place.buildings[0]).unwrap();
        let grass = ck_economy_herds_upkeep::internal::trade_tests::grazing::allot(
            &rules, ground, date, &access,
        )
        .unwrap();
        // Nothing that an animal could eat lies in any store.
        let none = vec![vec![0; rules.goods.len()]; place.buildings.len()];
        let prices = place.prices_milli.clone();
        let serve = |place: &mut crate::PlaceState, plans: &mut [BuildingMorning]| {
            let day = (date, &prices[..]);
            feed_place(&rules, place, plans, grass.clone(), day, &book, &none)
        };
        let fed = serve(&mut place, &mut morning.plans).unwrap();
        assert_eq!(fed.ledger.herds_before[cattle], 10);
        assert_eq!(fed.ledger.herd_slaughter[cattle], 10 - left);
        assert_eq!(fed.ledger.herds_after[cattle], left);
        assert_eq!(place.buildings[0].herds[cattle], left);
        assert_eq!(
            ck_economy::herd_rooms(&rules, &place.buildings[0]).unwrap(),
            room
        );
        let condition = place.buildings[0].recipe_state.conditions.of(cattle);
        assert_eq!((condition.points, condition.fed_on), (points, 7_680_302));
        let part = Fraction::ratio(u128::from(left * gives), 10_000);
        assert_eq!(milk(&morning.plans[0]), healthy.mul(&part));
        // The same plans cut and feed nothing a second time, and a reload keeps the day.
        assert!(serve(&mut place, &mut morning.plans).is_err());
        let mut saved = state.clone();
        saved.places[0] = place;
        let loaded = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
        let mut place = loaded.places[0].clone();
        let grass = ck_economy_herds_upkeep::internal::trade_tests::grazing::allot(
            &rules, &place, date, &access,
        )
        .unwrap();
        ck_economy_herds_upkeep::internal::consumption::grazing::feed(
            &rules, &mut place, &grass, date,
        )
        .unwrap();
        assert_eq!(place, loaded.places[0]);
    }
}
