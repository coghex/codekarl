//! CK-684: in the year before the start a craft workshop is filled to a month of work and a year of its other needs.
use super::*;
use crate::building_target_cap;
use crate::supply::reserve::{YearlyNeeds, workshop_lacks};

const CAMP: usize = 0;
const SHOP: usize = 1;
const PILE: usize = 2;

fn staffed(rules: &Rules, kind: &str, levels: u32, ground: Option<&str>) -> BuildingState {
    let mut building = building_state(rules, kind, levels, 1);
    building.method_levels[0] = levels;
    sync_levels(rules, &mut building);
    for record in &mut building.level_records {
        record.ground = ground.map(Into::into);
    }
    let def = rules.buildings.iter().find(|b| b.id == kind).unwrap();
    let jobs = crate::level_job_pools(def, &building.method_levels)
        .unwrap()
        .iter()
        .map(|pool| (pool.job.id.clone(), pool.places))
        .collect::<BTreeMap<_, _>>();
    building.employment[0] = Employment {
        workers: jobs.values().sum(),
        jobs,
        ..Employment::default()
    };
    building
}

/// A camp and `shops`, all with their full number of workers, beside one household of a thousand peasants.
fn beside_a_camp(rules: &Rules, shops: &[&str]) -> PlaceState {
    let mut place = place(rules, 1);
    place
        .buildings
        .push(staffed(rules, "lumber_camp", 2, Some("forest")));
    for kind in shops {
        place.buildings.push(staffed(rules, kind, 1, None));
    }
    place.pops[0].employment = place
        .buildings
        .iter()
        .map(|building| building.employment[0].clone())
        .collect();
    place
}

/// The room of a workshop for `good` when it holds `held`: for its month of work, and in all.
fn room(rules: &Rules, place: &PlaceState, held: &[(usize, u64)], good: usize) -> (u64, u64) {
    let prices = rules.goods.iter().map(|g| g.base_price).collect::<Vec<_>>();
    let mut stock = vec![0; rules.goods.len()];
    for &(good, units) in held {
        stock[good] = units;
    }
    let shop = &place.buildings[SHOP];
    let needs = YearlyNeeds::with_a_year_of_ore(rules, shop, place.supply_year, &prices).unwrap();
    let lacks = workshop_lacks(rules, shop, &needs, &prices, &stock).unwrap();
    (lacks.month.room(good).unwrap(), lacks.room(good).unwrap())
}

/// Offer `amount` from the camp, whose own store has no room for it, and return what the workshop takes.
fn taken(
    rules: &Rules,
    place: &PlaceState,
    receipts: &mut Receipts,
    good: usize,
    amount: u64,
) -> u64 {
    amount
        - receipts
            .route_operational(
                rules,
                place,
                &mut WorkersPart::new(rules, place).unwrap(),
                CAMP,
                Origin::Raw,
                (good, amount),
            )
            .unwrap()
}

fn fill_the_camp(rules: &Rules, place: &mut PlaceState, goods: &[usize]) {
    for &good in goods {
        let cap = crate::daily_capacity::good_cap(rules, &place.buildings[CAMP], good).unwrap();
        place.buildings[CAMP].stock[good] = cap;
    }
}

#[test]
fn workshops_hold_a_month_of_wood_and_make_as_much_while_homes_get_the_rest() {
    let rules = shipped();
    let (wood, beams, charcoal) = (
        good(&rules, "hardwood"),
        good(&rules, "hewn_timber_hard"),
        good(&rules, "charcoal"),
    );
    let place = beside_a_camp(&rules, &["wright", "charcoal_pile"]);
    let land = LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 100)]),
        fertility_pm: BTreeMap::from([("forest".into(), 100_000)]),
        fertile_cells: 100,
        ..LandCounts::default()
    };
    // The year that ends in each month of 769. Wood is felled from November to February, 200 loads a day.
    for month in 1..=12 {
        let mut place = place.clone();
        let ledger =
            replay_place(&rules, &mut place, &land, 530_000, date(769, month, 9, 0)).unwrap();
        assert!(place.buildings[SHOP].stock[wood] <= 751, "month {month}");
        assert!(place.buildings[PILE].stock[wood] <= 640, "month {month}");
        // The same as when they were filled to a year of wood. Their own stores have the shipped size, about 60 days of make, and
        // are full before the felling ends, so a month of wood stops neither.
        assert!((611..=615).contains(&ledger.gross_produced[beams]));
        assert_eq!(ledger.gross_produced[charcoal], 976);
        // Of 24,000 loads felled the two would hold about 17,000.
        assert!(place.pops[0].stock[wood] > 13_000, "month {month}");
    }
}

#[test]
fn one_walk_counts_every_load_once() {
    let rules = shipped();
    let wood = good(&rules, "hardwood");
    let mut place = beside_a_camp(&rules, &["wright"]);
    fill_the_camp(&rules, &mut place, &[wood]);
    // 750 loads for thirty days of work and one for a year of upkeep.
    for (held, month, both) in [(0, 750, 751), (750, 0, 1), (751, 0, 0)] {
        assert_eq!(room(&rules, &place, &[(wood, held)], wood), (month, both));
        place.buildings[SHOP].stock[wood] = held;
        let mut receipts = Receipts::new(&rules, &place);
        assert_eq!(taken(&rules, &place, &mut receipts, wood, 5000), both);
        assert_eq!(taken(&rules, &place, &mut receipts, wood, 5000), 0);
    }
    // Wood of another kind that came the same day counts towards the same lack.
    let mut rules = rules;
    let peat = good(&rules, "peat");
    rules.goods[peat].tags.push("roundwood".into());
    rules.invalidate_derived_caches();
    fill_the_camp(&rules, &mut place, &[wood, peat]);
    place.buildings[SHOP].stock[wood] = 0;
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(taken(&rules, &place, &mut receipts, peat, 300), 300);
    assert_eq!(taken(&rules, &place, &mut receipts, wood, 5000), 451);
}

#[test]
fn a_bloomery_takes_a_year_of_ore_and_a_month_of_charcoal() {
    let rules = shipped();
    let (ore, charcoal) = (good(&rules, "bog_ore"), good(&rules, "charcoal"));
    let mut place = beside_a_camp(&rules, &["bloomery"]);
    fill_the_camp(&rules, &mut place, &[ore, charcoal]);
    let year = |good| building_target_cap(&rules, &place.buildings[SHOP], good).unwrap();
    let mut receipts = Receipts::new(&rules, &place);
    assert_eq!(taken(&rules, &place, &mut receipts, ore, 50_000), year(ore));
    let month = taken(&rules, &place, &mut receipts, charcoal, 50_000);
    assert_eq!(month, room(&rules, &place, &[], charcoal).0);
    assert!(month * 12 <= year(charcoal) + 12);
}
