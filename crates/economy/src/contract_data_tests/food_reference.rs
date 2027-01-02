//! Contract rewards and saved monthly food references.

#[test]
fn rules_without_caloric_food_refuse_the_missing_reference() {
    let mut rules = crate::fixtures::rules();
    for good in &mut rules.goods {
        good.kcal = 0;
    }
    let error = rules.validate("fixture").unwrap_err();
    assert_eq!(error.entry, "goods.food_reference");
    assert!(error.problem.contains("kcal-positive"));
}
