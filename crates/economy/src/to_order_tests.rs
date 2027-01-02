//! Hand querns: grain ground to order, the stone it wears and what is left begun (CK-877).

use super::*;
use crate::fixtures::shipped;
use crate::fixtures::to_order::{BARLEY_BAGS, OAT_BAGS};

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
