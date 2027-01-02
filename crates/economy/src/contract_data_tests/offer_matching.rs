//! Contract kind validation, live matching, and calendar limits.

use super::*;

#[test]
fn merge_does_not_carry_an_old_window_into_the_current_one() {
    let limit = NewLimit {
        group: "fief".into(),
        count: 2,
        window: LimitWindow::Month,
    };
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.credit.insert(2, Credit::new(500).unwrap());
    book.note_match(1, &limit, date(768, 11, 30)).unwrap();
    book.note_match(2, &limit, date(768, 12, 1)).unwrap();
    book.merge_full(1, 2, 1, 1).unwrap();
    assert_eq!(
        book.matched_count(2, "fief", LimitWindow::Month, date(768, 12, 1)),
        Some(1)
    );
    assert_eq!(
        book.matched_count(2, "fief", LimitWindow::Month, date(769, 1, 1)),
        Some(0)
    );
}

#[test]
fn kind_data_names_sides_and_reports_invalid_credit_and_periods() {
    let text = r#"
id = "example"
sides = ["giver", "receiver"]
offering_side = 0
timing = "daily"
seeking_rule = "never"
term_rule = "principal"
offering_rule = "eligible"
seeker_rule = "eligible"
minimum_credit_pm = 200
breakable_sides = [false, false]
forced_end = ["close_out", "close_out"]
tradable_sides = [true, true]
duration_periods = 12
allow_open_ended = false
rate_pm = 10
[new_limits.receiver]
group = "example"
count = 1
window = "month"
"#;
    let kind: ContractKind = toml::from_str(text).unwrap();
    assert_eq!(
        kind.new_limits["receiver"],
        NewLimit {
            group: "example".into(),
            count: 1,
            window: LimitWindow::Month
        }
    );
    let mut rules = crate::fixtures::rules();
    let index = rules.contract_kinds.len();
    rules.contract_kinds.push(kind);
    rules.validate("fixture").unwrap();
    rules.contract_kinds[index].seeking_rule = "unknown".into();
    let error = rules.validate("fixture").unwrap_err();
    assert_eq!(error.entry, "contract_kinds.example.seeking_rule");
    assert!(error.problem.contains("unknown contract seeking rule"));
    rules.contract_kinds[index].seeking_rule = "never".into();
    let mut other = rules.contract_kinds[index].clone();
    other.id = "other".into();
    other.new_limits.get_mut("receiver").unwrap().count = 2;
    rules.contract_kinds.push(other);
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.other.new_limits"
    );
    rules.contract_kinds.pop();
    rules.contract_kinds[index].minimum_credit_pm = 1001;
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.minimum_credit_pm"
    );
    rules.contract_kinds[index].minimum_credit_pm = 200;
    rules.contract_kinds[index].duration_periods = Some(-1);
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.duration_periods"
    );
    rules.contract_kinds[index].duration_periods = None;
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.duration_periods"
    );
    rules.contract_kinds[index].duration_periods = Some(0);
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.duration_periods"
    );
    rules.contract_kinds[index].duration_periods = Some(12);
    rules.contract_kinds[index].period_days = Some(0);
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.period_days"
    );
    rules.contract_kinds[index].period_days = None;
    rules.contract_kinds[index].new_limits.insert(
        "stranger".into(),
        NewLimit {
            group: "example".into(),
            count: 1,
            window: LimitWindow::Day,
        },
    );
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.new_limits"
    );
    rules.contract_kinds[index].new_limits.remove("stranger");
    rules.contract_kinds[index].sides[1] = "giver".into();
    assert_eq!(
        rules.validate("fixture").unwrap_err().entry,
        "contract_kinds.example.sides"
    );
}

#[test]
fn kind_data_accepts_known_icons_and_refuses_unknown_ones() {
    let mut rules = crate::fixtures::rules();
    let mut kind = rules.contract_kinds[0].clone();
    kind.id = "icon_example".into();
    kind.icon = Some("unknown".into());
    let index = rules.contract_kinds.len();
    rules.contract_kinds.push(kind);
    let err = rules.validate("fixture").unwrap_err();
    assert_eq!(err.entry, "contract_kinds.icon_example.icon");
    assert!(err.problem.contains("unknown contract icon"));
    rules.contract_kinds[index].icon = Some("sack".into());
    rules.validate("fixture").unwrap();
    rules.contract_kinds[index].icon = None;
    rules.validate("fixture").unwrap();
}

#[test]
fn shipped_loan_kind_has_no_range_or_voluntary_break_and_closes_out_when_forced() {
    let rules = crate::fixtures::shipped();
    let kind = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap();
    assert_eq!(kind.sides, ["lender", "borrower"]);
    assert_eq!(kind.offering_side, 0);
    assert_eq!(kind.timing, MatchTiming::Daily);
    assert_eq!(
        kind.seeking_rule, "never",
        "ordinary loan seeking is deferred"
    );
    assert_eq!(kind.range_m, None);
    assert!(kind.active_limits.is_empty() && kind.new_limits.is_empty());
    assert_eq!(kind.minimum_credit_pm, 200);
    assert_eq!(kind.breakable_sides, [false, false]);
    assert_eq!(kind.forced_end, [ForcedEnd::CloseOut, ForcedEnd::CloseOut]);
    assert_eq!(kind.tradable_sides, [true, true]);
    assert_eq!(
        (kind.period_days, kind.duration_periods, kind.rate_pm),
        (None, Some(12), 10)
    );
}
