//! Bone and sheepskins from the butcher, and the class of handle material (CK-802).

use crate::food_draw::butcher_emergency;
use crate::{DailyConsumptionLedger, Rules};
use ck_economy::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use ck_economy::population;
use ck_economy_herds_upkeep::herd_condition;

fn prices(rules: &Rules) -> Vec<u64> {
    rules.goods.iter().map(|g| g.base_price * 1000).collect()
}

#[test]
fn ck802_an_emergency_slaughter_at_home_gives_bone_and_a_skin() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let [bone, skins] = ["bone", "sheepskins"].map(|id| good_at(&rules, id));
    for (species, pounds, given) in [(0, 100, 0), (1, 15, 0), (2, 12, 1)] {
        let mut state = shipped_production_fixture(&rules);
        let place = &mut state.places[0];
        place.buildings[0].herds = vec![0; rules.herd_species.len()];
        place.buildings[0].herds[species] = 1;
        place.pops[0].consumption.necessities_pm = 200;
        place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        let mut ledger = DailyConsumptionLedger {
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..DailyConsumptionLedger::default()
        };
        butcher_emergency(&rules, place, 0, 1, &mut ledger).unwrap();
        assert_eq!(ledger.herd_slaughter[species], 1);
        let made = (ledger.butchered[bone], ledger.butchered[skins]);
        assert_eq!(made, (pounds, given));
    }
}

#[test]
fn a_home_wears_a_pound_of_leather_eighty_days() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let leather = good_at(&rules, "leather");
    let pop = &mut state.places[0].pops[0];
    pop.cells = population::Population::default();
    pop.cells.men.adults = 8;
    pop.stock.fill(0);
    pop.stock[leather] = 3;
    pop.clothing_state =
        ck_economy::internal::consumption::state_records::body::ClothingState::default();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    // Eight people wear a pound out in ten days.
    for day in 0..30 {
        crate::clothing::consume(&rules, pop, &prices(&rules), &mut ledger).unwrap();
        assert_eq!(ledger.opened[leather], day / 10 + 1, "{day}");
    }
    assert_eq!(
        (pop.stock[leather], pop.clothing_state.balance_tenths),
        (0, 0)
    );
}

#[test]
fn ck886_an_emergency_slaughter_gives_a_thin_sheeps_whole_fleece() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let [mutton, wool] = ["mutton", "wool"].map(|id| good_at(&rules, id));
    for (points, pounds) in [(1_000_000, 34), (500_000, 25)] {
        let mut state = shipped_production_fixture(&rules);
        let place = &mut state.places[0];
        let farm = &mut place.buildings[0];
        farm.herds = vec![0; rules.herd_species.len()];
        farm.herds[2] = 1;
        farm.recipe_state.fleece.insert("sheep".into(), 12_000);
        let condition = herd_condition::Condition {
            points,
            ..Default::default()
        };
        farm.recipe_state.conditions.set(2, condition);
        place.pops[0].consumption.necessities_pm = 200;
        place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        let mut ledger = DailyConsumptionLedger {
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..DailyConsumptionLedger::default()
        };
        butcher_emergency(&rules, place, 0, 1, &mut ledger).unwrap();
        assert_eq!(
            (ledger.butchered[mutton], ledger.butchered[wool]),
            (pounds, 1)
        );
        assert!(
            place.buildings[0]
                .recipe_state
                .fleece
                .values()
                .all(|&left| left == 0)
        );
    }
}
