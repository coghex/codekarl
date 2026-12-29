//! Wright workshops, ownership, staffing and reload tests.

use super::*;

/// A wright's workshop of `levels` levels added to the fixture's place, with `wrights` of its peasant pop employed in it.
fn add_wright(rules: &Rules, state: &mut EconomyState, levels: u32, wrights: u64) -> usize {
    let place = &mut state.places[0];
    let mut building = wright_workshop(rules, place.pops.len(), levels, None).unwrap();
    let entry = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("wrights".to_owned(), wrights)]),
        workers: wrights,
        labour: BTreeMap::new(),
    };
    for (index, pop) in place.pops.iter_mut().enumerate() {
        if index == 0 {
            pop.workers += wrights;
            pop.employment.push(entry.clone());
        } else {
            pop.employment.push(Employment::default());
        }
    }
    building.employment[0] = entry;
    place.buildings.push(building);
    place.buildings.len() - 1
}

/// The job and the method of the wright's workshop (CK-495 section 4): 4 places a level, men first and women at most a tenth (CK-456),
/// labourers and then clergy, a workshop of 100 m² a level that houses nobody and keeps no herd.
#[test]
fn the_wrights_workshop_is_a_footprint_and_a_job_and_a_recipe() {
    let rules = shipped();
    let wright = rules.buildings.iter().find(|b| b.id == "wright").unwrap();
    assert_eq!(wright.methods.len(), 1);
    let hewing = &wright.methods[0];
    assert_eq!((hewing.id.as_str(), hewing.size_units), ("hewing", 5));
    let job = &hewing.jobs[0];
    assert_eq!(
        (job.id.as_str(), job.places, job.manager),
        ("wrights", 4, false)
    );
    assert_eq!(job.pop_types, ["labourer", "clergy"]);
    assert_eq!(job.wage_weight_pm, 1000);
    let shares = |shares: &Option<SexShares>| shares.as_ref().map(|s| (s.women, s.men));
    assert_eq!(shares(&job.sex_target), Some((0, 1000)));
    assert_eq!(shares(&job.sex_max), Some((100, 1000)));
    assert_eq!(
        rules.footprint_m2_per_unit["wright"] * i64::from(hewing.size_units),
        100
    );
    assert_eq!(rules.housing_milli_per_unit["wright"], 0);
    assert!(wright.herds.is_empty() && wright.land_per_level == 0);
    assert_eq!(hewing.recipes.len(), 1);
    assert_eq!(
        hewing.recipes[0].input,
        RecipeInput::Class("roundwood".to_owned()),
        "CK-497 moves hewing to the roundwood class"
    );
}

/// A single April day of a fully staffed wright level uses 25 hardwood loads, makes timber and chips, and respects its tools factor.
#[test]
fn a_wright_level_hews_daily_and_needs_hardwood_and_upkeep() {
    for (loads, upkeep) in [(25_u64, true), (25, false), (0, false)] {
        let rules = shipped();
        let mut state = production_fixture(&rules);
        let workshop = add_wright(&rules, &mut state, 1, 4);
        let (hardwood, beams, faggots) = (
            good_at(&rules, "hardwood"),
            good_at(&rules, "hewn_timber_hard"),
            good_at(&rules, "brushwood"),
        );
        let place = &mut state.places[0];
        let building = place.buildings.remove(workshop);
        place.buildings = vec![building];
        for pop in &mut place.pops {
            pop.employment = vec![pop.employment.remove(workshop)];
        }
        place.buildings[0].stock.fill(0);
        place.buildings[0].stock[hardwood] = loads;
        if upkeep {
            place.buildings[0].stock[hardwood] += 20;
            place.buildings[0].stock[good_at(&rules, "hemp")] += 50;
            place.buildings[0].stock[good_at(&rules, "iron_tools")] = 20;
        }
        tests::prepare_test_people(place);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        let day = run_daily_economy(
            &rules,
            &mut state,
            Date {
                year: 768,
                month: 4,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        match (loads, upkeep) {
            (25, true) => {
                assert_eq!((day.produced[beams], day.produced[faggots]), (10, 25));
                assert_eq!(day.recipe_inputs_opened[hardwood], 25);
            }
            (25, false) => assert_eq!((day.produced[beams], day.produced[faggots]), (5, 12)),
            _ => assert_eq!((day.produced[beams], day.produced[faggots]), (0, 0)),
        }
    }
}

/// A fixture place with a wright's workshop of one level whose four wrights are three of the peasant pop (slot 0) and one of the labourer
/// pop (slot 2), with `loads` of hardwood in its stock.
fn workshop_place(rules: &Rules, loads: u64) -> (EconomyState, usize) {
    let mut state = shipped_production_fixture(rules);
    add_wright(rules, &mut state, 1, 3);
    let place = &mut state.places[0];
    // The workshop stands alone in its place.
    let building = place.buildings.pop().unwrap();
    place.buildings = vec![building];
    for pop in &mut place.pops {
        let entry = pop.employment.pop().unwrap();
        pop.employment = vec![entry];
    }
    let workshop = 0;
    place.pops[2].workers += 1;
    let entry = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("wrights".to_owned(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    place.buildings[workshop].employment[2] = entry.clone();
    place.pops[2].employment[workshop] = entry;
    place.buildings[workshop].stock[good_at(rules, "hardwood")] = loads;
    place.buildings[workshop]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    // The wrights work for nothing, so that the profit of a level is that of its recipe.
    place.buildings[workshop].wage_offers = BTreeMap::from([("wrights".to_owned(), 0)]);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    (state, workshop)
}

/// A workshop's owners are the pops that work it, by their employed wrights (CK-495 section 4.3): wrights of two pops, 3 and 1, own it
/// in shares of 750 and 250 per mille.
#[test]
fn a_wright_workshop_is_owned_by_its_wrights_pops_in_the_shares_of_their_employed_wrights() {
    let rules = shipped();
    let (mut state, workshop) = workshop_place(&rules, 0);
    let place = &mut state.places[0];
    assert_eq!(
        resolve_owner_shares(place, workshop).unwrap(),
        [750, 0, 250]
    );
}

/// With hardwood priced above what its timber and chips fetch (2.5 loads cost more than a beam and its 2.5 faggots) the level's profit is
/// below nothing and it pauses; the owners saved at the pause stay its owners through a reload and when it resumes. A shop that merely
/// has no hardwood makes nothing and keeps working, at no profit.
#[test]
fn a_loss_pauses_the_workshop_and_keeps_its_owners_while_no_hardwood_does_not_pause_it() {
    let rules = shipped();
    let hardwood = good_at(&rules, "hardwood");
    // No hardwood: the level is not paused.
    let (mut state, workshop) = workshop_place(&rules, 0);
    switching::monthly_pause(
        &rules,
        &mut state.places[0],
        5,
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert!(!state.places[0].buildings[workshop].level_records[0].paused);
    assert!(state.places[0].buildings[workshop].paused_owners.is_empty());
    // Hardwood at a price above the output's value: paused, and the shares kept.
    let (mut state, workshop) = workshop_place(&rules, 750);
    state.places[0].prices_milli[hardwood] = 100_000;
    switching::monthly_pause(
        &rules,
        &mut state.places[0],
        5,
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    let building = &state.places[0].buildings[workshop];
    assert!(
        building.level_records[0].paused,
        "the level pauses at a loss"
    );
    assert_eq!(building.paused_owners, BTreeMap::from([(0, 750), (2, 250)]));
    assert_eq!(
        building
            .employment
            .iter()
            .map(|entry| entry.workers)
            .sum::<u64>(),
        0
    );
    // A reload keeps them.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(
        loaded.places[0].buildings[workshop].paused_owners,
        BTreeMap::from([(0, 750), (2, 250)])
    );
    validate_level_records(&rules, &loaded).unwrap();
    // The price falls and the level resumes, with its owners kept until a new hire.
    let place = &mut state.places[0];
    place.prices_milli[hardwood] = 10_000;
    switching::monthly_pause(&rules, place, 5, &FarmlandQuality::uniform(1000)).unwrap();
    let building = &state.places[0].buildings[workshop];
    assert!(
        !building.level_records[0].paused,
        "the level resumes when it pays"
    );
    assert_eq!(building.paused_owners, BTreeMap::from([(0, 750), (2, 250)]));
}

/// The workshop of `workshop_place` with nobody hired to it, as the opening leaves an authored workshop.
fn unstaffed_workshop(rules: &Rules) -> (EconomyState, usize) {
    let (mut state, workshop) = workshop_place(rules, 10);
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = pop.workers.saturating_sub(pop.employment[workshop].workers);
        pop.employment[workshop] = Employment::default();
    }
    place.buildings[workshop].employment = vec![Employment::default(); place.pops.len()];
    (state, workshop)
}

/// An authored workshop nobody was hired to at the opening saves an opening owner, the place's largest peasant pop (with no peasant pop,
/// its largest labourer pop; with neither it is abandoned). The opening owner is its sole owner while it has no wright, and survives a
/// save and reload; the first hire clears it for good, and the shares are those of the wrights' pops, 750 and 250 per mille.
#[test]
fn an_unstaffed_workshops_opening_owner_survives_a_reload_and_the_first_hire_clears_it() {
    let rules = shipped();
    let (mut state, workshop) = unstaffed_workshop(&rules);
    let place = &mut state.places[0];
    assign_opening_owners(&place.pops, &mut place.buildings);
    assert_eq!(
        place.buildings[workshop].opening_owner,
        Some(0),
        "the largest peasant pop"
    );
    assert!(!place.buildings[workshop].abandoned);
    assert_eq!(
        resolve_owner_shares(place, workshop).unwrap(),
        [1000, 0, 0],
        "its sole owner"
    );
    // A save and reload keep it.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded.places[0].buildings[workshop].opening_owner, Some(0));
    validate_level_records(&rules, &loaded).unwrap();
    // The first hires: three of the peasant pop and one of the labourer pop.
    let place = &mut state.places[0];
    assign_job(place, workshop, 0, "wrights", 3).unwrap();
    assign_job(place, workshop, 2, "wrights", 1).unwrap();
    let building = &place.buildings[workshop];
    assert_eq!(
        building.opening_owner, None,
        "the first hire clears it for good"
    );
    assert_eq!(
        resolve_owner_shares(place, workshop).unwrap(),
        [750, 0, 250]
    );
    // With no peasant pop the largest labourer pop; with neither the clergy; with nobody, the workshop is abandoned.
    let (mut state, workshop) = unstaffed_workshop(&rules);
    let place = &mut state.places[0];
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    assign_opening_owners(&place.pops, &mut place.buildings);
    assert_eq!(
        place.buildings[workshop].opening_owner,
        Some(2),
        "the largest labourer pop"
    );
    let (mut state, workshop) = unstaffed_workshop(&rules);
    let place = &mut state.places[0];
    for index in [0, 2] {
        place.pops[index].workers = 0;
        place.pops[index].dependents = 0;
    }
    assign_opening_owners(&place.pops, &mut place.buildings);
    assert_eq!(place.buildings[workshop].opening_owner, Some(1));
    let (mut state, workshop) = unstaffed_workshop(&rules);
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        (pop.workers, pop.dependents) = (0, 0);
    }
    assign_opening_owners(&place.pops, &mut place.buildings);
    assert_eq!(place.buildings[workshop].opening_owner, None);
    assert!(place.buildings[workshop].abandoned);
}

/// The opening owner whose pop reaches no people before any hire is cleared that day and the workshop becomes abandoned, with its stock
/// kept; a new pop later filling the same slot does not become its owner; the first hire clears the abandonment and the hired wrights'
/// pops own it.
#[test]
fn an_opening_owner_that_dies_out_leaves_the_workshop_abandoned_and_a_new_pop_does_not_revive_it() {
    let rules = shipped();
    let hardwood = good_at(&rules, "hardwood");
    let (mut state, workshop) = unstaffed_workshop(&rules);
    let place = &mut state.places[0];
    assign_opening_owners(&place.pops, &mut place.buildings);
    assert_eq!(place.buildings[workshop].opening_owner, Some(0));
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    assert_eq!(resolve_owner_shares(place, workshop).unwrap(), [0, 0, 0]);
    let building = &place.buildings[workshop];
    assert_eq!(
        building.opening_owner, None,
        "cleared the day its pop has no people"
    );
    assert!(building.abandoned);
    assert_eq!(building.stock[hardwood], 10, "its stock is kept");
    // A new pop fills slot 0 later: it is not the owner.
    place.pops[0].workers = 4;
    assert_eq!(resolve_owner_shares(place, workshop).unwrap(), [0, 0, 0]);
    assert_eq!(place.buildings[workshop].opening_owner, None);
    // The first hire clears the abandonment, and the hired wrights' pops own it.
    assign_job(place, workshop, 2, "wrights", 1).unwrap();
    let building = &place.buildings[workshop];
    assert!(!building.abandoned);
    assert_eq!(resolve_owner_shares(place, workshop).unwrap(), [0, 0, 1000]);
}

/// A stocked workshop nobody was hired to pauses at a loss on the recipe forecast (which restores full staffing on its copy), and keeps
/// its opening owner as its one ownership state through the pause (review 4 of CK-495): no retained owners beside it, so the save loads;
/// the opening owner survives a reload and the resume, and the first hire clears it for good as before.
#[test]
fn a_stocked_workshop_paused_before_its_first_hire_keeps_its_opening_owner_and_reloads() {
    let rules = shipped();
    let hardwood = good_at(&rules, "hardwood");
    let (mut state, workshop) = unstaffed_workshop(&rules);
    state.places[0].buildings[workshop].stock[hardwood] = 750;
    state.places[0].prices_milli[hardwood] = 100_000;
    let place = &mut state.places[0];
    assign_opening_owners(&place.pops, &mut place.buildings);
    switching::monthly_pause(
        &rules,
        &mut state.places[0],
        5,
        &FarmlandQuality::uniform(1000),
    )
    .unwrap();
    let place = &mut state.places[0];
    let building = &place.buildings[workshop];
    assert!(
        building.level_records[0].paused,
        "the level pauses at a loss before anyone is hired"
    );
    assert_eq!(building.opening_owner, Some(0));
    assert!(
        building.paused_owners.is_empty(),
        "one ownership state: the opening owner alone"
    );
    assert_eq!(resolve_owner_shares(place, workshop).unwrap(), [1000, 0, 0]);
    // The save loads through the loader's validator.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded.places[0].buildings[workshop].opening_owner, Some(0));
    assert!(
        loaded.places[0].buildings[workshop]
            .paused_owners
            .is_empty()
    );
    validate_level_records(&rules, &loaded).unwrap();
    // The price falls and the level resumes, still owned by the opening owner, and a reload of that loads too.
    let place = &mut state.places[0];
    place.prices_milli[hardwood] = 10_000;
    switching::monthly_pause(&rules, place, 5, &FarmlandQuality::uniform(1000)).unwrap();
    let building = &state.places[0].buildings[workshop];
    assert!(!building.level_records[0].paused, "it resumes when it pays");
    assert_eq!(building.opening_owner, Some(0));
    assert!(building.paused_owners.is_empty());
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    validate_level_records(&rules, &loaded).unwrap();
    // The first hire clears it for good: the wrights' pops own the shop.
    let place = &mut state.places[0];
    assign_job(place, workshop, 0, "wrights", 3).unwrap();
    assign_job(place, workshop, 2, "wrights", 1).unwrap();
    assert_eq!(place.buildings[workshop].opening_owner, None);
    assert_eq!(
        resolve_owner_shares(place, workshop).unwrap(),
        [750, 0, 250]
    );
}

/// CK-497 craft workshops retain the wright's ownership through a full pause and take an opening owner before hiring.
#[test]
fn stone_iron_workshops_use_working_paused_and_opening_owners() {
    let rules = shipped();
    for kind in [
        "masons_yard",
        "lime_kiln",
        "charcoal_pile",
        "bloomery",
        "smithy",
    ] {
        let (mut state, index) = workshop_place(&rules, 0);
        let place = &mut state.places[0];
        place.buildings[index].kind = kind.to_owned();
        assert_eq!(
            resolve_owner_shares(place, index).unwrap(),
            [750, 0, 250],
            "{kind}"
        );
        place.buildings[index].paused_owners = BTreeMap::from([(0, 750), (2, 250)]);
        for employment in &mut place.buildings[index].employment {
            *employment = Employment::default();
        }
        assert_eq!(
            resolve_owner_shares(place, index).unwrap(),
            [750, 0, 250],
            "paused {kind}"
        );
        place.buildings[index].paused_owners.clear();
        assign_opening_owners(&place.pops, &mut place.buildings);
        assert_eq!(
            place.buildings[index].opening_owner,
            Some(0),
            "opening {kind}"
        );
        assert_eq!(
            resolve_owner_shares(place, index).unwrap(),
            [1000, 0, 0],
            "opening {kind}"
        );
    }
}
