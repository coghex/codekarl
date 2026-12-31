use super::*;

#[test]
fn year_files_are_read_with_their_hash_checked_and_a_missing_or_damaged_one_is_a_gap() {
    let dir = std::env::temp_dir().join(format!("ck-history-view-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let folder = dir.join("history").join(format!("{:016x}", 1_u64));
    std::fs::create_dir_all(&folder).unwrap();
    let years = |year: u16, people: u64| {
        let bytes = encode_year(&[month(year, 12, vec![place("cong", people, 0, 0, 0)])]).unwrap();
        let hash: [u8; 32] = Sha256::digest(&bytes).into();
        (bytes, hash)
    };
    let (first, first_hash) = years(768, 10);
    let (second, second_hash) = years(769, 20);
    let (third, third_hash) = years(770, 30);
    std::fs::write(
        folder.join(format!("0768-{}.ckhist", hex(&first_hash))),
        &first,
    )
    .unwrap();
    let mut damaged = second.clone();
    *damaged.last_mut().unwrap() ^= 1;
    std::fs::write(
        folder.join(format!("0769-{}.ckhist", hex(&second_hash))),
        &damaged,
    )
    .unwrap();
    let game = View {
        revision: 7,
        saves: dir.clone(),
        campaign: 1,
        origin: (768, 12),
        start: start(768, 12, 1),
        years: vec![(768, first_hash), (769, second_hash), (770, third_hash)],
        // 770's file is not written yet: its bytes are held.
        pending: vec![(third_hash, Arc::new(third))],
        running: Arc::new(Vec::new()),
        horizon: Some((770, 12)),
    };
    let cache = Mutex::new(Cache::default());
    let request = Request {
        subject: Subject::Global,
        graph: Graph::People,
        range: Range::All,
        budget: 250,
        serial: 1,
    };
    let answer = graph(&game, &cache, &request);
    let result = chart(answer.outcome);
    let workers: Vec<_> = result
        .columns
        .iter()
        .map(|c| c.values.first().copied())
        .collect();
    assert_eq!(
        workers,
        [Some(Value::Number(10.0)), None, Some(Value::Number(30.0))]
    );
    assert_eq!(
        cache.lock().unwrap().len(),
        2,
        "the damaged file is not kept"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_last_year_keeps_the_right_edge_and_a_missing_first_year_keeps_the_left() {
    let running = vec![month(770, 1, vec![place("cong", 5, 0, 0, 0)])];
    // The history began in October 768 and has read nothing before 770, and the horizon is 770-03.
    let game = view((768, 10), Some((770, 3)), running);
    let result = chart(ask(&game, Graph::People, Range::All, 250));
    assert_eq!(result.columns.len(), 3, "768, 769 and 770");
    assert_eq!(
        result.columns[0].from,
        (768, 10),
        "all starts at the origin"
    );
    assert_eq!(
        result.columns.iter().map(|c| c.months).collect::<Vec<_>>(),
        [0, 0, 1]
    );
    assert_eq!(result.horizon, (770, 3));
    let short = view(
        (768, 10),
        Some((770, 3)),
        vec![month(770, 1, vec![place("cong", 5, 0, 0, 0)])],
    );
    let recent = chart(ask(&short, Graph::People, Range::Years3, 250));
    assert_eq!(
        recent.columns.last().unwrap().to,
        (770, 3),
        "the chart never slides back"
    );
}

#[test]
fn pops_are_labelled_by_what_tells_them_apart_and_numbered_when_nothing_does() {
    let pop = |id: u64, kind: &str, culture: &str, religion: &str| PopRecord {
        id,
        place: "cong".into(),
        kind: kind.into(),
        culture: culture.into(),
        religion: religion.into(),
        people: 1,
        workers: 1,
        dependents: 0,
        food_year_pm: Some(1),
        births: 0,
        deaths: 0,
    };
    let mut ties = Vec::new();
    let split = label_pops(
        &[
            pop(1, "peasant", "irish", "christian"),
            pop(2, "peasant", "irish", "pagan"),
            pop(3, "lord", "irish", "christian"),
        ],
        &mut ties,
    );
    assert_eq!(
        split.iter().map(|row| row.adds).collect::<Vec<_>>(),
        ["religion", "religion", "none"]
    );
    assert!(ties.is_empty());
    let by_culture = label_pops(
        &[
            pop(1, "peasant", "irish", "christian"),
            pop(2, "peasant", "norse", "christian"),
        ],
        &mut ties,
    );
    assert_eq!(by_culture[0].adds, "culture");
    let mut alike = label_pops(
        &[
            pop(30, "peasant", "irish", "christian"),
            pop(20, "peasant", "irish", "christian"),
            pop(10, "peasant", "irish", "pagan"),
        ],
        &mut ties,
    );
    assert_eq!(alike[0].adds, "both");
    assert_eq!(ties, [30, 20]);
    // Pop 30 appeared before pop 20; ids break the rest.
    number_ties(&mut alike, &HashMap::from([(30, 5), (20, 9)]));
    assert_eq!(
        alike.iter().map(|row| row.ordinal).collect::<Vec<_>>(),
        [1, 2, 0]
    );
    number_ties(&mut alike, &HashMap::new());
    assert_eq!(
        alike.iter().map(|row| row.ordinal).collect::<Vec<_>>(),
        [2, 1, 0],
        "same month: lower id first"
    );
}

#[test]
fn a_pops_answer_carries_its_own_latest_record_even_when_the_latest_month_lacks_it() {
    let pop = |place: &str, religion: &str| PopRecord {
        id: 9,
        place: place.into(),
        kind: "peasant".into(),
        culture: "irish".into(),
        religion: religion.into(),
        people: 5,
        workers: 3,
        dependents: 2,
        food_year_pm: Some(4),
        births: 0,
        deaths: 0,
    };
    let mut early = place("cong", 3, 2, 0, 0);
    early.pops = vec![pop("cong", "pagan")];
    let mut moved = place("armagh", 3, 2, 0, 0);
    moved.pops = vec![pop("armagh", "christian")];
    let running = vec![
        month(770, 1, vec![early]),
        month(770, 2, vec![moved]),
        // The pop is in no place this month.
        month(770, 3, vec![place("cong", 1, 0, 0, 0)]),
    ];
    let game = view((770, 1), Some((770, 3)), running);
    let request = Request {
        subject: Subject::Pop(9),
        graph: Graph::People,
        range: Range::Year,
        budget: 250,
        serial: 1,
    };
    let answer = graph(&game, &Mutex::new(Cache::default()), &request);
    let record = answer.pop.expect("the pop's last record").pop;
    assert_eq!(
        (record.place.as_str(), record.religion.as_str()),
        ("armagh", "christian"),
        "its latest month, not the latest month of the game"
    );
    assert!(
        graph(
            &game,
            &Mutex::new(Cache::default()),
            &Request {
                subject: Subject::Global,
                ..request
            }
        )
        .pop
        .is_none()
    );
}

#[test]
fn a_pops_label_is_its_own_latest_records_whatever_range_is_plotted_and_alike_pops_are_numbered() {
    let pop = |id: u64| PopRecord {
        id,
        place: "cong".into(),
        kind: "peasant".into(),
        culture: "irish".into(),
        religion: "pagan".into(),
        people: 5,
        workers: 3,
        dependents: 2,
        food_year_pm: Some(4),
        births: 0,
        deaths: 0,
    };
    // Two pops alike in type, culture and religion at one place in 770, then neither is in any place for two years: a last record
    // far outside a year's range, and absent from the latest month's subjects.
    let mut early = place("cong", 6, 4, 0, 0);
    early.pops = vec![pop(9), pop(8)];
    let held = encode_year(&[month(770, 1, vec![early])]).unwrap();
    let hash: [u8; 32] = Sha256::digest(&held).into();
    let game = View {
        revision: 7,
        saves: std::env::temp_dir().join("ck-history-view-missing"),
        campaign: 1,
        origin: (770, 1),
        start: start(770, 1, 1),
        years: vec![(770, hash)],
        pending: vec![(hash, Arc::new(held))],
        running: Arc::new(vec![month(772, 6, vec![place("cong", 1, 0, 0, 0)])]),
        horizon: Some((772, 6)),
    };
    for range in [Range::Year, Range::Years3, Range::All] {
        for (id, ordinal) in [(8, 1), (9, 2)] {
            let request = Request {
                subject: Subject::Pop(id),
                graph: Graph::People,
                range,
                budget: 250,
                serial: 1,
            };
            let answer = graph(&game, &Mutex::new(Cache::default()), &request);
            let named = answer.pop.expect("its own latest record, in range or not");
            assert_eq!(
                (
                    named.pop.id,
                    named.pop.place.as_str(),
                    named.adds,
                    named.ordinal
                ),
                (id, "cong", "both", ordinal),
                "{range:?}: alike pops are told apart as the picker does, by first appearance then id"
            );
        }
    }
    // What the Lua window reads carries the label's two parts.
    let request = Request {
        subject: Subject::Pop(9),
        graph: Graph::People,
        range: Range::Year,
        budget: 250,
        serial: 1,
    };
    let ConfigValue::Table(fields) =
        graph(&game, &Mutex::new(Cache::default()), &request).to_value()
    else {
        panic!("an answer is a table");
    };
    let ConfigValue::Table(pop) = &fields["pop"] else {
        panic!("a pop's answer names the pop");
    };
    assert_eq!(pop["adds"], text("both"));
    assert_eq!(pop["ordinal"], int(2));
}

#[test]
fn subjects_list_global_and_tags_and_each_places_pops_from_the_latest_readable_month() {
    let mut a = place("a", 1, 0, 0, 0);
    a.tag = Some("mide".into());
    a.pops = vec![PopRecord {
        id: 0xabc,
        place: "a".into(),
        kind: "peasant".into(),
        culture: "irish".into(),
        religion: "pagan".into(),
        people: 1,
        workers: 1,
        dependents: 0,
        food_year_pm: Some(1),
        births: 0,
        deaths: 0,
    }];
    let b = place("b", 1, 0, 0, 0);
    let game = view((768, 10), Some((768, 11)), vec![month(768, 10, vec![a, b])]);
    let ConfigValue::Table(result) = subjects(&game, &Mutex::new(Cache::default())) else {
        panic!("a table");
    };
    assert_eq!(
        result["tags"],
        ConfigValue::Array(vec![text("global"), text("mide")])
    );
    let ConfigValue::Table(places) = &result["places"] else {
        panic!("places")
    };
    assert_eq!(
        places["global"],
        ConfigValue::Array(vec![text("a"), text("b")])
    );
    assert_eq!(places["mide"], ConfigValue::Array(vec![text("a")]));
    let ConfigValue::Table(pops) = &result["pops"] else {
        panic!("pops")
    };
    let ConfigValue::Array(rows) = &pops["a"] else {
        panic!("rows")
    };
    let ConfigValue::Table(row) = &rows[0] else {
        panic!("row")
    };
    assert_eq!(row["id"], text("0000000000000abc"));
    // Without any record there is `global` alone (rule 25).
    let ConfigValue::Table(empty) = subjects(
        &view((768, 10), None, Vec::new()),
        &Mutex::new(Cache::default()),
    ) else {
        panic!("a table");
    };
    assert_eq!(empty["tags"], ConfigValue::Array(vec![text("global")]));
}

/// CK-651: a graph and the picker say the same until the first month is recorded. Months that are due but cannot be read are another case.
#[test]
fn a_graph_and_the_picker_say_there_are_no_records_until_the_first_month_ends() {
    let picker = |view: &View| {
        let ConfigValue::Table(fields) = subjects(view, &Mutex::new(Cache::default())) else {
            panic!("a table");
        };
        fields.get("message").cloned()
    };
    let sentence = text("no records until the first month ends");
    let request = Request {
        subject: Subject::Place("cong".into()),
        graph: Graph::People,
        range: Range::Years3,
        budget: 250,
        serial: 1,
    };
    for horizon in [None, Some((768, 9))] {
        let game = view((768, 10), horizon, Vec::new());
        let ConfigValue::Table(fields) =
            graph(&game, &Mutex::new(Cache::default()), &request).to_value()
        else {
            panic!("an answer is a table");
        };
        assert_eq!(fields.get("message"), Some(&sentence), "{horizon:?}");
        assert_eq!(picker(&game), Some(sentence.clone()), "{horizon:?}");
    }
    let recorded = vec![month(768, 10, vec![place("cong", 2, 0, 0, 0)])];
    assert_eq!(picker(&view((768, 10), Some((768, 10)), recorded)), None);
    let unreadable = view((768, 10), Some((768, 10)), Vec::new());
    assert_eq!(picker(&unreadable), None);
}

#[test]
fn the_host_answers_off_thread_and_keeps_years_until_a_load_drops_them() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let host = Host::new(Arc::new(move || {
        let _ = sender.send(());
    }));
    let game = view(
        (768, 10),
        Some((768, 10)),
        vec![month(768, 10, vec![place("cong", 2, 0, 0, 0)])],
    );
    assert!(host.subjects().is_none(), "no history is published yet");
    host.publish(game, false);
    let request = |number| Request {
        subject: Subject::Global,
        graph: Graph::People,
        range: Range::Year,
        budget: 250,
        serial: number,
    };
    host.request(request(1));
    host.request(request(2));
    receiver.recv().unwrap();
    receiver.recv().unwrap();
    let mut answers = host.take();
    answers.sort_by_key(|answer| answer.request);
    assert_eq!(
        answers
            .iter()
            .map(|a| (a.request, a.revision))
            .collect::<Vec<_>>(),
        [(1, 7), (2, 7)]
    );
    assert!(host.take().is_empty());
    host.publish(view((768, 10), None, Vec::new()), true);
    assert_eq!(host.cached_years(), 0);
}
