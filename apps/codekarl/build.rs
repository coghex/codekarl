//! Build script for `codekarl`. The program (the library and the binary) is pure Rust. This script does two things.
//!
//! **The simulation source hash.** Saves carry a build id (design §5.3) that names the sources able to change a simulation
//! result, not the executable's bytes, so every artifact built from the same sources has the same id: with Metal, Vulkan or
//! both, debug or release, on any supported machine. [`simulation_sources`] hashes them and embeds the hash as
//! `CK_SIM_SOURCES`.
//!
//! **The test support.** The other thing: the test-only keyboard filter, typist and window helpers that the windowed tests (`tests/windowed.rs` for
//! `native-metal`, `tests/vulkan_app.rs` for `glfw-vulkan`) install before their first window, so the owner's typing
//! (Escape included) never reaches a test window. It is compiled, with the one macOS deployment target and optionally
//! the Clang static analyzer (as `ck-render-2d`'s and `ck-gpu-metal`'s scripts do), into an archive that only the
//! integration tests link (`rustc-link-arg-tests`): the library and the binary carry none of it. Without the `metal`
//! and `vulkan` features, or off macOS, the script does nothing.
use std::{
    env,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Command,
};

/// The simulation's fixed source files, by workspace-relative path: the dependency versions (the Lua `mlua` builds included),
/// the toolchain, and the fixed non-economy manifests whose code can change a result. Economy crates under `crates/economy*`
/// are discovered dynamically from disk.
const SOURCE_FILES: [&str; 6] = [
    "Cargo.lock",
    "rust-toolchain.toml",
    "crates/sim/Cargo.toml",
    "crates/lua/Cargo.toml",
    "crates/characters/Cargo.toml",
    "crates/map/Cargo.toml",
];

/// The fixed source directories: every `.rs` file under each is part of the set. `apps/codekarl/src/game/` holds all of the
/// application's simulation code, and test files in these directories count too, which errs on the safe side.
const SOURCE_DIRECTORIES: [&str; 5] = [
    "crates/sim/src",
    "crates/lua/src",
    "crates/characters/src",
    "crates/map/src",
    "apps/codekarl/src/game",
];

fn is_discovered_economy_crate(name: &str) -> bool {
    (name == "economy" || (name.starts_with("economy-") && name.len() > "economy-".len()))
        && name != "economy-test-support"
}

fn discover_economy_crates(root: &Path) -> Vec<String> {
    let crates_dir = root.join("crates");
    let entries = std::fs::read_dir(&crates_dir)
        .unwrap_or_else(|error| panic!("cannot read crates: {error}"));
    let mut crates = Vec::new();
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| panic!("cannot read crates: {error}"));
        let name = entry.file_name();
        let name = name
            .to_str()
            .unwrap_or_else(|| panic!("crates holds a non-UTF-8 name"));
        if !is_discovered_economy_crate(name) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() && path.join("Cargo.toml").is_file() && path.join("src").is_dir() {
            crates.push(name.to_owned());
        }
    }
    crates.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    crates
}

/// FNV-1a 64 of `bytes`, written inline because a build script cannot use `ck-sim`.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Adds the `.rs` files under `directory` to `files` as workspace-relative paths with `/` separators,
/// recording every visited directory in `visited_dirs`.
fn collect_rust_files(
    root: &Path,
    relative: &str,
    files: &mut Vec<String>,
    visited_dirs: &mut Vec<String>,
) {
    visited_dirs.push(relative.to_owned());
    let entries = std::fs::read_dir(root.join(relative))
        .unwrap_or_else(|error| panic!("cannot read {relative}: {error}"));
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| panic!("cannot read {relative}: {error}"));
        let name = entry.file_name();
        let name = name
            .to_str()
            .unwrap_or_else(|| panic!("{relative} holds a non-UTF-8 name"));
        let child = format!("{relative}/{name}");
        let kind = entry
            .file_type()
            .unwrap_or_else(|error| panic!("cannot stat {child}: {error}"));
        if kind.is_dir() {
            collect_rust_files(root, &child, files, visited_dirs);
        } else if kind.is_file()
            && Path::new(name)
                .extension()
                .is_some_and(|extension| extension == "rs")
        {
            files.push(child);
        }
    }
}

/// Computes the simulation source hash and embeds it as `CK_SIM_SOURCES` (16 hex digits).
///
/// The files are sorted by workspace-relative path in byte order. Each contributes its path (a `u32` length and the UTF-8
/// bytes), then its contents (a `u64` length and the bytes); the hash is the FNV-1a 64 of all of it.
fn simulation_sources() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = manifest
        .parent()
        .and_then(Path::parent)
        .expect("the application lives two levels below the workspace root");
    let economy_crates = discover_economy_crates(root);
    let mut files: Vec<String> = SOURCE_FILES.iter().map(|file| (*file).to_owned()).collect();
    let mut rerun_paths: Vec<String> = Vec::new();
    rerun_paths.push("crates".to_owned());
    rerun_paths.extend(SOURCE_FILES.iter().map(|file| (*file).to_owned()));
    for directory in SOURCE_DIRECTORIES {
        collect_rust_files(root, directory, &mut files, &mut rerun_paths);
    }
    for crate_name in &economy_crates {
        let crate_dir = format!("crates/{crate_name}");
        let manifest_rel = format!("{crate_dir}/Cargo.toml");
        let build_script_rel = format!("{crate_dir}/build.rs");
        let src_rel = format!("{crate_dir}/src");
        rerun_paths.push(crate_dir);
        rerun_paths.push(manifest_rel.clone());
        files.push(manifest_rel);
        if root.join(&build_script_rel).is_file() {
            rerun_paths.push(build_script_rel.clone());
            files.push(build_script_rel);
        }
        collect_rust_files(root, &src_rel, &mut files, &mut rerun_paths);
    }
    files.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    let mut framed = Vec::new();
    for file in &files {
        let contents = std::fs::read(root.join(file))
            .unwrap_or_else(|error| panic!("cannot read {file}: {error}"));
        framed.extend_from_slice(
            &u32::try_from(file.len())
                .expect("a short path")
                .to_le_bytes(),
        );
        framed.extend_from_slice(file.as_bytes());
        framed.extend_from_slice(&(contents.len() as u64).to_le_bytes());
        framed.extend_from_slice(&contents);
    }
    rerun_paths.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    rerun_paths.dedup();
    for path in &rerun_paths {
        println!("cargo::rerun-if-changed={}", root.join(path).display());
    }
    println!("cargo::rustc-env=CK_SIM_SOURCES={:016x}", fnv1a(&framed));
    // The same sources have the same hash in every profile, so a benchmark's result says which one it was built with (CK-647).
    let profile = env::var("PROFILE").expect("PROFILE");
    println!("cargo::rustc-env=CK_BUILD_PROFILE={profile}");
}

/// The test support's native sources and its archive, linked into the integration tests only.
const TESTING: (&[&str], &str) = (&["tests/native/testing.m"], "libcodekarl_testing.a");

fn execute(program: &str, arguments: &[&OsStr]) {
    // A plain stdout line (not a directive): the build script's `output` file records each invocation.
    let shown: Vec<_> = arguments.iter().map(|a| a.to_string_lossy()).collect();
    println!("codekarl: {program} {}", shown.join(" "));
    let status = Command::new(program)
        .args(arguments)
        .status()
        .unwrap_or_else(|error| panic!("could not run {program}: {error}"));
    assert!(status.success(), "{program} failed; full Xcode is required");
}

/// Whether the Clang static analyzer runs: `CK_NATIVE_ANALYZE=1` turns it on, unset or `0` leave it
/// off, and anything else is an error rather than a silently skipped analysis.
fn analyzer_requested() -> bool {
    match env::var("CK_NATIVE_ANALYZE").as_deref() {
        Ok("1") => true,
        Err(env::VarError::NotPresent) | Ok("0") => false,
        other => panic!("CK_NATIVE_ANALYZE must be 1 or 0, not {other:?}"),
    }
}

/// Runs the analyzer and panics with its diagnostics when it reports a finding (or cannot run).
fn analyze(source: &str, program: &str, arguments: &[&OsStr]) {
    let shown: Vec<_> = arguments.iter().map(|a| a.to_string_lossy()).collect();
    println!("codekarl: {program} {}", shown.join(" "));
    let output = Command::new(program)
        .args(arguments)
        .output()
        .unwrap_or_else(|error| panic!("could not run {program}: {error}"));
    assert!(
        output.status.success(),
        "the Clang static analyzer reported findings in {source} (CK_NATIVE_ANALYZE=1):\n{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
}

/// The one macOS deployment target for native code and the Rust link: the environment override when
/// the variable is present, otherwise the value rustc itself uses for this target (never guessed from
/// the host or the SDK). A present but empty, non-Unicode or unparseable override is an error, not a
/// reason to fall back.
fn deployment_target() -> String {
    let (value, source) = match env::var("MACOSX_DEPLOYMENT_TARGET") {
        Ok(value) => (value, "MACOSX_DEPLOYMENT_TARGET"),
        Err(env::VarError::NotPresent) => (
            rustc_deployment_target(),
            "`rustc --print deployment-target`",
        ),
        Err(env::VarError::NotUnicode(value)) => {
            panic!(
                "MACOSX_DEPLOYMENT_TARGET is not valid Unicode: {}",
                value.display()
            )
        }
    };
    let parts: Vec<&str> = value.split('.').collect();
    let well_formed = (1..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
    assert!(
        well_formed,
        "cannot parse macOS deployment target {value:?} from {source}; expected MAJOR[.MINOR[.PATCH]]"
    );
    // A major-only target (`11`) is valid for rustc and clang; spell it `11.0` everywhere.
    if parts.len() == 1 {
        return format!("{value}.0");
    }
    value
}

/// What rustc uses for `$TARGET` (`MACOSX_DEPLOYMENT_TARGET=11.0` on Rust 1.91.1).
fn rustc_deployment_target() -> String {
    let rustc = env::var_os("RUSTC").expect("RUSTC");
    let target = env::var_os("TARGET").expect("TARGET");
    let output = Command::new(&rustc)
        .args(["--print", "deployment-target", "--target"])
        .arg(&target)
        .output()
        .unwrap_or_else(|error| panic!("could not run {}: {error}", rustc.display()));
    assert!(
        output.status.success(),
        "{} --print deployment-target --target {} failed",
        rustc.display(),
        target.display()
    );
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    printed
        .trim()
        .strip_prefix("MACOSX_DEPLOYMENT_TARGET=")
        .unwrap_or_else(|| {
            panic!("unexpected `rustc --print deployment-target` output: {printed:?}")
        })
        .to_owned()
}

/// Compiles `sources` (analysing each first when asked) and archives the objects as `archive` in `out`.
fn build_archive(
    sources: &[&str],
    archive: &str,
    out: &Path,
    common: &[&OsStr],
    analyzing: bool,
) -> PathBuf {
    let mut objects = Vec::new();
    for source in sources {
        let name = Path::new(source)
            .file_stem()
            .and_then(OsStr::to_str)
            .expect("a source file name");
        let object = out.join(format!("{name}.o"));
        // One argument vector for the real compile and the analysis, so they cannot drift apart: the
        // SDK, architecture, the deployment target, ARC, language level and warnings, then the source.
        // `-c` and `-o` differ (`-c` is rejected next to `--analyze` under `-Werror`), so they follow.
        let mut shared: Vec<&OsStr> = common.to_vec();
        shared.push(source.as_ref());
        if analyzing {
            let analysis = out.join(format!("{name}.analysis"));
            let mut arguments = shared.clone();
            arguments.extend([
                "--analyze".as_ref(),
                "-Xclang".as_ref(),
                "-analyzer-werror".as_ref(),
                "-o".as_ref(),
                analysis.as_os_str(),
            ]);
            analyze(source, "xcrun", &arguments);
        }
        let mut arguments = shared;
        arguments.extend(["-c".as_ref(), "-o".as_ref(), object.as_os_str()]);
        execute("xcrun", &arguments);
        objects.push(object);
    }
    let path = out.join(archive);
    // `ar rcs` adds to an existing archive; start from nothing so no stale member can linger.
    let _ = std::fs::remove_file(&path);
    let mut archiver: Vec<&OsStr> = vec!["ar".as_ref(), "rcs".as_ref(), path.as_os_str()];
    archiver.extend(objects.iter().map(|object| object.as_os_str()));
    execute("xcrun", &archiver);
    path
}

fn main() {
    simulation_sources();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos")
        || (env::var_os("CARGO_FEATURE_METAL").is_none()
            && env::var_os("CARGO_FEATURE_VULKAN").is_none())
    {
        return;
    }
    println!("cargo::rerun-if-changed=tests/native/testing.m");
    println!("cargo::rerun-if-changed=../../crates/window-cocoa/tests/native/activation_watch.inc");
    for key in [
        "DEVELOPER_DIR",
        "SDKROOT",
        "MACOSX_DEPLOYMENT_TARGET",
        "CK_NATIVE_ANALYZE",
    ] {
        println!("cargo::rerun-if-env-changed={key}");
    }
    let target = deployment_target();
    let version_min = OsString::from(format!("-mmacosx-version-min={target}"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let architecture = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("unsupported macOS architecture"),
    };
    let common: Vec<&OsStr> = vec![
        "--sdk".as_ref(),
        "macosx".as_ref(),
        "clang".as_ref(),
        "-arch".as_ref(),
        architecture.as_ref(),
        version_min.as_ref(),
        "-fobjc-arc".as_ref(),
        "-std=c11".as_ref(),
        "-Wall".as_ref(),
        "-Wextra".as_ref(),
        "-Werror".as_ref(),
    ];
    let testing = build_archive(TESTING.0, TESTING.1, &out, &common, analyzer_requested());
    println!("codekarl: deployment target {target}");
    // Handed to the integration tests' link only, with the frameworks it uses: never part of the library.
    println!("cargo::rustc-link-arg-tests={}", testing.display());
    for framework in ["AppKit", "CoreGraphics"] {
        println!("cargo::rustc-link-arg-tests=-framework");
        println!("cargo::rustc-link-arg-tests={framework}");
    }
    // The test checks the archive's symbols and the library's (the isolation of the test support).
    println!(
        "cargo::rustc-env=CK_CODEKARL_TESTING_ARCHIVE={}",
        testing.display()
    );
}
