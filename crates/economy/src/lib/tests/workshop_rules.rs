//! Rules of workshops and farms that are refused, and what the shipped ones are worth.

use crate::Rules;
use crate::fixtures::shipped;
use crate::fixtures::to_order::{BARLEY_BAGS, OAT_BAGS};
use crate::method_rules::{Method, check_amounts, check_method};

#[test]
fn rules_that_make_something_of_nothing_are_refused() {
    let rules = shipped();
    let check = |change: &dyn Fn(&mut Method)| {
        let mut farm = rules.building_def("farm").unwrap().clone();
        let mut methods = farm.methods.iter();
        let at = methods.position(|item| item.id == "hand_milling").unwrap();
        change(&mut farm.methods[at]);
        check_method(&rules, &farm, &farm.methods[at])
            .and_then(|()| check_amounts(&rules, &farm.methods[at]))
    };
    assert_eq!(check(&|_| ()), Ok(()));
    let more = |id: &'static str, milli: u64| {
        check(&move |method| {
            *method.recipes[0]
                .outputs_milli
                .entry(id.into())
                .or_default() = milli;
        })
    };
    for (id, milli) in [(OAT_BAGS, 5001), ("husks", 999), (BARLEY_BAGS, 1000)] {
        assert!(more(id, milli).is_err(), "{id}");
    }
    assert!(check(&|method| method.recipes[1] = method.recipes[0].clone()).is_err());
    assert!(check(&|method| method.recipes.clear()).is_err());
    assert!(check(&|method| method.made_to_order = Some("fuel".into())).is_err());
    // A quern that wears no stone.
    assert!(check(&|method| method.recipes[1].extra_inputs.clear()).is_err());
    assert!(check(&|method| method.recipes[0].extra_inputs[0].quantity.numerator = 0).is_err());
}

#[test]
fn rules_whose_flour_or_husks_take_no_room_are_not_loaded() {
    let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game");
    let text = std::fs::read_to_string(shipped.join("economy.toml")).unwrap();
    // The rules are read with the files beside them.
    let folder = std::env::temp_dir().join(format!("ck877-rules-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for entry in std::fs::read_dir(&shipped).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != "economy.toml" {
            std::os::unix::fs::symlink(entry.path(), folder.join(entry.file_name())).unwrap();
        }
    }
    let load = |text: &str| {
        let path = folder.join("economy.toml");
        std::fs::write(&path, text).unwrap();
        Rules::load(path)
    };
    let as_shipped = load(&text).map(|_| ());
    let changed = [
        (OAT_BAGS, "volume_ml=4200"),
        (BARLEY_BAGS, "volume_ml=7600"),
        ("husks", "volume_ml=32000"),
    ]
    .map(|(id, volume)| {
        let (before, after) = text.split_once(&format!("id=\"{id}\"")).unwrap();
        assert!(after.contains(volume));
        let after = after.replacen(volume, "volume_ml=0", 1);
        load(&format!("{before}id=\"{id}\"{after}")).map(|_| ())
    });
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(as_shipped, Ok(()));
    for refused in changed {
        let problem = refused.unwrap_err().problem;
        assert!(problem.contains("a weight and a volume"), "{problem}");
    }
}

#[test]
fn ck519_rules_refuse_shearing_with_any_other_recipe() {
    let mut rules = shipped();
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

    let mut two_shear = shipped();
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

#[test]
fn ck724_a_butchered_cow_and_sheep_are_worth_more_than_living_ones() {
    let rules = shipped();
    let price = |id: &str| rules.goods[crate::fixtures::good(&rules, id)].base_price;
    let mut found = 0;
    for recipe in rules
        .buildings
        .iter()
        .flat_map(|kind| &kind.methods)
        .flat_map(|method| &method.recipes)
    {
        let crate::RecipeInput::Butcher(animal) = &recipe.input else {
            continue;
        };
        if animal == "cattle" || animal == "sheep" {
            let worth: u64 = recipe
                .outputs_milli
                .iter()
                .map(|(good, amount)| amount * price(good))
                .sum();
            assert!(worth > price(animal) * 1000, "{animal}: {worth}");
            found += 1;
        }
    }
    assert_eq!(found, 8, "four kinds of building butcher cattle and sheep");
}
