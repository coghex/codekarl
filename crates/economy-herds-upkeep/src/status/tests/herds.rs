//! Herd reserve, ownership and funded status orders.

use super::{F, Snapshot, place_targets};

#[test]
fn live_reserve_tracks_current_heads_and_uses_owner_target() {
    let mut rules = crate::fixtures::herd_rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let kind = rules
        .buildings
        .iter()
        .position(|entry| entry.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|entry| entry.herding.as_deref() == Some("cattle"))
        .unwrap();
    let species = rules
        .herd_species
        .iter()
        .position(|entry| entry.animal == "cattle")
        .unwrap();
    rules.herd_species[species].head_per_herder = 10;
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.pops[0].consumption.status = Some(Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [Some(F::integer(10)), None],
    });
    for (heads, expected) in [(8, 8), (10, 10), (11, 10)] {
        place.buildings[farm].herds[species] = heads;
        let plan = super::herd_plan(
            &rules,
            &place,
            &crate::contracts::ContractBook::default(),
            None,
        )
        .unwrap();
        assert_eq!(plan.reserve[farm][species], expected);
    }
}

#[test]
fn one_herd_orders_only_its_remaining_gap_and_protects_live_heads() {
    let targets = [Some(F::integer(20))];
    let shares = [vec![1000]];
    for (heads, ordinary, limit, line, order, reserve) in [
        (14, 17, 25, 20, 6, 14),
        (18, 17, 25, 20, 2, 18),
        (20, 17, 25, 20, 0, 20),
        (21, 17, 25, 21, 0, 20),
        (12, 12, 12, 12, 0, 12),
    ] {
        let base = heads.max(ordinary);
        let (lines, additions) =
            place_targets(&targets, &shares, &[base], &[limit.max(base)]).unwrap();
        assert_eq!(lines[0], line);
        assert_eq!(base - heads + additions[0][0], order);
        let (held, _) = place_targets(&targets, &shares, &[0], &[heads]).unwrap();
        assert_eq!(held[0], reserve);
    }
}

#[test]
fn shared_herd_unequal_gap_is_charged_to_the_owner_who_raises_it() {
    let shares = [vec![250, 750]];
    let targets = [Some(F::integer(4)), Some(F::ratio(27, 4))];
    let (line, increments) = place_targets(&targets, &shares, &[11], &[16]).unwrap();
    assert_eq!(line, [16]);
    assert_eq!(increments, [vec![5, 0]]);
    let (line, increments) = place_targets(&targets, &shares, &[12], &[16]).unwrap();
    assert_eq!(line, [16]);
    assert_eq!(increments, [vec![4, 0]]);
}

#[test]
fn shared_lines_charge_only_the_raising_owner_and_reserve_both() {
    let targets = [Some(F::integer(10)), Some(F::integer(15))];
    let shares = vec![vec![500, 500]];
    let (lines, raises) = place_targets(&targets, &shares, &[21], &[30]).unwrap();
    assert_eq!(lines, [30]);
    assert_eq!(raises, [vec![0, 9]]);
    let (reserved, _) = place_targets(&targets, &shares, &[0], &[30]).unwrap();
    assert_eq!(reserved, [30]);
}

#[test]
fn shared_purchase_is_an_increment_not_an_even_split() {
    let targets = [Some(F::integer(10)), Some(F::integer(10))];
    let (lines, raises) = place_targets(&targets, &[vec![500, 500]], &[18], &[25]).unwrap();
    assert_eq!(lines, [20]);
    assert_eq!(raises, [vec![2, 0]]);
}
