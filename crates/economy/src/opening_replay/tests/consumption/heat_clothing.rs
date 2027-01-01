use super::super::super::consumption::heat_and_clothing::{
    burn, clothing_ranking, fuel_ranking, wear,
};
use super::*;
use crate::swap_tests::account;

#[test]
fn flat_heat_at_zero_degree_hours_and_hearth_remainder_carry() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    let wood = good(&rules, "hardwood");
    place.pops[0].stock[wood] = 1;
    place.dh_months.fill(0);
    let mut case = Case::new(&rules, place);
    for expected in [980, 960] {
        let (mut draw, history) = case.draw(&rules);
        burn(
            &mut draw,
            0,
            &mut history.pops[0],
            0,
            365,
            &fuel_ranking(&rules),
        )
        .unwrap();
        assert_eq!(history.pops[0].hearth, expected);
        assert_eq!(draw.ledger.household_opened[wood], 1);
    }
    case.finish(&rules);
}

#[test]
fn fuel_excludes_personal_storehouse_account_and_visits_building_before_ranking() {
    let mut rules = shipped();
    pop_type_mut(&mut rules, "peasant").fuel_need_milli_day = 700;
    let (wood, peat, brush) = (
        good(&rules, "hardwood"),
        good(&rules, "peat"),
        good(&rules, "brushwood"),
    );
    // Equal spoilage makes price per heat the deciding member in the farm.
    rules.goods[wood].spoil_ppm = rules.goods[peat].spoil_ppm;
    let mut place = fixture(&rules, 1);
    place.dh_months.fill(0);
    let barn = owned(&rules, &mut place, "barn", 0);
    let farm = owned(&rules, &mut place, "farm", 0);
    let house = storehouse(&rules, &mut place);
    account(&mut place, house, 0, brush, 10);
    place.buildings[barn].stock[brush] = 10;
    place.buildings[farm].stock[wood] = 1;
    place.buildings[farm].stock[peat] = 1;
    let mut case = Case::new(&rules, place);
    let ranking = fuel_ranking(&rules);
    let (mut draw, history) = case.draw(&rules);
    burn(&mut draw, 0, &mut history.pops[0], 0, 365, &ranking).unwrap();
    assert_eq!(draw.place.buildings[farm].stock[peat], 0);
    assert_eq!(draw.place.buildings[farm].stock[wood], 1);
    burn(&mut draw, 0, &mut history.pops[0], 0, 365, &ranking).unwrap();
    assert_eq!(draw.place.buildings[farm].stock[wood], 0);
    assert_eq!(draw.place.buildings[barn].stock[brush], 10);
    assert_eq!(draw.place.buildings[house].stock[brush], 10);
    assert_eq!(history.pops[0].hearth, 300);
    case.finish(&rules);
}

#[test]
fn fuel_ages_and_make_retire_old_stock_first() {
    let mut rules = shipped();
    pop_type_mut(&mut rules, "peasant").fuel_need_milli_day = 1000;
    let mut place = fixture(&rules, 1);
    place.dh_months.fill(0);
    let b = owned(&rules, &mut place, "farm", 0);
    let g = good(&rules, "hardwood");
    let key = u32::try_from(g).unwrap();
    place.buildings[b].stock[g] = 4;
    place.buildings[b]
        .recipe_state
        .stock_spoilage
        .set(key, 400_000);
    let mut case = Case::new(&rules, place);
    case.make = made_and_kept(&rules, &case.place, &[(b, g, 3)]);
    for (remaining, age, make) in [(3, 300_000, 3), (2, 200_000, 2)] {
        let (mut draw, history) = case.draw(&rules);
        burn(
            &mut draw,
            0,
            &mut history.pops[0],
            0,
            365,
            &fuel_ranking(&rules),
        )
        .unwrap();
        assert_eq!(draw.place.buildings[b].stock[g], remaining);
        assert_eq!(
            draw.place.buildings[b].recipe_state.stock_spoilage.get(key),
            age
        );
        assert_eq!((draw.make.kept[b][g], draw.make.made[b][g]), (make, 3));
    }
    case.finish(&rules);
}

/// Rules by which a home of one person needs a load for every 240,000 degree-hours of the place's year `heat`, and 365 thousandths of
/// that again for comfort.
fn comfort_home(heat: u64) -> (Rules, PlaceState) {
    let mut rules = shipped();
    let pop = pop_type_mut(&mut rules, "peasant");
    pop.fuel_need_milli_day = 0;
    pop.fuel_heat_micro_per_degree_day = 10_000;
    rules.comfort_heat_pm = 365;
    let mut place = fixture(&rules, 1);
    place.dh_months.fill(0);
    place.dh_months[0] = heat;
    place.pops[0].consumption.comfort_milli = 0;
    (rules, place)
}

#[test]
fn comfort_is_burned_only_from_what_a_home_holds_beyond_its_year() {
    // A year's need of 1,000 loads and 365 for comfort, one a day. The day needs two.
    let (rules, base) = comfort_home(24_000_000);
    let (wood, manure) = (good(&rules, "hardwood"), good(&rules, "manure"));
    for (what, held, set_aside, left) in [
        ("plenty", (wood, 1200), [199, 198], 1194),
        ("less than a year", (wood, 900), [0, 0], 896),
        // Manure keeps out the cold and gives no comfort: 20 pieces a day for the need, a tenth of a load each.
        ("manure alone", (manure, 12_000), [0, 0], 11_960),
    ] {
        let mut place = base.clone();
        place.pops[0].stock[held.0] = held.1;
        let mut case = Case::new(&rules, place);
        for day in set_aside {
            let (mut draw, history) = case.draw(&rules);
            let home = &mut history.pops[0];
            burn(&mut draw, 0, home, 48_000, 365, &fuel_ranking(&rules)).unwrap();
            assert_eq!((home.set_aside, home.hearth), (day * 1000, 0), "{what}");
        }
        assert_eq!(case.place.pops[0].stock[held.0], left, "{what}");
        assert_eq!(case.place.pops[0].consumption.comfort_milli, 0);
        case.finish(&rules);
    }
}

#[test]
fn the_need_takes_the_last_load_before_comfort() {
    // A year's comfort of 3,650 thousandths, ten a day. The day needs 100.
    let (rules, mut place) = comfort_home(240_000);
    let wood = good(&rules, "hardwood");
    place.pops[0].stock[wood] = 1;
    let mut case = Case::new(&rules, place);
    case.history.pops[0].set_aside = 100;
    let (mut draw, history) = case.draw(&rules);
    let home = &mut history.pops[0];
    burn(&mut draw, 0, home, 2400, 365, &fuel_ranking(&rules)).unwrap();
    assert_eq!((home.set_aside, home.hearth), (0, 900));
    assert_eq!(case.place.pops[0].stock[wood], 0);
    case.finish(&rules);
}

#[test]
fn wood_at_its_maker_covers_the_need_and_no_comfort() {
    let (rules, mut place) = comfort_home(24_000_000);
    let wood = good(&rules, "hardwood");
    let camp = owned(&rules, &mut place, "lumber_camp", 0);
    place.buildings[camp].stock[wood] = 1200;
    let mut case = Case::new(&rules, place);
    let (mut draw, history) = case.draw(&rules);
    let home = &mut history.pops[0];
    burn(&mut draw, 0, home, 48_000, 365, &fuel_ranking(&rules)).unwrap();
    assert_eq!((home.set_aside, home.hearth), (0, 0));
    assert_eq!(case.place.buildings[camp].stock[wood], 1198);
    case.finish(&rules);
}

#[test]
fn clothing_stage_weights_and_one_leather_opening() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    place.pops[0].cells.women.infants = 1;
    place.pops[0].cells.women.children = 1;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].cells.women.disabled = 1;
    place.pops[0].cells.women.elders = 1;
    assert_eq!(crate::clothing::daily_need(&place.pops[0].cells), Some(39));
    people(&mut place, 0, 1, 0);
    place.pops[0].cells.women.adults = 1;
    let g = good(&rules, "leather");
    place.pops[0].stock[g] = 1;
    place.pops[0].clothing_state.balance_tenths = 0;
    let mut case = Case::new(&rules, place);
    let (mut draw, history) = case.draw(&rules);
    wear(
        &mut draw,
        0,
        &mut history.pops[0],
        &clothing_ranking(&rules),
    )
    .unwrap();
    assert_eq!(history.pops[0].clothing, 790);
    assert_eq!(draw.ledger.household_opened[g], 1);
    assert_eq!(draw.place.pops[0].clothing_state.balance_tenths, 0);
    case.finish(&rules);
}

#[test]
fn clothing_redraw_uses_cheapest_members_and_sixty_day_threshold() {
    let mut rules = shipped();
    let (wool, leather) = (good(&rules, "woollen_cloth"), good(&rules, "leather"));
    for g in [wool, leather] {
        rules.goods[g].clothing_person_days = 100;
        rules.goods[g].pop_limit_milli = 10_000;
    }
    rules.goods[wool].base_price = 1;
    rules.goods[leather].base_price = 2;
    for needs_redraw in [false, true] {
        let mut place = fixture(&rules, 1);
        place.pops[0].cells.women.adults = 1;
        let b = owned(&rules, &mut place, "farm", 0);
        place.buildings[b].stock[wool] = 2;
        place.buildings[b].stock[leather] = 3;
        if !needs_redraw {
            place.pops[0].stock[wool] = 1;
        }
        let mut case = Case::new(&rules, place);
        let (mut draw, history) = case.draw(&rules);
        wear(
            &mut draw,
            0,
            &mut history.pops[0],
            &clothing_ranking(&rules),
        )
        .unwrap();
        assert_eq!(history.pops[0].clothing, 990);
        assert_eq!(
            draw.place.buildings[b].stock[wool],
            if needs_redraw { 0 } else { 2 }
        );
        assert_eq!(
            draw.place.buildings[b].stock[leather],
            if needs_redraw { 1 } else { 3 }
        );
        assert_eq!(
            draw.place.pops[0].stock[leather],
            if needs_redraw { 2 } else { 0 }
        );
        assert_eq!(draw.ledger.household_opened[wool], 1);
        case.finish(&rules);
    }
}

#[test]
fn next_day_reservation_offsets_use_historical_hearth_and_clothing() {
    let rules = shipped();
    let mut place = fixture(&rules, 1);
    place.dh_months.fill(0);
    place.pops[0].cells.women.adults = 1;
    let (leather, wood) = (good(&rules, "leather"), good(&rules, "hardwood"));
    place.pops[0].stock[leather] = 1;
    place.pops[0].stock[wood] = 1;
    place.pops[0].clothing_state.balance_tenths = 0;
    place.pops[0].consumption.hearth_milli = 0;
    let b = owned(&rules, &mut place, "farm", 0);
    place.buildings[b].stock[leather] = 1;
    place.buildings[b].stock[wood] = 1;
    let mut case = Case::new(&rules, place);
    let (mut draw, history) = case.draw(&rules);
    wear(
        &mut draw,
        0,
        &mut history.pops[0],
        &clothing_ranking(&rules),
    )
    .unwrap();
    burn(
        &mut draw,
        0,
        &mut history.pops[0],
        0,
        365,
        &fuel_ranking(&rules),
    )
    .unwrap();
    assert_eq!(case.history.pops[0].clothing, 790);
    assert_eq!(case.history.pops[0].hearth, 980);
    let day = date(769, 1, 3, 12);
    let empty = Households::new(&rules, &case.place).unwrap();
    let without =
        super::super::super::recipes::protection(&rules, &case.place, day, 0, &empty).unwrap();
    let with = super::super::super::recipes::protection(&rules, &case.place, day, 0, &case.history)
        .unwrap();
    assert_eq!(
        (
            without.reserved_household[&Holding::Building(b)][leather],
            without.reserved_household[&Holding::Building(b)][wood]
        ),
        (1, 1)
    );
    assert_eq!(
        (
            with.reserved_household[&Holding::Building(b)][leather],
            with.reserved_household[&Holding::Building(b)][wood]
        ),
        (0, 0)
    );
    assert_eq!(case.place.pops[0].clothing_state.balance_tenths, 0);
    assert_eq!(case.place.pops[0].consumption.hearth_milli, 0);
    case.finish(&rules);
}

#[test]
fn ck724_the_year_before_burns_tallow_after_the_wood_beside_it() {
    let rules = shipped();
    let (wood, tallow) = (good(&rules, "hardwood"), good(&rules, "tallow"));
    let ranking = fuel_ranking(&rules);
    assert_eq!(ranking.last().map(|&(g, _)| g), Some(tallow));
    for (logs, opened, hearth) in [(1, (1, 0), 980), (0, (0, 1), 2)] {
        let mut place = fixture(&rules, 1);
        place.pops[0].stock[wood] = logs;
        place.pops[0].stock[tallow] = 5;
        place.dh_months.fill(0);
        let mut case = Case::new(&rules, place);
        let (mut draw, history) = case.draw(&rules);
        burn(&mut draw, 0, &mut history.pops[0], 0, 365, &ranking).unwrap();
        assert_eq!(
            (
                draw.ledger.household_opened[wood],
                draw.ledger.household_opened[tallow]
            ),
            opened
        );
        assert_eq!(history.pops[0].hearth, hearth);
        case.finish(&rules);
    }
}

#[test]
fn ck724_the_year_before_burns_no_tallow_while_a_building_of_the_home_has_wood() {
    let mut rules = shipped();
    pop_type_mut(&mut rules, "peasant").fuel_need_milli_day = 2000;
    let (wood, tallow) = (good(&rules, "hardwood"), good(&rules, "tallow"));
    let ranking = fuel_ranking(&rules);
    // The tallow is in the home and the wood in its farm; a neighbour's wood is out of reach. Two logs are the day's heat,
    // one is half of it, and 46 pounds of tallow give the other half.
    for (logs, opened) in [(2, (2, 0)), (1, (1, 46)), (0, (0, 91))] {
        let mut place = fixture(&rules, 2);
        place.pops[0].stock[tallow] = 100;
        place.pops[1].stock[wood] = 5;
        place.dh_months.fill(0);
        let farm = owned(&rules, &mut place, "farm", 0);
        place.buildings[farm].stock[wood] = logs;
        let mut case = Case::new(&rules, place);
        let (mut draw, history) = case.draw(&rules);
        burn(&mut draw, 0, &mut history.pops[0], 0, 365, &ranking).unwrap();
        let household = &draw.ledger.household_opened;
        assert_eq!((household[wood], household[tallow]), opened);
        case.finish(&rules);
    }
}

#[test]
fn ck887_open_feed_leaves_less_room_for_the_clothes_that_a_home_fetches() {
    let mut rules = shipped();
    let [wool, husks] = ["woollen_cloth", "husks"].map(|id| good(&rules, id));
    (
        rules.goods[wool].volume_ml,
        rules.goods[wool].pop_limit_milli,
    ) = (1000, 10_000_000);
    rules.goods[wool].stacked_outside = false;
    for (grams, fetched) in [(0, 10), (875, 3)] {
        let mut place = fixture(&rules, 1);
        let b = owned(&rules, &mut place, "farm", 0);
        place.buildings[b].stock[wool] = 20;
        place.pops[0].stock[wool] = 710;
        let feed = stored_feed::tests::lying(&rules, husks, grams, 0);
        place.pops[0].consumption.open_feed = feed;
        let mut home = place.pops[0].clone();
        assert_eq!(
            crate::receive_pop(&rules, &mut home, wool, 20).unwrap(),
            20 - fetched
        );
        let mut case = Case::new(&rules, place);
        let (mut draw, _) = case.draw(&rules);
        let source = Holding::Building(b);
        assert_eq!(draw.redraw(0, source, wool, 20).unwrap(), fetched);
        case.finish(&rules);
    }
}
