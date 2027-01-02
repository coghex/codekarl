//! A new fief in play is as large as both sides carry (CK-708).

use super::*;

/// A noble with a demesne `spares[0]` cattle above its ordinary line, another at a place 5 km away with
/// `spares[1]`, and one or two peasant households of 80 on one farm with room for `room` more head.
fn world(rules: &Rules, spares: [u64; 2], room: u64, households: usize) -> EconomyState {
    let cattle = species_index(rules, "cattle");
    let mut state = obligations::clientship_world(rules, "mumu", "mumu", 80, 0, 500);
    let mut away = state.places[0].clone();
    away.id = "near".to_owned();
    away.pops.remove(0);
    away.buildings.truncate(1);
    away.buildings[0].employment.remove(0);
    away.pops[0].id = ck_sim::pop_id(3);
    away.pops[0].employment = vec![away.buildings[0].employment[0].clone()];

    let place = &mut state.places[0];
    for good in ["cattle", "beef", "pork", "barley", "cow_milk"] {
        let index = good_index(rules, good);
        place
            .market
            .enter(u32::try_from(index).unwrap(), place.prices_milli[index]);
    }
    let maximum =
        |building: &BuildingState| crate::herd_maximums(rules, building).unwrap()[cattle].unwrap();
    let line = crate::herd_standard_level(rules, maximum(&place.buildings[0]));
    place.buildings[0].herds[cattle] = line + spares[0];
    away.buildings[0].herds[cattle] = line + spares[1];
    place.buildings[1].herds[cattle] = maximum(&place.buildings[1]) - room;
    if households == 2 {
        let mut pop = place.pops[0].clone();
        pop.id = ck_sim::pop_id(4);
        place.buildings[0].employment.push(Employment::default());
        let own = place.buildings[1].employment[0].clone();
        place.buildings[1].employment.push(own);
        place.pops.push(pop);
    }
    state.places.push(away);
    for serial in [3, 4] {
        state
            .contracts
            .credit
            .insert(ck_sim::pop_id(serial), Credit::new(500).unwrap());
    }
    state
}

/// Parties and heads of every contract, each with the render of its heads at the prices of `before`.
fn fiefs(rules: &Rules, before: &PlaceState, state: &EconomyState) -> Vec<([u64; 2], u64)> {
    let herd = Resource::Herd(u32::try_from(species_index(rules, "cattle")).unwrap());
    state
        .contracts
        .records
        .values()
        .map(|record| {
            let heads = record.directions[1].final_payment[&herd];
            assert_eq!(record.directions[0].initial[&herd], heads);
            let kind = rules
                .contract_kinds
                .iter()
                .find(|kind| kind.id == record.kind)
                .unwrap();
            assert_eq!(
                record.directions[1].term,
                build_render_bundle(rules, before, kind, heads, true).unwrap(),
                "the render of the heads given"
            );
            (record.parties, heads)
        })
        .collect()
}

#[test]
fn a_new_fief_is_the_least_of_size_spare_and_room_and_an_empty_lord_is_passed_over() {
    let rules = fixtures::shipped();
    let cattle = species_index(&rules, "cattle");
    let today = date(768, 11, 1);
    let now = GameTime::from_date(today).unwrap().hours();
    let nearby = BTreeMap::from([("seat", "near"), ("near", "seat")].map(|(from, to)| {
        let row = NearbyPlace {
            id: to.to_owned(),
            distance_m: 5_000,
        };
        (from.to_owned(), vec![row])
    }));
    let [client, first, second, neighbour] = [1, 2, 3, 4].map(ck_sim::pop_id);
    for (spares, room, households, expected) in [
        ([8, 0], 30, 1, vec![([first, client], 8)]),
        ([8, 0], 5, 1, vec![([first, client], 5)]),
        ([0, 0], 30, 1, vec![]),
        ([0, 6], 30, 1, vec![([second, client], 6)]),
        ([8, 8], 0, 1, vec![]),
        (
            [8, 8],
            10,
            2,
            vec![([first, client], 8), ([second, neighbour], 2)],
        ),
    ] {
        let mut state = world(&rules, spares, room, households);
        let total = |state: &EconomyState| -> u64 {
            state
                .places
                .iter()
                .flat_map(|place| &place.buildings)
                .map(|building| building.herds[cattle])
                .sum()
        };
        let (before, farm) = (total(&state), state.places[0].buildings[1].herds[cattle]);
        let opening = state.places[0].clone();
        contracts::run_noon_stage(&rules, &mut state, today, &nearby, now).unwrap();
        assert_eq!(fiefs(&rules, &opening, &state), expected);
        assert_eq!(total(&state), before);
        assert_eq!(
            state.places[0].buildings[1].herds[cattle],
            farm + expected.iter().map(|(_, heads)| heads).sum::<u64>()
        );
    }
}

#[test]
fn ck881_the_render_of_a_fief_is_measured_on_what_the_given_animals_are_worth() {
    let rules = fixtures::shipped();
    let cattle = species_index(&rules, "cattle");
    let today = date(768, 11, 1);
    let now = GameTime::from_date(today).unwrap().hours();
    let render = |points| {
        let mut state = world(&rules, [8, 0], 30, 1);
        let condition = ck_economy::herd_condition::Condition {
            points,
            ..Default::default()
        };
        let conditions = &mut state.places[0].buildings[0].recipe_state.conditions;
        conditions.set(cattle, condition);
        contracts::run_noon_stage(&rules, &mut state, today, &BTreeMap::new(), now).unwrap();
        let record = state.contracts.records.values().next().unwrap();
        let heads = record.directions[0].initial.iter().map(|row| row.value);
        assert_eq!(heads.collect::<Vec<_>>(), [8]);
        let term = record.directions[1].term.iter();
        term.map(|row| row.value.base_millionths)
            .collect::<Vec<_>>()
    };
    let (healthy, half) = (render(1_000_000), render(500_000));
    assert!(!healthy.is_empty());
    for (healthy, half) in healthy.iter().zip(&half) {
        assert!(
            (healthy * 3 / 4).abs_diff(*half) <= healthy / 10_000 + 1,
            "{healthy} {half}"
        );
    }
}
