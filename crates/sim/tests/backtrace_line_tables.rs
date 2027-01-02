//! Integration witness for line-table backtrace resolution under `[profile.dev]` (`CK-933`).

use std::{
    backtrace::Backtrace,
    path::{Path, PathBuf},
};

#[inline(never)]
fn capture_backtrace_at_line() -> (u32, String) {
    let (expected_line, trace) = (line!(), Backtrace::force_capture());
    (expected_line, trace.to_string())
}

fn is_frame_header(trimmed: &str) -> Option<&str> {
    let (digits, rest) = trimmed.split_once(':')?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(rest.trim())
}

fn parse_at_location(trimmed: &str) -> Option<(&str, u32)> {
    let location = trimmed.strip_prefix("at ")?.trim();
    let (before_last, last) = location.rsplit_once(':')?;
    if last.bytes().all(|byte| byte.is_ascii_digit())
        && let Some((path_part, line_str)) = before_last.rsplit_once(':')
        && let Ok(line) = line_str.parse::<u32>()
    {
        return Some((path_part, line));
    }
    last.parse::<u32>().ok().map(|line| (before_last, line))
}

fn resolves_to_expected_file(raw_path: &str, expected_file: &Path) -> bool {
    let path = Path::new(raw_path);
    let candidate = if path.is_absolute() {
        PathBuf::from(path)
    } else {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let cleaned = raw_path.strip_prefix("./").unwrap_or(raw_path);
        if cleaned.starts_with("crates/sim/")
            && let Some(workspace_root) = manifest_dir.parent().and_then(Path::parent)
        {
            workspace_root.join(cleaned)
        } else {
            manifest_dir.join(cleaned)
        }
    };
    std::fs::canonicalize(candidate).is_ok_and(|resolved| resolved == expected_file)
}

fn has_capture_frame(rendered: &str, expected_line: u32, expected_file: &Path) -> bool {
    let mut in_capture_frame = false;
    for line in rendered.lines() {
        let trimmed = line.trim();
        if let Some(symbol) = is_frame_header(trimmed) {
            in_capture_frame = symbol == "capture_backtrace_at_line"
                || symbol.ends_with("::capture_backtrace_at_line");
            continue;
        }
        if in_capture_frame
            && let Some((raw_path, parsed_line)) = parse_at_location(trimmed)
            && parsed_line == expected_line
            && resolves_to_expected_file(raw_path, expected_file)
        {
            return true;
        }
    }
    false
}

fn expected_source_path() -> Result<PathBuf, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/backtrace_line_tables.rs");
    std::fs::canonicalize(&path)
        .map_err(|error| format!("cannot canonicalize {}: {error}", path.display()))
}

#[test]
fn debug_line_tables_resolve_workspace_file_and_line_in_backtraces() -> Result<(), String> {
    let expected_file = expected_source_path()?;
    let (expected_line, rendered) = capture_backtrace_at_line();
    assert!(
        has_capture_frame(&rendered, expected_line, &expected_file),
        "expected one backtrace frame for capture_backtrace_at_line at {}:{expected_line}, got:\n{rendered}",
        expected_file.display()
    );
    Ok(())
}

#[test]
fn backtrace_frame_matcher_rejects_split_frames_and_foreign_crates() -> Result<(), String> {
    let expected_file = expected_source_path()?;

    let split_frames = "\
   0: unrelated::capture_backtrace_at_line
   1: other_crate::some_frame
             at ./tests/backtrace_line_tables.rs:7:2
";
    assert!(!has_capture_frame(split_frames, 7, &expected_file));

    let foreign_crate = "\
   0: unrelated::capture_backtrace_at_line
             at /tmp/other/tests/backtrace_line_tables.rs:7:2
";
    assert!(!has_capture_frame(foreign_crate, 7, &expected_file));

    let wrong_line = "\
   0: capture_backtrace_at_line
             at ./tests/backtrace_line_tables.rs:8:2
";
    assert!(!has_capture_frame(wrong_line, 7, &expected_file));

    let exact_same_frame = "\
   0: backtrace_line_tables::capture_backtrace_at_line
             at crates/sim/tests/backtrace_line_tables.rs:7:44
";
    assert!(has_capture_frame(exact_same_frame, 7, &expected_file));
    Ok(())
}
