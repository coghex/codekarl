use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One folder gathers every kind of collision the next export must pass."
)]
fn export_names_are_safe_and_collisions_preserve_existing_files() {
    let directory = std::env::temp_dir().join(format!(
        "ck-export-{}-{}",
        std::process::id(),
        next_revision()
    ));
    let mut fixture = view((770, 1), None, Vec::new());
    fixture.saves = directory.clone();
    let host = Host::new(Arc::new(|| {}));
    host.publish(fixture, true);
    let first = host.export("Cong/People 0770-01", "first\n").unwrap();
    assert_eq!(
        first,
        ExportOutcome {
            filename: "cong-people-0770-01.csv".into(),
            unchanged: false,
        }
    );
    let repeat_first = host.export("Cong/People 0770-01", "first\n").unwrap();
    assert_eq!(
        repeat_first,
        ExportOutcome {
            filename: "cong-people-0770-01.csv".into(),
            unchanged: true,
        }
    );
    assert!(
        !directory
            .join("exports")
            .join("cong-people-0770-01-2.csv")
            .exists(),
        "repeating unchanged data must not create a numbered duplicate"
    );
    let same_len_diff = host.export("Cong/People 0770-01", "other\n").unwrap();
    assert_eq!(
        same_len_diff,
        ExportOutcome {
            filename: "cong-people-0770-01-2.csv".into(),
            unchanged: false,
        }
    );
    let second = host.export("Cong/People 0770-01", "second\n").unwrap();
    assert_eq!(
        second,
        ExportOutcome {
            filename: "cong-people-0770-01-3.csv".into(),
            unchanged: false,
        }
    );
    let repeat_second = host.export("Cong/People 0770-01", "second\n").unwrap();
    assert_eq!(
        repeat_second,
        ExportOutcome {
            filename: "cong-people-0770-01-3.csv".into(),
            unchanged: true,
        }
    );
    assert!(
        !directory
            .join("exports")
            .join("cong-people-0770-01-4.csv")
            .exists(),
        "repeating unchanged data must match the later numbered file too"
    );
    // A non-file collision (e.g. a directory at the candidate name) is skipped safely.
    std::fs::create_dir(directory.join("exports").join("cong-people-0770-01-4.csv")).unwrap();
    let third = host.export("Cong/People 0770-01", "third\n").unwrap();
    assert_eq!(
        third,
        ExportOutcome {
            filename: "cong-people-0770-01-5.csv".into(),
            unchanged: false,
        }
    );
    // Neither is a link followed, though what it leads to holds these very bytes, nor a pipe waited on.
    let exports = directory.join("exports");
    let target = directory.join("elsewhere.csv");
    std::fs::write(&target, "fourth\n").unwrap();
    std::os::unix::fs::symlink(&target, exports.join("cong-people-0770-01-6.csv")).unwrap();
    make_pipe(&exports.join("cong-people-0770-01-7.csv"));
    let fourth = host.export("Cong/People 0770-01", "fourth\n").unwrap();
    assert_eq!(
        fourth,
        ExportOutcome {
            filename: "cong-people-0770-01-8.csv".into(),
            unchanged: false,
        }
    );
    assert!(
        std::fs::symlink_metadata(exports.join("cong-people-0770-01-6.csv"))
            .unwrap()
            .is_symlink()
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "fourth\n");
    assert_eq!(
        std::fs::read_to_string(directory.join("exports").join(&first.filename)).unwrap(),
        "first\n"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("exports").join(&same_len_diff.filename)).unwrap(),
        "other\n"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("exports").join(&second.filename)).unwrap(),
        "second\n"
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("exports").join(&third.filename)).unwrap(),
        "third\n"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

fn date(year: u16, month: u8, day: u8, hour: u8) -> ck_sim::Date {
    ck_sim::Date {
        year,
        month,
        day,
        hour,
    }
}

#[test]
fn the_horizon_follows_the_first_of_the_month_being_recorded() {
    let noon = crate::game::core::ECONOMY_HOUR;
    assert_eq!(horizon_at(date(768, 11, 1, noon)), Some((768, 9)));
    assert_eq!(horizon_at(date(768, 11, 1, noon + 1)), Some((768, 10)));
    assert_eq!(horizon_at(date(768, 11, 2, 0)), Some((768, 10)));
    assert_eq!(horizon_at(date(769, 1, 1, noon + 1)), Some((768, 12)));
    assert_eq!(horizon_at(date(769, 1, 1, 0)), Some((768, 11)));
    assert_eq!(horizon_at(date(1, 1, 5, 0)), None);
}

#[test]
fn steps_follow_the_range_and_grow_to_fit_the_budget() {
    let long = view((768, 10), Some((9999, 12)), Vec::new());
    // 768 to 9999 is 93 centuries; the narrowest window's plot holds them all.
    let all = chart(ask(&long, Graph::People, Range::All, 300));
    assert_eq!((all.step, all.columns.len()), (Step::Century, 93));
    assert_eq!(all.columns[0].from, (768, 10));
    assert_eq!(all.columns[92].to, (9999, 12));
    assert_eq!(
        ask(&long, Graph::People, Range::All, 92),
        Outcome::TooNarrow
    );
    assert_eq!(
        chart(ask(&long, Graph::People, Range::All, 93))
            .columns
            .len(),
        93
    );
    let quarter = chart(ask(&long, Graph::People, Range::All, 250));
    assert_eq!(
        quarter.step,
        Step::Century,
        "370 quarter centuries are too many"
    );
    // Ranges of the running game.
    let game = view((768, 10), Some((772, 5)), Vec::new());
    for (range, step, columns) in [
        (Range::Year, Step::Month, 12),
        (Range::Years3, Step::Month, 36),
        (Range::Years10, Step::Season, 40),
        (Range::All, Step::Year, 5),
    ] {
        let result = chart(ask(&game, Graph::People, range, 250));
        assert_eq!(
            (result.step, result.columns.len()),
            (step, columns),
            "{range:?}"
        );
    }
    // A plot narrower than a range's columns takes the next larger step.
    let narrow = chart(ask(&game, Graph::People, Range::Years3, 20));
    assert_eq!((narrow.step, narrow.columns.len()), (Step::Season, 12));
    let narrower = chart(ask(&game, Graph::People, Range::Years3, 5));
    assert_eq!((narrower.step, narrower.columns.len()), (Step::Year, 4));
    let none = view((768, 10), Some((772, 5)), Vec::new());
    assert_eq!(
        ask(&none, Graph::People, Range::Years3, 0),
        Outcome::TooNarrow
    );
}

#[test]
fn seasons_run_december_to_february_and_so_on() {
    // Ten years back from November 770 begin in December 760.
    let game = view((760, 12), Some((770, 11)), Vec::new());
    let result = chart(ask(&game, Graph::People, Range::Years10, 250));
    assert_eq!(result.columns.len(), 40);
    let spans: Vec<_> = result
        .columns
        .iter()
        .take(5)
        .map(|c| (c.from, c.to))
        .collect();
    assert_eq!(
        spans,
        [
            ((760, 12), (761, 2)),
            ((761, 3), (761, 5)),
            ((761, 6), (761, 8)),
            ((761, 9), (761, 11)),
            ((761, 12), (762, 2)),
        ]
    );
}

#[test]
fn before_the_first_record_there_is_nothing_to_draw() {
    assert_eq!(
        ask(
            &view((768, 10), None, Vec::new()),
            Graph::People,
            Range::All,
            250
        ),
        Outcome::NoRecords
    );
    assert_eq!(
        ask(
            &view((768, 10), Some((768, 9)), Vec::new()),
            Graph::People,
            Range::All,
            250
        ),
        Outcome::NoRecords
    );
}

#[test]
fn counts_rates_and_averages_follow_rule_36() {
    let running = vec![
        month(768, 10, vec![place("cong", 6, 4, 1, 2)]),
        month(768, 11, vec![place("cong", 8, 2, 0, 1)]),
        month(768, 12, vec![place("cong", 5, 5, 3, 0)]),
    ];
    let game = view((768, 10), Some((768, 12)), running);
    let people = chart(ask(&game, Graph::People, Range::All, 250));
    assert_eq!(people.series, ["workers", "dependents"]);
    assert_eq!(people.columns.len(), 1);
    assert_eq!(
        people.columns[0].values,
        [Value::Number(19.0 / 3.0), Value::Number(11.0 / 3.0)]
    );
    assert!(people.stacked && !people.rate);
    let monthly = chart(ask(&game, Graph::BirthsDeaths, Range::Year, 250));
    assert_eq!(monthly.columns.len(), 12);
    let december = &monthly.columns[11];
    assert_eq!(december.counts, [3, 0]);
    // 3 births among 10 people in a month: 36 a year per 10, so 3,600 per 1,000 people a year.
    assert_eq!(
        december.values,
        [Value::Number(3_600.0), Value::Number(0.0)]
    );
    let all = chart(ask(&game, Graph::BirthsDeaths, Range::All, 250));
    let column = &all.columns[0];
    assert_eq!(column.counts, [4, 3]);
    assert_eq!(column.values[1], Value::Number(3.0 * 12_000.0 / 30.0));
    assert!((column.people - 10.0).abs() < 1e-9);
    assert!(all.rate && !all.stacked);
}

#[test]
fn a_partial_first_month_counts_its_days_in_the_rate_only() {
    let running = vec![
        month(768, 10, vec![place("cong", 600, 400, 1, 3)]),
        month(768, 11, vec![place("cong", 500, 400, 0, 1)]),
        month(768, 12, vec![place("cong", 500, 300, 2, 2)]),
    ];
    let mut game = view((768, 10), Some((768, 12)), running);
    game.start = start(768, 10, 9);
    let monthly = chart(ask(&game, Graph::BirthsDeaths, Range::Year, 250));
    let october = &monthly.columns[9];
    // 9 to 31 October is 23 of 31 days.
    assert_eq!(
        october.values[1],
        Value::Number(3.0 * 12_000.0 * 31.0 / (1_000.0 * 23.0))
    );
    assert_eq!(october.counts, [1, 3]);
    assert!((october.people - 1_000.0).abs() < 1e-9);
    let november = &monthly.columns[10];
    assert_eq!(november.values[1], Value::Number(12_000.0 / 900.0));
    let all = chart(ask(&game, Graph::BirthsDeaths, Range::All, 250));
    let year = &all.columns[0];
    assert_eq!(
        year.values[1],
        Value::Number(6.0 * 12_000.0 * 31.0 / (1_000.0 * 23.0 + 1_700.0 * 31.0))
    );
    assert_eq!(year.counts, [3, 6]);
    assert!((year.people - 900.0).abs() < 1e-9);
    // A history that begins after the scenario's start month counts its first month whole.
    game.start = start(768, 9, 9);
    let later = chart(ask(&game, Graph::BirthsDeaths, Range::Year, 250));
    assert_eq!(later.columns[9].values[1], Value::Number(36.0));
}

#[test]
fn a_gap_is_no_record_and_a_rate_without_people_is_undefined() {
    let running = vec![
        month(770, 1, vec![place("cong", 0, 0, 0, 2)]),
        month(770, 3, vec![place("cong", 4, 1, 0, 0)]),
    ];
    let game = view((770, 1), Some((770, 3)), running);
    let result = chart(ask(&game, Graph::BirthsDeaths, Range::Year, 250));
    assert_eq!(
        result.columns.len(),
        12,
        "the year's columns stay, the history is shorter"
    );
    let (january, february, march) = (&result.columns[9], &result.columns[10], &result.columns[11]);
    assert_eq!((january.months, february.months, march.months), (1, 0, 1));
    assert_eq!(january.values, [Value::Undefined, Value::Undefined]);
    assert_eq!(january.counts, [0, 2], "an undefined rate keeps its count");
    assert!(february.values.is_empty() && february.counts.is_empty());
    assert_eq!(
        march.values,
        [Value::Number(0.0), Value::Number(0.0)],
        "a measured zero is a value"
    );
    assert!(
        result.columns[..9].iter().all(|column| column.months == 0),
        "before the origin"
    );
}

#[test]
fn tags_add_their_places_and_weight_food_and_prices_by_people() {
    let mut a = place("a", 10, 0, 0, 0);
    let mut b = place("b", 30, 0, 0, 0);
    let c = place("c", 100, 0, 0, 0);
    a.tag = Some("mide".into());
    b.tag = Some("mide".into());
    a.food_year_pm = Some(1_000);
    b.food_year_pm = Some(2_000);
    a.goods = vec![GoodRecord {
        id: "oats".into(),
        price: 100,
        produced: 0,
        used: 0,
        lost: 0,
        produced_value: 0,
        used_value: 0,
    }];
    b.goods = vec![GoodRecord {
        id: "oats".into(),
        price: 200,
        produced: 0,
        used: 0,
        lost: 0,
        produced_value: 0,
        used_value: 0,
    }];
    let game = view(
        (768, 10),
        Some((768, 10)),
        vec![month(768, 10, vec![a, b, c])],
    );
    let request = |subject, graph| Request {
        subject,
        graph,
        range: Range::Year,
        budget: 250,
        serial: 1,
    };
    let run = |subject, graph| {
        let Outcome::Chart(chart) = super::graph(
            &game,
            &Mutex::new(Cache::default()),
            &request(subject, graph),
        )
        .outcome
        else {
            panic!("a chart");
        };
        chart.columns[11].values.clone()
    };
    assert_eq!(
        run(Subject::Tag("mide".into()), Graph::People),
        [Value::Number(40.0), Value::Number(0.0)]
    );
    assert_eq!(
        run(Subject::Tag("mide".into()), Graph::FoodYear),
        [Value::Number(1.75)]
    );
    assert_eq!(
        run(Subject::Tag("mide".into()), Graph::Price("oats".into())),
        [Value::Number(175.0)]
    );
    assert_eq!(
        run(Subject::Global, Graph::People),
        [Value::Number(140.0), Value::Number(0.0)]
    );
    assert_eq!(
        run(Subject::Place("b".into()), Graph::People),
        [Value::Number(30.0), Value::Number(0.0)]
    );
    assert_eq!(
        run(Subject::Place("c".into()), Graph::Price("oats".into())),
        [Value::Undefined]
    );
}

#[test]
fn value_graphs_name_the_six_largest_goods_and_fold_the_rest_into_other() {
    let mut p = place("cong", 1, 0, 0, 0);
    p.goods = (0..8_u64)
        .map(|i| GoodRecord {
            id: format!("good{i}"),
            price: 0,
            produced: 0,
            used: 0,
            lost: 0,
            produced_value: u128::from(1000 * (i + 1)),
            used_value: 0,
        })
        .collect();
    let game = view((768, 10), Some((768, 10)), vec![month(768, 10, vec![p])]);
    let result = chart(ask(&game, Graph::Made, Range::Year, 250));
    assert_eq!(
        result.series,
        [
            "good7", "good6", "good5", "good4", "good3", "good2", "other"
        ]
    );
    assert_eq!(
        result.columns[11].values[6],
        Value::Number(3.0),
        "good1 and good0 are 2 + 1 value units"
    );
    assert_eq!(result.columns[11].values[0], Value::Number(8.0));
    assert!(result.stacked);
    let used = chart(ask(&game, Graph::Used, Range::Year, 250));
    assert!(used.series.is_empty(), "nothing was used, so no series");
}
