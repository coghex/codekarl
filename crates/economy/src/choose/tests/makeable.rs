//! What the vehicles of a plan are made of and whether the trader can pay for it (CK-731 A).

use super::super::makeable::Supply;
use super::*;
use crate::fixtures::{good, place, rules_with, set_price};

/// A trader at a place where wood costs 10, an ox 30, a hide 10 and honey 1.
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
            animals: vec![Supply::default(); rules.herd_species.len()],
            spare: vec![0; rules.goods.len()],
        };
        let mut case = Self {
            rules,
            place,
            makeable,
        };
        // Others offer an ox and four hides.
        case.makeable.animals[0].others = 1;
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
    let wood = &parts[0].goods[0];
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
