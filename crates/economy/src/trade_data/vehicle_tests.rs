use super::*;
use crate::fixtures;

fn index(rules: &Rules, good: &str) -> u32 {
    crate::trade_data::convert(rules.good_index_by_id(good).unwrap())
}

#[test]
fn ck882_three_quarters_of_each_line_come_back_and_at_least_one_unit() {
    let rules = fixtures::shipped();
    let (hide, oak) = (index(&rules, "hides"), index(&rules, "hardwood"));
    let back = |parts: BuildParts| {
        let units = recovered(&rules, &parts).unwrap();
        (units[hide as usize], units[oak as usize])
    };
    assert_eq!(back(vec![vec![(oak, 4)]]), (0, 3));
    assert_eq!(back(vec![vec![(oak, 2)]]), (0, 1));
    assert_eq!(back(vec![vec![(oak, 1)]]), (0, 1));
    assert_eq!(back(vec![vec![]]), (0, 0));
    // Each line is rounded by itself, also where two are of one good.
    assert_eq!(back(vec![vec![(oak, 2)], vec![(oak, 2)]]), (0, 2));
    // A line of two goods is rounded as one, and what comes back is shared between them. None gives more than went in.
    for (hides, oaks) in [(1, 3), (3, 1), (2, 2), (7, 4)] {
        let (hides_back, oaks_back) = back(vec![vec![(hide, hides), (oak, oaks)]]);
        assert_eq!(hides_back + oaks_back, (hides + oaks) * 3 / 4);
        assert!(hides_back <= hides && oaks_back <= oaks);
    }
}

#[test]
fn ck882_a_line_of_a_category_has_no_unit_too_many() {
    let rules = fixtures::shipped();
    let [wood, hide, linen, hemp] =
        ["hardwood", "hides", "linen", "hemp"].map(|id| index(&rules, id));
    let wagon = rules
        .vehicles
        .iter()
        .find(|kind| kind.id == "covered_wagon");
    let wagon = wagon.unwrap();
    let of = |category: &str| {
        let mut inputs = wagon.inputs.iter();
        inputs.position(|input| input.category.as_deref() == Some(category))
    };
    let (planks, cover) = (of("wood").unwrap(), of("fabric").unwrap());
    assert_eq!(wagon.inputs[cover].amount, 8);
    let fits = |line: &[(u32, u64)]| {
        let mut parts = vec![Vec::new(); wagon.inputs.len()];
        parts[planks] = vec![(wood, wagon.inputs[planks].amount)];
        parts[cover] = line.to_vec();
        parts[cover].sort_unstable();
        wagon.can_be_made_of(&rules, &parts)
    };
    // A hide is eight units of fabric, and a pound of linen or hemp is one.
    assert!(fits(&[(hide, 1)]) && fits(&[(linen, 8)]) && fits(&[(hemp, 8)]));
    assert!(fits(&[(linen, 3), (hemp, 5)]), "a mixture");
    assert!(!fits(&[(linen, 3), (hemp, 4)]), "too little");
    assert!(!fits(&[(linen, 4), (hemp, 5)]), "one pound too many");
    assert!(!fits(&[(hide, 1), (linen, 1)]), "the linen is of no use");
    assert!(!fits(&[(hide, 1), (linen, 8), (hemp, 8)]), "three covers");
    assert!(!fits(&[(hide, 2)]) && !fits(&[(hide, 1), (linen, 0)]));
    // What cannot be avoided stands: the last hide is not used up.
    let mut odd = wagon.clone();
    odd.inputs[cover].amount = 9;
    let parts = |line: Vec<(u32, u64)>| {
        let mut parts = vec![Vec::new(); odd.inputs.len()];
        parts[planks] = vec![(wood, odd.inputs[planks].amount)];
        parts[cover] = line;
        parts
    };
    assert!(odd.can_be_made_of(&rules, &parts(vec![(hide, 2)])));
    assert!(!odd.can_be_made_of(&rules, &parts(vec![(hide, 3)])));
}
