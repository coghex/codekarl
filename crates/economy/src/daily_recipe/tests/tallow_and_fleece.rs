//! Tests for the worth of a butchered animal and the fleece that comes off it (CK-724).

use super::*;

fn position(rules: &Rules, animal: &str) -> usize {
    rules
        .herd_species
        .iter()
        .position(|species| species.animal == animal)
        .unwrap()
}

fn base_prices(rules: &Rules) -> Vec<u64> {
    rules.goods.iter().map(|good| good.base_price).collect()
}

/// The shipped farm's index, its butchering method and the recipe for a sheep.
fn sheep_butchering(rules: &Rules) -> (usize, usize, usize) {
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    let recipe = rules.buildings[kind].methods[method]
        .recipes
        .iter()
        .position(|recipe| {
            matches!(&recipe.input, crate::RecipeInput::Butcher(animal) if animal == "sheep")
        })
        .unwrap();
    (kind, method, recipe)
}

/// A farm of one butchering level with a flock of `heads` sheep carrying `fleece`.
fn flock(rules: &Rules, heads: u64, fleece: u64) -> crate::BuildingState {
    let (_, method, _) = sheep_butchering(rules);
    let mut place = crate::fixtures::place(rules, 1);
    let farm = crate::swap_tests::add_building(rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    crate::tests::sync_levels(rules, building);
    let species = rules.herd_species.len();
    building.herds = vec![0; species];
    building.herds[position(rules, "sheep")] = heads;
    building.herd_birth_carries = vec![0; species];
    building.herd_death_carries = vec![0; species];
    building.herd_grazing_sums = vec![0; species];
    building.recipe_state.culture = Some("connachta".into());
    building.recipe_state.fleece.insert("sheep".into(), fleece);
    building.clone()
}

fn butcher_one(rules: &Rules, building: &mut crate::BuildingState) -> crate::WorkInHand {
    let (kind, method, recipe) = sheep_butchering(rules);
    let mut limits = vec![None; rules.herd_species.len()];
    limits[position(rules, "sheep")] = Some(50);
    let committed = commit_carcass(
        rules,
        &rules.buildings[kind],
        building,
        0,
        method,
        recipe,
        &limits,
        &crate::contracts::PlaceEstateLocks::default(),
        &base_prices(rules),
        4,
    )
    .unwrap();
    assert!(committed);
    building.recipe_state.work_in_hand["butchering"].clone()
}

#[test]
fn ck724_a_butchered_cow_and_sheep_are_worth_more_than_living_ones() {
    let rules = crate::fixtures::shipped();
    let price = |id: &str| rules.goods[crate::fixtures::good(&rules, id)].base_price;
    let mut found = 0;
    for recipe in rules
        .buildings
        .iter()
        .flat_map(|kind| &kind.methods)
        .flat_map(|method| &method.recipes)
    {
        let crate::RecipeInput::Butcher(animal) = &recipe.input else {
            continue;
        };
        if animal == "cattle" || animal == "sheep" {
            let worth: u64 = recipe
                .outputs_milli
                .iter()
                .map(|(good, amount)| amount * price(good))
                .sum();
            assert!(worth > price(animal) * 1000, "{animal}: {worth}");
            found += 1;
        }
    }
    assert_eq!(found, 8, "four kinds of building butcher cattle and sheep");
}

#[test]
fn ck724_a_just_shorn_sheep_gives_no_wool() {
    let rules = crate::fixtures::shipped();
    let mut building = flock(&rules, 100, 0);
    let carcass = butcher_one(&rules, &mut building);
    assert!(!carcass.outputs_milli.contains_key("wool"));
    assert!(carcass.output_fractions.is_empty());
    assert_eq!(building.recipe_state.fleece["sheep"], 0);
}

#[test]
fn ck724_half_a_year_on_a_sheep_gives_its_share_of_the_fleece() {
    let rules = crate::fixtures::shipped();
    let (kind, _, _) = sheep_butchering(&rules);
    let sheep = position(&rules, "sheep");
    let mut building = flock(&rules, 100, 600_000);
    let mut carcass = butcher_one(&rules, &mut building);
    assert_eq!(carcass.outputs_milli["wool"], 750);
    assert_eq!(building.herds[sheep], 99);
    assert_eq!(building.recipe_state.fleece["sheep"], 594_000);

    // Half the work pays half the wool; a carcass given up then loses only the other half, and no second share of fleece.
    let half = Fraction::ratio(u128::from(carcass.work_milli), 2000);
    let (_, made) = spend_in_hand(&mut carcass, &half).unwrap();
    assert_eq!(rational(&made["wool"]), ExactRatio::from(375));
    assert_eq!(carcass.outputs_milli["wool"], 375);
    building
        .recipe_state
        .work_in_hand
        .insert("butchering".into(), carcass);
    spoil_in_hand(&mut building.recipe_state, "butchering").unwrap();
    assert_eq!(building.recipe_state.spoiled_milli["wool"], 375);
    assert_eq!(building.recipe_state.fleece["sheep"], 594_000);

    // The next sheep takes the same share, and a share that is no whole number of thousandths keeps its fraction.
    assert_eq!(
        butcher_one(&rules, &mut building).outputs_milli["wool"],
        750
    );
    assert_eq!(building.recipe_state.fleece["sheep"], 588_000);
    let mut uneven = flock(&rules, 100, 600_100);
    let carcass = butcher_one(&rules, &mut uneven);
    assert_eq!(carcass.outputs_milli["wool"], 750);
    let eighth = &carcass.output_fractions["wool"];
    assert_eq!(
        (eighth.numerator.as_slice(), eighth.denominator.as_slice()),
        ([1].as_slice(), [8].as_slice())
    );

    // A building with no shearing recipe for the animal gives none.
    let mut unshorn = rules.clone();
    for method in &mut unshorn.buildings[kind].methods {
        method
            .recipes
            .retain(|recipe| !matches!(recipe.input, crate::RecipeInput::Shear(_)));
    }
    let mut building = flock(&rules, 100, 600_000);
    let carcass = butcher_one(&unshorn, &mut building);
    assert!(!carcass.outputs_milli.contains_key("wool"));
    assert_eq!(building.recipe_state.fleece["sheep"], 594_000);
}

#[test]
fn ck724_a_forecast_counts_the_wool_and_its_money() {
    let shipped = crate::fixtures::shipped();
    let (kind, method, recipe) = sheep_butchering(&shipped);
    // A recipe that takes any fuel sends the whole method through the batch forecast; the farm has no fuel, so it makes nothing.
    let mut batch = shipped.clone();
    let mut burner = batch.buildings[kind].methods[method].recipes[recipe].clone();
    burner.input = crate::RecipeInput::Class("fuel".into());
    burner.outputs_milli = BTreeMap::from([("honey".into(), 1000)]);
    batch.buildings[kind].methods[method].recipes.push(burner);
    for rules in [&shipped, &batch] {
        let prices = base_prices(rules);
        let wool_price = prices[crate::fixtures::good(rules, "wool")];
        let forecast = |building: &crate::BuildingState| {
            crate::recipe::monthly_recipe_projection(
                rules,
                &rules.buildings[kind],
                building,
                4,
                30,
                &prices,
                None,
            )
            .unwrap()
        };
        let wool = |projection: &crate::recipe::MonthlyRecipeProjection| {
            projection.nominal[0]
                .get("wool")
                .cloned()
                .unwrap_or(ExactRatio::ZERO)
        };
        let shorn = forecast(&flock(rules, 100, 0));
        let woolly = forecast(&flock(rules, 100, 600_000));
        let taken = 600_000 - woolly.projected.recipe_state.fleece["sheep"];
        assert!(taken > 0);
        assert_eq!(wool(&shorn), ExactRatio::ZERO);
        assert_eq!(
            wool(&woolly),
            ExactRatio::from_unsigned(u128::from(taken) * 1500, 12_000 * 1000)
        );
        assert_eq!(woolly.nominal[0]["mutton"], shorn.nominal[0]["mutton"]);
        assert_eq!(
            &woolly.values[0] - &shorn.values[0],
            wool(&woolly) * ExactRatio::from(wool_price)
        );

        // A carcass already begun, with work for longer than the month, is worked on without a second share.
        let mut begun = flock(rules, 100, 600_000);
        begun.recipe_state.work_in_hand.insert(
            "butchering".into(),
            crate::WorkInHand {
                species: "sheep".into(),
                work_milli: 120_000,
                outputs_milli: BTreeMap::from([("wool".into(), 750)]),
                ..Default::default()
            },
        );
        let begun = forecast(&begun);
        assert_eq!(begun.projected.recipe_state.fleece["sheep"], 600_000);
        assert_eq!(wool(&begun), ExactRatio::from_unsigned(375, 1000));
        assert_eq!(begun.values[0], wool(&begun) * ExactRatio::from(wool_price));

        // A forecast that butchers from a surplus it is given takes no fleece and gives no wool.
        let mut building = flock(rules, 100, 600_000);
        let definition = &rules.buildings[kind];
        let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
        let staffed = pools
            .iter()
            .map(|pool| ExactRatio::from(pool.places))
            .collect::<Vec<_>>();
        let sheep = position(rules, "sheep");
        let mut surplus = vec![0; rules.herd_species.len()];
        surplus[sheep] = 5;
        let mut slaughter = vec![0; rules.herd_species.len()];
        let mut nominal = vec![BTreeMap::new(); building.level_records.len()];
        crate::recipe::settle_all_exact_with_nominal(
            rules,
            definition,
            &mut building,
            &pools,
            &staffed,
            1,
            30,
            1000,
            4,
            &prices,
            &mut vec![0; rules.goods.len()],
            &mut vec![0; rules.goods.len()],
            &mut slaughter,
            &mut vec![ExactRatio::ZERO; rules.herd_species.len()],
            &vec![Some(0); rules.herd_species.len()],
            None,
            Some(&mut surplus),
            None,
            Some(&mut nominal),
            None,
            None,
        )
        .unwrap();
        assert_eq!(slaughter[sheep], 5);
        assert!(nominal.iter().any(|made| made.contains_key("mutton")));
        assert!(nominal.iter().all(|made| !made.contains_key("wool")));
        assert_eq!(building.recipe_state.fleece["sheep"], 600_000);
    }
}

#[test]
fn a_forecast_cuts_the_same_with_and_without_the_account_of_the_cuts() {
    let rules = crate::fixtures::shipped();
    let (kind, _, _) = sheep_butchering(&rules);
    let definition = &rules.buildings[kind];
    let sheep = position(&rules, "sheep");
    let prices = base_prices(&rules);
    let mut left_over = 0;
    for (animals, days) in [(0, 30), (1, 30), (7, 28), (400, 31), (5_000, 30)] {
        let mut results = Vec::new();
        for with_account in [false, true] {
            let mut building = flock(&rules, 100, 600_000);
            let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
            let staffed: Vec<_> = pools
                .iter()
                .map(|pool| ExactRatio::from(pool.places))
                .collect();
            let goods = rules.goods.len();
            let species = rules.herd_species.len();
            let mut surplus = vec![0; species];
            surplus[sheep] = animals;
            let (mut output, mut opened) = (vec![0; goods], vec![0; goods]);
            let mut slaughter = vec![0; species];
            let mut milk = vec![ExactRatio::ZERO; goods];
            let mut consumed = milk.clone();
            let mut cuts = vec![BTreeMap::new(); building.level_records.len()];
            // Two months, so that the second begins with the carcass in hand.
            for month in [4, 5] {
                crate::recipe::settle_all_exact_with_nominal(
                    &rules,
                    definition,
                    &mut building,
                    &pools,
                    &staffed,
                    1,
                    days,
                    1000,
                    month,
                    &prices,
                    &mut output,
                    &mut opened,
                    &mut slaughter,
                    &mut vec![ExactRatio::ZERO; species],
                    &vec![Some(0); species],
                    None,
                    Some(&mut surplus),
                    Some(crate::recipe::MilkMade {
                        made: &mut milk,
                        alone: false,
                    }),
                    None,
                    Some(&mut consumed),
                    with_account.then_some(crate::recipe::Cutting {
                        speeds: None,
                        made: &mut cuts,
                        salting: None,
                    }),
                )
                .unwrap();
            }
            assert_eq!(cuts[0].is_empty(), !with_account || animals == 0);
            left_over += u64::from(surplus[sheep] > 0);
            results.push((building, output, opened, slaughter, surplus, milk, consumed));
        }
        assert!(results[0] == results[1], "{animals} animals");
        assert_eq!(results[0].3[sheep] > 0, animals > 0);
    }
    // The last flock is more than the butchers can cut.
    assert!(left_over >= 2);
}
