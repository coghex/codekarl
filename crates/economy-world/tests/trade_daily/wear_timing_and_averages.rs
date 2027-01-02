use super::*;
use ck_economy_consumption::fixtures::expeditions::two_places;

#[test]
fn ck480_waiting_and_away_daily_reference() {
    let mut rules = herd_rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = 1_000;
    rules.food_energy.basal_pm = 1_000;
    rules.food_energy.basal[1][0] = [0, 2_000];
    rules.food_energy.basal[1][1] = [0, 3_000];
    rules.food_energy.expedition_met = 1;
    let mut state = two_places(&mut rules);
    let pop = &mut state.places[0].pops[PEASANT];
    pop.workers = 2;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 1;
    pop.cells.women.adults = 1;
    pop.stock[oats] = 0;
    pop.disease_state = disease::DiseaseStates::default();
    seed_planning_cells(&mut state);
    let mut waiting = the_plan(&rules, 100, 100);
    waiting.people = vec![(u32::try_from(PEASANT).unwrap(), 1)];
    waiting.cargo.fill(0);
    waiting.wanted.fill(0);
    waiting.supplies.fill(0);
    waiting.supplies[oats] = 6;
    waiting.planning_food =
        food_expedition::planning_roster(&rules, &state.places[0], &waiting.people).unwrap();
    waiting.planned_food_kcal =
        u128::from(waiting.planning_food.burn(&rules.food_energy).unwrap()) * 3;
    let mut away = waiting.clone();
    away.vehicles = vec![add_vehicle(&mut state, &rules, "ox_cart")];
    away.supplies.fill(0);
    let made = hours(at(10, 5));
    state
        .order_trade(&rules, 0, PEASANT, waiting, made)
        .unwrap();
    state.order_trade(&rules, 0, PEASANT, away, made).unwrap();
    trade::start_ready(&rules, &mut state.places[0], &mut state.trade, made, true).unwrap();
    state.places[0].pops[PEASANT].stock[oats] = 2;
    let prices = state.places[0].prices_milli.clone();
    trade::take_waiting(&rules, &mut state.places[0], &prices).unwrap();
    assert_eq!(state.places[0].trade.jobs[0].stock[oats], 2);
    state.places[0].pops[PEASANT].stock[oats] = 2;
    assert_eq!(state.places[0].trade.expeditions.len(), 1);
    let pop = &state.places[0].pops[PEASANT];
    let home = state.places[0]
        .trade
        .anonymous_at_home(PEASANT, &pop.cells, &population::Population::default())
        .unwrap();
    assert_eq!(
        home.workers(),
        1,
        "the other worker is away and cannot eat at home"
    );
    let hash = |text: &str| {
        text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    };
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let ledger =
            pool.install(|| run_daily_economy(&rules, &mut candidate, at(10, 12)).unwrap());
        assert_eq!(
            candidate.places[0].trade.jobs[0].stock[oats], 4,
            "the waiting job took two more units"
        );
        assert_eq!(candidate.places[0].trade.expeditions.len(), 1);
        // CK-474 adds return estimates and receipts; CK-499 adds condition and ruin accounting.
        // CK-518 r27 §§4.1–4.2 change the fresh-food prices and add two goods.
        // CK-538: the food system in whole numbers on one body a pop changes the state's last digits.
        // CK-696: the fixture's households, settled at their wishes, hold and order table salt.
        // CK-680 adds two saved fields for digging.
        // CK-724 adds a good, tallow, to every list kept by good.
        // CK-802 adds two more, bone and sheepskins.
        // CK-809 gives farms and three other kinds one more method, boiled bones.
        // CK-812 adds three, flax, woollen cloth and leather.
        // CK-741 adds a boat's wear to each level's record and to the ledger. Nothing else moves.
        // CK-793: the homes eat more of the fish, which spoils, and so much less honey. Nothing else moves.
        // CK-786 keeps each month's first day apart in the two food records and gives a place its hour, here that of supper. The food
        // figure is now over the 387 days to the end of next March instead of 365; what anybody ate is the same.
        // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
        // CK-797: what the plates lack is made up with fish, which has nutrients, before honey. The homes eat as many calories.
        // CK-792 adds the evening's keeping row to the ledger. CK-793 adds the row of the helpings, and the fish and honey.
        // CK-797 has more of the one and less of the other.
        // CK-778 adds `local_tools` to each building's state. Nothing else moves.
        // CK-820 adds a good, soap.
        // CK-877 adds three, oatmeal, barley flour and husks.
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-886 adds `conditions` to each trip and job, empty here. Nothing else moves.
        // CK-886 adds `herd_starved` and `held_starved` to the ledger. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        // CK-887 adds a good, hay, `open_feed` to each home and `feed_opened` to the ledger, all empty. Nothing else moves.
        // CK-882 replaces the one `materials` of a vehicle by its `parts` and `gift`, and adds its `animals`, `fleece` and `conditions`.
        // Nothing else moves.
        assert_eq!(hash(&format!("{candidate:?}")), 2_275_077_259_313_492_488);
        // CK-882 adds `taken_apart` to the ledger, here nothing. Nothing else moves.
        assert_eq!(hash(&format!("{ledger:?}")), 14_298_064_871_012_552_268);
    }
}
