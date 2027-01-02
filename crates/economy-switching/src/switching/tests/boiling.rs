//! The look ahead at a boiler of bones (CK-809): it burns no more than what its building can spare on the day of the look.

use super::*;
pub(super) use crate::fixtures::level_farms::boiler_farm as farm;
use crate::fuel::after_homes;
use ck_economy_production::fixtures::boilers::named;

const YEAR: u16 = 768;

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
fn ck809_a_refused_boiler_is_not_even_weighed() {
    let (rules, mut place) = farm(&["mixed_farming"], 100_000);
    assert!(
        a_first_boiler(&rules, &place)
            .0
            .cmp(&Fraction::integer(0))
            .is_gt()
    );
    ck_economy::internal::testing::refuse_look_fuel(&mut place.buildings[0]);
    assert_eq!(
        a_first_boiler(&rules, &place),
        (Fraction::integer(0), false)
    );
}

#[test]
fn ck809_the_places_heat_want_counts_what_a_boiler_burns() {
    let (rules, place) = farm(&["bone_boiling"], 1);
    let mut cold = place.clone();
    ck_economy::internal::testing::refuse_look_fuel(&mut cold.buildings[0]);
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
    let rules = crate::fixtures::rules_without_farm_upkeep();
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
    let rules = crate::fixtures::rules_without_farm_upkeep();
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
