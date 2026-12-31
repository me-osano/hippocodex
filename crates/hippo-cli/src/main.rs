//! `hippo` CLI: scriptable, agent-friendly document tools (Kitab CLI
//! pattern, fresh code). Contract: stdout is data (use `--json` for machine
//! output), diagnostics go to stderr, inputs are never mutated (writes go
//! only to an explicit `-o` path or into the workspace store).
//!
//! Exit codes: 0 ok · 1 generic/io · 2 usage · 3 invalid/locked PDF ·
//! 4 store error.

mod cli;
mod commands;
mod error;

use std::process::ExitCode;

use clap::Parser;

use cli::Cli;
use commands::run;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::from(0),
        Err(e) => {
            eprintln!("hippo: {e}");
            ExitCode::from(e.exit_code())
        }
    }
}
