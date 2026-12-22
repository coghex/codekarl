//! Headless benchmark of the running game's simulated days (CK-647).

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    match codekarl::sim_bench_main(env::args().skip(1)) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("sim-bench: {message}");
            ExitCode::FAILURE
        }
    }
}
