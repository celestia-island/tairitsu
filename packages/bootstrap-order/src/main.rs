//! `bootstrap-order` - the doc/example bootstrap-order gate.
//!
//!     bootstrap-order --check      the gate (also what `just ci` runs)
//!     bootstrap-order --selftest   pin the lexer and the state machine
//!     bootstrap-order --list       print each corpus's step sequence
//!     bootstrap-order --print-wiring  print the bootstrap-order-check recipe from just's dump
//!
//! Exit codes: 0 green, 1 findings, 2 usage.

use std::path::PathBuf;
use std::process::ExitCode;

use tairitsu_bootstrap_order::gate::{check, ENTRY, EXAMPLE, STEPS};
use tairitsu_bootstrap_order::selftest;
use tairitsu_bootstrap_order::wiring::print_wiring;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(flag) = args.next() else {
        eprintln!(
            "usage: bootstrap-order --check | --selftest | --list | --print-wiring [--root DIR]"
        );
        return ExitCode::from(2);
    };
    let mut root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    while let Some(argument) = args.next() {
        if argument == "--root" {
            match args.next() {
                Some(dir) => root = PathBuf::from(dir),
                None => {
                    eprintln!("--root needs a directory");
                    return ExitCode::from(2);
                }
            }
        }
    }
    match flag.as_str() {
        // The recipe comes from the same just dump the gate reads, so the
        // printed block and the checked graph cannot drift apart.
        "--print-wiring" => match print_wiring(&root) {
            Ok(wiring) => {
                print!("{wiring}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("bootstrap-order: {error}");
                ExitCode::from(1)
            }
        },
        "--selftest" => match selftest() {
            Ok(count) => {
                println!(
                    "bootstrap-order gate self-test OK: {count} assertions (pinned {}; lexer tokens, nested comments, raw strings, char literals against lifetimes, arrow / shift / ge in generic lists, definitions versus trait declarations, same-line twins, cfg behind attributes, turbofish calls, docs fences)",
                    tairitsu_bootstrap_order::EXPECTED_SELFTEST_ASSERTIONS
                );
                ExitCode::SUCCESS
            }
            Err(failures) => {
                eprintln!("bootstrap-order gate self-test FAILED:");
                for failure in failures {
                    eprintln!("  - {failure}");
                }
                ExitCode::from(1)
            }
        },
        "--list" => {
            let report = check(&root);
            for (label, sequence) in &report.sequences {
                println!("{label}: {sequence}");
            }
            ExitCode::SUCCESS
        }
        "--check" => {
            if let Err(failures) = selftest() {
                eprintln!("bootstrap-order gate failed: the self-test did not pass");
                for failure in failures {
                    eprintln!("  - {failure}");
                }
                return ExitCode::from(1);
            }
            let report = check(&root);
            if !report.problems.is_empty() {
                eprintln!("bootstrap-order gate failed:");
                for problem in &report.problems {
                    eprintln!("  - {problem}");
                }
                return ExitCode::from(1);
            }
            println!(
                "bootstrap-order OK: {} documentation page(s) and {EXAMPLE} all run {} ({} compared, 0 disagreements)",
                report.sequences.len() - 2,
                STEPS.join(" -> "),
                report.sequences.len() - 2
            );
            let _ = ENTRY;
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("unknown flag {other}");
            ExitCode::from(2)
        }
    }
}
