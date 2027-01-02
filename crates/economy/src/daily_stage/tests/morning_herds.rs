//! Morning herd products, slaughter, births, and post-payday herd counts.

#[test]
fn ck519_rules_refuse_shearing_with_any_other_recipe() {
    let mut rules = crate::fixtures::shipped();
    rules.validate("shipped").unwrap();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let shear = farm
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let other = farm
        .methods
        .iter()
        .find(|method| method.id == "milking")
        .unwrap()
        .recipes[0]
        .clone();
    farm.methods[shear].recipes.push(other);
    let error = rules.validate("fixture").unwrap_err();
    assert!(error.entry.contains("shearing"));
    assert!(error.problem.contains("shearing"));

    let mut two_shear = crate::fixtures::shipped();
    let method = two_shear
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == "shearing")
        .unwrap();
    method.recipes.push(method.recipes[0].clone());
    assert!(
        two_shear
            .validate("fixture")
            .unwrap_err()
            .entry
            .contains("shearing")
    );
}
