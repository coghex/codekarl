//! CK-704: a noble seat's labourers fit its work.

use super::*;

const LABOURERS: (&str, &str) = ("ulaid", "christianity");

/// A building with the named levels.
fn with_levels(rules: &Rules, kind: &str, levels: &[(&str, u32)], pops: usize) -> BuildingState {
    let mut state = building_state(rules, kind, 0, pops);
    for (id, count) in levels {
        let method = building(rules, kind)
            .methods
            .iter()
            .position(|method| method.id == *id)
            .unwrap();
        state.method_levels[method] = *count;
        state.levels += count;
    }
    state
}

fn pop(rules: &Rules, kind: &str, heads: u64) -> PopState {
    make_pop(rules, kind, LABOURERS.0, LABOURERS.1, heads).unwrap()
}

/// The places of `building` nobody holds, managers' left out.
fn empty_places(rules: &Rules, state: &BuildingState) -> u64 {
    let filled = state
        .employment
        .iter()
        .flat_map(|entry| &entry.jobs)
        .filter(|(job, _)| !["steward", "prior"].contains(&job.as_str()))
        .map(|(_, count)| count)
        .sum::<u64>();
    ordinary_positions(rules, state) - filled
}

/// The labourers of a seat that stands alone with `levels`, and its places empty with them and with one worker less.
fn seat(levels: &[(&str, u32)]) -> (PopState, u64, u64) {
    let rules = rules();
    let nobles = [pop(&rules, "noble", 40)];
    let demesne = with_levels(&rules, "demesne", levels, 1);
    let household = EstateHousehold::new(&rules, "fort", LABOURERS, &nobles, &demesne)
        .unwrap()
        .unwrap();
    let mut buildings = [demesne];
    let mut pops = household.fitted(&buildings).unwrap();
    assert_eq!(pops.len(), 2);
    fill_starting_employment(&rules, &mut pops, &mut buildings);
    let empty = empty_places(&rules, &buildings[0]);
    let labourers = pops[1].clone();
    let fewer = labourer_household_heads(&rules, labourers.workers - 1).unwrap();
    let mut pops = [nobles[0].clone(), pop(&rules, "labourer", fewer)];
    fill_starting_employment(&rules, &mut pops, &mut buildings);
    (labourers, empty, empty_places(&rules, &buildings[0]))
}

#[test]
fn a_seats_household_is_the_smallest_that_fills_its_work() {
    // One field: four field hands, none of them a woman.
    let (labourers, empty, with_one_less) = seat(&[("demesne_farming", 1)]);
    let adults = (labourers.cells.men.adults, labourers.cells.women.adults);
    assert_eq!((labourers.workers, labourers.dependents), (7, 4));
    assert_eq!(adults, (4, 3));
    assert_eq!((empty, with_one_less), (0, 1));
    // Six herders and two milkers: every worker has a place.
    let (labourers, empty, _) = seat(&[("cattle_herding", 3), ("milking", 1)]);
    assert_eq!((labourers.workers, empty), (8, 0));
    // Twelve field hands and four herders: the field takes a man for each place.
    let (labourers, empty, with_one_less) = seat(&[("demesne_farming", 3), ("cattle_herding", 2)]);
    assert_eq!((labourers.workers, labourers.cells.men.adults), (27, 14));
    assert_eq!(empty, 0);
    assert!(with_one_less > 0);
}

#[test]
fn ck821_workshops_and_camps_beside_a_seat_leave_its_household_as_it_is() {
    let rules = rules();
    let others = [pop(&rules, "noble", 40), pop(&rules, "peasant", 40)];
    let demesne = with_levels(&rules, "demesne", &[("demesne_farming", 1)], 2);
    let household = EstateHousehold::new(&rules, "fort", LABOURERS, &others, &demesne)
        .unwrap()
        .unwrap();
    let alone = household.fitted(std::slice::from_ref(&demesne)).unwrap();
    let [smithy, camp] = ["smithy", "lumber_camp"].map(|kind| {
        let method = building(&rules, kind).methods[0].id.clone();
        with_levels(&rules, kind, &[(&method, 1)], 2)
    });
    let beside = household.fitted(&[demesne, smithy, camp]).unwrap();
    assert_eq!(beside, alone);
}

#[test]
fn the_work_women_may_hold_least_is_filled_first() {
    let rules = rules();
    let demesne = with_levels(
        &rules,
        "demesne",
        &[
            ("demesne_farming", 1),
            ("cattle_herding", 3),
            ("butchering", 1),
        ],
        2,
    );
    let mut labourers = pop(&rules, "labourer", 0);
    labourers.cells.men.adults = 9;
    labourers.cells.women.adults = 5;
    labourers.workers = 14;
    let mut pops = [pop(&rules, "noble", 40), labourers];
    let mut buildings = [demesne];
    fill_starting_employment(&rules, &mut pops, &mut buildings);
    let jobs = &buildings[0].employment[1].sex_jobs;
    // The field hands and the butchers are held to the same tenth, so the order of the rules stands between them.
    assert_eq!(jobs["field_hands"], SexCounts { women: 0, men: 4 });
    assert_eq!(jobs["butcher"], SexCounts { women: 0, men: 2 });
    assert_eq!(jobs["herder"], SexCounts { women: 3, men: 3 });
    // The steward is still hired before anyone.
    assert_eq!(buildings[0].employment[0].jobs["steward"], 1);
    // With men for the field and one butcher only, the field is full and the butchers' second place is empty.
    pops[1].cells.men.adults = 5;
    pops[1].workers = 10;
    fill_starting_employment(&rules, &mut pops, &mut buildings);
    let jobs = &buildings[0].employment[1].sex_jobs;
    assert_eq!(jobs["field_hands"], SexCounts { women: 0, men: 4 });
    assert_eq!(jobs["butcher"], SexCounts { women: 0, men: 1 });
    assert_eq!(jobs["herder"], SexCounts { women: 3, men: 0 });
}

#[test]
fn a_seat_whose_work_nobody_may_hold_is_refused_by_name() {
    let mut rules = rules();
    let demesne = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "demesne")
        .unwrap();
    let keeper = demesne
        .methods
        .iter_mut()
        .find(|method| method.id == "beekeeping")
        .unwrap();
    keeper.jobs[0].sex_max = Some(SexShares {
        women: 500,
        men: 500,
    });
    let demesne = with_levels(&rules, "demesne", &[("beekeeping", 1)], 1);
    let nobles = [pop(&rules, "noble", 40)];
    let error = EstateHousehold::new(&rules, "fort", LABOURERS, &nobles, &demesne)
        .unwrap()
        .unwrap()
        .fitted(&[demesne])
        .unwrap_err();
    assert_eq!(error.entry, "places.fort.demesne.beekeeper");
}

#[test]
fn a_seat_beside_a_monastery_counts_its_own_work_alone() {
    let rules = rules();
    let mut monks = pop(&rules, "labourer", 20);
    assert_eq!(monks.workers, 12);
    monks.literacy_pm = 0;
    let others = [pop(&rules, "clergy", 60), monks];
    let monastery = with_levels(
        &rules,
        "monastery",
        &[
            ("monastic_farming", 4),
            ("cattle_herding", 1),
            ("milking", 1),
        ],
        2,
    );
    let demesne = with_levels(&rules, "demesne", &[("shore_gathering", 10)], 2);
    let household = EstateHousehold::new(&rules, "fort", LABOURERS, &others, &demesne)
        .unwrap()
        .unwrap();
    let mut buildings = [monastery, demesne];
    let mut pops = household.fitted(&buildings).unwrap();
    // The seat's twenty join the monastery's twelve as one pop.
    assert_eq!(pops.len(), 2);
    assert_eq!(pops[1].workers, 12 + 20);
    fill_starting_employment(&rules, &mut pops, &mut buildings);
    // Nothing is promised there: the monastery's men's and women's work goes first.
    assert_eq!(buildings[1].employment[1].jobs["gatherers"], 14);
}
