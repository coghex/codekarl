//! What the vehicles of a plan are made of and whether the trader can pay for it (CK-731 A).

use super::super::makeable::{Herds, Supply};
use super::*;
use crate::animal_lots::{AnimalLot, Stand};
use crate::fixtures::{good, place, rules_with, set_price};

/// A trader at a place where wood costs 10, an ox 30, a hide 10 and honey 1.
/// One animal at a building, in this condition.
fn lot(building: usize, points: u32) -> AnimalLot {
    AnimalLot {
        from: Stand::Building(building),
        points,
        heads: 1,
    }
}

struct Case {
    rules: Rules,
    place: PlaceState,
    makeable: Makeable,
}

impl Case {
    fn new() -> Self {
        let rules = rules_with(&["ox_cart", "currach"]);
        let mut place = place(&rules, 1);
        for (id, price) in [
            ("hardwood", 10),
            ("cattle", 30),
            ("hides", 10),
            ("honey", 1),
        ] {
            set_price(&rules, &mut place, id, price);
        }
        let makeable = Makeable {
            goods: vec![Supply::default(); rules.goods.len()],
            animals: vec![Herds::default(); rules.herd_species.len()],
            spare: vec![0; rules.goods.len()],
            spare_animals: vec![Vec::new(); rules.herd_species.len()],
        };
        let mut case = Self {
            rules,
            place,
            makeable,
        };
        // Others offer an ox and four hides.
        case.makeable.animals[0].others = vec![lot(9, 1_000_000)];
        case.supply("hides", 0, 4);
        case
    }

    /// The trader has `own` of a good, all of it spare, and others offer the rest.
    fn supply(&mut self, id: &str, own: u128, others: u128) {
        let good = good(&self.rules, id);
        self.makeable.goods[good] = Supply { own, others };
        self.makeable.spare[good] = own;
    }

    fn parts(&self, kinds: &[&str]) -> Option<Vec<VehicleParts>> {
        let kinds: Vec<usize> = kinds
            .iter()
            .map(|id| {
                let mut vehicles = self.rules.vehicles.iter();
                vehicles.position(|kind| kind.id == *id).unwrap()
            })
            .collect();
        self.makeable
            .parts(&self.rules, &self.place, &kinds)
            .unwrap()
    }
}

#[test]
fn what_is_built_into_the_vehicle_pays_for_none_of_its_other_parts() {
    // An ox cart takes four wood and an ox. All the trader has to spare is the wood.
    let mut case = Case::new();
    case.supply("hardwood", 4, 0);
    assert_eq!(case.parts(&["ox_cart"]), None);
    case.supply("honey", 29, 0);
    assert_eq!(case.parts(&["ox_cart"]), None);
    case.supply("honey", 30, 0);
    assert!(case.parts(&["ox_cart"]).is_some());
    // Of the wood it has three: the fourth is bought with the ox, for 40.
    case.supply("hardwood", 3, 1);
    case.supply("honey", 39, 0);
    assert_eq!(case.parts(&["ox_cart"]), None);
    case.supply("honey", 40, 0);
    let parts = case.parts(&["ox_cart"]).unwrap();
    let (_, wood) = &parts[0].goods[0];
    assert_eq!((wood.units, wood.own), (4, 3));
}

#[test]
fn a_cart_and_a_boat_need_the_wood_and_the_pay_for_both() {
    let both = ["ox_cart", "currach"];
    let outcome = |wood, honey| {
        let mut case = Case::new();
        case.supply("hardwood", wood, 0);
        case.supply("honey", honey, 0);
        both.map(|kind| case.parts(&[kind]).is_some())
            .into_iter()
            .chain([case.parts(&both).is_some()])
            .collect::<Vec<_>>()
    };
    assert_eq!(outcome(4, 70), [true, true, false], "wood for one");
    // The ox costs 30 and the hides 40. Wood that is over pays as well, so the trader has just enough of it.
    assert_eq!(outcome(8, 69), [true, true, false], "pay for one");
    assert_eq!(outcome(8, 70), [true, true, true]);
}

#[test]
fn ck881_an_ox_in_poor_condition_costs_a_trader_less_and_pays_for_less() {
    // The trader has the wood. The others offer an ox at half of full condition and a healthy one.
    let mut case = Case::new();
    case.supply("hardwood", 4, 0);
    let ox = trade::good_index(&case.rules, "cattle").unwrap();
    let price = price(&case.place, ox);
    case.makeable.animals[0].others = vec![lot(7, 500_000), lot(8, 1_000_000)];
    case.supply("honey", 22, 0);
    assert_eq!(case.parts(&["ox_cart"]), None);
    case.supply("honey", 23, 0);
    let cost = |parts: Option<Vec<VehicleParts>>| {
        let parts = parts.unwrap();
        let animals = parts.iter().flat_map(|cart| &cart.animals);
        animals.map(|part| part.worth(price)).collect::<Vec<_>>()
    };
    // The cheaper one comes first, at 22.5.
    assert_eq!(cost(case.parts(&["ox_cart"])), [22_500]);
    case.supply("hardwood", 8, 0);
    case.supply("honey", 53, 0);
    let carts = case.parts(&["ox_cart", "ox_cart"]);
    assert_eq!(cost(carts), [22_500, 30_000]);
    // Its own goes into the cart at its own worth. Another that it can spare pays as little as it is worth.
    case.makeable.animals[0].own = vec![lot(1, 0)];
    assert_eq!(cost(case.parts(&["ox_cart"])), [15_000]);
    case.supply("honey", 0, 0);
    case.supply("hardwood", 4, 0);
    case.makeable.animals[0].own = Vec::new();
    case.makeable.spare[ox] = 1;
    for (points, enough) in [(0, false), (500_000, true)] {
        case.makeable.spare_animals[0] = vec![lot(1, points)];
        assert_eq!(case.parts(&["ox_cart"]).is_some(), enough);
    }
}

#[test]
fn ck881_oxen_are_priced_in_the_order_in_which_they_go_to_the_vehicle() {
    // Three farms in the building order with one cow past harness each: healthy, half, healthy.
    let rules = rules_with(&["ox_cart"]);
    let mut place = place(&rules, 1);
    let farms = [1_000_000, 500_000, 1_000_000].map(|points| {
        let farm = crate::swap_tests::cattle_farm(&rules, &mut place, 1, &[(0, 1)]);
        let condition = crate::herd_condition::Condition {
            points,
            ..Default::default()
        };
        let conditions = &mut place.buildings[farm].recipe_state.conditions;
        conditions.set(0, condition);
        AnimalLot {
            from: Stand::Building(farm),
            points,
            heads: 1,
        }
    });
    let ownership = vec![vec![1]; place.buildings.len()];
    let herds = place.buildings.iter();
    let unlocked = herds.map(|farm| farm.herds.clone()).collect::<Vec<_>>();
    let lots = trade::own_lots(&place, &ownership, &unlocked, &[0], (0, 0), 3).unwrap();
    assert_eq!(lots, farms);
    let mut herds = Herds {
        own: lots,
        others: Vec::new(),
    };
    let chosen = herds.draw(0, 2).unwrap();
    assert_eq!(chosen.worth(2400), 4200);
    assert_eq!(herds.own, farms[2..]);
}

#[test]
fn ck881_an_ox_for_the_vehicle_leaves_the_others_to_pay_as_they_stand() {
    let mut case = Case::new();
    case.supply("hardwood", 0, 4);
    case.makeable.animals[0].own = vec![lot(2, 1_000_000)];
    // The healthy one at the second farm goes into the cart. The one at the first, worth 22.5, is left for four of timber at 10.
    case.makeable.spare_animals[0] = vec![lot(1, 500_000), lot(2, 1_000_000)];
    assert_eq!(case.parts(&["ox_cart"]), None);
    case.supply("honey", 17, 0);
    assert_eq!(case.parts(&["ox_cart"]), None);
    case.supply("honey", 18, 0);
    assert!(case.parts(&["ox_cart"]).is_some());
}

#[test]
fn ck881_an_ox_of_a_given_up_job_counts_for_what_it_is_worth() {
    let rules = rules_with(&["ox_cart"]);
    for (points, credited) in [(1_000_000, 2400), (500_000, 1800)] {
        let mut place = place(&rules, 1);
        let mut animals = vec![0; rules.herd_species.len()];
        animals[0] = 1;
        let mut job = crate::Job {
            number: 7,
            pop: 0,
            kind: crate::JobKind::Held {
                origin: animals.clone(),
            },
            made: 0,
            need_goods: vec![0; rules.goods.len()],
            need_animals: vec![0; rules.herd_species.len()],
            stock: vec![0; rules.goods.len()],
            animals,
            fleece: BTreeMap::new(),
            conditions: crate::herd_condition::Conditions::default(),
            hands: None,
            given_up: Some(0),
        };
        let condition = crate::herd_condition::Condition {
            points,
            ..Default::default()
        };
        job.conditions.set(0, condition);
        place.trade.jobs.push(job);
        let view = swap::trader_view(&rules, &place, 0).unwrap();
        let ox = trade::good_index(&rules, "cattle").unwrap();
        assert_eq!(view.spare[ox], 1);
        let held = AnimalLot {
            from: Stand::Job(7),
            points,
            heads: 1,
        };
        assert_eq!(view.spare_animals[0], [held]);
        assert_eq!(
            crate::animal_lots::worth(&view.spare_animals[0], 2400),
            credited
        );
    }
}
