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

#[test]
fn independent_comfort_allowance_burns_only_after_full_survival() {
    let mut rules = shipped();
    let pop = pop_type_mut(&mut rules, "peasant");
    pop.fuel_need_milli_day = 900;
    pop.fuel_heat_micro_per_degree_day = 1000;
    rules.comfort_heat_pm = 1000;
    for sufficient in [false, true] {
        let mut place = fixture(&rules, 1);
        place.dh_months.fill(0);
        place.dh_months[0] = 35_040_000;
        place.pops[0].consumption.comfort_milli = 0;
        let wood = good(&rules, "hardwood");
        let peat = good(&rules, "peat");
        if sufficient {
            place.pops[0].stock[wood] = 2;
        } else {
            place.pops[0].stock[peat] = 1;
        }
        let allowance = crate::fuel::comfort_target(&rules, &place, &place.pops[0]).unwrap() / 365;
        assert_eq!(allowance, 400);
        let mut case = Case::new(&rules, place);
        let (mut draw, hist) = case.draw(&rules);
        burn(
            &mut draw,
            0,
            &mut hist.pops[0],
            0,
            365,
            &fuel_ranking(&rules),
        )
        .unwrap();
        assert_eq!(
            hist.pops[0].hearth,
            if sufficient {
                2000 - 900 - allowance
            } else {
                0
            }
        );
        assert_eq!(draw.place.pops[0].consumption.comfort_milli, 0);
        assert_eq!(
            draw.ledger.household_opened[wood],
            if sufficient { 2 } else { 0 }
        );
        assert_eq!(draw.ledger.household_opened[peat], u64::from(!sufficient));
        case.finish(&rules);
    }
}

#[test]
fn clothing_stage_weights_and_one_hide_opening() {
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
    let g = good(&rules, "hides");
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
    assert_eq!(history.pops[0].clothing, 7990);
    assert_eq!(draw.ledger.household_opened[g], 1);
    assert_eq!(draw.place.pops[0].clothing_state.balance_tenths, 0);
    case.finish(&rules);
}

#[test]
fn clothing_redraw_uses_cheapest_members_and_sixty_day_threshold() {
    let mut rules = shipped();
    let (wool, hide) = (good(&rules, "wool"), good(&rules, "hides"));
    for g in [wool, hide] {
        rules.goods[g].clothing_person_days = 100;
        rules.goods[g].pop_limit_milli = 10_000;
    }
    rules.goods[wool].base_price = 1;
    rules.goods[hide].base_price = 2;
    for needs_redraw in [false, true] {
        let mut place = fixture(&rules, 1);
        place.pops[0].cells.women.adults = 1;
        let b = owned(&rules, &mut place, "farm", 0);
        place.buildings[b].stock[wool] = 2;
        place.buildings[b].stock[hide] = 3;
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
            draw.place.buildings[b].stock[hide],
            if needs_redraw { 1 } else { 3 }
        );
        assert_eq!(
            draw.place.pops[0].stock[hide],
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
    let (hide, wood) = (good(&rules, "hides"), good(&rules, "hardwood"));
    place.pops[0].stock[hide] = 1;
    place.pops[0].stock[wood] = 1;
    place.pops[0].clothing_state.balance_tenths = 0;
    place.pops[0].consumption.hearth_milli = 0;
    let b = owned(&rules, &mut place, "farm", 0);
    place.buildings[b].stock[hide] = 1;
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
    assert_eq!(case.history.pops[0].clothing, 7990);
    assert_eq!(case.history.pops[0].hearth, 980);
    let day = date(769, 1, 3, 12);
    let empty = Households::new(&rules, &case.place);
    let without =
        super::super::super::recipes::protection(&rules, &case.place, day, 0, &empty).unwrap();
    let with = super::super::super::recipes::protection(&rules, &case.place, day, 0, &case.history)
        .unwrap();
    assert_eq!(
        (
            without.reserved_household[&Holding::Building(b)][hide],
            without.reserved_household[&Holding::Building(b)][wood]
        ),
        (1, 1)
    );
    assert_eq!(
        (
            with.reserved_household[&Holding::Building(b)][hide],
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
