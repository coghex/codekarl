//! CK-801: after the repairs, a household pays for the light of its church from what it has over.

use super::*;
use crate::fixtures::{place, set_price};
use crate::market::repair_orders::extra_demand;
use crate::swap_tests::{add_building, own, small};
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::settle_the_rest;
use ck_economy_consumption::fixtures::{spare, want};

const TALLOW: &str = "tallow";
const WAX: &str = "beeswax";

/// Monks with a monastery and this much oats over, and labourers who sell five of tallow, and this much straw, for oats. The peasants own
/// nothing and trade nothing. Returns the monastery too.
pub(super) fn church(oats: u64, straw: u64) -> (Rules, PlaceState, usize) {
    let mut rules = crate::fixtures::rules();
    let prices = [
        ("oats", 2),
        ("barley", 2),
        ("straw", 10),
        (TALLOW, 30),
        (WAX, 150),
    ];
    for (id, price) in prices {
        let item = good(&rules, id);
        rules.goods[item].base_price = price;
    }
    let mut place = place(&rules, 3);
    place.dh_months = vec![2000; 12];
    small(&mut place, 25);
    // The labourers are many, so that they want oats enough to sell all they have.
    place.pops[THIRD].workers = 500;
    place.pops[THIRD].cells.men.adults = 500;
    for kind in ["farm", "monastery", "farm"] {
        let kind = rules
            .buildings
            .iter_mut()
            .find(|item| item.id == kind)
            .unwrap();
        kind.market_capacity_ml_per_unit = 1_000_000_000;
        kind.market_capacity_g_per_unit = 1_000_000_000;
    }
    let kind = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "monastery");
    kind.unwrap().church = true;
    let monastery = add_building(&rules, &mut place, "monastery", 20);
    // Its indoor room comes with its levels of work.
    place.buildings[monastery].level_records = vec![crate::tests::level(0, 0, None, 13)].into();
    place.buildings[monastery].method_levels[0] = 1;
    own(&mut place, monastery, CLERGY, 1);
    for (id, price) in prices {
        set_price(&rules, &mut place, id, price);
    }
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, CLERGY, "oats", oats);
    want(&rules, &mut place, THIRD, "oats", 2000);
    place.pops[THIRD].stock[good(&rules, TALLOW)] = 5;
    place.pops[THIRD].stock[good(&rules, "straw")] = straw;
    (rules, place, monastery)
}

fn group<'a>(rules: &'a Rules, place: &PlaceState) -> GroupMarket<'a> {
    let day = PlaceDay::new_with(rules, place, &place.prices_milli, Vec::new()).unwrap();
    GroupMarket::new(
        rules,
        0,
        &[0],
        vec![place.clone()],
        vec![day],
        vec![vec![false]],
    )
}

/// What the monastery holds of straw and of tallow, and what the monks have left of oats, after the noon.
fn noon(rules: &Rules, place: &PlaceState, monastery: usize) -> [u64; 3] {
    let mut market = group(rules, place);
    market.run().unwrap();
    let [oats, straw, tallow] = ["oats", "straw", TALLOW].map(|id| good(rules, id));
    let stock = &market.places[0].buildings[monastery].stock;
    assert_eq!(stock[tallow], 0, "only the last step buys light");
    market.run_repair_step().unwrap();
    let after = &market.places[0];
    let church = &after.buildings[monastery].stock;
    [
        church[straw],
        church[tallow],
        after.pops[CLERGY].stock[oats],
    ]
}

#[test]
fn ck801_a_church_buys_its_month_of_light_once() {
    let (rules, mut place, monastery) = church(500, 0);
    let (oats, tallow) = (good(&rules, "oats"), good(&rules, TALLOW));
    let had = place.pops[CLERGY].stock[oats];
    let [_, bought, left] = noon(&rules, &place, monastery);
    // Two lamps for thirty days are 1,799 of light. A pound costs fifteen of oats.
    assert_eq!((bought, had - left), (2, 30));
    // Nothing is short with those two in the store, nor with one of them opened.
    place.buildings[monastery].stock[tallow] = 2;
    assert_eq!(noon_order(&rules, &place, monastery), 2);
    place.buildings[monastery].stock[tallow] = 1;
    place.buildings[monastery].recipe_state.church_light = 952;
    assert_eq!(noon_order(&rules, &place, monastery), 1);
    // A home without anything over buys none, though it holds a year of oats.
    let (rules, place, monastery) = church(0, 0);
    assert_eq!(noon(&rules, &place, monastery)[1], 0);
    // The morning's orders do not know of the light.
    let day = PlaceDay::new_with(&rules, &place, &place.prices_milli, Vec::new()).unwrap();
    let locks = PlaceEstateLocks::default();
    let none = vec![Vec::new(); 3];
    let extra = extra_demand(&rules, &place, &locks, &day.parts, &none, &[0; 3]).unwrap();
    assert_eq!(extra[tallow], 0);
}

/// The tallow in the monastery after a noon that starts with some there.
fn noon_order(rules: &Rules, place: &PlaceState, monastery: usize) -> u64 {
    let mut market = group(rules, place);
    market.run().unwrap();
    market.run_repair_step().unwrap();
    market.places[0].buildings[monastery].stock[good(rules, TALLOW)]
}

#[test]
fn ck801_repairs_come_before_light_and_may_leave_nothing_over() {
    // The labourers sell straw too. A monastery that has all its straw spends the same oats on light.
    for (lacks_straw, light) in [(true, 0), (false, 2)] {
        let (rules, mut place, monastery) = church(100, 0);
        let straw = good(&rules, "straw");
        let all = 1000;
        place.buildings[monastery].stock[straw] = if lacks_straw { 0 } else { all };
        place.pops[THIRD].stock[straw] = 100;
        let [held, tallow, _] = noon(&rules, &place, monastery);
        assert_eq!((held > 0, tallow), (true, light), "{lacks_straw}");
    }
}

/// The tallow and wax that the monastery buys, at a noon that leaves these of the two on sale by the monks and by the labourers.
fn lights_bought(
    rules: &Rules,
    place: &PlaceState,
    monastery: usize,
    on_sale: [[bool; 2]; 2],
) -> [u64; 2] {
    let lights = [TALLOW, WAX].map(|id| good(rules, id));
    let mut market = group(rules, place);
    market.run().unwrap();
    let offers = [CLERGY, THIRD].map(|pop| {
        lights.map(|light| {
            market.sales.iter().any(|sale| {
                let seller = market.participants[sale.seller].kind;
                sale.good == light
                    && sale.amount > 0
                    && matches!(seller, ParticipantKind::Pop(index) if index == pop)
            })
        })
    });
    assert_eq!(offers, on_sale);
    market.run_repair_step().unwrap();
    lights.map(|light| market.places[0].buildings[monastery].stock[light])
}

#[test]
fn ck801_a_church_buys_a_light_that_its_payer_does_not_sell() {
    let (rules, mut place, monastery) = church(500, 0);
    // Tallow burns first, but only the monks themselves sell any. The labourers sell wax, and a pound of it is more than the month.
    spare(&rules, &mut place, CLERGY, TALLOW, 5);
    place.pops[THIRD].stock[good(&rules, TALLOW)] = 0;
    place.pops[THIRD].stock[good(&rules, WAX)] = 5;
    let bought = lights_bought(&rules, &place, monastery, [[true, false], [false, true]]);
    assert_eq!(bought, [0, 1]);
    // With tallow on sale from the labourers too, the church buys that.
    place.pops[THIRD].stock[good(&rules, TALLOW)] = 5;
    let bought = lights_bought(&rules, &place, monastery, [[true, false], [true, true]]);
    assert_eq!(bought, [2, 0]);
}

#[test]
fn ck801_a_church_buys_a_light_that_it_has_room_for() {
    let (mut rules, mut place, monastery) = church(500, 0);
    place.pops[THIRD].stock[good(&rules, WAX)] = 5;
    let on_sale = [[false, false], [true, true]];
    assert_eq!(
        lights_bought(&rules, &place, monastery, on_sale),
        [2, 0],
        "tallow burns first"
    );
    // A pound of tallow that is larger than the whole church does not go in.
    let room = receipt_capacity_ml(&rules, &place.buildings[monastery]).unwrap();
    let tallow = good(&rules, TALLOW);
    rules.goods[tallow].volume_ml = u64::try_from(room + 1).unwrap();
    assert_eq!(
        lights_bought(&rules, &place, monastery, on_sale),
        [0, 1],
        "no room for tallow"
    );
}
