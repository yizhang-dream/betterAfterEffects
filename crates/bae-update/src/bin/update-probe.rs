//! Stands for BAE in the tests of updating: a program of the version that is written beside
//! it, which can end in the wrong moment. It is in no package.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use bae_update::{Product, Start, Then, Version, signature, step};

/// A file that goes with the program, wherever it is installed.
fn beside(exe: &Path, name: &str) -> Option<String> {
    let folder = exe.parent()?;
    let found = std::fs::read_to_string(folder.join(name))
        .or_else(|_| std::fs::read_to_string(folder.join("../Resources").join(name)));
    Some(found.ok()?.trim().to_owned())
}

fn product(exe: &Path, releases: &str, key: &str) -> Product {
    let version = beside(exe, "version.txt").and_then(|v| Version::parse(&v));
    let mac = cfg!(target_os = "macos") && exe.components().any(|c| c.as_os_str() == "MacOS");
    Product {
        name: "BAE".into(),
        version: version.unwrap_or(Version(0, 0, 0)),
        releases: releases.split(' ').map(str::to_owned).collect(),
        package: if mac {
            "BAE-{version}.dmg"
        } else {
            "BAE-{version}.zip"
        }
        .into(),
        inside: None,
        program: "bae".into(),
        keys: signature::from_hex(key)
            .and_then(|k| k.try_into().ok())
            .into_iter()
            .collect(),
    }
}

fn say(log: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .unwrap();
    // (In one piece: two may write at once.)
    file.write_all(format!("{text}\n").as_bytes()).unwrap();
}

fn main() -> ExitCode {
    let exe = std::env::current_exe().unwrap();
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let text = |i: usize| arguments[i].to_str().unwrap().to_owned();
    let first = arguments
        .first()
        .and_then(|a| a.to_str())
        .unwrap_or_default();
    match first {
        step::ARGUMENT => {
            let product = product(&exe, "", "");
            let Some(log) = std::env::var_os("PROBE_LOG").map(PathBuf::from) else {
                // As BAE does it, with its log.
                return bae_update::step_if_asked(&product).unwrap_or(ExitCode::FAILURE);
            };
            let say = |line: &str| say(&log, &format!("step: {line}"));
            step::run(&product, arguments[1..].to_vec(), &say)
        }
        "--version" => {
            if beside(&exe, "behave.txt").as_deref() == Some("does not start") {
                return ExitCode::from(9);
            }
            println!("bae {}", product(&exe, "", "").version);
            ExitCode::SUCCESS
        }
        // update <releases>… <key> <downloads> <start|nothing|wait>: the old BAE from the look for a
        // new version to its end.
        "update" => {
            let product = product(&exe, &text(1), &text(2));
            let done = bae_update::newest(&product).and_then(|found| {
                let Some(version) = found else {
                    println!("newest");
                    return Ok(());
                };
                let said = |status| println!("{status:?}");
                let downloads = PathBuf::from(&arguments[3]);
                let go_on = AtomicBool::new(false);
                bae_update::ready(&product, &exe, &downloads, version, &go_on, &said)?;
                let then = match text(4).as_str() {
                    "start" => Then::Start(vec!["a project.bae".into()]),
                    "nothing" => Then::Nothing,
                    _ => return Ok(()),
                };
                bae_update::install_now(&product, &exe, &then)
            });
            if let Err(problem) = done {
                println!("problem {problem:?}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        "sleep" => {
            println!("sleeping");
            std::thread::sleep(Duration::from_secs(60));
            ExitCode::SUCCESS
        }
        // The window.
        _ => {
            let log = PathBuf::from(std::env::var_os("PROBE_LOG").unwrap());
            let product = product(&exe, "", "");
            let start = bae_update::at_start(&product, &exe, &arguments);
            say(
                &log,
                &format!("{} {start:?} {arguments:?}", product.version),
            );
            if start == Start::End {
                return ExitCode::SUCCESS;
            }
            match beside(&exe, "behave.txt").as_deref() {
                Some("crash") => return ExitCode::from(3),
                Some("slow") => std::thread::sleep(Duration::from_secs(2)),
                _ => {}
            }
            if start == Start::First {
                bae_update::good(&product, &exe);
            }
            ExitCode::SUCCESS
        }
    }
}
