//! The look ahead at a boiler of bones (CK-809): it burns no more than what its building can spare on the day of the look.

use super::*;
use crate::fuel::after_homes;

const YEAR: u16 = 768;

fn named(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|good| good.id == id).unwrap()
}

/// A farm with a level of each of `methods`, bone for years and `wood` loads, whose owners are warm.
pub(super) fn farm(methods: &[&str], wood: u64) -> (Rules, PlaceState) {
    let rules = crate::tests::bone_boiling::rules_without_farm_upkeep();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    let kind = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    // Room for a level of mixed farming and one beside it.
    building.units = 6;
    for id in methods {
        let method = kind.methods.iter().position(|method| method.id == *id);
        building.method_levels[method.unwrap()] = 1;
    }
    crate::tests::sync_levels(&rules, building);
    building.stock.fill(0);
    building.herds = vec![0; rules.herd_species.len()];
    building.herd_birth_carries = vec![0; rules.herd_species.len()];
    building.herd_death_carries = vec![0; rules.herd_species.len()];
    building.herd_grazing_sums = vec![0; rules.herd_species.len()];
    building.stock[named(&rules, "bone")] = 1_000_000;
    building.stock[named(&rules, "hardwood")] = wood;
    // Without tools a level is reckoned at half its work.
    building.stock[named(&rules, "iron_tools")] = 1000;
    crate::tests::prepare_test_people(&mut place);
    place.pops[0].consumption.comfort_milli = 0;
    place.pops[0].consumption.hearth_milli = 1_000_000_000;
    (rules, place)
}

/// The tallow of twelve months, in units, on the answer that `place` gives today.
fn a_year(rules: &Rules, place: &PlaceState) -> Fraction {
    let prices = &place.prices_milli;
    let asked = after_homes::asked(rules, place, 0, YEAR, prices).unwrap();
    let building = asked.as_ref().unwrap_or(&place.buildings[0]);
    let kind = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let context = LookUpkeep {
        place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &vec![0; rules.goods.len()],
        spare: &[],
        salting: None,
    };
    let run = || {
        current_joint_projection(rules, building, kind, YEAR, 9, prices, &context)
            .unwrap()
            .output[named(rules, "tallow")]
        .clone()
    };
    // A second run starts from the same allowance.
    let made = run();
    assert_eq!(made, run());
    made
}

#[test]
fn ck809_one_free_load_fires_no_more_than_its_batches_in_a_year() {
    let (rules, place) = farm(&["bone_boiling"], 1);
    let made = a_year(&rules, &place);
    // 1,000 thousandths of heat at 272 a batch: 3.68 pounds, whatever the bones.
    assert!(made.cmp(&Fraction::integer(3)).is_gt());
    assert!(made.cmp(&Fraction::ratio(1000, 272)).is_le());
}

#[test]
fn ck809_brushwood_still_to_come_lights_no_boiler() {
    let (rules, place) = farm(&["mixed_farming", "bone_boiling"], 0);
    assert_eq!(a_year(&rules, &place), Fraction::integer(0));
    let (rules, place) = farm(&["mixed_farming", "bone_boiling"], 1);
    assert!(
        a_year(&rules, &place)
            .cmp(&Fraction::ratio(1000, 272))
            .is_le()
    );
}

#[test]
fn ck809_a_cold_owner_stops_the_boiler_for_the_whole_look() {
    let (rules, mut place) = farm(&["bone_boiling"], 500);
    assert!(a_year(&rules, &place).cmp(&Fraction::integer(100)).is_gt());
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 0;
    assert_eq!(a_year(&rules, &place), Fraction::integer(0));
}

/// The best that a look says of boilers in place of the farm's own work, nothing when it weighs none, and whether it takes one.
pub(super) fn a_first_boiler(rules: &Rules, place: &PlaceState) -> (Fraction, bool) {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    let boiler = methods.position(|method| method.id == "bone_boiling");
    let orders = BTreeMap::from([("tallow".to_owned(), 1_000_000)]);
    let land = LandCounts::default();
    let prices = &place.prices_milli;
    let look = test_look_in_year(rules, place, &land, 0, 9, Some(YEAR), prices, &orders).unwrap();
    let rows = || look.moves.iter().filter(|row| Some(row.method) == boiler);
    let mut best = Fraction::integer(0);
    for row in rows() {
        if row.switching.cmp(&best).is_gt() {
            best = row.switching.clone();
        }
    }
    let taken = look.answer.map(|index| look.moves[index].method);
    (best, taken == boiler)
}

#[test]
fn ck809_a_first_boiler_needs_fuel_that_is_free_today_and_warm_owners() {
    let levels = ["mixed_farming"];
    let (rules, none) = farm(&levels, 0);
    let (without, taken) = a_first_boiler(&rules, &none);
    assert!(!taken);
    let (rules, mut place) = farm(&levels, 100_000);
    let (with, _) = a_first_boiler(&rules, &place);
    assert!(with.cmp(&without).is_gt());
    // The same wood under a cold home is as good as none.
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 0;
    let (cold, taken) = a_first_boiler(&rules, &place);
    assert!(!taken);
    assert_eq!(cold, without);
}

#[test]
fn ck809_the_boilers_job_is_ranked_by_todays_spare_fuel() {
    let (rules, mut place) = farm(&["bone_boiling"], 500);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let month = |place: &PlaceState| {
        let prices = &place.prices_milli;
        let mut building = place.buildings[0].clone();
        let spare = after_homes::weighed(&rules, place, 0, YEAR, prices).unwrap();
        after_homes::set_weighed(&mut building, spare);
        crate::recipe::monthly_recipe_values(&rules, kind.unwrap(), &building, 9, 30, prices)
            .unwrap()
            .remove(0)
    };
    assert!(month(&place) > ExactRatio::ZERO);
    place.pops[0].consumption.hearth_milli = 0;
    place.pops[0].stock.fill(0);
    assert_eq!(month(&place), ExactRatio::ZERO);
}

#[test]
fn ck809_a_refused_boiler_is_not_even_weighed() {
    let (rules, mut place) = farm(&["mixed_farming"], 100_000);
    assert!(
        a_first_boiler(&rules, &place)
            .0
            .cmp(&Fraction::integer(0))
            .is_gt()
    );
    place.buildings[0].recipe_state.look_fuel = crate::fuel::LookFuel::Refused;
    assert_eq!(
        a_first_boiler(&rules, &place),
        (Fraction::integer(0), false)
    );
}

/// A year of the farm's work on today's answer.
fn projected(rules: &Rules, place: &PlaceState) -> JointProjection {
    let prices = &place.prices_milli;
    let asked = after_homes::asked(rules, place, 0, YEAR, prices).unwrap();
    let building = asked.as_ref().unwrap_or(&place.buildings[0]);
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let context = LookUpkeep {
        place,
        quality: &crate::FarmlandQuality::uniform(1000),
        reserved: &vec![0; rules.goods.len()],
        spare: &[],
        salting: None,
    };
    current_joint_projection(rules, building, kind.unwrap(), YEAR, 9, prices, &context).unwrap()
}

#[test]
fn ck809_a_look_pays_for_the_wood_burnt_and_not_for_the_load_opened() {
    let (rules, mut whole) = farm(&["bone_boiling"], 1);
    // One batch and no more: twenty pounds of bone.
    whole.buildings[0].stock[named(&rules, "bone")] = 20;
    let mut open = whole.clone();
    open.buildings[0].stock[named(&rules, "hardwood")] = 0;
    open.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("hardwood".to_owned(), 1000);
    let price = |place: &PlaceState, id: &str| u128::from(place.prices_milli[named(&rules, id)]);
    let mut bare = whole.clone();
    bare.buildings[0].stock[named(&rules, "bone")] = 0;
    let upkeep = projected(&rules, &bare).debit;
    for place in [&whole, &open] {
        let year = projected(&rules, place);
        assert_eq!(year.output[named(&rules, "tallow")], Fraction::integer(1));
        let bone = Fraction::integer(20 * price(place, "bone"));
        let wood = Fraction::ratio(272 * price(place, "hardwood"), 1000);
        assert_eq!(year.debit.saturating_sub(&upkeep), bone.add(&wood));
        assert_eq!(year.burnt_heat, Fraction::ratio(272, 1000));
        // The load that it opens is not among the goods that the building uses, for its heat is counted already.
        assert_eq!(year.used[named(&rules, "hardwood")], 0);
    }
    // Dear wood turns the batch into a loss, opened before or not.
    let gain = |place: &PlaceState| {
        let year = projected(&rules, place);
        let made = Fraction::integer(price(place, "tallow"));
        SignedFraction::difference(&made, &year.debit.saturating_sub(&upkeep)).positive()
    };
    assert!(gain(&whole) && gain(&open));
    for place in [&mut whole, &mut open] {
        place.prices_milli[named(&rules, "hardwood")] *= 5;
    }
    assert!(!gain(&whole) && !gain(&open));
}

#[test]
fn ck809_the_places_heat_want_counts_what_a_boiler_burns() {
    let (rules, place) = farm(&["bone_boiling"], 1);
    let mut cold = place.clone();
    cold.buildings[0].recipe_state.look_fuel = crate::fuel::LookFuel::Refused;
    let burnt = |place: &PlaceState| {
        let quality = crate::FarmlandQuality::uniform(1000);
        let jobs = BTreeMap::new();
        let base = wanted_base(
            &rules,
            place,
            &jobs,
            9,
            &quality,
            YEAR,
            &place.prices_milli,
            None,
        )
        .unwrap();
        // The boiler wants no fuel as work, only what it burns counts.
        assert_eq!(base.work_by_building[0].heat, Fraction::integer(0));
        // Its own look takes it off, any other building's look counts it.
        assert_eq!(base.burnt_elsewhere(0), Fraction::integer(0));
        base.burnt_elsewhere(1)
    };
    assert_eq!(burnt(&cold), Fraction::integer(0));
    assert!(burnt(&place).cmp(&Fraction::ratio(9, 10)).is_gt());
    assert!(burnt(&place).cmp(&Fraction::integer(1)).is_le());
}

#[test]
fn ck809_heat_burnt_is_wanted_only_when_the_others_supply_runs_out() {
    let (rules, place) = farm(&["bone_boiling"], 0);
    let base = |offered: u128| {
        let quality = crate::FarmlandQuality::uniform(1000);
        let jobs = BTreeMap::new();
        let prices = &place.prices_milli;
        let mut base = wanted_base(&rules, &place, &jobs, 9, &quality, YEAR, prices, None).unwrap();
        // The homes' heat is all this place wants, and others offer so much more or less.
        let homes = wanted_without(&rules, &base, 0, &base.produced.clone()).heat;
        base.produced.fill(Fraction::integer(0));
        let wood = named(&rules, "hardwood");
        let one = rules.goods[wood].category_supplied("fuel", 1);
        base.produced[wood] = homes.mul(&Fraction::ratio(offered, one));
        (base, homes)
    };
    let none = vec![Fraction::integer(0); rules.goods.len()];
    let burn = Fraction::ratio(272, 1000);
    // Twice what the homes want: a fire more makes no want.
    let (twice, homes) = base(2000);
    let want = wanted_without(&rules, &twice, 0, &none);
    assert_eq!(want.heat, Fraction::integer(0));
    assert_eq!(want.heat_over, homes);
    assert_eq!(want.burning(&burn).heat, Fraction::integer(0));
    // Burnt in two steps or in one, the part beyond the surplus is wanted.
    let past = homes.add(&burn);
    assert_eq!(want.burning(&past).heat, burn);
    assert_eq!(want.burning(&homes).burning(&burn).heat, burn);
    // With the homes short, all of it is.
    let (half, homes) = base(500);
    let want = wanted_without(&rules, &half, 0, &none);
    let short = homes.mul(&Fraction::ratio(1, 2));
    assert_eq!(want.heat, short);
    assert_eq!(want.burning(&burn).heat, short.add(&burn));
}

#[test]
fn ck809_one_who_comes_back_is_offered_the_boiler_by_its_spare_fuel() {
    let (mut rules, place) = farm(&["beekeeping", "bone_boiling"], 1000);
    // The boiler gets a job of its own, and tallow so dear that its work earns the most.
    let mut kinds = rules.buildings.iter_mut();
    let kind = kinds.find(|kind| kind.id == "farm").unwrap();
    let mut methods = kind.methods.iter_mut();
    let boiler = methods.find(|method| method.id == "bone_boiling").unwrap();
    boiler.jobs[0].id = "boiler".into();
    boiler.producer = Some("boiler".into());
    // The owner works with the bees already, and there is room for one more.
    let mut methods = kind.methods.iter_mut();
    let bees = methods.find(|method| method.id == "beekeeping").unwrap();
    bees.jobs[0].places = 2;
    let tallow = named(&rules, "tallow");
    let job_taken = |hearth: u64| {
        let mut place = place.clone();
        place.prices_milli[tallow] *= 1000;
        let offers = &mut place.buildings[0].wage_offers;
        offers.extend(["boiler", "peasant_labour"].map(|job| (job.to_owned(), 0)));
        place.pops[0].consumption.hearth_milli = hearth;
        place.pops[0].stock.fill(0);
        let row = crate::away::AwayRow {
            building: Some(0),
            job: Some("peasant_labour".into()),
            sex: crate::population::Sex::Man,
            count: 1,
            flagged: 1,
            disease: BTreeMap::new(),
            conditions: BTreeMap::new(),
            plague: [1, 0, 0, 0],
        };
        let noon = Date {
            year: YEAR,
            month: 3,
            day: 5,
            hour: 12,
        };
        let now = ck_sim::GameTime::from_date(noon).unwrap().hours();
        let quality = crate::FarmlandQuality::uniform(1000);
        offer_flagged_returns(&rules, &mut place, 0, &[row], 3, &quality, now).unwrap();
        assert!(place.buildings[0].recipe_state.spare_fuel.is_none());
        let jobs = &place.buildings[0].employment[0].sex_jobs;
        jobs.keys().cloned().collect::<Vec<_>>()
    };
    assert_eq!(job_taken(1_000_000_000), ["boiler", "peasant_labour"]);
    // A cold home's boiler stands still, so other work comes first.
    assert_eq!(job_taken(0), ["peasant_labour"]);
}

fn soap_look_farm(
    rules: &Rules,
    methods: &[&str],
    wood: u64,
    free_tallow: u64,
    light_held: u64,
) -> PlaceState {
    let (_, mut place) = farm(methods, wood);
    place.pops[0].kind = "clergy".into();
    place.pops[0].stock[named(rules, "tallow")] = light_held;
    let building = &mut place.buildings[0];
    building.stock[named(rules, "bone")] = 0;
    building.stock[named(rules, "tallow")] = free_tallow;
    place
}

fn proj_soap_asked(rules: &Rules, place: &PlaceState) -> JointProjection {
    let quality_1000 = crate::FarmlandQuality::uniform(1000);
    let zero_reserved = vec![0; rules.goods.len()];
    let asked = after_homes::asked(rules, place, 0, YEAR, &place.prices_milli).unwrap();
    let building = asked.as_ref().unwrap_or(&place.buildings[0]);
    let kind = rules.buildings.iter().find(|k| k.id == "farm").unwrap();
    let ctx = LookUpkeep {
        place,
        quality: &quality_1000,
        reserved: &zero_reserved,
        spare: &[],
        salting: None,
    };
    current_joint_projection(rules, building, kind, YEAR, 9, &place.prices_milli, &ctx).unwrap()
}

fn proj_soap_building(rules: &Rules, place: &PlaceState) -> JointProjection {
    let quality_1000 = crate::FarmlandQuality::uniform(1000);
    let zero_reserved = vec![0; rules.goods.len()];
    let kind = rules.buildings.iter().find(|k| k.id == "farm").unwrap();
    let ctx = LookUpkeep {
        place,
        quality: &quality_1000,
        reserved: &zero_reserved,
        spare: &[],
        salting: None,
    };
    current_joint_projection(
        rules,
        &place.buildings[0],
        kind,
        YEAR,
        9,
        &place.prices_milli,
        &ctx,
    )
    .unwrap()
}

#[test]
fn ck820_soap_looks_snapshot_zero_tallow_want_and_zero_heat_credit() {
    let rules = crate::tests::bone_boiling::rules_without_farm_upkeep();
    let tallow = named(&rules, "tallow");
    let soap = named(&rules, "soap");

    let none_wood = soap_look_farm(&rules, &["mixed_farming", "bone_boiling"], 0, 50, 500);
    assert_eq!(
        proj_soap_asked(&rules, &none_wood).output[soap],
        Fraction::integer(0)
    );

    let warm_wood = soap_look_farm(&rules, &["mixed_farming", "bone_boiling"], 1, 50, 500);
    let first = proj_soap_asked(&rules, &warm_wood);
    let second = proj_soap_asked(&rules, &warm_wood);
    assert_eq!(first.output[soap], second.output[soap]);
    assert!(first.output[soap].cmp(&Fraction::integer(37)).is_gt());
    assert!(first.output[soap].cmp(&Fraction::ratio(1000, 27)).is_le());

    // Short on personal light reserve (50 lb free tallow vs huge light shortfall) -> 0 soap.
    let mut cold_light = soap_look_farm(&rules, &["mixed_farming", "bone_boiling"], 1, 50, 0);
    cold_light.pops[0].workers = 100;
    assert_eq!(
        proj_soap_asked(&rules, &cold_light).output[soap],
        Fraction::integer(0)
    );

    // No tallow want from bone_boiling for other buildings (`wanted_base`), even with fuel and no leave.
    let mut cold_no_leave = soap_look_farm(&rules, &["mixed_farming", "bone_boiling"], 5, 50, 500);
    cold_no_leave.pops[0].consumption.hearth_milli = 0;
    let base = wanted_base(
        &rules,
        &cold_no_leave,
        &BTreeMap::new(),
        9,
        &crate::FarmlandQuality::uniform(1000),
        YEAR,
        &cold_no_leave.prices_milli,
        None,
    )
    .unwrap();
    assert_eq!(base.goods[tallow], Fraction::integer(0));
    let wanted = &base.work_by_building[0].goods;
    assert!(wanted.contains_key(&named(&rules, "bone")));
    assert!(!wanted.contains_key(&tallow));
}

#[test]
fn ck820_soap_look_charges_opened_tallow_with_zero_heat_credit_and_rule10_mix() {
    let rules = crate::tests::bone_boiling::rules_without_farm_upkeep();
    let tallow = named(&rules, "tallow");
    let soap = named(&rules, "soap");
    let hardwood = named(&rules, "hardwood");
    let peat = named(&rules, "peat");
    let bone = named(&rules, "bone");

    let mut one_lb_case = farm(&["bone_boiling"], 0).1;
    one_lb_case.buildings[0].stock[bone] = 0;
    one_lb_case.buildings[0].stock[tallow] = 1;
    one_lb_case.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("hardwood".to_owned(), 27);
    let mut p_soap = one_lb_case.clone();
    p_soap.buildings[0].recipe_state.spare_fuel = Some(BTreeMap::from([(
        u32::try_from(hardwood).unwrap(),
        after_homes::Spare {
            left: 27,
            ..Default::default()
        },
    )]));
    p_soap.buildings[0].recipe_state.spare_tallow = Some(crate::fuel::SpareTallow {
        good: u32::try_from(tallow).unwrap(),
        claimed: 0,
        reserve: 0,
        left: 1000,
        opened: 0,
    });
    let mut p_zero = p_soap.clone();
    p_zero.buildings[0].recipe_state.spare_fuel = Some(BTreeMap::new());
    let year_soap = proj_soap_building(&rules, &p_soap);
    let zero_soap = proj_soap_building(&rules, &p_zero);
    assert_eq!(zero_soap.output[soap], Fraction::integer(0));
    assert_eq!(zero_soap.burnt_heat, Fraction::integer(0));
    assert_eq!(year_soap.output[soap], Fraction::integer(1));
    assert_eq!(year_soap.burnt_heat, Fraction::ratio(27, 1000));
    let expected_debit = Fraction::integer(u128::from(one_lb_case.prices_milli[tallow])).add(
        &Fraction::ratio(27 * u128::from(one_lb_case.prices_milli[hardwood]), 1000),
    );
    assert_eq!(year_soap.debit.sub(&zero_soap.debit), Some(expected_debit));
    // Its tallow is paid for, but is no want of heat: only the fire is.
    assert_eq!(year_soap.used[tallow], 0);
    let nothing = vec![Fraction::integer(0); rules.goods.len()];
    let want = Wanted {
        goods: nothing.clone(),
        jobs: nothing.clone(),
        heat: Fraction::integer(0),
        heat_over: Fraction::integer(0),
        classes: BTreeMap::new(),
        fresh: FreshWants::default(),
    };
    let prices = &one_lb_case.prices_milli;
    let (want_soap, _) = want.after_own_use(&rules, &nothing, Some(&year_soap), prices);
    assert_eq!(want_soap.heat, Fraction::ratio(27, 1000));

    // Mixed-fuel Rule 10 look case: soap 31, tallow 30, 10 lb tallow, 135/1000 hardwood at 10, plentiful peat at 42
    // -> boils 5 lb soap on hardwood, leaving peat and 0.5 day/month to bone.
    let (_, mut mixed) = farm(&["bone_boiling"], 0);
    mixed.prices_milli[soap] = 31;
    mixed.prices_milli[tallow] = 30;
    mixed.prices_milli[hardwood] = 10;
    mixed.prices_milli[peat] = 42;
    mixed.buildings[0].stock[tallow] = 10;
    mixed.buildings[0].stock[bone] = 1_000_000;
    mixed.buildings[0].stock[peat] = 500;
    mixed.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("hardwood".to_owned(), 135);
    let mixed_proj = proj_soap_asked(&rules, &mixed);
    assert_eq!(mixed_proj.output[soap], Fraction::integer(5));
}
