//! Housing allocation, priority and live month-boundary view.

use crate::rent_collection::collect_monthly_rent;
use crate::{PlaceProductionLedger, total_stored_goods};
use ck_economy::fixtures::nobles::Tenant;
use ck_economy::fixtures::nobles::good;
use ck_economy::fixtures::nobles::paid_and_short;
use ck_economy::fixtures::nobles::place_of;
use ck_economy::fixtures::nobles::rules_with_small_housing;
use ck_economy::{MonthlyCounters, housing_fill};

#[test]
fn two_pops_two_buildings_each_with_one_spare_place_only_the_demesne_tenant_pays() {
    let rules = rules_with_small_housing();
    let prices = [("oats", 2000), ("barley", 1000)];
    let place =
        |tenants: Vec<Tenant>| place_of(&rules, &[("demesne", 1), ("farm", 1)], tenants, &prices);
    let labourer = || Tenant::new("labourer", "a", 1).with_stock(&[("oats", 10)]);
    let peasant = || Tenant::new("peasant", "b", 1).with_stock(&[("barley", 10)]);

    let fill = housing_fill(&rules, &place(vec![labourer(), peasant()]), 0).unwrap();
    assert_eq!(
        fill.housed,
        [[1, 0], [0, 1]],
        "the first pop takes the first building on the tie"
    );
    assert_eq!(fill.building_occupants, [1, 1]);
    assert_eq!(
        fill.pops.iter().map(|pop| pop.basic).collect::<Vec<_>>(),
        [1, 1]
    );

    // Flagged pops come after the others in the tie order: the peasant, unflagged, takes the demesne.
    let flagged_first = place(vec![labourer().flagged(), peasant()]);
    let fill = housing_fill(&rules, &flagged_first, 0).unwrap();
    assert_eq!(fill.housed, [[0, 1], [1, 0]]);

    // Rent: only the person in the demesne pays; the farm's tenant pays nothing.
    let mut place = place(vec![labourer(), peasant()]);
    let fill = housing_fill(&rules, &place, 0).unwrap();
    let mut ledger =
        PlaceProductionLedger::new("fixture", rules.goods.len(), rules.herd_species.len());
    ledger.stock_after = total_stored_goods(&rules, &place).unwrap();
    collect_monthly_rent(&rules, &mut place, &fill, 30, &mut ledger).unwrap();
    assert_eq!(
        paid_and_short(&place.pops[0]),
        (2000, 1000),
        "3 due, one unit of oats at 2"
    );
    assert_eq!(place.pops[1].counters.current, MonthlyCounters::default());
    assert_eq!(place.pops[1].stock[good(&rules, "barley")], 10);
}
