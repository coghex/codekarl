//! Morning herd products, slaughter, births, and post-payday herd counts.

use super::*;

#[test]
fn ck519_rules_refuse_shearing_with_any_other_recipe() {
    let mut rules = crate::fixtures::shipped();
    rules.validate("shipped").unwrap();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let shear = farm
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let other = farm
        .methods
        .iter()
        .find(|method| method.id == "milking")
        .unwrap()
        .recipes[0]
        .clone();
    farm.methods[shear].recipes.push(other);
    let error = rules.validate("fixture").unwrap_err();
    assert!(error.entry.contains("shearing"));
    assert!(error.problem.contains("shearing"));

    let mut two_shear = crate::fixtures::shipped();
    let method = two_shear
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == "shearing")
        .unwrap();
    method.recipes.push(method.recipes[0].clone());
    assert!(
        two_shear
            .validate("fixture")
            .unwrap_err()
            .entry
            .contains("shearing")
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_morning_stage_commits_and_records_slaughter() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let cattle_good = crate::fixtures::good(&rules, "cattle");
    let beef = crate::fixtures::good(&rules, "beef");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].culture = "connachta".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 1;
    building.recipe_state.culture = Some("connachta".into());
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[cattle_good] = 1;
    prices[beef] = 1000;
    let mut morning = plan_place_morning(
        &rules,
        &place,
        &crate::contracts::ContractBook::default(),
        &prices,
        4,
        &today,
    )
    .unwrap();
    assert_eq!(
        morning[farm]
            .herd_preview
            .as_ref()
            .unwrap()
            .recipe_state
            .culture
            .as_deref(),
        Some("connachta")
    );
    assert_eq!(morning[farm].slaughtered[cattle], 1);
    let rates = crate::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let ledger = morning[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &[1000],
            &[crate::fractions::Fraction::integer(1)],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(ledger.herds_before[cattle], 1);
    assert_eq!(ledger.herd_slaughter[cattle], 1);
    assert_eq!(ledger.herds_after[cattle], 0);
    assert_eq!(ledger.produced[beef], 220);
    assert_eq!(place.buildings[farm].herds[cattle], 0);
    place.buildings[farm].recipe_state.work_in_hand.insert(
        "butchering".into(),
        crate::WorkInHand {
            species: "cattle".into(),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("beef".into(), 110_000)]),
            ..Default::default()
        },
    );
    place.buildings[farm].level_records[0].paused = true;
    let mut paused = plan_place_morning(
        &rules,
        &place,
        &crate::contracts::ContractBook::default(),
        &prices,
        4,
        &BTreeMap::new(),
    )
    .unwrap();
    let ledger = paused[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &[1000],
            &[crate::fractions::Fraction::integer(1)],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(ledger.herd_slaughter[cattle], 0);
    assert_eq!(
        place.buildings[farm].recipe_state.spoiled_milli["beef"],
        110_000
    );
    assert!(
        !place.buildings[farm]
            .recipe_state
            .work_in_hand
            .contains_key("butchering")
    );
}

#[test]
fn ck887_stores_feed_what_the_pasture_does_not_and_never_what_work_has_bound() {
    use crate::grazing::tests::{place_with, species};
    use ck_sim::{Canonical, Reader};
    let (rules, mut place) = place_with(
        &[("cattle_herding", "pasture")],
        &[("cattle", 25), ("pigs", 0)],
    );
    let cattle = species(&rules, "cattle");
    let [straw, hay] = ["straw", "hay"].map(|id| crate::fixtures::good(&rules, id));
    place.buildings[0].stock[straw] = 20;
    place.buildings[0].stock[hay] = 20;
    let date = crate::fixtures::noon(768, 7, 2);
    // The pasture feeds ten of the twenty-five.
    let places = std::slice::from_ref(&place);
    let part = [(&*place.id, "pasture", 400)];
    let access = crate::grazing::GrazingAccess::new(&rules, places, part).unwrap();
    let book = crate::contracts::ContractBook::default();
    let prices = place.prices_milli.clone();
    let day = |bound: [u64; 2]| {
        let mut place = place.clone();
        let today = BTreeMap::new();
        let plans = plan_place_morning(&rules, &place, &book, &prices, 7, &today);
        let mut plans = plans.unwrap();
        let mut reserved = vec![vec![0; rules.goods.len()]];
        [reserved[0][straw], reserved[0][hay]] = bound;
        let mut feed = |place: &mut crate::PlaceState| {
            let grass = crate::grazing::allot(&rules, place, date, &access).unwrap();
            let day = (date, &prices[..]);
            feed_place(&rules, place, &mut plans, grass, day, &book, &reserved)
        };
        let opened = feed(&mut place).unwrap().opened;
        (opened, place)
    };
    // Half a day's need is 12.5 days of straw, 156.25 kg, and 2.5 days of hay are 15.625 kg.
    let (opened, mut fed) = day([0, 0]);
    assert_eq!((opened[straw], opened[hay]), (7, 1));
    let condition = fed.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!((condition.fed_pm, condition.stored_pm), (1000, 600));
    assert_eq!(fed.buildings[0].stock[straw], 13);
    // Whoever asks again that day finds nobody hungry, after a reload too. Whose straw it was is known until the noon is over.
    assert!(!fed.buildings[0].recipe_state.fed_units.is_empty());
    crate::stored_feed::forget(&mut fed);
    let state = crate::fixtures::world(vec![fed]);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let loaded = crate::EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    let fed = &loaded.places[0];
    assert_eq!(fed.buildings, state.places[0].buildings);
    let open = fed.buildings[0].recipe_state.open_feed.values();
    let open = open.flat_map(crate::stored_feed::OpenFeed::grams);
    let goods = open.map(|(good, _)| good);
    assert_eq!(goods.collect::<std::collections::BTreeSet<_>>().len(), 2);
    let again = crate::grazing::allot(&rules, fed, date, &access).unwrap();
    assert!(again.eaters(fed).is_empty());
    // The farm keeps its last straw for its roof. The work leaves one truss of hay, which is 25,000 units of 6,250 a day.
    let (opened, fed) = day([19, 19]);
    assert_eq!((opened[straw], opened[hay]), (0, 1));
    let condition = fed.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!((condition.fed_pm, condition.stored_pm), (560, 160));
    let (opened, fed) = day([20, 20]);
    assert_eq!((opened[straw], opened[hay]), (0, 0));
    let condition = fed.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!((condition.fed_pm, condition.stored_pm), (400, 0));
}
