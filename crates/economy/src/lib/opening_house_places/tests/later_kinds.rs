//! CK-818: the start's places for the later kinds of a job.

use super::*;
use crate::{craft_workshop, fill_starting_employment, resolve_owner_shares};

/// The hiring of the start itself, before the turn.
fn start(fort: &mut Fort) {
    let place = &mut fort.state.places[0];
    fill_starting_employment(&fort.rules, &mut place.pops, &mut place.buildings);
}

#[test]
fn ck818_labourers_then_new_labourers_then_monks_take_a_houses_places() {
    let rules = rules_with_places(&[("monastery", "shore_gathering", "gatherers", 6)]);
    let mut fort = Fort::new(rules, None, |_| {});
    fort.methods("farm", &[]);
    fort.methods("monastery", &["shore_gathering"]);
    fort.people("labourer", adults(0, 2));
    fort.people("peasant", adults(1, 1));
    fort.people("clergy", adults(0, 10));
    let heads = fort.heads();
    start(&mut fort);
    assert_eq!(fort.at_work("monastery", "gatherers", "labourer"), (0, 2));
    assert_eq!(fort.at_work("monastery", "gatherers", "clergy"), (0, 0));

    fort.turn();
    assert_eq!(fort.at_work("monastery", "gatherers", "labourer"), (1, 3));
    assert_eq!(fort.at_work("monastery", "gatherers", "peasant"), (0, 0));
    assert_eq!(fort.at_work("monastery", "gatherers", "clergy"), (0, 2));
    assert_eq!(fort.cells("labourer"), &adults(1, 3));
    assert_eq!(fort.cells("clergy"), &adults(0, 10));
    assert_eq!(fort.heads(), heads);
    // The peasants' turn left half a call, which two men called from monks alone do not change.
    let house = &fort.place().buildings[fort.building("monastery")];
    assert_eq!(
        house.hire_carries["gatherers"],
        HireCarry::from_permille(500).unwrap()
    );
}

#[test]
fn ck818_monks_work_the_fields_of_a_house_without_others() {
    let mut fort = Fort::new(shipped(), Some(noble()), |_| {});
    fort.methods("monastery", &["monastic_farming"]);
    fort.methods("demesne", &["demesne_farming"]);
    fort.people("labourer", Population::default());
    fort.people("peasant", Population::default());
    fort.people("clergy", adults(0, 20));
    fort.staff("monastery", "prior", "clergy", 0, 1);
    fort.turn();
    assert_eq!(fort.at_work("monastery", "field_hands", "clergy"), (0, 5));
    // The seat's field hands are labourers only.
    assert_eq!(fort.at_work("demesne", "field_hands", "clergy"), (0, 0));
}

#[test]
fn ck818_places_above_the_fuel_hands_wait_for_the_other_jobs() {
    for (monks, fields, shearers) in [(1, 1, 0), (5, 3, 2)] {
        let mut fort = Fort::new(shipped(), None, |_| {});
        fort.methods("monastery", &["monastic_farming", "shearing"]);
        fort.people("labourer", Population::default());
        fort.people("peasant", Population::default());
        fort.people("clergy", adults(0, monks + 1));
        fort.staff("monastery", "prior", "clergy", 0, 1);
        let house = fort.building("monastery");
        fort.state.places[0].buildings[house]
            .fuel_hands
            .insert("field_hands".into(), 2);
        fort.turn();
        assert_eq!(
            fort.at_work("monastery", "field_hands", "clergy"),
            (0, fields)
        );
        assert_eq!(
            fort.at_work("monastery", "shearers", "clergy"),
            (0, shearers)
        );
    }
}

#[test]
fn ck818_a_workshop_far_from_any_house_takes_later_kinds_who_then_own_it() {
    let mut fort = Fort::new(shipped(), None, |defaults| defaults.monastery_levels = 0);
    fort.people("peasant", Population::default());
    fort.people("labourer", Population::default());
    fort.people("clergy", adults(0, 6));
    let peasants = fort.slot("peasant");
    let clergy = fort.slot("clergy");
    let place = &mut fort.state.places[0];
    let mut shop = craft_workshop(&fort.rules, place.pops.len(), "wright", 1, None).unwrap();
    shop.opening_owner = Some(u32::try_from(peasants).unwrap());
    place.buildings.push(shop);
    for pop in &mut place.pops {
        pop.employment.push(crate::Employment::default());
    }
    fort.turn();
    assert_eq!(fort.at_work("wright", "wrights", "clergy"), (0, 4));
    let shop = fort.building("wright");
    let place = &mut fort.state.places[0];
    assert_eq!(place.buildings[shop].opening_owner, None);
    assert_eq!(resolve_owner_shares(place, shop).unwrap()[clergy], 1000);
}

#[test]
fn ck818_the_start_draws_the_sex_among_the_first_kind_that_can_come() {
    let rules = rules_with_places(&[("farm", "mixed_farming", "peasant_labour", 2)]);
    let mut fort = Fort::new(rules, None, |_| {});
    fort.methods("farm", &["mixed_farming"]);
    fort.methods("monastery", &[]);
    fort.people("peasant", adults(10, 0));
    fort.people("labourer", adults(0, 50));
    start(&mut fort);
    assert_eq!(fort.at_work("farm", "peasant_labour", "peasant"), (2, 0));
    assert_eq!(fort.at_work("farm", "peasant_labour", "labourer"), (0, 0));
}
