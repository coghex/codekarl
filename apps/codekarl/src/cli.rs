//! The command line: which command was asked for, or why the arguments are not understood.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use crate::mode::Backend;

/// The usage line printed by `--help`.
pub(crate) const USAGE: &str = "Usage: codekarl [--config PATH] [--headless | --backend NAME] [--load PATH | --seed N] [--save PATH] [--export-ore-claims OUT.png] | --help | --version | --metal-smoke";

/// What the runtime command asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RunOptions {
    /// The configuration file, or `None` for the built-in defaults.
    pub(crate) config: Option<PathBuf>,
    /// `--headless`: no window, whatever the configuration says.
    pub(crate) headless: bool,
    /// `--backend NAME`: the window backend, overriding the configuration's.
    pub(crate) backend: Option<Backend>,
    /// `--load PATH`: start from a save file instead of the scenario's start.
    pub(crate) load: Option<PathBuf>,
    /// `--seed N`: the master seed of a new game.
    pub(crate) seed: Option<u64>,
    /// `--save PATH`: write the game to a new file once start-up is complete, and exit (a headless run with a game only).
    pub(crate) save: Option<PathBuf>,
    /// Export the loaded save's ore claims without advancing the game.
    pub(crate) export_ore_claims: Option<PathBuf>,
}

/// What the arguments ask for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// Run the runtime.
    Run(RunOptions),
    /// Print the usage line.
    Help,
    /// Print the version.
    Version,
    /// Run the Metal smoke test.
    MetalSmoke,
}

fn is(argument: &OsStr, flag: &str) -> bool {
    argument.to_str() == Some(flag)
}

/// Whether `argument` is exactly one of the option words. As the operand of an option it is not a value
/// (`./--version` and `--version.toml` are paths; the bare word is a usage error).
fn is_option_word(argument: &OsStr) -> bool {
    [
        "--config",
        "--headless",
        "--backend",
        "--load",
        "--seed",
        "--save",
        "--export-ore-claims",
        "--help",
        "--version",
        "--metal-smoke",
    ]
    .iter()
    .any(|word| is(argument, word))
}

const UNKNOWN: &str = "unknown arguments; use --help";

/// Parses the arguments after the program name. The error is the one-line usage message that the
/// executable prints after `codekarl: `.
pub(crate) fn parse(args: &[OsString]) -> Result<Command, String> {
    for option in [
        "--config",
        "--headless",
        "--backend",
        "--load",
        "--seed",
        "--save",
        "--export-ore-claims",
    ] {
        if args.iter().filter(|argument| is(argument, option)).count() > 1 {
            return Err(format!("{option} given more than once; use --help"));
        }
    }
    let mut options = RunOptions {
        export_ore_claims: None,
        config: None,
        headless: false,
        backend: None,
        load: None,
        seed: None,
        save: None,
    };
    let mut arguments = args.iter();
    while let Some(argument) = arguments.next() {
        if is(argument, "--config") {
            match arguments.next() {
                None => return Err("--config needs a path; use --help".into()),
                // An option word after `--config` is another option, not a file name.
                Some(path) if is_option_word(path) => return Err(UNKNOWN.into()),
                Some(path) => options.config = Some(PathBuf::from(path)),
            }
        } else if is(argument, "--headless") {
            options.headless = true;
        } else if is(argument, "--backend") {
            let Some(name) = arguments.next().filter(|name| !is_option_word(name)) else {
                return Err(format!(
                    "--backend needs a backend name ({}); use --help",
                    Backend::NAMES
                ));
            };
            let Some(backend) = name.to_str().and_then(Backend::from_name) else {
                return Err(format!(
                    "unknown backend {}: expected {}; use --help",
                    name.to_string_lossy(),
                    Backend::NAMES
                ));
            };
            options.backend = Some(backend);
        } else if is(argument, "--load") {
            match arguments.next() {
                None => return Err("--load needs a path; use --help".into()),
                Some(path) if is_option_word(path) => return Err(UNKNOWN.into()),
                Some(path) => options.load = Some(PathBuf::from(path)),
            }
        } else if is(argument, "--save") {
            match arguments.next() {
                None => return Err("--save needs a path; use --help".into()),
                Some(path) if is_option_word(path) => return Err(UNKNOWN.into()),
                Some(path) => options.save = Some(PathBuf::from(path)),
            }
        } else if is(argument, "--export-ore-claims") {
            match arguments.next() {
                None => return Err("--export-ore-claims needs a path; use --help".into()),
                Some(path) if is_option_word(path) => return Err(UNKNOWN.into()),
                Some(path) => options.export_ore_claims = Some(PathBuf::from(path)),
            }
        } else if is(argument, "--seed") {
            let Some(number) = arguments.next().filter(|number| !is_option_word(number)) else {
                return Err("--seed needs a number; use --help".into());
            };
            let Some(seed) = number.to_str().and_then(parse_seed) else {
                return Err(format!(
                    "--seed {} is not a decimal number from 0 to {}; use --help",
                    number.to_string_lossy(),
                    u64::MAX
                ));
            };
            options.seed = Some(seed);
        } else if args.len() == 1 && is(argument, "--help") {
            return Ok(Command::Help);
        } else if args.len() == 1 && is(argument, "--version") {
            return Ok(Command::Version);
        } else if args.len() == 1 && is(argument, "--metal-smoke") {
            return Ok(Command::MetalSmoke);
        } else {
            return Err(UNKNOWN.into());
        }
    }
    check(&options)?;
    Ok(Command::Run(options))
}

/// The refusals of options that do not go together or need what is not given.
fn check(options: &RunOptions) -> Result<(), String> {
    if let Some(path) = &options.export_ore_claims {
        if options.config.is_none()
            || !options.headless
            || options.load.is_none()
            || options.seed.is_some()
            || options.save.is_some()
        {
            return Err("--export-ore-claims needs --config, --headless and --load, without --seed or --save; use --help".into());
        }
        if path.symlink_metadata().is_ok() {
            return Err("--export-ore-claims output already exists; use --help".into());
        }
    }
    if options.headless && options.backend.is_some() {
        return Err("--headless and --backend cannot be combined; use --help".into());
    }
    if options.backend.is_some() && options.config.is_none() {
        return Err("--backend needs --config with a [window] backend; use --help".into());
    }
    if options.load.is_some() && options.seed.is_some() {
        return Err(
            "--load and --seed cannot be combined; a save holds its seed; use --help".into(),
        );
    }
    if options.save.is_some() && !options.headless {
        return Err("--save needs --headless; use --help".into());
    }
    if options.config.is_none() {
        for (given, option) in [
            (options.load.is_some(), "--load"),
            (options.seed.is_some(), "--seed"),
            (options.save.is_some(), "--save"),
        ] {
            if given {
                return Err(needs_game(option));
            }
        }
    }
    Ok(())
}

/// The refusal of `--load` or `--seed` without a configuration that has `[game] scenario`.
pub(crate) fn needs_game(option: &str) -> String {
    format!("{option} needs --config with a [game] scenario; use --help")
}

/// A decimal `u64`: digits only, with no sign, prefix or separator.
fn parse_seed(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(args: &[&str]) -> Result<Command, String> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse(&args)
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "it builds the expected `Result` of `parse`"
    )]
    fn run(
        config: Option<&str>,
        headless: bool,
        backend: Option<Backend>,
    ) -> Result<Command, String> {
        Ok(Command::Run(RunOptions {
            export_ore_claims: None,
            config: config.map(PathBuf::from),
            headless,
            backend,
            load: None,
            seed: None,
            save: None,
        }))
    }

    #[test]
    fn ore_export_requires_a_loaded_headless_game_and_new_output() {
        let dir = crate::testing::Dir::new();
        let output = dir.0.join("claims.png");
        let output = output.to_str().unwrap();
        let expected = RunOptions {
            config: Some(PathBuf::from("game.toml")),
            headless: true,
            backend: None,
            load: Some(PathBuf::from("save.cksave")),
            seed: None,
            save: None,
            export_ore_claims: Some(PathBuf::from(output)),
        };
        assert_eq!(
            parse_strs(&[
                "--config",
                "game.toml",
                "--headless",
                "--load",
                "save.cksave",
                "--export-ore-claims",
                output
            ]),
            Ok(Command::Run(expected))
        );
        for args in [
            vec![
                "--config",
                "game.toml",
                "--headless",
                "--export-ore-claims",
                output,
            ],
            vec![
                "--config",
                "game.toml",
                "--load",
                "save.cksave",
                "--export-ore-claims",
                output,
            ],
            vec![
                "--config",
                "game.toml",
                "--headless",
                "--load",
                "save.cksave",
                "--save",
                "other",
                "--export-ore-claims",
                output,
            ],
        ] {
            assert!(parse_strs(&args).is_err());
        }
        std::fs::write(output, b"do not overwrite").unwrap();
        assert!(
            parse_strs(&[
                "--config",
                "game.toml",
                "--headless",
                "--load",
                "save.cksave",
                "--export-ore-claims",
                output
            ])
            .is_err()
        );
        assert_eq!(std::fs::read(output).unwrap(), b"do not overwrite");
        std::fs::remove_file(output).unwrap();
        std::os::unix::fs::symlink(dir.0.join("missing-target"), output).unwrap();
        assert!(
            parse_strs(&[
                "--config",
                "game.toml",
                "--headless",
                "--load",
                "save.cksave",
                "--export-ore-claims",
                output
            ])
            .is_err()
        );
    }

    fn unknown() -> Result<Command, String> {
        Err("unknown arguments; use --help".to_owned())
    }

    #[test]
    fn no_arguments_run_with_the_defaults_and_a_path_runs_with_that_file() {
        assert_eq!(parse_strs(&[]), run(None, false, None));
        assert_eq!(
            parse_strs(&["--config", "/some/where.toml"]),
            run(Some("/some/where.toml"), false, None)
        );
    }

    #[test]
    fn the_flags_that_do_not_start_the_runtime() {
        assert_eq!(parse_strs(&["--help"]), Ok(Command::Help));
        assert_eq!(parse_strs(&["--version"]), Ok(Command::Version));
        assert_eq!(parse_strs(&["--metal-smoke"]), Ok(Command::MetalSmoke));
    }

    #[test]
    fn the_usage_line_is_the_one_the_specification_expects() {
        assert_eq!(
            USAGE,
            "Usage: codekarl [--config PATH] [--headless | --backend NAME] [--load PATH | --seed N] [--save PATH] [--export-ore-claims OUT.png] | --help | --version | --metal-smoke"
        );
    }

    #[test]
    fn config_headless_and_backend_are_accepted_in_every_combination_and_order() {
        let metal = Some(Backend::NativeMetal);
        let vulkan = Some(Backend::GlfwVulkan);
        assert_eq!(parse_strs(&["--headless"]), run(None, true, None));
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--headless"]),
            run(Some("c.toml"), true, None)
        );
        assert_eq!(
            parse_strs(&["--headless", "--config", "c.toml"]),
            run(Some("c.toml"), true, None)
        );
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--backend", "native-metal"]),
            run(Some("c.toml"), false, metal)
        );
        assert_eq!(
            parse_strs(&["--backend", "glfw-vulkan", "--config", "c.toml"]),
            run(Some("c.toml"), false, vulkan)
        );
    }

    #[test]
    fn config_without_a_value_or_given_twice_has_its_own_message() {
        assert_eq!(
            parse_strs(&["--config"]),
            Err("--config needs a path; use --help".to_owned())
        );
        assert_eq!(
            parse_strs(&["--headless", "--config"]),
            Err("--config needs a path; use --help".to_owned())
        );
        for args in [
            &["--config", "a", "--config", "b"][..],
            &["--config", "a", "--config"][..],
            &["--config", "--config"][..],
        ] {
            assert_eq!(
                parse_strs(args),
                Err("--config given more than once; use --help".to_owned()),
                "{args:?}"
            );
        }
    }

    #[test]
    fn an_option_given_twice_is_its_own_error() {
        assert_eq!(
            parse_strs(&["--headless", "--headless"]),
            Err("--headless given more than once; use --help".to_owned())
        );
        assert_eq!(
            parse_strs(&[
                "--config",
                "a",
                "--backend",
                "glfw-vulkan",
                "--backend",
                "native-metal"
            ]),
            Err("--backend given more than once; use --help".to_owned())
        );
    }

    #[test]
    fn headless_and_backend_cannot_be_combined_and_backend_needs_config() {
        for args in [
            &["--config", "c", "--headless", "--backend", "native-metal"][..],
            &["--backend", "native-metal", "--config", "c", "--headless"][..],
        ] {
            assert_eq!(
                parse_strs(args),
                Err("--headless and --backend cannot be combined; use --help".to_owned()),
                "{args:?}"
            );
        }
        assert_eq!(
            parse_strs(&["--backend", "native-metal"]),
            Err("--backend needs --config with a [window] backend; use --help".to_owned())
        );
        assert_eq!(
            parse_strs(&["--backend", "glfw-vulkan", "--headless"]),
            Err("--headless and --backend cannot be combined; use --help".to_owned()),
            "the combination is reported before the missing configuration"
        );
    }

    #[test]
    fn a_backend_needs_a_known_name() {
        let missing = Err(
            "--backend needs a backend name (native-metal or glfw-vulkan); use --help".to_owned(),
        );
        assert_eq!(parse_strs(&["--backend"]), missing);
        assert_eq!(parse_strs(&["--config", "c", "--backend"]), missing);
        for word in [
            "--config",
            "--headless",
            "--help",
            "--version",
            "--metal-smoke",
        ] {
            // An option word is not a name: `--backend` has no value.
            assert_eq!(parse_strs(&["--backend", word]), missing, "{word}");
        }
        assert_eq!(
            parse_strs(&["--config", "c", "--backend", "metal"]),
            Err(
                "unknown backend metal: expected native-metal or glfw-vulkan; use --help"
                    .to_owned()
            )
        );
        assert_eq!(
            parse_strs(&["--config", "c", "--backend", ""]),
            Err("unknown backend : expected native-metal or glfw-vulkan; use --help".to_owned())
        );
    }

    #[test]
    fn everything_else_is_unknown_arguments() {
        for args in [
            &["--unknown"][..],
            &["--help", "extra"][..],
            &["--config", "x", "--version"][..],
            &["--version", "--config", "x"][..],
            &["--config", "a", "b"][..],
            &["x", "--config"][..],
            &["--metal-smoke", "--help"][..],
            &["--help", "--headless"][..],
            &["--headless", "--version"][..],
            &["--headless", "extra"][..],
            &["--metal-smoke", "--backend", "native-metal"][..],
            &[""][..],
        ] {
            assert_eq!(parse_strs(args), unknown(), "{args:?}");
        }
    }

    #[test]
    fn an_option_word_after_config_is_unknown_arguments_not_a_path() {
        for word in [
            "--help",
            "--version",
            "--metal-smoke",
            "--headless",
            "--backend",
        ] {
            assert_eq!(parse_strs(&["--config", word]), unknown(), "{word}");
        }
        // An explicit path that merely looks like an option stays a path.
        for path in [
            "./--version",
            "./--help",
            "dir/--metal-smoke",
            "./--headless",
            "dir/--backend",
            "--headless.toml",
            "--backend.toml",
            "--version.toml",
            "-x",
        ] {
            assert_eq!(
                parse_strs(&["--config", path]),
                run(Some(path), false, None),
                "{path}"
            );
        }
    }

    #[test]
    fn a_path_need_not_be_utf8() {
        use std::os::unix::ffi::OsStringExt;
        let path = OsString::from_vec(vec![b'/', 0xff, b'.', b't']);
        let args = [OsString::from("--config"), path.clone()];
        assert_eq!(
            parse(&args),
            Ok(Command::Run(RunOptions {
                export_ore_claims: None,
                config: Some(PathBuf::from(path)),
                headless: false,
                backend: None,
                load: None,
                seed: None,
                save: None,
            }))
        );
        assert_eq!(parse(&[OsString::from_vec(vec![0xff])]), unknown());
        // A backend name that is not UTF-8 is an unknown backend, not a panic.
        let bad = OsString::from_vec(vec![b'x', 0xff]);
        assert!(
            parse(&[
                OsString::from("--config"),
                OsString::from("c"),
                OsString::from("--backend"),
                bad
            ])
            .expect_err("an unknown backend")
            .starts_with("unknown backend x")
        );
    }

    #[test]
    fn load_and_seed_are_accepted_with_a_configuration_in_any_order() {
        let with = |load: Option<&str>, seed: Option<u64>| {
            Ok(Command::Run(RunOptions {
                export_ore_claims: None,
                config: Some(PathBuf::from("c.toml")),
                headless: false,
                backend: None,
                load: load.map(PathBuf::from),
                seed,
                save: None,
            }))
        };
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--load", "save.cksave"]),
            with(Some("save.cksave"), None)
        );
        assert_eq!(
            parse_strs(&["--load", "save.cksave", "--config", "c.toml"]),
            with(Some("save.cksave"), None)
        );
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--seed", "42"]),
            with(None, Some(42))
        );
        assert_eq!(
            parse_strs(&["--seed", "0", "--config", "c.toml"]),
            with(None, Some(0))
        );
        assert_eq!(
            parse_strs(&["--seed", "18446744073709551615", "--config", "c.toml"]),
            with(None, Some(u64::MAX))
        );
        // Leading zeros are digits.
        assert_eq!(
            parse_strs(&["--seed", "007", "--config", "c.toml"]),
            with(None, Some(7))
        );
    }

    #[test]
    fn load_and_seed_together_are_refused_with_their_own_message() {
        let message = "--load and --seed cannot be combined; a save holds its seed; use --help";
        for args in [
            ["--config", "c.toml", "--load", "s", "--seed", "1"],
            ["--config", "c.toml", "--seed", "1", "--load", "s"],
        ] {
            assert_eq!(parse_strs(&args), Err(message.to_owned()));
        }
    }

    #[test]
    fn load_or_seed_without_a_configuration_is_refused_with_its_own_message() {
        assert_eq!(
            parse_strs(&["--load", "s"]),
            Err("--load needs --config with a [game] scenario; use --help".to_owned())
        );
        assert_eq!(
            parse_strs(&["--seed", "1"]),
            Err("--seed needs --config with a [game] scenario; use --help".to_owned())
        );
    }

    #[test]
    fn a_malformed_seed_is_refused() {
        for text in [
            "",
            "-1",
            "+1",
            "0x2a",
            "1_000",
            "1,000",
            " 1",
            "1 ",
            "1.5",
            "abc",
            "18446744073709551616",
        ] {
            let message = format!(
                "--seed {text} is not a decimal number from 0 to 18446744073709551615; use --help"
            );
            assert_eq!(
                parse_strs(&["--config", "c.toml", "--seed", text]),
                Err(message),
                "{text:?}"
            );
        }
    }

    #[test]
    fn load_and_seed_need_a_value_and_may_not_repeat() {
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--load"]),
            Err("--load needs a path; use --help".to_owned())
        );
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--seed"]),
            Err("--seed needs a number; use --help".to_owned())
        );
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--seed", "--headless"]),
            Err("--seed needs a number; use --help".to_owned())
        );
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--load", "--headless"]),
            unknown()
        );
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--load", "a", "--load", "b"]),
            Err("--load given more than once; use --help".to_owned())
        );
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--seed", "1", "--seed", "2"]),
            Err("--seed given more than once; use --help".to_owned())
        );
    }

    /// CK-466: `--save PATH` is a headless option with a configured game, as `--load` and `--seed` are.
    #[test]
    fn save_is_accepted_only_with_headless_and_a_configuration_and_names_a_path() {
        let save = |load: Option<&str>, seed: Option<u64>| {
            Ok(Command::Run(RunOptions {
                export_ore_claims: None,
                config: Some(PathBuf::from("c.toml")),
                headless: true,
                backend: None,
                load: load.map(PathBuf::from),
                seed,
                save: Some(PathBuf::from("out.cksave")),
            }))
        };
        assert_eq!(
            parse_strs(&["--config", "c.toml", "--headless", "--save", "out.cksave"]),
            save(None, None)
        );
        assert_eq!(
            parse_strs(&[
                "--save",
                "out.cksave",
                "--headless",
                "--seed",
                "7",
                "--config",
                "c.toml"
            ]),
            save(None, Some(7))
        );
        assert_eq!(
            parse_strs(&[
                "--config",
                "c.toml",
                "--headless",
                "--load",
                "in.cksave",
                "--save",
                "out.cksave"
            ]),
            save(Some("in.cksave"), None)
        );
        let refused = |args: &[&str], message: &str| {
            assert_eq!(parse_strs(args), Err(message.to_owned()), "{args:?}");
        };
        refused(
            &["--config", "c.toml", "--save", "out.cksave"],
            "--save needs --headless; use --help",
        );
        refused(
            &[
                "--config",
                "c.toml",
                "--backend",
                "native-metal",
                "--save",
                "out.cksave",
            ],
            "--save needs --headless; use --help",
        );
        refused(
            &[
                "--config",
                "c.toml",
                "--headless",
                "--backend",
                "native-metal",
                "--save",
                "out.cksave",
            ],
            "--headless and --backend cannot be combined; use --help",
        );
        refused(
            &["--config", "c.toml", "--headless", "--save"],
            "--save needs a path; use --help",
        );
        refused(
            &["--config", "c.toml", "--headless", "--save", "--seed", "1"],
            "unknown arguments; use --help",
        );
        refused(
            &["--headless", "--save", "out.cksave"],
            "--save needs --config with a [game] scenario; use --help",
        );
        refused(
            &[
                "--config",
                "c.toml",
                "--headless",
                "--save",
                "a",
                "--save",
                "b",
            ],
            "--save given more than once; use --help",
        );
    }
}
