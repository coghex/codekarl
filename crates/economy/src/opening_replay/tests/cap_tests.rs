use super::*;
use crate::opening_replay::caps::CapTable;
use crate::{
    ReceiptCaps, RecipeInput, building_condition, building_good_cap, building_target_cap,
    daily_capacity, daily_production::receive_own_make, receive_building,
    receive_building_with_caps, receive_own_make_with_caps, receive_storehouse,
    receive_storehouse_with_caps, storehouse_good_cap,
};

fn live(rules: &Rules, building: &BuildingState, good: usize) -> (u64, u64) {
    (
        building_target_cap(rules, building, good).unwrap(),
        daily_capacity::good_cap(rules, building, good).unwrap(),
    )
}

fn held(
    table: &CapTable,
    rules: &Rules,
    index: usize,
    building: &BuildingState,
    good: usize,
) -> (u64, u64) {
    let source = table.at(index);
    (
        source.target(rules, building, good).unwrap(),
        source.own_make(rules, building, good).unwrap(),
    )
}

fn all_caps(table: &CapTable, rules: &Rules, place: &PlaceState) {
    let expected = place
        .buildings
        .iter()
        .map(|building| {
            (0..rules.goods.len())
                .map(|good| live(rules, building, good))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    assert!(expected.iter().flatten().any(|&(target, _)| target > 0));
    assert!(expected.iter().flatten().any(|&(target, _)| target == 0));
    for (index, (building, row)) in place.buildings.iter().zip(expected).enumerate() {
        for (good, expected) in row.into_iter().enumerate() {
            assert_eq!(held(table, rules, index, building, good), expected);
            assert_eq!(held(table, rules, index, building, good), expected);
        }
    }
}

#[test]
fn caps_match_before_and_after_replay_and_ignore_stock() {
    let rules = shipped();
    let (mut place, land) = shipped_place(&rules);
    let table = CapTable::default();
    all_caps(&table, &rules, &place);
    replay_place(&rules, &mut place, &land, 530_000, date(768, 10, 9, 0)).unwrap();
    all_caps(&table, &rules, &place);
    for amount in [0, 1_000_000] {
        for building in &mut place.buildings {
            if building.storehouse_accounts.is_none() {
                building.stock.fill(amount);
            }
        }
        all_caps(&table, &rules, &place);
    }
}

fn material(rules: &Rules, good: &crate::Good) -> bool {
    [
        "wood",
        "stone",
        "timber",
        "straw",
        "clay",
        "cut_stone",
        "lime",
        "tools",
    ]
    .iter()
    .any(|class| building_condition::building_class_supply(rules, good, class) != 0)
}

fn recipe_input(method: &crate::Method, good: &crate::Good) -> bool {
    let matches = |input: &RecipeInput| match input {
        RecipeInput::Good(id) => *id == good.id,
        RecipeInput::Class(id) => good.category_supplied(id, 1) != 0,
        RecipeInput::Butcher(_) | RecipeInput::Milk(_) | RecipeInput::Shear(_) => false,
    };
    method.recipes.iter().any(|recipe| {
        matches(&recipe.input)
            || recipe
                .extra_inputs
                .iter()
                .any(|extra| matches(&extra.input))
    })
}

fn add_level_case(rules: &Rules, building: &BuildingState) -> Option<(BuildingState, usize)> {
    if !matches!(
        building.kind.as_str(),
        "farm" | "wright" | "monastery" | "nunnery" | "demesne"
    ) {
        return None;
    }
    let def = rules
        .buildings
        .iter()
        .find(|def| def.id == building.kind)
        .unwrap();
    for record in &building.level_records {
        let method_index = record.method as usize;
        let method = &def.methods[method_index];
        if method.recipes.is_empty() {
            continue;
        }
        let mut changed = building.clone();
        let mut extra = record.clone();
        extra.number = changed
            .level_records
            .iter()
            .map(|r| r.number)
            .max()
            .unwrap()
            + 1;
        changed.level_records.push(extra);
        changed.method_levels[method_index] += 1;
        changed.levels += 1;
        changed.units += method.size_units;
        for (index, good) in rules.goods.iter().enumerate() {
            if !recipe_input(method, good)
                || material(rules, good)
                || matches!(crate::spoilage::keep_days(good.spoil_ppm), Some(Some(days)) if days < 366)
            {
                continue;
            }
            let (target, own) = live(rules, building, index);
            let (new_target, new_own) = live(rules, &changed, index);
            if target != new_target && own != new_own {
                return Some((changed, index));
            }
        }
    }
    None
}

#[test]
fn added_recipe_level_invalidates_both_warm_caps() {
    let rules = shipped();
    let (place, _) = shipped_place(&rules);
    let (before, after, good, fixture) = place
        .buildings
        .iter()
        .find_map(|building| {
            add_level_case(&rules, building)
                .map(|(after, good)| (building.clone(), after, good, "shipped place"))
        })
        .unwrap_or_else(|| {
            let before = farm(&rules, &[("brewing", 1)], "pasture");
            let (after, good) =
                add_level_case(&rules, &before).expect("brewing input has two changing caps");
            (before, after, good, "one-level brewing farm")
        });
    eprintln!(
        "A3a: {fixture}, {} {}, cap guard",
        before.kind, rules.goods[good].id
    );
    let table = CapTable::default();
    let old = held(&table, &rules, 0, &before, good);
    assert_eq!(old, live(&rules, &before, good));
    let expected = live(&rules, &after, good);
    assert_ne!(old.0, expected.0);
    assert_ne!(old.1, expected.1);
    assert_eq!(held(&table, &rules, 0, &after, good), expected);
}

fn with_repair(building: &BuildingState) -> BuildingState {
    let mut changed = building.clone();
    changed.condition.repair_intent = Some(building_condition::RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([(
            "straw".into(),
            building_condition::RepairAmount(ck_sim::exact_ratio::ExactRatio::from(12)),
        )]),
        plan: None,
    });
    changed
}

#[test]
fn repair_intent_invalidates_both_warm_caps() {
    let rules = shipped();
    let (place, _) = shipped_place(&rules);
    let straw = good(&rules, "straw");
    let (before, fixture) = place
        .buildings
        .iter()
        .find(|building| {
            let (target, own) = live(&rules, building, straw);
            let (new_target, new_own) = live(&rules, &with_repair(building), straw);
            target != new_target && own != new_own
        })
        .map_or_else(
            || {
                let mut building = building_state(&rules, "farm", 1, 1);
                building.units = 5;
                (building, "one-level farm of five units")
            },
            |building| (building.clone(), "shipped place"),
        );
    eprintln!("A3b: {fixture}, {} straw, cap guard", before.kind);
    let table = CapTable::default();
    let old = held(&table, &rules, 0, &before, straw);
    assert_eq!(old, live(&rules, &before, straw));
    let after = with_repair(&before);
    let expected = live(&rules, &after, straw);
    assert_ne!(old.0, expected.0);
    assert_ne!(old.1, expected.1);
    assert_eq!(held(&table, &rules, 0, &after, straw), expected);
}

#[test]
fn condition_value_invalidates_warm_perishable_target() {
    // The shipped spoilage modifiers belong to storage buildings. Give a
    // brewing farm a grain input that keeps for less than a year even in good condition.
    let mut rules = shipped();
    let barley = good(&rules, "barley");
    rules.goods[barley].spoil_ppm = 10_000;
    rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap()
        .spoil_pm
        .goods
        .insert("barley".into(), 500);
    let mut building = farm(&rules, &[("brewing", 1)], "pasture");
    let table = CapTable::default();
    let old = held(&table, &rules, 0, &building, barley);
    assert_eq!(old, live(&rules, &building, barley));
    building.condition.value = 0;
    let expected = live(&rules, &building, barley);
    assert_ne!(old.0, expected.0);
    assert_eq!(held(&table, &rules, 0, &building, barley), expected);
}

#[test]
fn failed_fill_leaves_no_cap() {
    let rules = shipped();
    let (place, _) = shipped_place(&rules);
    let mut building = place.buildings[0].clone();
    building.kind = "unknown-kind".into();
    let barley = good(&rules, "barley");
    let table = CapTable::default();
    let source = table.at(0);
    let target = building_target_cap(&rules, &building, barley).unwrap_err();
    let own = daily_capacity::good_cap(&rules, &building, barley).unwrap_err();
    for _ in 0..2 {
        assert_eq!(
            source.target(&rules, &building, barley),
            Err(target.clone())
        );
        assert_eq!(source.own_make(&rules, &building, barley), Err(own.clone()));
        let entries = table.entries.borrow();
        assert!(entries[&0].target.is_empty());
        assert!(entries[&0].own_make.is_empty());
    }
}

fn three_offers(
    building: &BuildingState,
    live_receipt: impl Fn(&mut BuildingState, u64) -> Result<u64, DataError>,
    cached_receipt: impl Fn(&mut BuildingState, u64) -> Result<u64, DataError>,
) {
    let mut direct = building.clone();
    let mut cached = building.clone();
    for (offer, expected) in [(1, Some(0)), (u64::MAX, None), (7, Some(7))] {
        let remainder = live_receipt(&mut direct, offer).unwrap();
        if let Some(expected) = expected {
            assert_eq!(remainder, expected);
        } else {
            assert!(remainder > 0 && remainder < offer);
        }
        assert_eq!(cached_receipt(&mut cached, offer), Ok(remainder));
        assert_eq!(cached, direct);
    }
}

#[test]
fn receipt_seams_preserve_fit_cut_and_refusal() {
    let rules = shipped();
    let (place, _) = shipped_place(&rules);
    let table = CapTable::default();
    // Find an ordinary building/good for which the numeric cap, rather than
    // volume, limits receipts, and there is room for the first and second offers.
    let (index, building, g) = place
        .buildings
        .iter()
        .enumerate()
        .find_map(|(index, building)| {
            if building.storehouse_accounts.is_some() {
                return None;
            }
            (0..rules.goods.len())
                .find(|&g| {
                    let cap = building_good_cap(&rules, building, g).unwrap();
                    if cap < 2
                        || cap == u64::MAX
                        || daily_capacity::good_cap(&rules, building, g).unwrap() != cap
                    {
                        return false;
                    }
                    let mut projected = building.clone();
                    receive_building(&rules, &mut projected, g, u64::MAX).unwrap() == u64::MAX - cap
                })
                .map(|g| (index, building, g))
        })
        .expect("a fixture building limited by its numeric cap");
    three_offers(
        building,
        |b, offer| receive_building(&rules, b, g, offer),
        |b, offer| receive_building_with_caps(&rules, b, g, offer, &table.at(index)),
    );
    three_offers(
        building,
        |b, offer| receive_own_make(&rules, b, g, offer),
        |b, offer| receive_own_make_with_caps(&rules, b, g, offer, &table.at(index)),
    );
    // The fixture assigns storehouse levels by production, so choose a good
    // in a group that actually has space instead of assuming a grain level.
    let (index, house, g) = place
        .buildings
        .iter()
        .enumerate()
        .filter(|(_, building)| building.storehouse_accounts.is_some())
        .find_map(|(index, house)| {
            rules.goods.iter().enumerate().find_map(|(g, item)| {
                crate::storehouse_group(&item.id)?;
                let cap = storehouse_good_cap(&rules, house, g).unwrap();
                if cap < 2 || cap == u64::MAX {
                    return None;
                }
                let mut projected = house.clone();
                let left = receive_storehouse(&rules, &mut projected, None, g, u64::MAX).unwrap();
                (left == u64::MAX - cap).then_some((index, house, g))
            })
        })
        .expect("a fixture storehouse group limited by its numeric cap");
    for account in [None, Some(0)] {
        three_offers(
            house,
            |b, offer| receive_storehouse(&rules, b, account, g, offer),
            |b, offer| receive_storehouse_with_caps(&rules, b, account, g, offer, &table.at(index)),
        );
    }
    three_offers(
        house,
        |b, offer| receive_own_make(&rules, b, g, offer),
        |b, offer| receive_own_make_with_caps(&rules, b, g, offer, &table.at(index)),
    );
}

struct FailingCaps;

fn cap_error() -> DataError {
    error("test cap source was called")
}

impl ReceiptCaps for FailingCaps {
    fn target(&self, _: &Rules, _: &BuildingState, _: usize) -> Result<u64, DataError> {
        Err(cap_error())
    }
    fn own_make(&self, _: &Rules, _: &BuildingState, _: usize) -> Result<u64, DataError> {
        Err(cap_error())
    }
}

#[test]
fn personal_receipt_can_return_before_asking_for_a_cap() {
    let rules = shipped();
    let (place, _) = shipped_place(&rules);
    let house = place
        .buildings
        .iter()
        .find(|b| b.storehouse_accounts.is_some())
        .unwrap();
    for g in [good(&rules, "straw"), rules.goods.len()] {
        let mut direct = house.clone();
        let mut supplied = house.clone();
        assert_eq!(
            receive_storehouse(&rules, &mut direct, Some(0), g, 12),
            Ok(12)
        );
        assert_eq!(
            receive_storehouse_with_caps(&rules, &mut supplied, Some(0), g, 12, &FailingCaps),
            Ok(12)
        );
        assert_eq!(&direct, house);
        assert_eq!(supplied, direct);
    }
}

#[test]
fn stock_and_make_errors_precede_cap_source() {
    let rules = shipped();
    let (place, _) = shipped_place(&rules);
    let building = place
        .buildings
        .iter()
        .find(|b| b.storehouse_accounts.is_none())
        .unwrap();
    let barley = good(&rules, "barley");
    let mut malformed = building.clone();
    malformed.stock.pop();
    let expected = receive_building(&rules, &mut malformed.clone(), barley, 7).unwrap_err();
    assert_ne!(expected, cap_error());
    assert_eq!(
        receive_building_with_caps(&rules, &mut malformed, barley, 7, &FailingCaps),
        Err(expected)
    );
    let mut malformed = building.clone();
    malformed
        .monthly_make
        .insert(u32::try_from(barley).unwrap(), malformed.stock[barley] + 1);
    let expected = receive_own_make(&rules, &mut malformed.clone(), barley, 7).unwrap_err();
    assert_ne!(expected, cap_error());
    assert_eq!(
        receive_own_make_with_caps(&rules, &mut malformed, barley, 7, &FailingCaps),
        Err(expected)
    );
}

#[test]
fn ck887_a_warm_cap_knows_the_open_feed_of_the_day() {
    let rules = shipped();
    let [peat, husks] = ["peat", "husks"].map(|id| good(&rules, id));
    let mut building = farm(&rules, &[("mixed_farming", 1)], "pasture");
    let warm = CapTable::default();
    let room = |table: &CapTable, building: &BuildingState| {
        table.at(0).capacity(&rules, building, peat).unwrap()
    };
    let bare = room(&warm, &building);
    for grams in [875, 1750, 0] {
        let holder = stored_feed::Holder::Share(0);
        let feed = stored_feed::tests::lying(&rules, husks, grams, 0);
        building.recipe_state.open_feed = [(holder, feed)].into();
        assert_eq!(room(&warm, &building), bare - u128::from(grams) * 8);
        assert_eq!(
            room(&CapTable::default(), &building),
            room(&warm, &building)
        );
    }
}
