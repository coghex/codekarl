//! CK-802: a smithy's need of handles is one need, asked for in wood as far as wood is on offer and in bone for the rest. CK-872: what
//! its household needs of the wood before is not on offer to the smithy as well.

use super::*;
use crate::budget::{Destination, Want};
use crate::fixtures::{place, rules, set_price, warm_by_turf};
use crate::swap_tests::small;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{full_smithy, settle_the_rest};
use ck_economy_consumption::fixtures::{spare, want};
use ck_economy_production::fixtures::{building_wants, handles_needed, handles_short};

const WOOD: &str = "hardwood";
const BONE: &str = "bone";
/// What the smithy's household pays with, at a price of 1.
const HERBS: &str = "herbs";

/// The smithy's orders of wood and of bone, each as units and units paid for.
type Orders = [Vec<(u128, u128)>; 2];

struct Noon {
    rules: Rules,
    place: PlaceState,
    smithy: usize,
}

/// A place whose peasants own a smithy that needs this many handles and nothing else. They have `purse` to spend. The monks and the
/// labourers want what they pay with, and lack nothing else.
fn noon(handles: u64, purse: u64) -> Noon {
    let mut rules = rules();
    let herbs = good(&rules, HERBS);
    rules.goods[herbs].base_price = 1;
    let mut kinds = rules.buildings.iter_mut();
    let kind = kinds.find(|kind| kind.id == "smithy").unwrap();
    kind.market_capacity_ml_per_unit = 1_000_000_000;
    kind.market_capacity_g_per_unit = 1_000_000_000;
    let mut place = place(&rules, 3);
    small(&mut place, 1000);
    // The lower standing puts its goods up first, so the smith buys at what the sellers ask.
    place.pops[PEASANT].consumption.status_pm = 1000;
    for seller in [CLERGY, THIRD] {
        place.pops[seller].consumption.status_pm = 0;
    }
    set_price(&rules, &mut place, HERBS, 1);
    settle_the_rest(&rules, &mut place, &[]);
    warm_by_turf(&rules, &mut place);
    // The smithy is the only building, so nothing but handles and herbs is wanted or to spare.
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
    }
    let smithy = full_smithy(&rules, &mut place, PEASANT);
    handles_short(&rules, &mut place, smithy, handles);
    spare(&rules, &mut place, PEASANT, HERBS, purse);
    for seller in [CLERGY, THIRD] {
        want(&rules, &mut place, seller, HERBS, 100);
    }
    Noon {
        rules,
        place,
        smithy,
    }
}

fn open<'a>(rules: &'a Rules, place: &PlaceState) -> GroupMarket<'a> {
    let day = PlaceDay::new_with(rules, place, &place.prices_milli, Vec::new()).unwrap();
    let places = vec![place.clone()];
    GroupMarket::new(rules, 0, &[0], places, vec![day], vec![vec![false]])
}

fn spare_herbs(rules: &Rules, place: &PlaceState) -> u64 {
    let held = place.pops[PEASANT].stock[good(rules, HERBS)];
    held - ck_economy_consumption::fixtures::target(rules, place, PEASANT, HERBS)
}

/// The smithy's orders of wood and bone, each as units and units paid for, wood first.
fn orders(noon: &Noon, group: &GroupMarket<'_>) -> Orders {
    orders_of(&noon.rules, group, (PEASANT, noon.smithy))
}

/// The same for any household and smithy.
fn orders_of(rules: &Rules, group: &GroupMarket<'_>, (pop, building): (usize, usize)) -> Orders {
    let rows: &[Want] = &group.days[0].book.funded.as_ref().unwrap()[pop];
    [WOOD, BONE].map(|id| {
        let good = good(rules, id);
        let of = Destination::BuildingInput { building, good };
        let rows = rows.iter().filter(|row| row.destination == of);
        rows.map(|row| (row.units, row.funded)).collect()
    })
}

/// What the sellers offer, the orders after the second sharing, the loads and pounds the smithy receives, and the thousandths of a
/// handle that it needs after.
fn sold(noon: &Noon, offers: &[(usize, &str, u64)]) -> (Orders, [u64; 2], u64) {
    let Noon {
        rules,
        place,
        smithy,
    } = noon;
    let mut place = place.clone();
    for &(seller, id, units) in offers {
        place.pops[seller].stock[good(rules, id)] += units;
    }
    let mut group = open(rules, &place);
    let purse = spare_herbs(rules, &place) * 1000;
    assert_eq!(group.days[0].book.budgets[PEASANT], u128::from(purse));
    let first = orders(noon, &group);
    let loads = u128::from(handles_needed(rules, &place, *smithy).div_ceil(20_000));
    assert_eq!(first[0].len(), 1);
    assert_eq!(first[0][0].0, loads, "the day's first list asks for wood");
    assert!(first[1].is_empty());
    group.share_out_again().unwrap();
    let asked = orders(noon, &group);
    group.run().unwrap();
    let got = [WOOD, BONE].map(|id| {
        let good = good(rules, id);
        group.places[0].buildings[*smithy].stock[good] - place.buildings[*smithy].stock[good]
    });
    let needed = handles_needed(rules, &group.places[0], *smithy);
    (asked, got, needed)
}

#[test]
fn ck802_bone_is_bought_for_what_the_wood_on_offer_does_not_cover() {
    for sellers in [[CLERGY, THIRD], [THIRD, CLERGY]] {
        let one_load = [(sellers[0], WOOD, 1), (sellers[1], BONE, 40)];
        let (asked, got, needed) = sold(&noon(40, 50), &one_load);
        assert_eq!(asked, [vec![(1, 1)], vec![(40, 40)]]);
        assert_eq!((got, needed), ([1, 40], 0));
        // A short purse is shared over the two orders, each cut to whole units.
        let (asked, got, _) = sold(&noon(40, 20), &one_load);
        assert_eq!(asked, [vec![(1, 0)], vec![(40, 16)]]);
        assert_eq!(got, [0, 16]);
        // More bone than is needed changes nothing.
        let plenty = [(sellers[0], WOOD, 1), (sellers[1], BONE, 400)];
        assert_eq!(sold(&noon(40, 50), &plenty).1, [1, 40]);
    }
}

#[test]
fn ck802_with_one_of_the_two_on_offer_the_whole_need_is_asked_in_it() {
    for (purse, pounds) in [(50, 50), (20, 20), (100, 80)] {
        let (asked, got, _) = sold(&noon(40, purse), &[(THIRD, BONE, 80)]);
        assert_eq!(asked, [vec![], vec![(80, u128::from(pounds))]]);
        assert_eq!(got, [0, pounds]);
    }
    let wood_enough = [(CLERGY, WOOD, 2), (THIRD, BONE, 80)];
    let (asked, got, needed) = sold(&noon(40, 50), &wood_enough);
    assert_eq!(asked, [vec![(2, 2)], vec![]]);
    assert_eq!((got, needed), ([2, 0], 0));
}

#[test]
fn ck802_with_neither_on_offer_the_order_stands_as_wood() {
    let noon = noon(40, 50);
    let before = handles_needed(&noon.rules, &noon.place, noon.smithy);
    let (asked, got, needed) = sold(&noon, &[]);
    assert_eq!(asked, [vec![(2, 2)], vec![]]);
    assert_eq!((got, needed), ([0, 0], before));
}

#[test]
fn ck802_the_last_unit_is_whole_and_the_next_need_smaller_by_it() {
    let noon = noon(3, 50);
    let both = [(CLERGY, WOOD, 1), (THIRD, BONE, 80)];
    let (asked, got, needed) = sold(&noon, &both);
    assert_eq!(asked, [vec![(1, 1)], vec![]]);
    assert_eq!((got, needed), ([1, 0], 0));
    // The load holds more than the need, so when the smith has used as many handles it needs none still.
    let mut later = noon.place.clone();
    let [wood, bone] = [WOOD, BONE].map(|id| good(&noon.rules, id));
    let stock = &mut later.buildings[noon.smithy].stock;
    stock[wood] += 1;
    stock[bone] = stock[bone].saturating_sub(2 * 17);
    assert_eq!(handles_needed(&noon.rules, &later, noon.smithy), 0);

    let (asked, got, needed) = sold(&noon, &[(THIRD, BONE, 80)]);
    assert_eq!(asked, [vec![], vec![(6, 6)]]);
    assert_eq!((got, needed), ([0, 6], 0));
}

/// The smith of `noon` also uses this input, as many units for a thousand tools.
fn with_another_use(
    mut noon: Noon,
    input: crate::RecipeInput,
    numerator: u64,
    denominator: u64,
) -> Noon {
    let kind = noon.rules.buildings.iter_mut();
    let kind = kind.into_iter().find(|kind| kind.id == "smithy").unwrap();
    kind.methods[0].recipes[0]
        .extra_inputs
        .push(crate::RecipeIngredient {
            input,
            quantity: crate::ProductionRatio {
                numerator,
                denominator,
            },
        });
    // Plans are remembered by the rules they were made with.
    noon.rules = noon.rules.clone();
    noon
}

/// How many loads of wood the smithy wants for its other use.
fn wood_for_the_other_use(noon: &Noon) -> u64 {
    let wood = good(&noon.rules, WOOD);
    let plan = building_wants(&noon.rules, &noon.place, noon.smithy);
    let members = plan.choices[0].members.iter();
    let handles: u64 = members
        .filter(|member| member.good == wood)
        .map(|member| member.wanted)
        .sum();
    let other = plan.wants[wood] - handles;
    assert!(handles > 0 && other > 0);
    other
}

#[test]
fn ck802_wood_on_offer_serves_the_other_use_first_and_is_counted_once() {
    // With as much wood on offer as the other use takes, bone makes all 40 handles. One load more makes 20 of them.
    for (more, pounds) in [(0, 80), (1, 40)] {
        let input = crate::RecipeInput::Good(WOOD.into());
        let mut noon = with_another_use(noon(40, 2000), input, 1, 10);
        for seller in [CLERGY, THIRD] {
            want(&noon.rules, &mut noon.place, seller, HERBS, 3000);
        }
        let loads = wood_for_the_other_use(&noon) + more;
        let Noon {
            rules,
            place,
            smithy,
        } = &noon;
        let mut place = place.clone();
        place.pops[CLERGY].stock[good(rules, WOOD)] += loads;
        place.pops[THIRD].stock[good(rules, BONE)] += 400;
        let mut group = open(rules, &place);
        group.share_out_again().unwrap();
        let wood = u128::from(loads);
        assert_eq!(
            orders(&noon, &group),
            [vec![(wood, wood)], vec![(pounds, pounds)]]
        );
        group.run().unwrap();
        // Both uses receive what they lack.
        let got = [WOOD, BONE].map(|id| {
            let good = good(rules, id);
            group.places[0].buildings[*smithy].stock[good] - place.buildings[*smithy].stock[good]
        });
        assert_eq!(got.map(u128::from), [wood, pounds]);
        assert_eq!(handles_needed(rules, &group.places[0], *smithy), 0);
    }
}

#[test]
fn ck802_a_smithys_wood_for_its_fire_is_asked_for_as_before() {
    let build = |alternatives: bool| {
        let input = crate::RecipeInput::Class("fuel".into());
        let mut noon = with_another_use(noon(40, 200), input, 100, 1);
        let class = noon.rules.goods_class.get_mut("handle").unwrap();
        class.alternatives = alternatives;
        noon.rules = noon.rules.clone();
        // Turf is dear, so the fire takes wood.
        set_price(&noon.rules, &mut noon.place, "peat", 1000);
        noon.place.pops[THIRD].stock[good(&noon.rules, BONE)] += 4000;
        noon
    };
    let marked = build(true);
    let wood = good(&marked.rules, WOOD);
    let plan = building_wants(&marked.rules, &marked.place, marked.smithy);
    let fire = wood_for_the_other_use(&marked);
    let mut group = open(&marked.rules, &marked.place);
    let first = orders(&marked, &group);
    assert_eq!(first[0][0].0, u128::from(plan.wants[wood]));
    group.share_out_again().unwrap();
    // Bone is on offer and wood is not: the handles are asked for in bone, and the wood for the fire as it was.
    let second = orders(&marked, &group);
    assert_eq!(second[0][0].0, u128::from(fire));
    assert_eq!(second[1].len(), 1);
    // Without the mark the first list is the same, and it stands.
    let unmarked = build(false);
    let mut group = open(&unmarked.rules, &unmarked.place);
    assert_eq!(orders(&unmarked, &group), first);
    group.share_out_again().unwrap();
    let units = |orders: &Orders| orders.clone().map(|rows| rows.first().map(|row| row.0));
    assert_eq!(units(&orders(&unmarked, &group)), units(&first));
}

/// The place at noon with these offers of (seller, good, units).
fn offering(noon: &Noon, offers: &[(usize, &str, u64)]) -> PlaceState {
    let mut place = noon.place.clone();
    for &(seller, id, units) in offers {
        place.pops[seller].stock[good(&noon.rules, id)] += units;
    }
    place
}

/// The loads and pounds that a smithy received.
fn received(
    rules: &Rules,
    before: &PlaceState,
    group: &GroupMarket<'_>,
    smithy: usize,
) -> [u64; 2] {
    let stock = |place: &PlaceState, id: &str| place.buildings[smithy].stock[good(rules, id)];
    [WOOD, BONE].map(|id| stock(&group.places[0], id) - stock(before, id))
}

const ONE_LOAD: (usize, &str, u64) = (CLERGY, WOOD, 1);

#[test]
fn ck872_a_load_for_another_use_is_not_made_into_handles() {
    // A load for another use and 20 handles.
    let input = crate::RecipeInput::Good(WOOD.into());
    let noon = with_another_use(noon(20, 20), input, 1, 1_000_000);
    assert_eq!(wood_for_the_other_use(&noon), 1);
    let place = offering(&noon, &[ONE_LOAD, (THIRD, BONE, 40)]);
    let mut group = open(&noon.rules, &place);
    assert_eq!(orders(&noon, &group), [vec![(2, 2)], vec![]]);
    group.share_out_again().unwrap();
    // The load costs 10 and the bone 40, so 20 pay for no load and 16 pounds. That the load came first does not pay for it.
    assert_eq!(orders(&noon, &group), [vec![(1, 0)], vec![(40, 16)]]);
    group.run().unwrap();
    assert_eq!(received(&noon.rules, &place, &group, noon.smithy), [0, 16]);
}

/// The same noon with a second smithy like the first, that this household owns.
fn with_a_second_smithy(mut noon: Noon, owner: usize) -> (Noon, usize) {
    let mut second = noon.place.buildings[noon.smithy].clone();
    second.opening_owner = Some(u32::try_from(owner).unwrap());
    noon.place.buildings.push(second);
    for pop in &mut noon.place.pops {
        let job = pop.employment[noon.smithy].clone();
        pop.employment.push(job);
    }
    let second = noon.place.buildings.len() - 1;
    (noon, second)
}

#[test]
fn ck872_one_load_is_planned_for_one_of_a_households_two_smithies() {
    let (noon, second) = with_a_second_smithy(noon(20, 10), PEASANT);
    let place = offering(&noon, &[ONE_LOAD]);
    let mut group = open(&noon.rules, &place);
    let both = |group: &GroupMarket<'_>| {
        [noon.smithy, second].map(|smithy| orders_of(&noon.rules, group, (PEASANT, smithy)))
    };
    let wood = |paid| [vec![(1, paid)], vec![]];
    // Ten pay for neither of two loads.
    assert_eq!(both(&group), [wood(0), wood(0)]);
    group.share_out_again().unwrap();
    assert_eq!(both(&group), [wood(1), wood(0)]);
    group.run().unwrap();
    let got = [noon.smithy, second].map(|at| received(&noon.rules, &place, &group, at));
    assert_eq!(got, [[1, 0], [0, 0]]);
}

/// A workshop that is given the smithy's work, with bone in the place of handles.
const CARVER: &str = "masons_yard";

/// The same noon with a workshop that this household owns, after its smithy. It puts bone itself into its goods, has no choice of
/// another, and lacks a pound of it.
fn with_a_bone_carver(mut noon: Noon) -> (Noon, usize) {
    let bone = good(&noon.rules, BONE);
    let kinds = &mut noon.rules.buildings;
    let mut kind_of = |id: &str| kinds.iter().position(|kind| kind.id == id).unwrap();
    let [smithy, workshop] = ["smithy", CARVER].map(&mut kind_of);
    let mut methods = kinds[smithy].methods.clone();
    for input in &mut methods[0].recipes[0].extra_inputs {
        if matches!(input.input, crate::RecipeInput::Class(_)) {
            input.input = crate::RecipeInput::Good(BONE.into());
            (input.quantity.numerator, input.quantity.denominator) = (1, 1000);
        }
    }
    kinds[workshop].methods = methods;
    kinds[workshop].market_capacity_ml_per_unit = 1_000_000_000;
    kinds[workshop].market_capacity_g_per_unit = 1_000_000_000;
    noon.rules = noon.rules.clone();
    let (mut noon, carver) = with_a_second_smithy(noon, PEASANT);
    noon.place.buildings[carver].kind = CARVER.into();
    noon.place.buildings[carver].stock[good(&noon.rules, WOOD)] = 0;
    noon.place.buildings[carver].stock[bone] = 0;
    let plan = building_wants(&noon.rules, &noon.place, carver);
    assert!(plan.choices.is_empty());
    noon.place.buildings[carver].stock[bone] = plan.wants[bone] - 1;
    let wants = building_wants(&noon.rules, &noon.place, carver).wants;
    assert_eq!((wants[bone], wants.iter().sum::<u64>()), (1, 1));
    (noon, carver)
}

#[test]
fn ck872_a_pound_is_paid_for_in_one_of_two_workshops_without_a_choice() {
    // The load for the smithy costs 10 and a pound of bone 1. With 12 the first list pays for all three orders.
    for purse in [11, 12] {
        let (noon, first) = with_a_bone_carver(noon(20, purse));
        let (noon, second) = with_a_bone_carver(noon);
        let shops = [noon.smithy, first, second];
        let place = offering(&noon, &[ONE_LOAD, (THIRD, BONE, 1)]);
        let mut group = open(&noon.rules, &place);
        group.share_out_again().unwrap();
        // The smithy's own order stays as it was. Both workshops still want their pound, and only the first can bid for it.
        assert_eq!(
            shops.map(|shop| orders_of(&noon.rules, &group, (PEASANT, shop))),
            [
                [vec![(1, 1)], vec![]],
                [vec![], vec![(1, 1)]],
                [vec![], vec![(1, 0)]]
            ],
            "{purse}"
        );
        group.run().unwrap();
        let got = shops.map(|shop| received(&noon.rules, &place, &group, shop));
        assert_eq!(got, [[1, 0], [0, 1], [0, 0]], "{purse}");
    }
}

#[test]
fn ck872_another_household_counts_the_same_load() {
    let (mut noon, second) = with_a_second_smithy(noon(20, 10), THIRD);
    spare(&noon.rules, &mut noon.place, THIRD, HERBS, 10);
    let place = offering(&noon, &[ONE_LOAD]);
    let mut group = open(&noon.rules, &place);
    group.share_out_again().unwrap();
    let smithies = [(PEASANT, noon.smithy), (THIRD, second)];
    for smithy in smithies {
        let asked = orders_of(&noon.rules, &group, smithy);
        assert_eq!(asked, [vec![(1, 1)], vec![]]);
    }
    group.run().unwrap();
    let got = smithies.map(|(_, at)| received(&noon.rules, &place, &group, at)[0]);
    assert_eq!(got.iter().sum::<u64>(), 1);
}

#[test]
fn ck872_wood_that_the_home_burns_is_not_on_offer_to_its_smithy() {
    // The household lacks five loads of its year's turf, and nobody sells any.
    let asked = |purse: u64, offers: &[(usize, &str, u64)]| {
        let mut noon = noon(20, purse);
        noon.place.pops[PEASANT].stock[good(&noon.rules, "peat")] -= 5;
        let place = offering(&noon, offers);
        let mut group = open(&noon.rules, &place);
        let first = orders(&noon, &group);
        assert_eq!((first[0][0].0, first[1].len()), (1, 0));
        group.share_out_again().unwrap();
        orders(&noon, &group)
    };
    let bone = (THIRD, BONE, 40);
    assert_eq!(asked(200, &[ONE_LOAD, bone]), [vec![], vec![(40, 40)]]);
    // Without bone the smithy still wants the load, and cannot bid for it against its own hearth.
    assert_eq!(asked(200, &[ONE_LOAD]), [vec![(1, 0)], vec![]]);
    // A household that can pay for no fuel leaves the load to the smithy's plan.
    assert_eq!(asked(0, &[ONE_LOAD, bone]), [vec![(1, 0)], vec![]]);
    // With a second load there is one for each.
    let two = [(CLERGY, WOOD, 2)];
    assert_eq!(asked(200, &two)[0][0].0, 1);
}

#[test]
fn ck872_of_two_goods_at_one_price_a_handle_the_earlier_is_asked_for() {
    // A load makes 20 handles and a pound of bone half of one.
    for (load, expected) in [(40, [vec![], vec![(40, 40)]]), (39, [vec![(1, 1)], vec![]])] {
        let mut noon = noon(20, 50);
        let [wood, bone] = [WOOD, BONE].map(|id| good(&noon.rules, id));
        assert!(bone < wood);
        // The wood spoils fast and the bone not at all, which decides nothing.
        noon.rules.goods[wood].spoil_ppm = 20_000;
        noon.rules.goods[bone].spoil_ppm = 0;
        noon.rules = noon.rules.clone();
        set_price(&noon.rules, &mut noon.place, WOOD, load);
        set_price(&noon.rules, &mut noon.place, BONE, 1);
        let place = offering(&noon, &[ONE_LOAD, (THIRD, BONE, 80)]);
        let mut group = open(&noon.rules, &place);
        group.share_out_again().unwrap();
        assert_eq!(orders(&noon, &group), expected);
    }
}
