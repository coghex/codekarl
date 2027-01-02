//! Opening credit, clean-year rewards, losses, and write-offs.

use super::*;

#[test]
fn credit_losses_are_floored_and_merged_by_people() {
    let mut credit = Credit::new(450).unwrap();
    credit.proportional_loss(100, 1, 13).unwrap();
    assert_eq!(credit.value(), 443);
    credit.proportional_loss(50, 4, 10).unwrap();
    assert_eq!(credit.value(), 423);
    let loaded = Credit::from_bytes(&credit.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded
            .merged(3, Credit::new(700).unwrap(), 1)
            .unwrap()
            .value(),
        492
    );
    credit.award(1000);
    assert_eq!(credit.value(), 1000);
    assert_eq!(credit.proportional_loss(50, 1, 0), None);
    assert!(Credit::from_bytes(&1001_u16.to_le_bytes()).is_err());
}

#[test]
fn clean_year_award_uses_saved_flags_even_if_a_contract_has_ended() {
    let mut book = ContractBook::default();
    for id in 1..=4 {
        book.credit.insert(id, Credit::new(500).unwrap());
    }
    book.years.insert(
        1,
        CleanYear {
            owed: true,
            short: false,
        },
    );
    book.years.insert(
        2,
        CleanYear {
            owed: true,
            short: true,
        },
    );
    book.years.insert(
        3,
        CleanYear {
            owed: false,
            short: false,
        },
    );
    book.years.insert(
        4,
        CleanYear {
            owed: true,
            short: false,
        },
    );
    let mut loaded = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    loaded.merge_full(4, 2, 1, 1).unwrap();
    assert_eq!(
        loaded.years[&2],
        CleanYear {
            owed: true,
            short: true
        }
    );
    loaded.finish_year().unwrap();
    assert_eq!(loaded.credit[&1].value(), 505);
    assert_eq!(loaded.credit[&2].value(), 500);
    assert_eq!(loaded.credit[&3].value(), 500);
    assert!(loaded.years.is_empty());
    loaded.finish_year().unwrap();
    assert_eq!(loaded.credit[&1].value(), 505);
}

#[test]
fn every_pop_type_must_author_a_valid_opening_credit_range() {
    let mut rules = crate::fixtures::rules();
    let name = rules.pop_types[0].id.clone();
    rules.pop_types[0].opening_credit_pm = None;
    let error = rules.validate("test").unwrap_err();
    assert_eq!(error.entry, format!("pop_types.{name}.opening_credit_pm"));
    rules.pop_types[0].opening_credit_pm = Some([700, 600]);
    assert_eq!(
        rules.validate("test").unwrap_err().entry,
        format!("pop_types.{name}.opening_credit_pm")
    );
    rules.pop_types[0].opening_credit_pm = Some([0, 1001]);
    assert_eq!(
        rules.validate("test").unwrap_err().entry,
        format!("pop_types.{name}.opening_credit_pm")
    );
}
