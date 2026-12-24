//! The figures of the rules, and what a pick costs and may be.

use super::*;

fn shipped() -> Rules {
    Rules::load(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/game/economy.toml"
    ))
    .unwrap()
}

#[test]
fn the_real_rules_give_five_dug_goods_with_their_rates_and_open_months() {
    let rules = shipped();
    let found = rules
        .dug_goods
        .iter()
        .map(|dug| {
            let months = (1..=12)
                .filter(|&month| month_open(&rules, dug.good, month))
                .collect::<Vec<u8>>();
            (rules.goods[dug.good].id.as_str(), dug.rate, months)
        })
        .collect::<std::collections::BTreeSet<_>>();
    let year = (1..=12).collect::<Vec<u8>>();
    let summer = (5..=9).collect::<Vec<u8>>();
    assert_eq!(
        found,
        std::collections::BTreeSet::from([
            ("bog_ore", 3, summer.clone()),
            ("clay", 10, summer),
            ("limestone", 8, year.clone()),
            ("quarry_stone", 5, year.clone()),
            ("stone", 10, year),
        ])
    );
    let diggers = rules
        .buildings
        .iter()
        .filter(|building| building.digs)
        .map(|building| building.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(diggers, ["farm", "monastery", "nunnery", "demesne"]);
    assert_eq!(rules.digging_limit_pm, 20);
}

#[test]
fn rules_that_name_a_dug_good_badly_are_refused() {
    let rules = shipped();
    let refused = |change: &dyn Fn(&mut crate::Method)| {
        let mut rules = rules.clone();
        let method = rules
            .buildings
            .iter_mut()
            .flat_map(|building| &mut building.methods)
            .find(|method| method.id == "bog_ore_digging")
            .unwrap();
        change(method);
        dug_goods(&rules, "rules").unwrap_err().problem
    };
    assert!(refused(&|m| m.dug_by_the_day = Some("oats".into())).contains("annual output"));
    assert!(refused(&|m| m.jobs.clear()).contains("one job"));
    assert!(refused(&|m| m.cells_per_level = None).contains("cells"));
    assert!(refused(&|m| *m.annual_output.get_mut("bog_ore").unwrap() += 1).contains("whole"));
    assert!(
        refused(&|m| {
            m.annual_output.insert("clay".into(), 36_500);
            m.dug_by_the_day = Some("clay".into());
        })
        .contains("another method")
    );
}

#[test]
fn three_loads_of_ore_in_three_picks_cost_one_day() {
    let (mut allowance, mut dug) = (DAY, 0);
    for cost in [333_334, 333_333, 333_333] {
        assert_eq!(most_units(3, dug, 1, 9, allowance, DAY).unwrap(), 1);
        let further = charge(dug + 1, 3).unwrap() - charge(dug, 3).unwrap();
        assert_eq!(further, cost);
        allowance -= further;
        dug += 1;
    }
    assert_eq!(allowance, 0);
    // After one load has cost 333,334, what is left of the day pays for two more and not for three.
    assert_eq!(most_units(3, 1, 9, 9, 666_666, DAY).unwrap(), 2);
    assert_eq!(most_units(3, 1, 9, 9, 666_665, DAY).unwrap(), 1);
    // The days still open and the ground bind in the same way as the allowance.
    assert_eq!(most_units(3, 1, 9, 9, DAY, 666_665).unwrap(), 1);
    assert_eq!(most_units(3, 0, 9, 2, DAY, DAY).unwrap(), 2);
}

#[test]
fn a_month_carries_less_than_a_day_and_a_year_begins_at_nothing() {
    let mut farm = Digging::default();
    farm.start_morning(26 * DAY, 20, false);
    assert_eq!((farm.allowance, farm.morning), (520_000, 26 * DAY));
    farm.allowance = 7 * DAY;
    farm.start_morning(0, 20, true);
    assert_eq!((farm.allowance, farm.morning), (999_999, 0));

    let rules = shipped();
    let mut ground = Vec::new();
    let years = |ground: &[DugGround]| [768, 769].map(|year| dug_in_year(ground, 1, year));
    assert_eq!(years(&ground), [0, 0]);
    add_dug(&rules, &mut ground, 1, 768, 547).unwrap();
    assert_eq!(years(&ground), [547, 0]);
    add_dug(&rules, &mut ground, 1, 769, 1).unwrap();
    assert_eq!(years(&ground), [0, 1]);
}

#[test]
fn a_place_digs_a_year_what_its_ground_allows() {
    let rules = shipped();
    let limit = |id: &str, material: &str, ground: u64| {
        let dug = rules
            .dug_goods
            .iter()
            .find(|dug| rules.goods[dug.good].id == id)
            .unwrap();
        let mut land = LandCounts::default();
        assert_eq!(ground_limit(dug, &land), 0);
        land.material_pm.insert(material.into(), ground);
        ground_limit(dug, &land)
    };
    assert_eq!(limit("clay", "clay", 30), 547);
    assert_eq!(limit("bog_ore", "iron_ore", 2200), 6022);
}

#[test]
fn the_days_owed_come_off_all_producers_in_the_same_share_in_whole_millionths() {
    let ratio =
        |numerator: i128, denominator: i128| ExactRatio::from_signed(numerator, denominator);
    let mut farm = Digging {
        owed: 12 * DAY,
        ..Digging::default()
    };
    // Pool 1 holds the managers, who give nothing.
    let mut left = [ratio(400, 1), ratio(3, 1), ratio(14, 1)];
    assert!(farm.repay(&[0, 2], &mut left));
    assert_eq!(farm.owed, 0);
    assert_eq!(&left[0] + &left[2], ratio(402, 1));
    assert_eq!(&left[0] / &left[2], ratio(400, 14));
    assert_eq!(left[1], ratio(3, 1));
    assert!(!farm.repay(&[0, 2], &mut left));

    // Repairs left three millionths and a half: three are taken, the half stays with the workers and the rest stays owed.
    farm.owed = 5;
    let mut left = [ratio(7, 2_000_000)];
    assert!(farm.repay(&[0], &mut left));
    assert_eq!((farm.owed, &left[0]), (2, &ratio(1, 2_000_000)));
    assert!(!farm.repay(&[0], &mut left));
    assert!(!farm.repay(&[0], &mut [ratio(0, 1)]));
    assert_eq!(farm.owed, 2);
}
