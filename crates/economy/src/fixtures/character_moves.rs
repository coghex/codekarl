//! Places and rules that the tests of more than one crate share (from `character_moves.rs`).

use crate::EconomyState;
use crate::fixtures::employed_place;
use crate::fixtures::reserve_test_place;
use crate::fixtures::reserve_test_pop;

/// Two places of one pop each: `from` (`workers` workers, `dependents` dependents, `jobs` as in [`employed_place`]) and `to`
/// (`to_workers` workers and one dependent), with the genetics of each seeded with a different mean.
pub fn marriage_state(
    workers: u64,
    dependents: u64,
    jobs: &[u64],
    to_workers: u64,
) -> EconomyState {
    let mut state = employed_place(workers, jobs);
    state.places[0].pops[0].dependents = dependents;
    "from".clone_into(&mut state.places[0].id);
    let mut destination = reserve_test_pop(to_workers);
    destination.dependents = 1;
    let mut place = reserve_test_place(destination, Vec::new());
    "to".clone_into(&mut place.id);
    state.places.push(place);
    for (index, mean) in [(0, 8000), (1, 2000)] {
        let genetics = &mut state.places[index].pops[0].genetics;
        genetics.mean[0] = mean;
        genetics.paternal.insert("p".to_owned(), 1000);
        genetics.maternal.insert("m".to_owned(), 1000);
    }
    state
}
