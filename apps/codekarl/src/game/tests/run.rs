//! The game as a whole run: the configuration, `--load` and `--seed`, and the owner under the runtime.

use std::{
    fs,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

use ck_window::Notifier;

use super::setup::{fixture, write_save};
use crate::{
    FAILED, Shared, cli::RunOptions, execute_with, game::tests::write_scenario, mode::Backend,
    testing::Dir, windowed::Plan,
};

fn shared() -> Shared {
    Shared {
        quit: Arc::new(AtomicBool::new(false)),
        notifier: Notifier::new(),
    }
}

fn options(config: &Path, headless: bool, load: Option<&Path>, seed: Option<u64>) -> RunOptions {
    RunOptions {
        export_ore_claims: None,
        config: Some(config.to_path_buf()),
        headless,
        backend: None,
        load: load.map(Path::to_path_buf),
        seed,
        save: None,
    }
}

/// A configuration beside the fixture scenario: `[game]` (and a native-metal window when `windowed`).
fn configuration(dir: &Dir, windowed: bool) -> std::path::PathBuf {
    let window = if windowed {
        "[window]\nbackend = \"native-metal\"\n"
    } else {
        ""
    };
    let path = dir.0.join("config.toml");
    fs::write(
        &path,
        format!("{window}[game]\nscenario = \"assets/scenarios/fixture\"\nsaves = \"saves\"\n"),
    )
    .unwrap();
    path
}

fn no_window(_: crate::windowed::Setup) -> Plan {
    panic!("a failed start-up must stop before any window plan");
}

#[test]
fn load_and_seed_need_a_configuration_with_a_game_table() {
    let dir = Dir::new();
    let config = dir.0.join("config.toml");
    fs::write(&config, "[map]\ndirectory = \"nowhere\"\n").unwrap();
    for options in [
        options(&config, true, Some(Path::new("save")), None),
        options(&config, true, None, Some(1)),
    ] {
        let status = execute_with(&options, shared(), &[Backend::NativeMetal], no_window);
        assert_eq!(status.code, FAILED.code);
    }
}

#[test]
fn a_game_run_without_a_window_starts_the_owner_and_stops_it_cleanly() {
    let (dir, _game) = fixture();
    let config = configuration(&dir, false);
    for seed in [Some(42), None] {
        let status = execute_with(
            &options(&config, true, None, seed),
            shared(),
            &[],
            no_window,
        );
        assert_eq!(status.code, 0);
        assert!(!status.owners_incomplete);
    }
}

#[test]
fn a_headless_load_checks_the_save_and_exits_0() {
    let (dir, game) = fixture();
    let (save, _) = write_save(&game, 24, 7);
    let config = configuration(&dir, false);
    let status = execute_with(
        &options(&config, true, Some(&save), None),
        shared(),
        &[],
        no_window,
    );
    assert_eq!(status.code, 0);
    assert!(!status.owners_incomplete);
}

#[test]
fn a_refused_load_exits_1_and_opens_no_window() {
    let (dir, game) = fixture();
    let (save, _) = write_save(&game, 24, 7);
    let config = configuration(&dir, true);
    let available = [Backend::NativeMetal];

    // One changed byte.
    let mut bytes = fs::read(&save).unwrap();
    bytes[0] ^= 1;
    fs::write(&save, bytes).unwrap();
    let status = execute_with(
        &options(&config, false, Some(&save), None),
        shared(),
        &available,
        no_window,
    );
    assert_eq!(status.code, FAILED.code);

    // A save that is not there.
    let missing = dir.0.join("missing.cksave");
    let status = execute_with(
        &options(&config, false, Some(&missing), None),
        shared(),
        &available,
        no_window,
    );
    assert_eq!(status.code, FAILED.code);
}

#[test]
fn an_invalid_start_date_is_a_configuration_error_before_any_window() {
    let dir = Dir::new();
    write_scenario(
        &dir.0.join("assets/scenarios/fixture"),
        ck_sim::Date {
            year: 769,
            month: 2,
            day: 29,
            hour: 0,
        },
    );
    let config = configuration(&dir, true);
    let status = execute_with(
        &options(&config, false, None, Some(1)),
        shared(),
        &[Backend::NativeMetal],
        no_window,
    );
    assert_eq!(status.code, FAILED.code);
}

#[test]
fn a_game_and_a_map_directory_together_are_a_configuration_error() {
    let (dir, _game) = fixture();
    let config = dir.0.join("config.toml");
    fs::write(
        &config,
        "[game]\nscenario = \"assets/scenarios/fixture\"\n[map]\ndirectory = \"assets/map/fixture\"\n",
    )
    .unwrap();
    let status = execute_with(
        &options(&config, true, None, None),
        shared(),
        &[],
        no_window,
    );
    assert_eq!(status.code, FAILED.code);
}

/// The options of `--config FILE --headless [--load PATH | --seed N] --save PATH` (CK-466).
fn saving(config: &Path, load: Option<&Path>, seed: Option<u64>, save: &Path) -> RunOptions {
    RunOptions {
        save: Some(save.to_path_buf()),
        ..options(config, true, load, seed)
    }
}

/// What a game is, by its canonical state: its digest, its time and its seed.
fn state_of(
    game: &crate::config::GameConfig,
    path: Option<&Path>,
    seed: Option<u64>,
) -> (u64, ck_sim::GameTime, u64) {
    let prepared = crate::game::setup::prepare(
        &crate::game::setup::Request {
            game,
            vms: &[],
            load: path,
            seed,
        },
        || Ok(0x1234_5678_9abc_def0),
        &mut |_, _| {},
    )
    .unwrap();
    (
        prepared.simulation.digest().unwrap(),
        prepared.simulation.time(),
        prepared.simulation.seed(),
    )
}

#[test]
fn a_new_game_saved_from_the_command_line_loads_headless_as_the_game_it_was() {
    let (dir, game) = fixture();
    let config = configuration(&dir, false);
    // A path whose directory is not there yet is made, as a named save's is.
    let out = dir.0.join("elsewhere").join("new.cksave");
    let status = execute_with(
        &saving(&config, None, Some(42), &out),
        shared(),
        &[],
        no_window,
    );
    assert_eq!(status.code, 0);
    assert!(!status.owners_incomplete);
    assert!(out.is_file(), "the save is at the path");
    assert_eq!(
        state_of(&game, Some(&out), None),
        state_of(&game, None, Some(42)),
        "the loaded game is the saved one"
    );
    // The command line that loads it is the ordinary one.
    let status = execute_with(
        &options(&config, true, Some(&out), None),
        shared(),
        &[],
        no_window,
    );
    assert_eq!(status.code, 0);
}

#[test]
fn ore_export_loads_without_advancing_or_overwriting_the_save() {
    fn files(dir: &Path, exclude: &Path, result: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(&path, exclude, result);
            } else if path != exclude {
                result.push((path.clone(), fs::read(path).unwrap()));
            }
        }
    }
    let (dir, game) = fixture();
    let map = dir.0.join("assets/map/fixture");
    fs::copy(map.join("fertility.png"), map.join("ore.png")).unwrap();
    let manifest = map.join("map.toml");
    let mut contents = fs::read_to_string(&manifest).unwrap();
    contents.push_str("material_iron_ore = \"ore.png\"\n");
    fs::write(manifest, contents).unwrap();
    let (save, _) = write_save(&game, 24, 7);
    let before = fs::read(&save).unwrap();
    let config = configuration(&dir, false);
    let out = dir.0.join("ore.png");
    let mut before_files = Vec::new();
    files(&dir.0, &out, &mut before_files);
    before_files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut run = options(&config, true, Some(&save), None);
    run.export_ore_claims = Some(out.clone());
    let status = execute_with(&run, shared(), &[], no_window);
    assert_eq!(status.code, 0);
    assert_eq!(fs::read(&save).unwrap(), before);
    let mut after_files = Vec::new();
    files(&dir.0, &out, &mut after_files);
    after_files.sort_by(|a, b| a.0.cmp(&b.0));
    let changed: Vec<_> = after_files
        .iter()
        .filter(|entry| !before_files.contains(entry))
        .map(|entry| entry.0.clone())
        .collect();
    let removed: Vec<_> = before_files
        .iter()
        .filter(|entry| !after_files.contains(entry))
        .map(|entry| entry.0.clone())
        .collect();
    assert!(
        changed.is_empty() && removed.is_empty(),
        "export changed {changed:?}; removed {removed:?}"
    );
    let reader = png::Decoder::new(std::io::BufReader::new(fs::File::open(out).unwrap()))
        .read_info()
        .unwrap();
    assert_eq!((reader.info().width, reader.info().height), (4, 4));
}

#[test]
fn a_loaded_game_after_the_opening_is_saved_to_another_path_as_it_was() {
    let (dir, game) = fixture();
    let (source, digest) = write_save(&game, 24, 7);
    let config = configuration(&dir, false);
    let out = dir.0.join("copy.cksave");
    let status = execute_with(
        &saving(&config, Some(&source), None, &out),
        shared(),
        &[],
        no_window,
    );
    assert_eq!(status.code, 0);
    let (copied, time, seed) = state_of(&game, Some(&out), None);
    assert_eq!(
        copied, digest,
        "the copy holds the state of the input after 24 ticks"
    );
    assert_eq!((time, seed), {
        let (_, time, seed) = state_of(&game, Some(&source), None);
        (time, seed)
    });
}

#[test]
fn a_save_is_never_written_over_a_file_that_is_there_the_load_input_included() {
    let (dir, game) = fixture();
    let (source, _) = write_save(&game, 24, 7);
    let config = configuration(&dir, false);
    let known = b"not a save, and not to be touched".to_vec();
    let there = dir.0.join("there.cksave");
    fs::write(&there, &known).unwrap();
    let before = fs::read(&source).unwrap();
    for (load, save) in [
        (None, &there),
        (Some(&source), &there),
        (Some(&source), &source),
    ] {
        let status = execute_with(
            &saving(
                &config,
                load.map(std::path::PathBuf::as_path),
                if load.is_none() { Some(42) } else { None },
                save,
            ),
            shared(),
            &[],
            no_window,
        );
        assert_eq!(status.code, FAILED.code, "{load:?} to {save:?}");
    }
    assert_eq!(
        fs::read(&there).unwrap(),
        known,
        "the file that was there is as it was"
    );
    assert_eq!(
        fs::read(&source).unwrap(),
        before,
        "the load input is as it was"
    );
    // A directory there is refused too.
    let directory = dir.0.join("a_directory");
    fs::create_dir(&directory).unwrap();
    let status = execute_with(
        &saving(&config, None, Some(42), &directory),
        shared(),
        &[],
        no_window,
    );
    assert_eq!(status.code, FAILED.code);
    assert!(directory.is_dir());
}

#[test]
fn a_save_that_cannot_be_written_exits_1_and_leaves_no_file() {
    let (dir, _game) = fixture();
    let config = configuration(&dir, false);
    // A regular file where the destination's directory has to be.
    let blocker = dir.0.join("blocker");
    fs::write(&blocker, b"a file").unwrap();
    let out = blocker.join("new.cksave");
    let status = execute_with(
        &saving(&config, None, Some(42), &out),
        shared(),
        &[],
        no_window,
    );
    assert_eq!(status.code, FAILED.code);
    assert!(!out.exists());
    assert_eq!(fs::read(&blocker).unwrap(), b"a file");
}

#[test]
fn a_save_needs_a_configuration_with_a_game_table() {
    let dir = Dir::new();
    // A valid configuration with no `[game] table: without the guard the run would start (as an ordinary headless run does) and only
    // the refusal of the save can fail it.
    let config = dir.0.join("config.toml");
    fs::write(&config, "[log]\nlevel = \"error\"\n").unwrap();
    let out = dir.0.join("new.cksave");
    let status = execute_with(&saving(&config, None, None, &out), shared(), &[], |_| {
        panic!("the save is refused before any window plan")
    });
    assert_eq!(status.code, FAILED.code);
    assert!(!out.exists());
}
