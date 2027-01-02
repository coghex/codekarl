//! Tests for character moves.

use ck_economy::fixtures::character_moves::marriage_state;
use ck_economy::{body, fixtures, population, weight};

/// CK-538 review 2: a head joining another pop settles the pop's body and stores as any arrival does, and an undo
/// puts them back.
#[test]
fn a_married_head_joins_the_receiving_pops_body_and_stores_and_an_undo_restores_them() {
    let rules = fixtures::shipped();
    let mut state = marriage_state(1, 0, &[], 1);
    state.places[1].pops[0].dependents = 0;
    for (place, kilograms) in [(0, 84), (1, 68)] {
        let pop = &mut state.places[place].pops[0];
        pop.cells = population::Population::default();
        pop.cells.men.adults = 1;
        pop.genetics.mean[0] = 170_000;
        pop.genetics.mean[1] = kilograms * 1000;
        pop.genetics.mean[2] = 10_000;
        pop.cell_weights = weight::CellWeights::at_genetics(&rules, &pop.genetics).unwrap();
        pop.cell_weights.childhood = body::ChildhoodRecord::seeded(900, 120);
        pop.cell_weights.grams =
            body::normal_g(&rules, &pop.genetics, &pop.cell_weights, 4).unwrap();
    }
    state.places[0].pops[0].consumption.nutrients.units[0] = 600_000;
    // Enter the live phase through the real transition, on cells that agree with the totals.
    state.finish_provisional_opening().unwrap();
    assert!(!state.provisional_opening);
    let before = state.places[1].pops[0].clone();
    assert_eq!(before.cell_weights.grams, 68_000);
    let undo = state
        .move_character_head_named_with_rules(
            ("from", 0),
            ("to", 0),
            population::PersonCell {
                sex: population::Sex::Man,
                stage: population::Stage::Adult,
                childhood_mark: false,
            },
            &rules,
            &crate::CarriedAssets,
        )
        .unwrap();
    // The genetics merge makes the receiver's normal weight 76,000 g, and the merged share is one, so its body reads
    // 76,000 g as well; the stores are the head-count mean.
    let pop = &state.places[1].pops[0];
    assert_eq!(
        body::normal_g(&rules, &pop.genetics, &pop.cell_weights, 4),
        Some(76_000)
    );
    assert_eq!(pop.cell_weights.grams, 76_000);
    assert_eq!(
        body::share_millionths(&rules, &pop.genetics, &pop.cell_weights),
        Some(1_000_000)
    );
    assert_eq!(pop.consumption.nutrients.units[0], 800_000);
    // The source pop's body is not touched, and an undo puts the receiver's back with its genetics.
    assert_eq!(state.places[0].pops[0].cell_weights.grams, 84_000);
    state.restore_character_move(&undo);
    let restored = &state.places[1].pops[0];
    assert_eq!(restored.cell_weights, before.cell_weights);
    assert_eq!(restored.consumption.nutrients, before.consumption.nutrients);
    assert_eq!(restored.genetics, before.genetics);
}

/// CK-538 review 3: the aggregate move is for the provisional opening only, and its successive arrivals are counted
/// by the pop's aggregate head counts, not by cells that are not yet built.
#[test]
fn provisional_moves_settle_by_the_aggregate_counts() {
    let rules = fixtures::shipped();
    let mut state = marriage_state(3, 0, &[], 1);
    state.places[1].pops[0].dependents = 0;
    for place in 0..2 {
        let pop = &mut state.places[place].pops[0];
        pop.genetics.mean[0] = 170_000;
        pop.genetics.mean[1] = 68_000;
        pop.genetics.mean[2] = 10_000;
        pop.cell_weights = weight::CellWeights::at_genetics(&rules, &pop.genetics).unwrap();
        pop.cell_weights.grams =
            body::normal_g(&rules, &pop.genetics, &pop.cell_weights, 4).unwrap();
    }
    state.places[0].pops[0].consumption.nutrients.units[0] = 600_000;
    // One resident at 1,000,000 and two arrivals at 600,000 each: 800,000, then 733,333 (three heads, not two).
    let mut stores = Vec::new();
    for _ in 0..2 {
        state
            .move_character_head_with_rules(
                ("from", 0),
                ("to", 0),
                false,
                &rules,
                &crate::CarriedAssets,
            )
            .unwrap();
        stores.push(state.places[1].pops[0].consumption.nutrients.units[0]);
    }
    assert_eq!(stores, [800_000, 733_333]);
}

/// CK-538 reviews 3 and 4: a live world, entered through the real transition on consistent cells, refuses the
/// aggregate move and changes nothing.
#[test]
fn a_live_world_refuses_the_aggregate_head_move() {
    let rules = fixtures::shipped();
    let mut state = marriage_state(1, 0, &[], 1);
    state.places[1].pops[0].dependents = 0;
    for place in 0..2 {
        let pop = &mut state.places[place].pops[0];
        pop.cells = population::Population::default();
        pop.cells.men.adults = 1;
        pop.cell_weights = weight::CellWeights::at_genetics(&rules, &pop.genetics).unwrap();
    }
    state.finish_provisional_opening().unwrap();
    assert!(!state.provisional_opening);
    let before = state.clone();
    assert!(
        state
            .move_character_head_with_rules(
                ("from", 0),
                ("to", 0),
                false,
                &rules,
                &crate::CarriedAssets
            )
            .is_err()
    );
    assert_eq!(state, before);
}
