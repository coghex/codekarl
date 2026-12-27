//! Strand chances, birthdays, calendar rolls and fading.

use super::*;

// --- Chances -------------------------------------------------------------------------------------------------------------------

#[test]
fn each_kind_has_a_worked_chance_exact_to_the_billionth() {
    let lifecycle = &rules().lifecycle;
    let mut ruler_in_house = housed(ruler(man(3, 30, "h")), "ui_neill");
    ruler_in_house.life.skills.insert("oratory".into(), 60_000);
    let mut skilled = housed(man(2, 30, "h"), "ui_neill");
    skilled.life.skills.insert("oratory".into(), 60_000);
    let store = store_of(vec![
        housed(man(1, 30, "h"), "ui_neill"),
        skilled,
        ruler_in_house,
        housed(woman(4, 30, "h"), "ui_neill"),
    ]);
    // The pop holds a ruler, so the household's 0.9 gains the court's 0.05: contact 0.95.
    // friend: 0.12 x 0.95 x 1 x 1 x (1 + 0.2 x (1 - 0)) x 1 / (1 + 0)
    assert_eq!(chance(&store, lifecycle, 1, 2, "friend"), 136_800_000);
    // rival: 0.06 x 0.95 (neither holds power).
    assert_eq!(chance(&store, lifecycle, 1, 2, "rival"), 57_000_000);
    // lover: 0.04 x 0.95, a man and a woman, both straight, not kin, both 16 or more; two straight men cannot.
    assert_eq!(chance(&store, lifecycle, 1, 4, "lover"), 38_000_000);
    assert_eq!(chance(&store, lifecycle, 1, 2, "lover"), 0);
    // love: 0.06 x 0.95 (a straight man toward a woman: beauty none = 1).
    assert_eq!(chance(&store, lifecycle, 1, 4, "love"), 57_000_000);
    // respect: 0.06 x 0.95 x (1 + 0) x (skills 60 / 60) x (1 + 0.3 x power), power 0 or 2.
    assert_eq!(chance(&store, lifecycle, 1, 2, "respect"), 57_000_000);
    assert_eq!(chance(&store, lifecycle, 1, 3, "respect"), 91_200_000);
    // envy: 0.04 x 0.95 x (0 / 3 + 0.2) x 1 x 1.
    assert_eq!(chance(&store, lifecycle, 1, 2, "envy"), 7_600_000);
    // fear: 0.04 x 0.95 x (power gap 2) toward the ruler; none toward a peer.
    assert_eq!(chance(&store, lifecycle, 1, 3, "fear"), 76_000_000);
    assert_eq!(chance(&store, lifecycle, 1, 2, "fear"), 0);
    // hatred: 0.006 x 0.95.
    assert_eq!(chance(&store, lifecycle, 1, 2, "hatred"), 5_700_000);
}

#[test]
fn a_spouse_and_a_parent_multiply_love_and_a_negative_product_is_no_chance_at_all() {
    let lifecycle = &rules().lifecycle;
    let mut husband = housed(man(1, 40, "h"), "ui_neill");
    let mut wife = housed(woman(2, 40, "h"), "ui_neill");
    husband.spouses.push(2);
    wife.spouses.push(1);
    let father = housed(man(3, 60, "h"), "ui_neill");
    let mut son = housed(man(4, 30, "h"), "ui_neill");
    son.father = 3;
    let mut reckless = housed(man(5, 30, "h"), "ui_neill");
    reckless.personality.manner[manner_index("wary_daring")] = 51_000;
    let ruler_peer = housed(ruler(man(6, 50, "h")), "ui_neill");
    let store = store_of(vec![husband, wife, father, son, reckless, ruler_peer]);
    // (A ruler lives in the pop: contact 0.95.) love of a husband for his wife: 0.06 x 0.95 x 4 (spouse) x 1.
    assert_eq!(chance(&store, lifecycle, 1, 2, "love"), 228_000_000);
    // love of a son for his father: 0.06 x 0.95 x 5 (a straight man toward a man is not attracted).
    assert_eq!(chance(&store, lifecycle, 4, 3, "love"), 285_000_000);
    // fear: a plain man toward the ruler is possible; for the reckless one `1 - 0.02 x wary_daring` is negative: no chance.
    assert!(chance(&store, lifecycle, 4, 6, "fear") > 0);
    assert_eq!(chance(&store, lifecycle, 5, 6, "fear"), 0);
}

// --- The yearly rolls ------------------------------------------------------------------------------------------------------------

#[test]
fn a_bond_is_rolled_once_a_pair_a_year_a_new_strand_starts_at_one_and_both_lives_log_it() {
    let lifecycle = certain(&["friend"]);
    let pops = Pops::new();
    let mut env = Env::new("once");
    let mut store = store_of(vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
    ]);
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    for (a, b) in [(1, 2), (2, 1)] {
        assert_eq!(strength(&store, a, b, "friend"), 1);
        assert_eq!(get(&store, a).ties.links[&b].mutual_roll, 768);
    }
    assert_eq!(env.lines(1), vec!["c1 and c2 became friends."]);
    assert_eq!(env.lines(2), vec!["c2 and c1 became friends."]);
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(769, 3, 3));
    assert_eq!(strength(&store, 1, 2, "friend"), 2);
    assert_eq!(strength(&store, 2, 1, "friend"), 2);
    assert_eq!(get(&store, 1).ties.strand(2, "friend").grew, 769);
    assert_eq!(strength(&store, 1, 2, "rival"), 0);
    assert_eq!(strength(&store, 1, 2, "love"), 0);
}

#[test]
fn a_bond_logs_on_reaching_five_and_ten_and_no_line_for_the_points_between() {
    let lifecycle = certain(&["friend"]);
    let pops = Pops::new();
    let mut env = Env::new("milestones");
    let mut store = store_of(vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
    ]);
    for year in 768..778 {
        birthdays(&mut store, &lifecycle, &mut env, &pops, date(year, 3, 3));
    }
    assert_eq!(strength(&store, 1, 2, "friend"), 10);
    assert_eq!(
        env.lines(1),
        vec![
            "c1 and c2 became friends.",
            "c1 and c2 became close friends.",
            "c1 and c2 became the closest of friends."
        ]
    );
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(778, 3, 3));
    assert_eq!(strength(&store, 1, 2, "friend"), 10);
    assert_eq!(env.lines(1).len(), 3);
}

#[test]
fn a_lover_needs_attraction_both_ways_no_kinship_and_both_sixteen() {
    let mut lifecycle = certain(&["lover"]);
    // A lover chance of 1 whatever the age gap.
    lifecycle.connections.strands.lover_beauty = [10 * u64::from(PPB); 7];
    let pops = Pops::new();
    let run = |characters: Vec<Character>| {
        let mut env = Env::new("lover");
        let mut store = store_of(characters);
        birthdays(&mut store, &lifecycle, &mut env, &pops, today());
        store
    };
    let house = |c: Character| housed(c, "ui_neill");
    let store = run(vec![house(man(1, 30, "h")), house(woman(2, 30, "h"))]);
    assert_eq!(strength(&store, 1, 2, "lover"), 1);
    let store = run(vec![house(man(1, 30, "h")), house(man(2, 30, "h"))]);
    assert_eq!(strength(&store, 1, 2, "lover"), 0);
    let store = run(vec![
        house(gay(man(1, 30, "h"))),
        house(gay(man(2, 30, "h"))),
    ]);
    assert_eq!(strength(&store, 1, 2, "lover"), 1);
    let store = run(vec![house(gay(man(1, 30, "h"))), house(man(2, 30, "h"))]);
    assert_eq!(strength(&store, 1, 2, "lover"), 0);
    let mut brother = house(man(1, 30, "h"));
    let mut sister = house(woman(2, 30, "h"));
    brother.father = 9;
    sister.father = 9;
    assert_eq!(strength(&run(vec![brother, sister]), 1, 2, "lover"), 0);
    let father = house(man(1, 50, "h"));
    let mut daughter = house(woman(2, 25, "h"));
    daughter.father = 1;
    assert_eq!(strength(&run(vec![father, daughter]), 1, 2, "lover"), 0);
    // An uncle and his half-brother's daughter.
    let mut uncle = house(man(1, 30, "h"));
    let mut niece = house(woman(2, 30, "h"));
    let mut father = house(man(3, 50, "h"));
    uncle.father = 9;
    niece.father = 3;
    father.father = 9;
    let store = run(vec![uncle, niece, father]);
    assert_eq!(strength(&store, 1, 2, "lover"), 0, "uncle and niece");
    let grandfather = house(man(1, 60, "h"));
    let mut granddaughter = house(woman(2, 20, "h"));
    let mut father = house(man(3, 40, "h"));
    granddaughter.father = 3;
    father.father = 1;
    let store = run(vec![grandfather, granddaughter, father]);
    assert_eq!(
        strength(&store, 1, 2, "lover"),
        0,
        "grandfather and granddaughter"
    );
    let store = run(vec![house(man(1, 15, "h")), house(woman(2, 30, "h"))]);
    assert_eq!(strength(&store, 1, 2, "lover"), 0);
}

#[test]
fn a_feeling_is_the_holders_alone_and_rolled_at_its_birthday_once_a_year() {
    let lifecycle = certain(&["respect"]);
    let pops = Pops::new();
    let mut env = Env::new("feeling");
    let mut admired = housed(man(2, 30, "h"), "ui_neill");
    admired.life.skills.insert("oratory".into(), 60_000);
    let mut fan = housed(man(1, 30, "h"), "ui_neill");
    fan.life.skills.insert("oratory".into(), 0);
    let mut store = store_of(vec![fan, admired]);
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    assert_eq!(strength(&store, 1, 2, "respect"), 1);
    assert_eq!(strength(&store, 2, 1, "respect"), 0);
    assert_eq!(get(&store, 1).ties.links[&2].feeling_roll, 768);
    assert_eq!(env.lines(1), vec!["c1 came to respect c2."]);
    assert!(env.lines(2).is_empty());
}

#[test]
fn friends_who_move_apart_lose_one_point_once_a_year_on_the_first_of_january() {
    let lifecycle = rules().lifecycle.clone();
    let pops = Pops::new();
    let mut env = Env::new("apart");
    let mut characters = vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "z"), "ui_neill"),
    ];
    bond(&mut characters, 1, 2, "friend", 3, 760);
    let mut store = store_of(characters);
    new_year(&mut store, &lifecycle, &mut env, &pops, 768);
    assert_eq!(strength(&store, 1, 2, "friend"), 2);
    assert_eq!(strength(&store, 2, 1, "friend"), 2);
    assert_eq!(get(&store, 1).ties.links[&2].resolved, 767);
    // The same day again, and a save between: the closed year is resolved exactly once.
    new_year(&mut store, &lifecycle, &mut env, &pops, 768);
    let mut store = reloaded(&store);
    new_year(&mut store, &lifecycle, &mut env, &pops, 768);
    assert_eq!(strength(&store, 1, 2, "friend"), 2);
    // A birthday never fades a bond: only the resolution does.
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    assert_eq!(strength(&store, 1, 2, "friend"), 2);
    new_year(&mut store, &lifecycle, &mut env, &pops, 769);
    assert_eq!(strength(&store, 1, 2, "friend"), 1);
    new_year(&mut store, &lifecycle, &mut env, &pops, 770);
    assert_eq!(strength(&store, 1, 2, "friend"), 0);
    assert_eq!(env.lines(1), vec!["c1 and c2 drifted apart."]);
    assert_eq!(env.lines(2), vec!["c2 and c1 drifted apart."]);
}

#[test]
fn a_feeling_whose_partner_is_out_of_reach_fades_at_the_birthday_once_and_never_in_the_year_it_grew()
 {
    let lifecycle = rules().lifecycle.clone();
    let pops = Pops::new();
    let mut env = Env::new("feeling-fade");
    let mut characters = vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "z"), "ui_neill"),
    ];
    feeling(&mut characters, 1, 2, "envy", 3, 760);
    feeling(&mut characters, 1, 2, "fear", 3, 768);
    let mut store = store_of(characters);
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    // Envy fades (the partner is elsewhere); fear grew this year and keeps its strength.
    assert_eq!(strength(&store, 1, 2, "envy"), 2);
    assert_eq!(strength(&store, 1, 2, "fear"), 3);
    assert_eq!(get(&store, 1).ties.strand(2, "envy").faded, 768);
    // The same year's second pass changes nothing more.
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    assert_eq!(strength(&store, 1, 2, "envy"), 2);
}

fn feeling(
    characters: &mut [Character],
    holder: u64,
    partner: u64,
    kind: &str,
    strength: u8,
    grew: u16,
) {
    let link = find(characters, holder)
        .ties
        .links
        .entry(partner)
        .or_default();
    link.strands[kind_at(kind)] = Strand {
        strength,
        grew,
        faded: 0,
    };
}

#[test]
fn a_rivalry_at_five_makes_hatred_each_way_whatever_the_ordinary_hatred_roll_is() {
    let mut lifecycle = certain(&[]);
    lifecycle.connections.strands.hatred_chance_ppb = PPB;
    let pops = Pops::new();
    let mut env = Env::new("hatred");
    let mut characters = vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
    ];
    bond(&mut characters, 1, 2, "rival", 5, 760);
    let mut store = store_of(characters);
    new_year(&mut store, &lifecycle, &mut env, &pops, 768);
    assert_eq!(strength(&store, 1, 2, "hatred"), 1);
    assert_eq!(strength(&store, 2, 1, "hatred"), 1);
    // Below five there is none.
    let mut characters = vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
    ];
    bond(&mut characters, 1, 2, "rival", 4, 760);
    let mut store = store_of(characters);
    new_year(&mut store, &lifecycle, &mut env, &pops, 768);
    assert_eq!(strength(&store, 1, 2, "hatred"), 0);
}

#[test]
fn a_coarse_and_a_full_member_at_low_contact_grow_a_bond_in_either_birthday_order_and_it_does_not_fade_that_year()
 {
    let mut lifecycle = certain(&["friend"]);
    // A friend chance of 1 at contact 0.1.
    lifecycle.connections.strands.friend_withdrawn = [1000 * u64::from(PPB); 7];
    let pops = Pops::new();
    for (full_birthday, coarse_birthday) in [((3, 3), (3, 5)), ((3, 5), (3, 3))] {
        let mut env = Env::new("tiers");
        let mut characters = vec![
            born_on(ruler(man(1, 40, "h")), full_birthday.0, full_birthday.1),
            born_on(
                coarse(in_slot(man(2, 30, "h"), 1)),
                coarse_birthday.0,
                coarse_birthday.1,
            ),
        ];
        bond(&mut characters, 1, 2, "friend", 1, 760);
        let mut store = store_of(characters);
        for (month, day) in [(3, 3), (3, 5)] {
            birthdays(
                &mut store,
                &lifecycle,
                &mut env,
                &pops,
                date(768, month, day),
            );
        }
        // Only the full member's birthday rolls it (the coarse one shares no setting but the same location), and it grew.
        assert_eq!(strength(&store, 1, 2, "friend"), 2);
        assert_eq!(strength(&store, 2, 1, "friend"), 2);
        // The closed year's resolution leaves it: it grew in 768.
        new_year(&mut store, &lifecycle, &mut env, &pops, 769);
        assert_eq!(strength(&store, 1, 2, "friend"), 2);
        assert!(env.lines(1).is_empty() && env.lines(2).is_empty());
    }
}

#[test]
fn two_coarse_characters_never_roll_with_each_other() {
    let lifecycle = certain(&["friend"]);
    let pops = Pops::new();
    let mut env = Env::new("coarse");
    let mut store = store_of(vec![
        coarse(housed(man(1, 30, "h"), "ui_neill")),
        coarse(housed(man(2, 30, "h"), "ui_neill")),
    ]);
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    assert_eq!(strength(&store, 1, 2, "friend"), 0);
    assert!(get(&store, 1).ties.links.is_empty());
}

#[test]
fn a_floor_of_zero_admits_a_partner_with_no_contact() {
    let mut lifecycle = rules().lifecycle.clone();
    lifecycle.connections.circle.floor_ppb = 0;
    let pops = Pops::new();
    let mut env = Env::new("zero-floor");
    // Two houseless characters in one noble pop with no ruler: no setting at all, contact 0.
    let store = store_of(vec![man(1, 30, "h"), man(2, 30, "h")]);
    let world = world(&lifecycle, &mut env, &pops, 7);
    assert_eq!(
        store.circle_of(&world, 1, today()).expect("circle"),
        vec![2]
    );
}

#[test]
fn a_fear_whose_exact_product_is_minus_one_over_a_hundred_and_twenty_five_is_no_chance() {
    // base 0.1 x contact 1 x power gap 2 x (1 - 0.02 x 52) = 0.2 x -0.04 = -1/125.
    let mut lifecycle = certain(&[]);
    lifecycle
        .connections
        .strands
        .base_ppb
        .insert("fear".into(), 100_000_000);
    lifecycle.connections.extra_setting_ppb = 0;
    let build = |daring: i64| {
        let mut reckless = housed(man(5, 30, "h"), "ui_neill");
        reckless.personality.manner[manner_index("wary_daring")] = daring;
        store_of(vec![reckless, housed(ruler(man(6, 50, "h")), "ui_neill")])
    };
    assert_eq!(chance(&build(52_000), &lifecycle, 5, 6, "fear"), 0);
    // 40 points: 0.2 x (1 - 0.8) = 0.04.
    assert_eq!(chance(&build(40_000), &lifecycle, 5, 6, "fear"), 40_000_000);
}

#[test]
fn separate_rivalries_of_one_character_are_separate_draws() {
    let mut lifecycle = certain(&[]);
    lifecycle.connections.strands.hatred_chance_ppb = 500_000_000;
    let pops = Pops::new();
    let mut hits = [0_u32; 2];
    for seed in 0..16_u64 {
        let mut characters = vec![
            housed(man(1, 30, "h"), "ui_neill"),
            housed(man(2, 30, "h"), "ui_neill"),
            housed(man(3, 30, "h"), "ui_neill"),
        ];
        bond(&mut characters, 1, 2, "rival", 5, 760);
        bond(&mut characters, 1, 3, "rival", 5, 760);
        let mut store = store_of(characters);
        let root = (seed * 7 + 1) | 1;
        store.fix_seed(root);
        let mut env = Env::new("two-rivalries");
        new_year(&mut store, &lifecycle, &mut env, &pops, 768);
        hits[0] += u32::from(strength(&store, 1, 2, "hatred"));
        hits[1] += u32::from(strength(&store, 1, 3, "hatred"));
        // Each matches its own pair's draw.
        for other in [2, 3] {
            let want = u8::from(rolls(
                root,
                1,
                &format!("rivalry_hatred.767.{other}"),
                date(768, 1, 1),
                500_000_000,
            ));
            assert_eq!(
                strength(&store, 1, other, "hatred"),
                want,
                "seed {seed}, rival {other}"
            );
        }
    }
    // Were they one draw the two counts would be equal over every seed.
    assert_ne!(hits[0], hits[1]);
}

#[test]
fn a_birthday_at_zero_contact_does_not_claim_the_year_for_a_later_one_with_contact() {
    let mut lifecycle = certain(&["friend"]);
    lifecycle.connections.circle.floor_ppb = 0;
    lifecycle.connections.strands.friend_withdrawn = [1000 * u64::from(PPB); 7];
    let pops = Pops::new();
    let mut env = Env::new("zero-claim");
    // Two houseless characters in one pop with no ruler: contact 0, so 1's birthday on 3 March rolls nothing.
    let mut store = store_of(vec![man(1, 30, "h"), born_on(man(2, 30, "h"), 3, 5)]);
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    assert_eq!(
        get(&store, 1)
            .ties
            .links
            .get(&2)
            .map_or(0, |l| l.mutual_roll),
        0
    );
    // 2 moves to another pop of the place before its birthday: contact 0.1, and the friendship rolls then.
    store
        .move_to_with_events(
            &mut world(&lifecycle, &mut env, &pops, 7),
            2,
            locator("h", 1),
            date(768, 3, 4),
        )
        .expect("move");
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(768, 3, 5));
    assert_eq!(strength(&store, 2, 1, "friend"), 1);
}

#[test]
fn ck467_generated_year_close_replays_across_play_seeds_and_saves() {
    let mut lifecycle = certain(&[]);
    lifecycle.connections.strands.hatred_chance_ppb = 500_000_000;
    let pops = Pops::new();
    let initial = || {
        let mut people = vec![
            housed(man(1, 30, "h"), "ui_neill"),
            housed(man(2, 30, "h"), "ui_neill"),
        ];
        bond(&mut people, 1, 2, "rival", 5, 760);
        store_of(people)
    };
    for start in [date(768, 1, 1), date(768, 10, 9)] {
        let mut generated = initial();
        let mut env = Env::new("ck467-generated-close");
        generated
            .burn_in(&mut world(&lifecycle, &mut env, &pops, 768), 1, start)
            .unwrap();
        let want = strength(&generated, 1, 2, "hatred");
        for seed in [100, 200] {
            let mut replay = initial();
            replay.set_play_seed(768, seed, start);
            let mut loaded = reloaded(&replay);
            let mut env = Env::new("ck467-replay-close");
            new_year(&mut replay, &lifecycle, &mut env, &pops, 768);
            new_year(&mut loaded, &lifecycle, &mut env, &pops, 768);
            assert_eq!(strength(&replay, 1, 2, "hatred"), want);
            assert_eq!(strength(&loaded, 1, 2, "hatred"), want);
        }
    }
}
