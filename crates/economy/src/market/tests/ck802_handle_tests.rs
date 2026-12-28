//! CK-802: a smithy's need of handles is one need, asked for in wood as far as wood is on offer and in bone for the rest.

use super::*;
use crate::budget::{Destination, Want};
use crate::fixtures::{
    building_wants, full_smithy, handles_needed, handles_short, place, rules, set_price,
    settle_the_rest, warm_by_turf,
};
use crate::swap_tests::small;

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
    held - crate::fixtures::target(rules, place, PEASANT, HERBS)
}

/// The smithy's orders of wood and bone, each as units and units paid for, wood first.
fn orders(noon: &Noon, group: &GroupMarket<'_>) -> Orders {
    let rows: &[Want] = &group.days[0].book.funded.as_ref().unwrap()[PEASANT];
    [WOOD, BONE].map(|id| {
        let of = Destination::BuildingInput {
            building: noon.smithy,
            good: good(&noon.rules, id),
        };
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
