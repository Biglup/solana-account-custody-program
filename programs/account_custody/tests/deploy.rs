//
// Copyright 2026 IOG.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Deployment tests.
//!
//! They show that `scripts/deploy-check.sh` refuses every deployment other
//! than account_custody alone, also as the pre-deploy hook of
//! `anchor test`, that `scripts/deploy.sh` runs it first, that Anchor.toml
//! runs it before `anchor deploy` and lists no test program outside
//! localnet, and that the test exchange targets the program id this crate
//! declares.

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
};

/// Path of a file relative to the workspace root.
fn workspace_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

/// Runs the deploy check on the given anchor arguments and returns whether it passed.
fn deploy_check(args: &[&str]) -> bool {
    Command::new("bash")
        .arg(workspace_path("scripts/deploy-check.sh"))
        .args(args)
        .output()
        .expect("bash runs")
        .status
        .success()
}

/// Runs the deploy check with no arguments, as the pre-deploy hook, from a
/// fake `anchor` process with the given arguments, and returns whether it
/// passed.
fn hook_check(args: &[&str]) -> bool {
    let mut anchor = Command::new("bash")
        .arg0("anchor")
        .args(["-s", "--"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("bash runs");
    writeln!(
        anchor.stdin.take().expect("stdin is piped"),
        "bash '{}'",
        workspace_path("scripts/deploy-check.sh").display()
    )
    .expect("bash reads the hook");
    anchor.wait().expect("bash exits").success()
}

/// Reads Anchor.toml into its key value pairs by section.
fn anchor_toml() -> BTreeMap<String, BTreeMap<String, String>> {
    let content = fs::read_to_string(workspace_path("Anchor.toml")).expect("Anchor.toml exists");
    let mut sections = BTreeMap::<String, BTreeMap<String, String>>::new();
    let mut section = String::new();
    for line in content.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_owned();
        } else if let Some((key, value)) = line.split_once('=') {
            sections.entry(section.clone()).or_default().insert(
                key.trim().to_owned(),
                value.trim().trim_matches('"').to_owned(),
            );
        }
    }
    sections
}

#[test]
fn deploy_check_accepts_account_custody_alone() {
    for args in [
        &["deploy", "-p", "account_custody"][..],
        &[
            "deploy",
            "--verifiable",
            "--program-name",
            "account_custody",
        ],
        &["deploy", "--program-name=account_custody"],
        &[
            "program",
            "deploy",
            "target/verifiable/account_custody.so",
            "--upgrade-authority",
            "authority.json",
        ],
    ] {
        assert!(deploy_check(args), "refused {args:?}");
    }
}

#[test]
fn deploy_check_refuses_test_programs() {
    for args in [
        &["deploy", "-p", "test_dex"][..],
        &["deploy", "-p", "test_hook"],
        &["program", "deploy", "target/deploy/test_dex.so"],
        &[
            "deploy",
            "-p",
            "account_custody",
            "--program-keypair",
            "target/deploy/test_hook-keypair.json",
        ],
    ] {
        assert!(!deploy_check(args), "accepted {args:?}");
    }
}

#[test]
fn deploy_check_refuses_workspace_deploys() {
    for args in [
        &["deploy"][..],
        &["deploy", "--verifiable"],
        &["program", "deploy"],
        &["test"],
        &["test", "-p", "account_custody"],
    ] {
        assert!(!deploy_check(args), "accepted {args:?}");
    }
}

#[test]
fn deploy_hook_accepts_anchor_deploy_of_account_custody() {
    for args in [
        &["deploy", "-p", "account_custody"][..],
        &[
            "--provider.cluster",
            "devnet",
            "deploy",
            "--verifiable",
            "--program-name",
            "account_custody",
        ],
    ] {
        assert!(hook_check(args), "refused {args:?}");
    }
}

#[test]
fn deploy_hook_refuses_anchor_test() {
    for args in [
        &["test", "-p", "account_custody"][..],
        &["test", "--skip-local-validator", "-p", "account_custody"],
        &[
            "--provider.cluster",
            "devnet",
            "test",
            "-p",
            "account_custody",
        ],
        &["deploy"],
    ] {
        assert!(!hook_check(args), "accepted {args:?}");
    }
}

#[test]
fn deploy_script_checks_before_deploying() {
    let status = Command::new("bash")
        .arg(workspace_path("scripts/deploy.sh"))
        .args(["--program-keypair", "target/deploy/test_dex-keypair.json"])
        .stderr(Stdio::null())
        .status()
        .expect("bash runs");
    assert!(!status.success());
}

#[test]
fn deploy_check_refuses_outside_anchor() {
    assert!(!deploy_check(&[]));
}

#[test]
fn anchor_toml_guards_deploys() {
    let sections = anchor_toml();
    assert_eq!(
        sections["hooks"]["pre-deploy"],
        "bash scripts/deploy-check.sh"
    );
    let id = account_custody::ID.to_string();
    assert_eq!(sections["programs.devnet"]["account_custody"], id);
    for (name, programs) in sections
        .iter()
        .filter(|(name, _)| name.starts_with("programs.") && *name != "programs.localnet")
    {
        assert_eq!(
            programs.keys().collect::<Vec<_>>(),
            ["account_custody"],
            "{name}"
        );
    }
}

#[test]
fn test_dex_targets_account_custody() {
    assert_eq!(test_dex::CUSTODY_PROGRAM_ID, account_custody::ID);
}
