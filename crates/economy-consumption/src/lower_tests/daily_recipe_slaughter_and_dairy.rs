//! Tests for daily slaughter allocation, carcass carry, and herd milk accrual.

use ck_economy::fractions::Fraction;
use ck_economy_production::daily_recipe::{CuttingSpeeds, plan_morning, recipe_credit_rates};
use ck_economy_production::internal::consumption::daily_recipe::allocate_shared_morning;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Both ranked herd cases and the reload share one authored mixed method."
)]
fn ck519_shared_morning_ranks_slaughter_milk_and_stock_work() {
    use ck_sim::Canonical;
    let mut rules = ck_economy::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let butcher = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butchering")
        .unwrap();
    let milker = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let butter = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let slaughter = rules.buildings[kind].methods[butcher]
        .recipes
        .iter()
        .find(|recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(id) if id == "cattle"))
        .unwrap()
        .clone();
    let milk = rules.buildings[kind].methods[milker]
        .recipes
        .iter()
        .find(|recipe| matches!(&recipe.input, crate::RecipeInput::Milk(id) if id == "cattle"))
        .unwrap()
        .clone();
    let mut stock = rules.buildings[kind].methods[butter].recipes[0].clone();
    stock.input = crate::RecipeInput::Good("oats".into());
    stock.input_units = 1;
    stock.input_denominator = 1;
    stock.extra_inputs.clear();
    stock.physical_byproducts.clear();
    stock.work_milli = 200;
    rules.buildings[kind].methods[butcher].recipes = vec![slaughter, milk, stock];
    let definition = &rules.buildings[kind];
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let cattle_good = ck_economy::fixtures::good(&rules, "cattle");
    let beef = ck_economy::fixtures::good(&rules, "beef");
    let cow_milk = ck_economy::fixtures::good(&rules, "cow_milk");
    let butter_good = ck_economy::fixtures::good(&rules, "butter");
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[cattle_good] = 1;
    prices[beef] = 1000;
    prices[cow_milk] = 10;
    prices[butter_good] = 1;
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels[butcher] = 1;
    ck_economy::fixtures::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.recipe_state.culture = Some("connachta".into());
    let mut limits = vec![None; rules.herd_species.len()];
    limits[cattle] = Some(50);
    let floor = ck_economy::internal::herd_standard_level(&rules, 50);
    building.herds[cattle] = floor + 1;
    let mut work = vec![Vec::new(); definition.methods.len()];
    work[butcher].push((building.level_records[0].number, Fraction::integer(1)));
    let estate =
        vec![ck_economy_production::daily_production::HoldSplit::default(); rules.goods.len()];
    let locks = ck_economy::contracts::PlaceEstateLocks::default();
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    let allocate = |b: &crate::BuildingState| {
        allocate_shared_morning(
            &rules,
            definition,
            b,
            farm,
            &prices,
            date,
            &estate,
            &locks,
            &limits,
            &work,
            None,
            &CuttingSpeeds::new(),
        )
        .unwrap()
    };
    let starting = building.clone();
    let first = allocate(&starting);
    assert_eq!(first.slaughtered[cattle], 1);
    assert_eq!(
        first.herd_nominal[&work[butcher][0].0]["beef"],
        Fraction::integer(110_000)
    );
    assert!(first.milk_nominal[butcher].is_empty());
    assert_eq!(first.remaining[butcher][0].1, Fraction::integer(0));
    let mut saved = ck_economy::fixtures::world(vec![place.clone()]);
    saved.places[0].buildings[farm] = first.preview.unwrap();
    let saved = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    let second = allocate(&saved.places[0].buildings[farm]);
    assert_eq!(second.slaughtered[cattle], 0);
    assert_eq!(
        second.herd_nominal[&work[butcher][0].0]["beef"],
        Fraction::integer(110_000)
    );
    assert!(
        !second
            .preview
            .unwrap()
            .recipe_state
            .work_in_hand
            .contains_key("butchering")
    );
    let mut dairy = starting;
    dairy.herds[cattle] = 10;
    let no_surplus = allocate(&dairy);
    assert_eq!(no_surplus.slaughtered[cattle], 0);
    assert_eq!(no_surplus.remaining[butcher][0].1, Fraction::ratio(1, 5));
    assert_eq!(
        no_surplus.milk_nominal[butcher][&work[butcher][0].0]["cow_milk"],
        Fraction::integer(40_000)
    );
    assert!(no_surplus.stock.recipes.is_empty());
    let mut noon = no_surplus.preview.as_ref().unwrap().clone();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    noon.stock[oats] = 1;
    let remaining = no_surplus
        .remaining
        .iter()
        .map(|levels| {
            levels
                .iter()
                .fold(Fraction::integer(0), |sum, (_, amount)| sum.add(amount))
        })
        .collect::<Vec<_>>();
    let after_purchase =
        plan_morning(&rules, definition, &noon, &prices, 4, &estate, &remaining).unwrap();
    assert_eq!(after_purchase.reservation.stock[oats], 1);
    assert_eq!(after_purchase.remaining_work[butcher], Fraction::integer(0));
    let mut live_place = place.clone();
    live_place.buildings[farm] = dairy.clone();
    let mut morning = crate::daily_stage::morning_planning::BuildingMorning {
        date: ck_economy::fixtures::noon(768, 4, 1),
        recipes: no_surplus.stock,
        level_work: no_surplus.remaining,
        reservation_splits: vec![
            ck_economy_production::daily_production::HoldSplit::default();
            rules.goods.len()
        ],
        estate: estate.clone(),
        stock_nominal: no_surplus.stock_nominal,
        herd_nominal: no_surplus.herd_nominal,
        milk_nominal: no_surplus.milk_nominal,
        milk_lots: no_surplus.milk_lots,
        herd_preview: no_surplus.preview,
        herds_settled: false,
        slaughtered: no_surplus.slaughtered,
        has_herd: true,
        workshop: None,
        butchers: None,
    };
    let rates = recipe_credit_rates(&rules, definition).unwrap();
    let morning_ledger = morning
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut live_place,
            farm,
            &prices,
            4,
            &[1000],
            &[Fraction::integer(1)],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(morning_ledger.produced[cow_milk], 40);
    assert!(
        ck_economy::daily_ledger::production_segment(
            ck_economy::daily_ledger::Phase::Raw,
            &morning_ledger
        )
        .is_some()
    );
    live_place.buildings[farm].stock[oats] = 1;
    let processing = morning
        .process_reserved(&rules, &mut live_place, farm, &prices, 4, &[1000], &rates)
        .unwrap();
    assert_eq!(processing.produced[butter_good], 1);
    assert_eq!(processing.recipe_inputs_opened[oats], 1);
    assert!(
        ck_economy::daily_ledger::production_segment(
            ck_economy::daily_ledger::Phase::Processing,
            &processing
        )
        .is_some()
    );
    let mut locked_herd = dairy;
    locked_herd.herds[cattle] = floor;
    let mut held = ck_economy::contracts::PlaceEstateLocks::default();
    held.set_herd_total(farm, u32::try_from(cattle).unwrap(), floor);
    let mut enough_work = work.clone();
    enough_work[butcher][0].1 = Fraction::integer(100);
    let locked = allocate_shared_morning(
        &rules,
        definition,
        &locked_herd,
        farm,
        &prices,
        date,
        &estate,
        &held,
        &limits,
        &enough_work,
        None,
        &CuttingSpeeds::new(),
    )
    .unwrap();
    assert_eq!(locked.slaughtered[cattle], 0);
    assert_eq!(
        locked.milk_nominal[butcher][&work[butcher][0].0]["cow_milk"],
        Fraction::integer(u128::from(floor) * 4000)
    );
    let mut shadow = place.clone();
    ck_economy::fixtures::own(&mut shadow, farm, 0, 1);
    shadow.pops[0].consumption.status = Some(ck_economy::status::Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "connachta".into(),
        components: Vec::new(),
        targets: [Some(Fraction::integer(u128::from(floor + 1))), None],
    });
    shadow.buildings[farm].herds[cattle] = floor + 2;
    let source = shadow.buildings[farm].clone();
    let protected = allocate_shared_morning(
        &rules,
        definition,
        &source,
        farm,
        &prices,
        date,
        &estate,
        &locks,
        &limits,
        &enough_work,
        Some(&mut shadow),
        &CuttingSpeeds::new(),
    )
    .unwrap();
    assert_eq!(
        protected.slaughtered[cattle], 1,
        "the second take must see the first"
    );
    assert_eq!(protected.preview.unwrap().herds[cattle], floor + 1);

    // The live estate keeps its half-share and its locked eleven heads while
    // two routine commitments each recompute the physical status reserve.
    let mut estate_rules = rules.clone();
    estate_rules.herd_standard_pm = 340; // the ordinary line is 17 of 50
    let estate_definition = &estate_rules.buildings[kind];
    let mut estate_place = ck_economy::fixtures::place(&estate_rules, 2);
    estate_place.pops[0].id = 1;
    estate_place.pops[1].id = 2;
    let estate_farm =
        ck_economy::fixtures::add_building(&estate_rules, &mut estate_place, "farm", 1);
    ck_economy::fixtures::own(&mut estate_place, estate_farm, 0, 1);
    ck_economy::fixtures::own(&mut estate_place, estate_farm, 1, 1);
    let estate_building = &mut estate_place.buildings[estate_farm];
    estate_building.method_levels[butcher] = 1;
    ck_economy::fixtures::sync_levels(&estate_rules, estate_building);
    estate_building.herds = vec![0; estate_rules.herd_species.len()];
    estate_building.herds[cattle] = 22;
    estate_building.recipe_state.culture = Some("connachta".into());
    estate_place.pops[0].consumption.status = Some(ck_economy::status::Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "connachta".into(),
        components: Vec::new(),
        targets: [Some(Fraction::integer(10)), None],
    });
    let mut book = ck_economy::contracts::ContractBook::default();
    book.capture_estate(&estate_place, 1).unwrap();
    estate_place.pops[1].workers = 0;
    estate_place.pops[1].dependents = 0;
    let held = ck_economy::contracts::PlaceEstateLocks::snapshot(&estate_place, &book).unwrap();
    let estate_source = estate_place.buildings[estate_farm].clone();
    let committed = allocate_shared_morning(
        &estate_rules,
        estate_definition,
        &estate_source,
        estate_farm,
        &prices,
        date,
        &estate,
        &held,
        &limits,
        &enough_work,
        Some(&mut estate_place),
        &CuttingSpeeds::new(),
    )
    .unwrap();
    assert_eq!(committed.slaughtered[cattle], 2);
    assert_eq!(committed.preview.unwrap().herds[cattle], 20);
}
