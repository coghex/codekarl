//! CK-613: read-only room queries preserve the complete old projected receipt result.
use super::super::caps::CapTable;
use super::whole_window::shipped_place;
use super::*;
use crate::{
    ReceiptCaps, receive_building_with_caps, receive_own_make_with_caps,
    receive_storehouse_with_caps,
};

#[derive(Clone, Copy, Debug)]
enum Form {
    Building,
    Communal,
    Personal(usize),
    OwnMake,
}

struct Comparison<'a> {
    rules: &'a Rules,
    place: &'a PlaceState,
    receipts: &'a Receipts,
    index: usize,
}

impl Comparison<'_> {
    fn reference(
        &self,
        form: Form,
        g: usize,
        offer: u64,
        caps: &impl ReceiptCaps,
    ) -> Result<u64, DataError> {
        let mut projected = self
            .receipts
            .building_projection(self.rules, self.place, self.index)?;
        let leftover = match form {
            Form::Building => {
                receive_building_with_caps(self.rules, &mut projected, g, offer, caps)
            }
            Form::Communal => {
                receive_storehouse_with_caps(self.rules, &mut projected, None, g, offer, caps)
            }
            Form::Personal(pop) => {
                receive_storehouse_with_caps(self.rules, &mut projected, Some(pop), g, offer, caps)
            }
            Form::OwnMake => receive_own_make_with_caps(self.rules, &mut projected, g, offer, caps),
        }?;
        Ok(offer - leftover)
    }

    fn projected(
        &self,
        form: Form,
        g: usize,
        offer: u64,
        caps: &impl ReceiptCaps,
    ) -> Result<u64, DataError> {
        let projected = self
            .receipts
            .projected_stock(self.rules, self.place, self.index)?;
        let building = &self.place.buildings[self.index];
        match form {
            Form::Building => projected.building_accepts(self.rules, building, g, offer, caps),
            Form::Communal => {
                projected.storehouse_accepts(self.rules, building, None, g, offer, caps)
            }
            Form::Personal(pop) => {
                projected.storehouse_accepts(self.rules, building, Some(pop), g, offer, caps)
            }
            Form::OwnMake => projected.own_make_accepts(self.rules, building, g, offer, caps),
        }
    }

    fn compare(
        &self,
        form: Form,
        g: usize,
        offer: u64,
        old_caps: &impl ReceiptCaps,
        new_caps: &impl ReceiptCaps,
    ) -> Result<u64, DataError> {
        let expected = self.reference(form, g, offer, old_caps);
        let actual = self.projected(form, g, offer, new_caps);
        assert_eq!(
            actual, expected,
            "building {}, {form:?}, good {g}, offer {offer}",
            self.index
        );
        actual
    }
    fn compare_checked(
        &self,
        form: Form,
        g: usize,
        offer: u64,
        old_caps: &impl ReceiptCaps,
        new_caps: &impl ReceiptCaps,
    ) -> Result<u64, DataError> {
        let before = self.place.clone();
        let receipts = self.receipts.clone();
        let result = self.compare(form, g, offer, old_caps, new_caps);
        assert_eq!(&before, self.place);
        assert_eq!(&receipts, self.receipts);
        result
    }
}

fn every_room(rules: &Rules, place: &PlaceState, receipts: &Receipts) {
    assert!(
        place
            .buildings
            .iter()
            .any(|b| b.storehouse_accounts.is_none())
    );
    assert!(place.buildings.iter().any(|b| {
        b.storehouse_accounts
            .as_ref()
            .is_some_and(|a| !a.pops.is_empty())
    }));
    let before = place.clone();
    let books = receipts.clone();
    let old_caps = CapTable::default();
    let new_caps = CapTable::default();
    let mut branches = [false; 4];
    let mut bounded = false;
    let mut zero = false;
    for (index, building) in place.buildings.iter().enumerate() {
        let compare = Comparison {
            rules,
            place,
            receipts,
            index,
        };
        for g in 0..rules.goods.len() {
            for (branch, form) in [
                Form::OwnMake,
                Form::Building,
                Form::Communal,
                Form::Personal(0),
            ]
            .into_iter()
            .enumerate()
            {
                let room =
                    compare.compare(form, g, u64::MAX, &old_caps.at(index), &new_caps.at(index));
                if let Ok(room) = room {
                    branches[branch] |= match form {
                        Form::Building => building.storehouse_accounts.is_none(),
                        Form::Communal | Form::Personal(_) => {
                            building.storehouse_accounts.is_some()
                        }
                        Form::OwnMake => true,
                    };
                    bounded |= room > 0 && room < u64::MAX;
                    zero |= room == 0;
                }
                let room = room.unwrap_or(0);
                for offer in [0, 1, room, room.saturating_add(1)] {
                    let _ =
                        compare.compare(form, g, offer, &old_caps.at(index), &new_caps.at(index));
                }
            }
        }
    }
    assert!(branches.into_iter().all(|met| met));
    assert!(bounded && zero);
    assert_eq!(&before, place);
    assert_eq!(&books, receipts);
}

#[test]
fn every_room_agrees_before_and_after_replay_with_booked_receipts() {
    let rules = shipped();
    let (mut place, land) = shipped_place(&rules);
    let start = date(768, 10, 9, 0);
    for replayed in [false, true] {
        if replayed {
            replay_place(&rules, &mut place, &land, 530_000, start).unwrap();
        }
        let mut receipts = Receipts::new(&rules, &place);
        every_room(&rules, &place, &receipts);
        let empty = receipts.clone();
        let mut booked = 0;
        for b in 0..place.buildings.len() {
            for g in 0..rules.goods.len() {
                if receipts
                    .route_operational(
                        &rules,
                        &place,
                        &mut WorkersPart::new(&rules, &place).unwrap(),
                        b,
                        Origin::Raw,
                        (g, 1),
                    )
                    .unwrap()
                    == 0
                {
                    booked += 1;
                    break;
                }
            }
        }
        assert!(booked > 0);
        assert_ne!(receipts, empty);
        every_room(&rules, &place, &receipts);
    }
}

struct FailingCaps;

impl ReceiptCaps for FailingCaps {
    fn target(&self, _: &Rules, _: &BuildingState, _: usize) -> Result<u64, DataError> {
        Err(error("test cap source was called"))
    }

    fn own_make(&self, _: &Rules, _: &BuildingState, _: usize) -> Result<u64, DataError> {
        Err(error("test cap source was called"))
    }
}

#[test]
fn projection_errors_precede_receipt_caps_even_on_zero_offer() {
    let rules = shipped();
    let (mut place, _) = shipped_place(&rules);
    let building = place
        .buildings
        .iter()
        .position(|b| b.storehouse_accounts.is_none())
        .unwrap();
    let house = place
        .buildings
        .iter()
        .position(|b| b.storehouse_accounts.is_some())
        .unwrap();
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    let mut receipts = Receipts::new(&rules, &place);
    place.buildings[building].stock[barley] = u64::MAX;
    receipts.today_own_make[building][barley] = 1;
    for form in [
        Form::Building,
        Form::OwnMake,
        Form::Personal(0),
        Form::Communal,
    ] {
        let compare = Comparison {
            rules: &rules,
            place: &place,
            receipts: &receipts,
            index: building,
        };
        assert_eq!(
            compare.compare_checked(form, oats, 0, &FailingCaps, &FailingCaps),
            Err(error("physical units overflow"))
        );
    }
    receipts.today_own_make[building][barley] = 0;
    receipts.today_own_make[building].pop();
    let compare = Comparison {
        rules: &rules,
        place: &place,
        receipts: &receipts,
        index: building,
    };
    assert_eq!(
        compare.compare_checked(Form::Building, oats, 0, &FailingCaps, &FailingCaps),
        Err(error("goods dimensions do not match"))
    );

    // Both receipt rows agree with a malformed ordinary stock length. The
    // projection succeeds, then the ordinary receipt shape check fails.
    place.buildings[building].stock.pop();
    let mut short_rules = rules.clone();
    short_rules.goods.pop();
    let short_receipts = Receipts::new(&short_rules, &place);
    let compare = Comparison {
        rules: &rules,
        place: &place,
        receipts: &short_receipts,
        index: building,
    };
    let actual = compare.compare_checked(Form::Building, oats, 1, &FailingCaps, &FailingCaps);
    assert_ne!(actual, Err(error("test cap source was called")));
    assert!(actual.is_err());

    let accounts = place.buildings[house].storehouse_accounts.as_mut().unwrap();
    accounts.pops[0][oats] = u64::MAX;
    accounts.communal[oats] = 1;
    let compare = Comparison {
        rules: &rules,
        place: &place,
        receipts: &receipts,
        index: house,
    };
    let result = compare.compare_checked(Form::Personal(0), barley, 0, &FailingCaps, &FailingCaps);
    assert!(result.is_err());
    assert_ne!(result, Err(error("test cap source was called")));
}

#[test]
fn early_returns_missing_accounts_and_cleared_monthly_make_match() {
    let mut rules = shipped();
    let oats = good(&rules, "oats");
    // This fixture must have positive grain room before testing the missing
    // account branch. The shipped place need not have grain store levels.
    rules.goods[oats].pop_limit_milli = 100_000;
    rules.goods[oats].volume_ml = 1;
    let (mut place, _) = shipped_place(&rules);
    let index = storehouse(&rules, &mut place);
    let ordinary = place
        .buildings
        .iter()
        .position(|b| b.storehouse_accounts.is_none())
        .unwrap();
    let receipts = Receipts::new(&rules, &place);
    let straw = good(&rules, "straw");
    for index in [index, ordinary] {
        let compare = Comparison {
            rules: &rules,
            place: &place,
            receipts: &receipts,
            index,
        };
        for g in [straw, rules.goods.len()] {
            assert_eq!(
                compare.compare_checked(
                    Form::Personal(usize::MAX),
                    g,
                    12,
                    &FailingCaps,
                    &FailingCaps
                ),
                Ok(0)
            );
        }
    }
    let compare = Comparison {
        rules: &rules,
        place: &place,
        receipts: &receipts,
        index,
    };
    let caps = crate::LiveCaps;
    assert!(
        compare
            .reference(Form::Personal(0), oats, 1, &caps)
            .unwrap()
            > 0
    );
    assert_eq!(
        compare.compare_checked(Form::Personal(usize::MAX), oats, 0, &caps, &caps),
        Ok(0)
    );
    assert!(
        compare
            .compare_checked(Form::Personal(usize::MAX), oats, 1, &caps, &caps)
            .is_err()
    );

    // A positive offer to an absent account is also harmless when the
    // physical holding already fills its good cap.
    let house = &mut place.buildings[index];
    house.storehouse_accounts.as_mut().unwrap().communal[oats] = u64::MAX;
    house.stock[oats] = u64::MAX;
    let compare = Comparison {
        rules: &rules,
        place: &place,
        receipts: &receipts,
        index,
    };
    assert_eq!(
        compare.compare_checked(Form::Personal(usize::MAX), oats, 1, &caps, &caps),
        Ok(0)
    );

    place.buildings[ordinary]
        .monthly_make
        .insert(u32::try_from(oats).unwrap(), u64::MAX);
    let before = place.clone();
    let compare = Comparison {
        rules: &rules,
        place: &place,
        receipts: &receipts,
        index: ordinary,
    };
    let result = compare.compare_checked(Form::OwnMake, oats, 1, &caps, &caps);
    assert!(result.is_ok());
    assert_eq!(place, before);
}
