use super::cases_lifecycle::{CASES, MORE_CASES, tagged_cases};
use super::{
    CHECKS, CaseSet, SETS, case_set, metrics, quad, requested_case, requested_sets, scene,
};

/// The sets partition the target: every case is in exactly one, each set has a case and a check, the `gpu` set is exactly the
/// readbacks, and each module's window cases are in the window set that module belongs to.
pub(super) fn check_the_case_sets_partition_the_target() -> Result<(), String> {
    let tagged: Vec<(&str, CaseSet)> = tagged_cases().map(|(case, set)| (case.0, set)).collect();
    // A name is listed once: a repeat would make one case belong to two arrays, hence possibly to two sets.
    let mut names: Vec<&str> = tagged.iter().map(|(name, _)| *name).collect();
    names.sort_unstable();
    if let Some(twice) = names.windows(2).find_map(|pair| match pair {
        [first, second] if first == second => Some(*first),
        _ => None,
    }) {
        return Err(format!("the case {twice:?} is listed twice"));
    }
    for (name, set) in SETS {
        if !tagged.iter().any(|(_, own)| *own == set) {
            return Err(format!("the {name} set has no case"));
        }
        if !CHECKS.iter().any(|(_, sets, _)| sets.contains(&set)) {
            return Err(format!("the {name} set has no supervisor check"));
        }
    }
    let gpu: Vec<&str> = tagged
        .iter()
        .filter(|(_, set)| *set == CaseSet::Gpu)
        .map(|(name, _)| *name)
        .collect();
    if !gpu.contains(&"readback") || !gpu.iter().all(|case| case.starts_with("readback")) {
        return Err(format!(
            "the gpu set is {gpu:?}; only the off-screen readbacks open no window"
        ));
    }
    if tagged
        .iter()
        .any(|(name, set)| name.starts_with("readback") && *set != CaseSet::Gpu)
    {
        return Err("a readback is not in the gpu set".to_owned());
    }
    // The array rule, stated per array here (not through `tagged_cases`): a module's window cases are in its set.
    let modules: [(&str, Vec<&str>, CaseSet); 5] = [
        (
            "presenter.rs and presenter_quad/",
            CASES
                .iter()
                .chain(MORE_CASES.iter())
                .chain(quad::CASES.iter())
                .chain(quad::MORE.iter())
                .map(|case| case.0)
                .collect(),
            CaseSet::WindowCore,
        ),
        (
            "presenter_metrics/",
            metrics::CASES
                .iter()
                .chain(metrics::MORE.iter())
                .map(|case| case.0)
                .collect(),
            CaseSet::WindowCore,
        ),
        (
            "presenter_scene/cases.rs",
            scene::CASES
                .iter()
                .chain(scene::MORE.iter())
                .map(|case| case.0)
                .collect(),
            CaseSet::WindowScene,
        ),
        (
            "presenter_scene/compat.rs",
            scene::compat::CASES
                .iter()
                .chain(scene::compat::MORE.iter())
                .chain(scene::compat::BINDLESS.iter())
                .map(|case| case.0)
                .collect(),
            CaseSet::WindowCompat,
        ),
        (
            "presenter_scene/instanced.rs",
            scene::instanced::CASES
                .iter()
                .chain(scene::instanced::MORE.iter())
                .chain(scene::instanced::BINDLESS.iter())
                .map(|case| case.0)
                .collect(),
            CaseSet::WindowInstanced,
        ),
    ];
    for (module, cases, expected) in modules {
        for case in cases {
            if case.starts_with("readback") {
                continue;
            }
            let seen = case_set(case);
            if seen != expected {
                return Err(format!(
                    "the case {case:?} of {module} is in {seen:?}, not {expected:?}"
                ));
            }
        }
    }
    Ok(())
}

/// The set arguments are validated: none means all five, one name means that set, anything else is an error (the old name
/// `window` included).
pub(super) fn check_the_case_set_arguments_are_validated() -> Result<(), String> {
    let args = |words: &[&str]| {
        words
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>()
    };
    let all = vec![
        CaseSet::Gpu,
        CaseSet::WindowCore,
        CaseSet::WindowScene,
        CaseSet::WindowCompat,
        CaseSet::WindowInstanced,
    ];
    if requested_sets(&args(&[])) != Ok(all.clone())
        || requested_sets(&args(&["--nocapture", "filter"])) != Ok(all)
    {
        return Err("no --set must mean all five sets, ignoring Cargo's own arguments".to_owned());
    }
    for (name, set) in SETS {
        if requested_sets(&args(&["--set", name])) != Ok(vec![set])
            || requested_sets(&args(&["--nocapture", "--set", name])) != Ok(vec![set])
        {
            return Err(format!("--set {name} must select exactly that set"));
        }
    }
    for bad in [
        &["--set"][..],
        &["--set", ""],
        &["--set", "all"],
        &["--set", "GPU"],
        &["--set", "window"],
        &["--set", "gpu", "--set", "window-core"],
        &["--set", "gpu", "--set", "gpu"],
        &["--set=gpu"],
        &["--sets", "gpu"],
    ] {
        if requested_sets(&args(bad)).is_ok() {
            return Err(format!("{bad:?} must be an error, not a run"));
        }
    }
    // The stale name fails loudly and names the five sets.
    let stale = requested_sets(&args(&["--set", "window"])).expect_err("`window` is not a set");
    if !(stale.contains("unknown case set") && SETS.iter().all(|(name, _)| stale.contains(name))) {
        return Err(format!(
            "the stale name's error does not list the sets: {stale}"
        ));
    }
    let case = "proven_teardown_minimised";
    let core = [CaseSet::WindowCore];
    if requested_case(&args(&["--set", "window-core", "--case", case]), &core)
        != Ok(Some(case.to_owned()))
        || requested_case(&args(&["--set", "window-core"]), &core) != Ok(None)
    {
        return Err("a case filter must select one case inside its explicit set".to_owned());
    }
    for bad in [
        &["--case", case][..],
        &["--set", "window-core", "--case"],
        &["--set", "window-core", "--case", ""],
        &["--set", "window-core", "--case", "missing_case"],
        &["--set", "window-scene", "--case", case],
        &["--set", "window-core", "--case", case, "--case", case],
        &["--case", case, "--set", "window-core"],
        &["--set", "window-core", "--case=proven_teardown_minimised"],
    ] {
        let bad_args = args(bad);
        let invalid = match requested_sets(&bad_args) {
            Ok(sets) => requested_case(&bad_args, &sets).is_ok(),
            Err(_) => false,
        };
        if invalid {
            return Err(format!("invalid case filter {bad:?} must be refused"));
        }
    }
    Ok(())
}
