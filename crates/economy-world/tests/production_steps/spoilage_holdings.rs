//! What spoils beside what homes eat, and hay in barns.

use ck_economy::contracts::ContractBook;
use ck_economy::food_energy::FoodHistory;
use ck_economy::food_plan::GrainPlace;
use ck_economy::internal::consumption::state_records::culture::Defaults;
use ck_economy::stored_feed::{Eater, Home, OpenFeed};
use ck_economy::{EconomyState, PlaceState};
use ck_economy_consumption::culture_goods::opening;
use ck_economy_consumption::stored_feed::reserve;
use ck_economy_production::internal::spoilage::spoil_place;
use ck_economy_world::fixtures::open_feed::species;
use ck_economy_world::fixtures::{add_building, good, own, place, shipped};

#[test]
fn spoiled_food_is_not_intake_use_or_a_receipt() {
    let rules = shipped();
    let milk = good(&rules, "cow_milk");
    let mut place = place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].stock[milk] = 2;
    place.pops[0].consumption.last_food_eaten = 73;
    place.pops[0].consumption.food_history = FoodHistory::seeded(12_000);
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture = opening(&ids, &rules.culture_goods["isles"], &Defaults::default());
    culture[milk].used_year = 12_345;
    culture[milk].wanted_year = 67_890;
    let culture_id = place.pops[0].culture.clone();
    let mut state = EconomyState {
        places: vec![place],
        culture_goods: std::collections::BTreeMap::from([(culture_id.clone(), culture)]),
        ..Default::default()
    };
    let before_intake = state.places[0].pops[0].consumption.last_food_eaten;
    let before_ring = state.places[0].pops[0].consumption.food_history.clone();
    let before_ledger = state.culture_goods[&culture_id].clone();
    let loss = spoil_place(&rules, &mut state.places[0], &mut state.contracts).unwrap();
    assert_eq!(loss.measured[milk], 1);
    assert_eq!(state.places[0].pops[0].stock[milk], 1);
    assert_eq!(
        state.places[0].pops[0].consumption.last_food_eaten,
        before_intake
    );
    assert_eq!(
        state.places[0].pops[0].consumption.food_history,
        before_ring
    );
    assert_eq!(state.culture_goods[&culture_id], before_ledger);
}

#[test]
fn ck887_hay_keeps_twice_as_long_in_a_sound_barn_and_its_open_part_goes_at_the_same_pace() {
    let mut rules = shipped();
    let hay = good(&rules, "hay");
    rules.goods[hay].spoil_ppm = 100_000;
    let lost = |kind: &str, condition: u32| {
        let mut place = place(&rules, 1);
        for pop in &mut place.pops {
            pop.stock.fill(0);
        }
        let slot = add_building(&rules, &mut place, kind, 1);
        own(&mut place, slot, 0, 1);
        place.buildings[slot].stock[hay] = 1000;
        place.buildings[slot].condition.value = condition;
        // A cow's day opens one of the trusses and leaves 18.75 kg of it.
        let eater = Eater {
            home: Home::Building(slot),
            species: species(&rules, "cattle"),
            heads: 1,
            grazed: ck_sim::exact_ratio::ExactRatio::ZERO,
        };
        let prices = place.prices_milli.clone();
        let free = |at, _, good| u64::from(good == hay && at == GrainPlace::Share(slot));
        let feed = reserve(&rules, &place, vec![eater], &prices, &free, false);
        let take = |place: &mut PlaceState, building: usize, good: usize, units: u64| {
            place.buildings[building].stock[good] -= units;
            Ok(())
        };
        let feed = feed.unwrap().unwrap();
        feed.eat(&rules, &mut place, |_, eater| eater.heads, take)
            .unwrap();
        place.buildings[slot].stock[hay] = 1000;
        let mut book = ContractBook::default();
        let losses = spoil_place(&rules, &mut place, &mut book).unwrap();
        let open = place.buildings[slot].recipe_state.open_feed.values();
        let grams = open.flat_map(OpenFeed::grams);
        (
            losses.measured[hay],
            grams.map(|(_, grams)| grams).sum::<u64>(),
        )
    };
    let sound = 120_000;
    // Stacks outside the farm lose a tenth, and those in a barn half of that while it stands well.
    assert_eq!(lost("farm", sound), (100, 16_875));
    assert_eq!(lost("barn", sound), (50, 17_812));
    let (units, grams) = lost("barn", sound / 10);
    assert!(units > 50 && grams < 17_812, "{units} {grams}");
}
