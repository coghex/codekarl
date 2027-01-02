//! Tests for fuel balances.

use super::*;

#[test]
fn saved_fuel_state_refuses_each_invalid_field_with_pop_location() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    assert!(validate_fuel_state(&rules, &state).is_ok());
    state.places[0].pops[0].consumption.hearth_milli = 1000;
    let error = validate_fuel_state(&rules, &state).unwrap_err();
    assert!(error.entry.contains("pops.0.fuel.hearth"));
    assert!(error.problem.contains("1000"));
    state.places[0].pops[0].consumption.hearth_milli = 999;
    state.places[0].pops[0].consumption.fuel_burned_month = 2;
    state.places[0].pops[0].consumption.fuel_need_month = 1;
    assert!(
        validate_fuel_state(&rules, &state)
            .unwrap_err()
            .entry
            .contains("burned")
    );
    state.places[0].pops[0].consumption.fuel_burned_month = 1;
    state.places[0].pops[0].consumption.fuel_death_carry = 12_000_000;
    assert!(
        validate_fuel_state(&rules, &state)
            .unwrap_err()
            .entry
            .contains("death_carry")
    );
    let pop = &mut state.places[0].pops[0];
    pop.consumption.fuel_death_carry = 0;
    pop.stock.fill(0);
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 1;
    let error = validate_fuel_state(&rules, &state).unwrap_err();
    assert!(error.entry.contains("pops.0.fuel.comfort"));
}

#[test]
fn fuel_method_data_refuses_missing_zero_and_misplaced_cell_limits() {
    for (index, cells) in [
        (2, None),
        (2, Some(0)),
        (3, None),
        (3, Some(0)),
        (0, Some(1)),
        (1, Some(1)),
    ] {
        let mut rules = shipped_rules();
        with_farm_wood(&mut rules);
        rules.buildings[0].methods[index].cells_per_level = cells;
        let error = rules.validate("fixture").unwrap_err();
        assert!(error.entry.contains("cells_per_level"), "{error}");
    }
}

#[test]
fn shipped_fuel_goods_have_the_authored_properties() {
    let rules = shipped_rules();
    for (id, tags, supply, (unit, weight), volume, price, cap) in [
        (
            "hardwood",
            vec!["wood", "fuel", "roundwood", "container", "handle"],
            1000,
            ("load", 50_000),
            100_000,
            10,
            45_000,
        ),
        (
            "peat",
            vec!["fuel"],
            700,
            ("load", 50_000),
            150_000,
            6,
            60_000,
        ),
        (
            "brushwood",
            vec!["wood", "fuel"],
            250,
            ("faggot", 15_000),
            100_000,
            2,
            20_000,
        ),
    ] {
        let good = &rules.goods[good_at(&rules, id)];
        assert_eq!(good.tags, tags);
        assert_eq!(good.supplies["fuel"], supply);
        assert_eq!(
            (
                good.unit.as_str(),
                good.weight_g,
                good.volume_ml,
                good.base_price,
                good.pop_limit_milli
            ),
            (unit, weight, volume, price, cap)
        );
        assert!(good.stacked_outside);
        assert_eq!(
            (
                good.hunger_centi,
                good.necessities_centi,
                good.niceties_centi,
                good.luxuries_centi
            ),
            (0, 0, 0, 0)
        );
    }
}
