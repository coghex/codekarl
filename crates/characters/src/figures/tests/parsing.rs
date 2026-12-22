//! Exact decimal and trait-grade parsing.

use super::super::*;

#[test]
fn a_decimal_is_read_as_exact_thousandths() {
    assert_eq!(thousandths("0.95"), Some(950));
    assert_eq!(thousandths("0.6"), Some(600));
    assert_eq!(thousandths("1"), Some(1000));
    assert_eq!(thousandths("0"), Some(0));
    assert_eq!(thousandths("0.0005"), None);
    assert_eq!(thousandths("1e-1"), None);
    assert_eq!(thousandths("-0.5"), None);
    assert_eq!(thousandths("."), None);
}

#[test]
fn a_trait_entry_names_a_trait_or_a_grade_of_it() {
    let file = File { name: "f" };
    assert_eq!(
        trait_entry(&file, "e", "blind").unwrap_or_default(),
        ("blind".to_owned(), 1)
    );
    assert_eq!(
        trait_entry(&file, "e", "fool:S").unwrap_or_default(),
        ("fool".to_owned(), 4)
    );
    assert!(trait_entry(&file, "e", "fool:Z").is_err());
    assert!(trait_entry(&file, "e", "").is_err());
}
