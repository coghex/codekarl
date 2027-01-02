//! Live-animal exchange, herd targets and payments in goods or fuel.

use super::*;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, target, want};

/// All the cattle of the place: every herd and every store (an animal is in a herd only).
fn all_cattle(rules: &Rules, place: &PlaceState) -> u64 {
    let cattle = good(rules, "cattle");
    place
        .buildings
        .iter()
        .map(|b| b.herds.first().copied().unwrap_or(0))
        .sum::<u64>()
        + place.pops.iter().map(|pop| pop.stock[cattle]).sum::<u64>()
}

/// One buyer (THIRD, with a day's capacity) of a cow for 24 bushels (cattle 24, oats 1) from the seller herd's owners, who want oats.
fn cattle_case(seller_head: u64, seller_owners: &[(usize, u64)]) -> (Rules, PlaceState, usize) {
    let mut rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 24);
    set_price(&rules, &mut place, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats"]);
    spare(&rules, &mut place, THIRD, "oats", 1000);
    for &(pop, _) in seller_owners {
        want(&rules, &mut place, pop, "oats", 100);
        // An offered animal cannot fund its own payment order.
        spare(&rules, &mut place, pop, "honey", 1000);
    }
    capacity(&mut rules, &mut place, THIRD, 100_000_000);
    let seller = cattle_farm(&rules, &mut place, seller_head, seller_owners);
    (rules, place, seller)
}

#[test]
fn the_standard_level_is_seventy_per_cent_rounded_down_and_the_two_thirds_level_is_read_nowhere() {
    let rules = herd_rules();
    assert_eq!(rules.herd_standard_pm, 700);
    assert_eq!(herd_standard_level(&rules, 10), 7);
    assert_eq!(herd_standard_level(&rules, 12), 8);
    assert_eq!(herd_standard_level(&rules, 1), 0);
    // Ten a level: 7 is the standard; two thirds of 10 would be 6, so 7 would offer one and 6 would want none.
    for (count, offer, want) in [(10, 3, 0), (8, 1, 0), (7, 0, 0), (6, 0, 1), (0, 0, 7)] {
        let mut place = place(&rules, 3);
        let farm = cattle_farm(&rules, &mut place, count, &[(PEASANT, 1)]);
        let levels = herd_levels(&rules, &place.buildings[farm]).unwrap();
        assert_eq!(levels[0], (offer, want), "a herd of {count}");
    }
}

#[test]
fn midmonth_herd_purchase_keeps_the_saved_status_sample_through_reload() {
    use ck_sim::Canonical;
    let (rules, mut place, seller) = cattle_case(10, &[(PEASANT, 2), (CLERGY, 1)]);
    let buyer = cattle_farm(&rules, &mut place, 4, &[(THIRD, 1)]);
    place.pops[CLERGY].stock[good(&rules, "oats")] = target(&rules, &place, CLERGY, "oats");
    let profile = status::Profile {
        components: [
            ("cattle", 400),
            ("horses", 300),
            ("land", 200),
            ("luxuries", 100),
        ]
        .into_iter()
        .map(|(kind, share)| status::ProfileComponent {
            kind: kind.into(),
            share,
        })
        .collect(),
        full: BTreeMap::from([(
            "noble".into(),
            BTreeMap::from([
                ("cattle".into(), [10, 1]),
                ("horses".into(), [0, 1]),
                ("land".into(), [0, 1]),
            ]),
        )]),
        sources: Vec::new(),
    };
    let holdings = BTreeMap::from([("cattle".into(), fractions::Fraction::integer(4))]);
    let snapshot = status::sample(&profile, "noble", "ulaid", 1, 900, &holdings, 500)
        .unwrap()
        .unwrap();
    assert_eq!(snapshot.status_pm, 710);
    place.pops[THIRD].consumption.status = Some(snapshot.clone());
    place.pops[THIRD].consumption.status_pm = snapshot.status_pm;
    exchange(&rules, &mut place);
    assert_eq!(head(&place, seller), 8);
    assert_eq!(head(&place, buyer), 6);
    assert_eq!(place.pops[THIRD].consumption.status, Some(snapshot.clone()));
    let state = fixtures::world(vec![place]);
    let restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(restored.places[0].buildings[buyer].herds[0], 6);
    assert_eq!(
        restored.places[0].pops[THIRD].consumption.status,
        Some(snapshot)
    );
}

#[test]
fn a_herd_above_standard_offers_exactly_the_animals_above_it_and_a_herd_below_wants_the_rest() {
    let (rules, mut place, seller) = cattle_case(10, &[(PEASANT, 2), (CLERGY, 1)]);
    let cattle = good(&rules, "cattle");
    // A buyer's herd at 4 wants 3, split nowhere else (one owner).
    let buyer = cattle_farm(&rules, &mut place, 4, &[(THIRD, 1)]);
    let sells = building_market_sells(&rules, &place, &place.prices_milli).unwrap();
    assert_eq!(sells[seller][cattle], 3);
    assert_eq!(sells[buyer][cattle], 0);
    let orders = daily_market_orders(&rules, &place).unwrap();
    assert_eq!(
        (orders.buy_units[cattle], orders.sell_units[cattle]),
        (3, 3)
    );
    // Each owner gives only its part (positions 2:1): only the peasant wants oats, so two head go.
    place.pops[CLERGY].stock[good(&rules, "oats")] = target(&rules, &place, CLERGY, "oats");
    let before = all_cattle(&rules, &place);
    exchange(&rules, &mut place);
    assert_eq!(head(&place, seller), 8, "the peasant's two");
    assert_eq!(head(&place, buyer), 6);
    assert_eq!(
        all_cattle(&rules, &place),
        before,
        "no head is lost or made"
    );
    assert_eq!(place.pops[THIRD].stock[cattle], 0, "never in the store");
}

#[test]
fn both_owners_give_their_parts_when_both_want_the_payment() {
    let (rules, mut place, seller) = cattle_case(10, &[(PEASANT, 2), (CLERGY, 1)]);
    let buyer = cattle_farm(&rules, &mut place, 4, &[(THIRD, 1)]);
    exchange(&rules, &mut place);
    assert_eq!(
        head(&place, seller),
        7,
        "the herd is sold down to its standard"
    );
    assert_eq!(head(&place, buyer), 7, "and the buyer's herd filled to it");
}

#[test]
fn one_head_into_a_pop_with_two_herds_below_standard_goes_to_the_first_and_is_paid_to_the_sellers_building()
 {
    let (rules, mut place, seller) = cattle_case(8, &[(CLERGY, 1)]);
    // The buyer's herds: shortfalls 3 and 2, the first in building order is the one of 3.
    let first = cattle_farm(&rules, &mut place, 4, &[(THIRD, 1)]);
    let second = cattle_farm(&rules, &mut place, 5, &[(THIRD, 1)]);
    let cattle = good(&rules, "cattle");
    let oats = good(&rules, "oats");
    let orders = daily_market_orders(&rules, &place).unwrap();
    assert_eq!(
        (orders.buy_units[cattle], orders.sell_units[cattle]),
        (5, 1)
    );
    let paid = stock(&rules, &place, THIRD, "oats");
    let credited = place.buildings[seller].stock[oats];
    exchange(&rules, &mut place);
    assert_eq!(head(&place, seller), 7, "one head left the offer");
    assert_eq!(
        head(&place, first),
        5,
        "the first herd by building order took it"
    );
    assert_eq!(head(&place, second), 5, "the second's want stays");
    assert_eq!(
        place.pops[THIRD].stock[cattle], 0,
        "the head never enters the pop's store"
    );
    let moved = paid - stock(&rules, &place, THIRD, "oats");
    assert!(moved > 0, "oats payment left the payer");
    assert_eq!(
        place.buildings[seller].stock[oats],
        credited + moved,
        "and went once into the seller's building"
    );
    let orders = daily_market_orders(&rules, &place).unwrap();
    assert_eq!(
        (orders.buy_units[cattle], orders.sell_units[cattle]),
        (4, 0),
        "two wants of two remain in orders and nothing is offered"
    );
}

#[test]
fn an_unfunded_herd_seller_cannot_be_paid_in_oats() {
    let (rules, mut place, seller) = cattle_case(8, &[(CLERGY, 1)]);
    let honey = good(&rules, "honey");
    place.pops[CLERGY].stock[honey] = target(&rules, &place, CLERGY, "honey");
    let buyer = cattle_farm(&rules, &mut place, 6, &[(THIRD, 1)]);
    let oats = good(&rules, "oats");
    let before = place.buildings[seller].stock[oats];
    exchange(&rules, &mut place);
    assert_eq!(head(&place, seller), 8);
    assert_eq!(head(&place, buyer), 6);
    assert_eq!(place.buildings[seller].stock[oats], before);
}

#[test]
fn a_payment_the_sellers_building_cannot_store_is_no_deal() {
    let (rules, mut place, seller) = cattle_case(8, &[(CLERGY, 1)]);
    let buyer = cattle_farm(&rules, &mut place, 4, &[(THIRD, 1)]);
    for job in &mut place.buildings[seller].employment {
        job.workers = 0;
    }
    let before = goods_everywhere(&place);
    exchange(&rules, &mut place);
    assert_eq!(head(&place, seller), 8);
    assert_eq!(head(&place, buyer), 4);
    assert_eq!(goods_everywhere(&place), before);
}

#[test]
fn a_herd_at_its_standard_level_with_no_buyer_changes_nothing() {
    let (rules, mut place, seller) = cattle_case(7, &[(CLERGY, 1)]);
    let before = goods_everywhere(&place);
    exchange(&rules, &mut place);
    assert_eq!(head(&place, seller), 7);
    assert_eq!(goods_everywhere(&place), before);
}

#[test]
fn the_want_for_an_animal_is_a_buy_order_that_moves_the_places_price() {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, PEASANT, "oats", 10_000);
    let cattle = good(&rules, "cattle");
    cattle_farm(&rules, &mut place, 4, &[(PEASANT, 1)]);
    let orders = daily_market_orders(&rules, &place).unwrap();
    assert_eq!(
        (orders.buy_units[cattle], orders.sell_units[cattle]),
        (3, 0)
    );
    let base = place.prices_milli[cattle];
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place],
        trade: TradeCounters::default(),
    };
    update_daily_prices(&rules, &mut state).unwrap();
    assert!(
        state.places[0].prices_milli[cattle] > base,
        "a want and no offer raises the price"
    );
}

#[test]
fn the_shipped_live_animals_have_no_pop_store_and_no_volume_and_the_standard_is_seventy_per_cent() {
    let rules = shipped();
    assert_eq!(rules.herd_standard_pm, 700);
    for species in &rules.herd_species {
        let animal = &rules.goods[good(&rules, &species.animal)];
        assert_eq!(
            animal.pop_limit_milli, 0,
            "{}: a pop's store takes none",
            animal.id
        );
        assert_eq!(
            animal.volume_ml, 0,
            "{}: an animal uses no market capacity",
            animal.id
        );
        assert!(animal.base_price > 0, "{}: priced like a good", animal.id);
    }
}

#[test]
fn a_payment_into_a_building_spends_the_owners_want_once_across_two_farms() {
    // One owner, two farms of 8 head each (one over the standard of 7): it wants 24 bushels, the price of one head.
    let (rules, mut place, first) = cattle_case(8, &[(CLERGY, 1)]);
    let second = cattle_farm(&rules, &mut place, 8, &[(CLERGY, 1)]);
    set_price(&rules, &mut place, "cattle", 15);
    want(&rules, &mut place, CLERGY, "oats", 24);
    // The buyer has two empty places below the standard in one herd (5 of 7).
    let buyer = cattle_farm(&rules, &mut place, 5, &[(THIRD, 1)]);
    let oats = good(&rules, "oats");
    let paid = stock(&rules, &place, THIRD, "oats");
    exchange(&rules, &mut place);
    assert_eq!(
        (
            head(&place, first),
            head(&place, second),
            head(&place, buyer)
        ),
        (7, 8, 6),
        "only the first farm sells: the want is spent by its payment"
    );
    assert_eq!(place.buildings[first].stock[oats], 24);
    assert_eq!(place.buildings[second].stock[oats], 0);
    assert_eq!(stock(&rules, &place, THIRD, "oats"), paid - 24);
    assert_eq!(
        daily_market_orders(&rules, &place).unwrap().buy_units[good(&rules, "cattle")],
        1,
        "the buyer still wants one head"
    );
}

#[test]
fn a_fuel_payment_into_a_building_also_spends_the_owners_want_once() {
    let mut rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 48);
    set_price(&rules, &mut place, "peat", 1);
    set_price(&rules, &mut place, "hardwood", 1000);
    settle_the_rest(&rules, &mut place, &[]);
    capacity(&mut rules, &mut place, THIRD, 100_000_000);
    let peat = good(&rules, "peat");
    let wood = good(&rules, "hardwood");
    let wool_index = good(&rules, "wool");
    rules.goods[wool_index].stacked_outside = true;
    spare(&rules, &mut place, CLERGY, "wool", 1000);
    spare(&rules, &mut place, THIRD, "wool", 1000);
    for pop in [CLERGY, THIRD] {
        place.pops[pop].stock[peat] = 0;
        place.pops[pop].stock[wood] = 0;
    }
    let supply = rules.goods[peat].category_supplied("fuel", 1);
    // The owner's hearth lacks exactly 24 loads of peat; the buyer holds 100 spare ones and a full hearth.
    let need = |place: &PlaceState, pop: usize| {
        fuel::fuel_year_target(&rules, place, &place.pops[pop]).unwrap()
    };
    let owner_need = need(&place, CLERGY);
    place.pops[CLERGY].consumption.hearth_milli = u64::try_from(owner_need - 24 * supply).unwrap();
    let buyer_need = need(&place, THIRD);
    place.pops[THIRD].consumption.hearth_milli = u64::try_from(buyer_need).unwrap();
    place.pops[THIRD].stock[peat] = 100;
    assert_eq!(position(&rules, &place, CLERGY, "peat").1, 24);
    let first = cattle_farm(&rules, &mut place, 8, &[(CLERGY, 1)]);
    let second = cattle_farm(&rules, &mut place, 8, &[(CLERGY, 1)]);
    let buyer = cattle_farm(&rules, &mut place, 5, &[(THIRD, 1)]);
    exchange(&rules, &mut place);
    assert_eq!(
        (
            head(&place, first),
            head(&place, second),
            head(&place, buyer)
        ),
        (7, 8, 6),
        "only the first farm sells"
    );
    assert_eq!(place.buildings[first].stock[peat], 24);
    assert_eq!(place.buildings[second].stock[peat], 0);
    assert_eq!(place.pops[THIRD].stock[peat], 76);
    assert_eq!(
        place.pops[CLERGY].stock[peat], 0,
        "the owner's own store is untouched"
    );
}

/// The seller owns two farms of 8 head each and lacks `loads` loads of peat of heat; the buyer holds spare peat and hardwood at prices
/// that make a head 24 loads of peat or 12 of hardwood.
fn two_fuels_case(loads: u64) -> (Rules, PlaceState, [usize; 3], u128) {
    let mut rules = herd_rules();
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "cattle", 80);
    set_price(&rules, &mut place, "peat", 1);
    set_price(&rules, &mut place, "hardwood", 2);
    settle_the_rest(&rules, &mut place, &[]);
    capacity(&mut rules, &mut place, THIRD, 100_000_000);
    let peat = good(&rules, "peat");
    let wood = good(&rules, "hardwood");
    let wool_index = good(&rules, "wool");
    rules.goods[wool_index].stacked_outside = true;
    spare(&rules, &mut place, CLERGY, "wool", 1000);
    spare(&rules, &mut place, THIRD, "wool", 1000);
    for pop in [CLERGY, THIRD] {
        place.pops[pop].stock[peat] = 0;
        place.pops[pop].stock[wood] = 0;
    }
    let supply = rules.goods[peat].category_supplied("fuel", 1);
    let owner_need = fuel::fuel_year_target(&rules, &place, &place.pops[CLERGY]).unwrap();
    place.pops[CLERGY].consumption.hearth_milli =
        u64::try_from(owner_need - u128::from(loads) * supply).unwrap();
    let buyer_need = fuel::fuel_year_target(&rules, &place, &place.pops[THIRD]).unwrap();
    place.pops[THIRD].consumption.hearth_milli = u64::try_from(buyer_need).unwrap();
    place.pops[THIRD].stock[peat] = 100;
    place.pops[THIRD].stock[good(&rules, "hardwood")] = 100;
    let first = cattle_farm(&rules, &mut place, 8, &[(CLERGY, 1)]);
    let second = cattle_farm(&rules, &mut place, 8, &[(CLERGY, 1)]);
    let buyer = cattle_farm(&rules, &mut place, 4, &[(THIRD, 1)]);
    (rules, place, [first, second, buyer], supply)
}

/// The heat of the fuel a farm was paid.
fn heat_paid(rules: &Rules, place: &PlaceState, farm: usize) -> u128 {
    rules
        .goods
        .iter()
        .enumerate()
        .map(|(index, item)| {
            u128::from(place.buildings[farm].stock[index]) * item.category_supplied("fuel", 1)
        })
        .sum()
}

#[test]
fn a_payment_in_one_fuel_spends_the_owners_want_for_the_other_fuel_too() {
    let (rules, mut place, [first, second, buyer], supply) = two_fuels_case(24);
    // One head costs nearly the whole shortfall in hardwood.
    set_price(&rules, &mut place, "cattle", 52);
    exchange(&rules, &mut place);
    assert_eq!(
        (
            head(&place, first),
            head(&place, second),
            head(&place, buyer)
        ),
        (7, 8, 5),
        "one sale meets the one fuel shortfall; the other farm does not sell for the other fuel"
    );
    assert!(
        heat_paid(&rules, &place, first) > 0 && heat_paid(&rules, &place, first) <= 24 * supply
    );
    assert_eq!(heat_paid(&rules, &place, second), 0);
}

#[test]
fn a_larger_fuel_shortfall_is_spent_by_heat_across_both_fuels_and_no_further() {
    // Forty-eight loads of peat of heat: two heads' worth, in either fuel, and no third.
    let (rules, mut place, [first, second, buyer], supply) = two_fuels_case(48);
    // At D=57 (ask 28_500), 2 heads cost 57_000 <= 28*2_003 + 1*1_002 = 57_086, paid across both
    // fuels (28 wood + 1 peat = 286_000 of the 288_000 fuel budget), exhausting both fuels so the
    // third farm does not sell.
    set_price(&rules, &mut place, "cattle", 57);
    let third = cattle_farm(&rules, &mut place, 8, &[(CLERGY, 1)]);
    exchange(&rules, &mut place);
    assert_eq!(
        (
            head(&place, first),
            head(&place, second),
            head(&place, third),
            head(&place, buyer)
        ),
        (7, 7, 8, 6)
    );
    let total_heat = heat_paid(&rules, &place, first) + heat_paid(&rules, &place, second);
    assert!(total_heat > 24 * supply && total_heat <= 48 * supply);
    assert_eq!(heat_paid(&rules, &place, third), 0);
}

/// Two homes with a farm each that keeps cattle and sheep, one with a cow past its standard and the other with a sheep.
fn barter() -> (Rules, PlaceState, [usize; 2], usize) {
    let mut rules = herd_rules();
    let sheep_method = shipped()
        .buildings
        .into_iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .into_iter()
        .find(|method| method.herding.as_deref() == Some("sheep"))
        .unwrap();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.herds
        .insert("sheep".into(), HerdCapacity { maximum: 10 });
    let sheep_method_index = farm.methods.len();
    farm.methods.push(sheep_method);
    let cattle = good(&rules, "cattle");
    let sheep = good(&rules, "sheep");
    rules.goods[sheep].base_price = rules.goods[cattle].base_price;
    let sheep_index = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "sheep")
        .unwrap();
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &[]);
    // The cattle ask 1_200_000 a head; a sheep is worth 1_275_000 to their seller.
    place.prices_milli[sheep] = 850_000;
    spare(&rules, &mut place, PEASANT, "oats", 1000);
    spare(&rules, &mut place, CLERGY, "oats", 1000);
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    let a = cattle_farm(&rules, &mut place, 8, &[(PEASANT, 1)]);
    let b = cattle_farm(&rules, &mut place, 6, &[(CLERGY, 1)]);
    for index in [a, b] {
        let farm = &mut place.buildings[index];
        farm.method_levels[sheep_method_index] = 1;
        farm.units += 1;
        farm.levels += 1;
        farm.level_records.push(LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: ck_economy_consumption::boat_wear::BoatWear::default(),
            paused: false,
            number: 1,
            method: u32::try_from(sheep_method_index).unwrap(),
            ground: Some("pasture".into()),
            paydays: MATURE_PAYDAYS,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        });
    }
    place.buildings[a].herds[sheep_index] = 6;
    place.buildings[b].herds[sheep_index] = 8;
    (rules, place, [a, b], sheep_index)
}

#[test]
fn ck881_sheep_in_poor_condition_pay_only_for_a_cow_that_is_worth_as_little() {
    let traded = |cow: u32, sheep: u32| {
        let (rules, mut place, [a, b], index) = barter();
        for (farm, species, points) in [(a, 0, cow), (b, index, sheep)] {
            let condition = herd_condition::Condition {
                points,
                ..Default::default()
            };
            let conditions = &mut place.buildings[farm].recipe_state.conditions;
            conditions.set(species, condition);
        }
        exchange(&rules, &mut place);
        place.buildings[a].herds[index] - 6
    };
    assert_eq!(traded(1_000_000, 1_000_000), 1);
    // A sheep at half is worth 956,250 to the seller, and the healthy cow asks 1,200,000.
    assert_eq!(traded(1_000_000, 500_000), 0);
    assert_eq!(traded(500_000, 500_000), 1);
}

#[test]
fn ck881_two_sheep_of_one_payment_join_the_herd_at_once() {
    let (rules, mut place, [a, b], index) = barter();
    // The buyer of the cow has a second farm with sheep past the standard, and the seller lacks two.
    let mut second = place.buildings[b].clone();
    second.herds[0] = 7;
    let c = place.buildings.len();
    place.buildings.push(second);
    for pop in &mut place.pops {
        let employment = pop.employment[b].clone();
        pop.employment.push(employment);
    }
    place.buildings[a].herds[index] = 5;
    for (farm, points) in [(b, 750_001), (c, 500_005)] {
        let condition = herd_condition::Condition {
            points,
            ..Default::default()
        };
        let conditions = &mut place.buildings[farm].recipe_state.conditions;
        conditions.set(index, condition);
    }
    let cattle = good(&rules, "cattle");
    place.prices_milli[cattle] = place.prices_milli[cattle] * 33 / 20;
    exchange(&rules, &mut place);
    let farms = [a, b, c].map(|farm| place.buildings[farm].herds[index]);
    assert_eq!((head(&place, a), farms), (7, [7, 7, 7]));
    // Five healthy ones and both. Brought one after the other, either way round, they would come to 892,857.
    let conditions = &place.buildings[a].recipe_state.conditions;
    assert_eq!(conditions.points(index), 892_858);
}

#[test]
fn funded_herds_barter_live_animals_for_live_animals() {
    let (rules, mut place, [a, b], sheep_index) = barter();
    let building_stocks = (
        place.buildings[a].stock.clone(),
        place.buildings[b].stock.clone(),
    );
    exchange(&rules, &mut place);
    assert_eq!(
        (head(&place, a), place.buildings[a].herds[sheep_index]),
        (7, 7)
    );
    assert_eq!(
        (head(&place, b), place.buildings[b].herds[sheep_index]),
        (7, 7)
    );
    assert_eq!(
        (
            place.buildings[a].stock.clone(),
            place.buildings[b].stock.clone()
        ),
        building_stocks
    );
}
