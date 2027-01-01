//! Shipped expedition rules, species pace, vehicle loads, and water-land carriage.

use super::*;

#[test]
fn the_shipped_expedition_numbers_are_the_specs_and_every_herd_species_has_its_pace() {
    let rules = herd_rules();
    let numbers = &rules.expedition;
    assert_eq!(
        (numbers.pack_g, numbers.pack_ml, numbers.walking_pace_pm),
        (25_000, 50_000, 1000)
    );
    assert_eq!(
        (numbers.animals_per_drover, numbers.full_load_slowing_pm),
        (20, 250)
    );
    assert_eq!(
        (numbers.short_crew_slowing_pm, numbers.no_supplies_pace_pm),
        (300, 500)
    );
    let pace = |animal: &str| numbers.driven(animal).unwrap().pace_pm;
    assert_eq!(
        [pace("cattle"), pace("sheep"), pace("horses"), pace("pigs")],
        [800, 800, 800, 600]
    );
    // A species without numbers cannot be taken: an assignment that needs its pace or room is not possible.
    let mut without = rules.clone();
    without
        .expedition
        .animals
        .retain(|animal| animal.animal != "pigs");
    let pigs = good(&without, "pigs");
    let mut cargo = vec![0; without.goods.len()];
    cargo[pigs] = 1;
    let none = vec![0; without.goods.len()];
    assert!(assign_leg(&without, &[], 2, &cargo, &none, Mode::Land).is_some());
    let boat = vehicles(&without, &["simple_barge"]);
    assert!(assign_leg(&without, &boat, 3, &cargo, &none, Mode::Water).is_none());
    let mut bad = rules.clone();
    bad.expedition.animals_per_drover = 0;
    assert!(bad.validate("fixture").is_err());
}

#[test]
fn a_leg_takes_the_pace_scaled_speed_with_its_fixed_delays_added_unchanged() {
    // The worked times of 11b.3 rule 8, carried as exact fractions.
    let leg = four_hour_road();
    assert_eq!(leg.hours(1000), ratio(4, 1));
    assert_eq!(
        leg.hours(800),
        ratio(5, 1),
        "an empty, fully crewed ox-cart"
    );
    assert_eq!(leg.hours(1300), ratio(40, 13), "a wagon: 3.08 hours");
    assert_eq!(
        leg.hours(560),
        ratio(50, 7),
        "an ox-cart at one of two crew: 7.14"
    );
    assert_eq!(
        leg.hours(600),
        ratio(20, 3),
        "an ox-cart with a full load: 6.67"
    );
    let mut ford = four_hour_road();
    ford.fixed = ratio(3, 4);
    assert_eq!(
        ford.hours(800),
        ratio(23, 4),
        "a ford adds the same at every pace"
    );
    assert_eq!(ford.hours(1300), ratio(40, 13) + ratio(3, 4));
    // Each profile speed is rounded down, and is never below 1.
    let slow = Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(10, 1),
            speed: Speed::Plain(3),
        }],
        fixed: ratio(0, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    assert_eq!(
        slow.hours(100),
        ratio(10, 1),
        "3 at a tenth is 0, and a speed is at least 1"
    );
    // A road's path and road speeds are scaled and then mixed by its condition, as CK-402 mixes them.
    let road = Leg {
        tide: None,
        mode: Mode::Land,
        terms: vec![Term {
            work: ratio(1000, 1),
            speed: Speed::Road {
                path: 1000,
                road: 2000,
                condition: 500,
            },
        }],
        fixed: ratio(0, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    assert_eq!(road.hours(1000), ratio(2, 3));
    assert_eq!(road.hours(500), ratio(4, 3));
    // A leg with nothing to travel takes no time.
    let nothing = Leg {
        tide: None,
        mode: Mode::Land,
        terms: Vec::new(),
        fixed: ratio(0, 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    assert_eq!(nothing.hours(1000), ratio(0, 1));
}

#[test]
fn the_slowest_member_sets_the_pace_and_each_vehicles_load_and_crew_lower_its_own() {
    let rules = herd_rules();
    let convoy = vehicles(&rules, &["ox_cart", "covered_wagon"]);
    // An empty ox-cart at full crew (800) with a fully loaded wagon at one of two crew: floor(floor(1300 x 750 / 1000) x 700 / 1000).
    let assigned = Assigned {
        moving: vec![(0, 2, 0), (1, 1, 700_000)],
        walkers: 0,
        drovers: 0,
        driven: Vec::new(),
        loads: vec![(0, 0), (700_000, 0)],
        carried: vec![],
    };
    let (pace, limiter) = pace_of(&rules, &convoy, &assigned, Mode::Land, false, false);
    assert_eq!(pace, 682);
    assert_eq!(limiter, Limiter::Vehicle(kind(&rules, "covered_wagon")));
    // Out of supplies it goes at half of that, rounded down.
    let (pace, _) = pace_of(&rules, &convoy, &assigned, Mode::Land, true, false);
    assert_eq!(pace, 341);
    // A hand cart's crew is always its full: it never slows for it.
    let cart = vehicles(&rules, &["hand_cart"]);
    let alone = Assigned {
        moving: vec![(0, 1, 0)],
        walkers: 0,
        drovers: 0,
        driven: Vec::new(),
        loads: vec![(0, 0)],
        carried: vec![],
    };
    assert_eq!(
        pace_of(&rules, &cart, &alone, Mode::Land, false, false).0,
        1000
    );
    // A person walking beside a faster wagon holds it to walking pace.
    let wagon = vehicles(&rules, &["covered_wagon"]);
    let with_walker = Assigned {
        moving: vec![(0, 2, 0)],
        walkers: 1,
        drovers: 0,
        driven: Vec::new(),
        loads: vec![(0, 0)],
        carried: vec![],
    };
    let (pace, limiter) = pace_of(&rules, &wagon, &with_walker, Mode::Land, false, false);
    assert_eq!((pace, limiter), (1000, Limiter::Walkers));
}

#[test]
fn a_two_person_ox_cart_plan_drives_twenty_sheep_with_one_crew_and_one_drover_and_refuses_twenty_one()
 {
    let rules = herd_rules();
    let cart = vehicles(&rules, &["ox_cart"]);
    let sheep = good(&rules, "sheep");
    let mut cargo = vec![0; rules.goods.len()];
    cargo[sheep] = 20;
    let none = vec![0; rules.goods.len()];
    let assigned = assign_leg(&rules, &cart, 2, &cargo, &none, Mode::Land).expect("possible");
    assert_eq!(
        (assigned.moving[0].1, assigned.drovers, assigned.walkers),
        (1, 1, 0)
    );
    // The cart is at its fewest crew, so its short-crew factor applies: 800 x 700 / 1000.
    let (pace, limiter) = pace_of(&rules, &cart, &assigned, Mode::Land, false, false);
    assert_eq!(pace, 560);
    assert_eq!(limiter, Limiter::Vehicle(kind(&rules, "ox_cart")));
    // The sheep walk at 800, which the cart's 560 is below.
    cargo[sheep] = 21;
    assert!(
        assign_leg(&rules, &cart, 2, &cargo, &none, Mode::Land).is_none(),
        "21 sheep need two drovers and the cart its one crew"
    );
    assert!(assign_leg(&rules, &cart, 3, &cargo, &none, Mode::Land).is_some());
}

#[test]
fn on_foot_each_person_carries_a_pack_and_driven_pigs_set_the_pace_at_600() {
    let rules = herd_rules();
    let pigs = good(&rules, "pigs");
    let oats = good(&rules, "oats");
    let mut cargo = vec![0; rules.goods.len()];
    cargo[pigs] = 5;
    let mut supplies = vec![0; rules.goods.len()];
    supplies[oats] = 2;
    let assigned = assign_leg(&rules, &[], 3, &cargo, &supplies, Mode::Land).expect("possible");
    assert_eq!(assigned.drovers, 1);
    assert_eq!(assigned.walkers, 2);
    let (pace, limiter) = pace_of(&rules, &[], &assigned, Mode::Land, false, true);
    assert_eq!(pace, 600);
    assert_eq!(
        limiter,
        Limiter::Species(u32::try_from(species_of(&rules, pigs).unwrap()).unwrap())
    );
    // No animals: walking pace, set by the walkers.
    let plain = assign_leg(
        &rules,
        &[],
        3,
        &vec![0; rules.goods.len()],
        &supplies,
        Mode::Land,
    )
    .unwrap();
    assert_eq!(
        pace_of(&rules, &[], &plain, Mode::Land, false, true),
        (1000, Limiter::Walkers)
    );
    // A pack holds 25 kg: a load heavier than the people's packs together cannot be taken, and nobody can go by water on foot.
    let heavy = goods(&rules, &[("oats", 100_000)]);
    assert!(
        assign_leg(
            &rules,
            &[],
            3,
            &heavy,
            &vec![0; rules.goods.len()],
            Mode::Land
        )
        .is_none()
    );
    assert!(assign_leg(&rules, &[], 3, &cargo, &supplies, Mode::Water).is_none());
}

#[test]
fn boats_ride_in_carts_on_land_and_carts_ride_in_boats_on_water_by_weight_and_space() {
    let rules = herd_rules();
    let none = vec![0; rules.goods.len()];
    // A currach takes 2 m3 when carried, so it never goes in an ox-cart's 1.5 m3 (11b.3 rule 9) but does in a wagon's 2.5 m3.
    let in_cart = vehicles(&rules, &["ox_cart", "currach"]);
    assert!(
        assign_leg(&rules, &in_cart, 6, &none, &none, Mode::Land).is_none(),
        "a currach's 2 m3 never goes in an ox-cart's 1.5 m3"
    );
    let in_wagon = vehicles(&rules, &["covered_wagon", "currach"]);
    let on_land = assign_leg(&rules, &in_wagon, 6, &none, &none, Mode::Land)
        .expect("the wagon carries the currach");
    assert_eq!(on_land.moving.len(), 1);
    assert_eq!(on_land.carried, vec![(1, 0)]);
    assert_eq!(
        on_land.moving[0].2, 150_000,
        "the currach's weight is the wagon's load"
    );
    // A barge cannot be carried, so no leg of land can be made with one.
    let barge = vehicles(&rules, &["hand_cart", "simple_barge"]);
    assert!(assign_leg(&rules, &barge, 6, &none, &none, Mode::Land).is_none());
    // On water the boat moves with its crew and the cart rides in it.
    let on_water = assign_leg(&rules, &barge, 6, &none, &none, Mode::Water)
        .expect("the barge carries the cart");
    assert_eq!(on_water.moving.len(), 1);
    assert_eq!(on_water.carried, vec![(0, 1)]);
    assert_eq!(on_water.moving[0].1, 3, "the barge's full crew");
    assert_eq!(on_water.walkers, 3);
}
