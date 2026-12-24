//! CK-712: the reckoning by itself, with given parts and claims.

use super::*;

/// Claims on good 0 in a place whose buildings are all craft workshops.
fn claims(buildings: usize, receivers: &[(usize, &[u128])]) -> Claims {
    Claims {
        workshops: (0..buildings).collect(),
        by_good: BTreeMap::from([(
            0,
            receivers
                .iter()
                .map(|(receiver, parts)| (*receiver, parts.to_vec()))
                .collect(),
        )]),
    }
}

/// Parts of good 0, by building and household.
fn parts(buildings: &[&[u128]]) -> Vec<Vec<Vec<u128>>> {
    let row = |pops: &&[u128]| pops.iter().map(|&units| vec![units]).collect();
    buildings.iter().map(row).collect()
}

fn covers(rows: &[(usize, u128)]) -> Cover {
    rows.iter()
        .map(|&(receiver, units)| ((receiver, 0), units))
        .collect()
}

#[test]
fn a_unit_is_kept_once_and_the_rest_is_on_offer() {
    // Two piles of 80, then a bloomery and a smithy.
    let mut spare = parts(&[&[80], &[80], &[0], &[0]]);
    let cover = claims(4, &[(2, &[100]), (3, &[30])]).keep(&mut spare);
    assert_eq!(cover, covers(&[(2, 100), (3, 30)]));
    assert_eq!(spare, parts(&[&[0], &[30], &[0], &[0]]));
}

#[test]
fn the_first_workshop_of_the_list_is_covered_first() {
    let mut spare = parts(&[&[50], &[50], &[0], &[0]]);
    let cover = claims(4, &[(2, &[100]), (3, &[90])]).keep(&mut spare);
    assert_eq!(cover, covers(&[(2, 100)]));
    assert_eq!(spare, parts(&[&[0], &[0], &[0], &[0]]));
}

#[test]
fn a_household_keeps_only_its_own_part() {
    // The first pile is held half each; the second pile and the bloomery are the first household's.
    let mut spare = parts(&[&[40, 40], &[80, 0], &[0, 0]]);
    let cover = claims(3, &[(2, &[100, 0])]).keep(&mut spare);
    assert_eq!(cover, covers(&[(2, 100)]));
    assert_eq!(spare, parts(&[&[0, 40], &[20, 0], &[0, 0]]));
}

#[test]
fn both_owners_cover_the_one_order_of_their_workshop() {
    let mut spare = parts(&[&[30, 0], &[0, 80], &[0, 0]]);
    let cover = claims(3, &[(2, &[50, 50])]).keep(&mut spare);
    assert_eq!(cover, covers(&[(2, 80)]));
    assert_eq!(spare, parts(&[&[0, 0], &[0, 30], &[0, 0]]));
}

#[test]
fn a_workshop_keeps_nothing_for_itself() {
    let mut spare = parts(&[&[25], &[0]]);
    let cover = claims(2, &[(0, &[100])]).keep(&mut spare);
    assert_eq!(cover, Cover::new());
    assert_eq!(spare, parts(&[&[25], &[0]]));
}
