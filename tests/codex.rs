#![cfg(unix)]

mod common;
use common::{Fixture, private, s};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    process::Stdio,
};

const FILE_AUTH: &str = "cli_auth_credentials_store = \"file\"";
const FAKE_CODEX: &str = r#"#!/bin/sh
set -eu
[ "$#" -eq 3 ]
[ "$1" = -c ]
[ "$2" = 'cli_auth_credentials_store = "file"' ]
[ "$3" = login ]
[ "$PWD" = / ]
[ -z "${OPENAI_API_KEY+x}${CODEX_API_KEY+x}${CODEX_ACCESS_TOKEN+x}" ]
[ "$CODEX_HOME" = "$ROOST_DIR/codex/work" ]
umask 077
printf '%s\n' 'fixture credential' > "$CODEX_HOME/auth.json"
printf '%s\n' 'native output'
exit 17
"#;

#[test]
fn add_and_home_print_the_absolute_private_path() {
    let f = Fixture::with_fakes("codex-path", &[]).with_var("ROOST_DIR", "state folder");
    let root = f.path.join("state folder");
    let work = root.join("codex/work");
    let path_line = format!("{}\n", work.display());
    f.fails(&["codex", "home", "work"], "not_found");
    f.fails(&["codex", "login", "work"], "not_found");
    assert_eq!(
        f.fails(&["codex", "add", "../work"], "usage").status.code(),
        Some(2)
    );
    assert!(!root.exists());

    assert_eq!(f.ok(&["codex", "add", "Work"]).stdout, path_line.as_bytes());
    assert_eq!(
        f.ok(&["codex", "home", "WORK"]).stdout,
        path_line.as_bytes()
    );
    assert_eq!(
        fs::metadata(&work).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let config = work.join("config.toml");
    assert_eq!(
        fs::metadata(&config).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        format!("{FILE_AUTH}\n")
    );
    assert!(!work.join("auth.json").exists());
    f.fails(&["codex", "add", "work"], "collision");
    f.fails(&["codex", "home", "missing"], "not_found");
    assert!(!root.join("codex/missing").exists());

    let default = f
        .command()
        .env_remove("ROOST_DIR")
        .args(["codex", "add", "test"])
        .output()
        .unwrap();
    assert!(default.status.success());
    assert_eq!(
        default.stdout,
        format!("{}\n", f.home.join(".roost/codex/test").display()).as_bytes()
    );
}

#[test]
fn native_login_uses_only_the_requested_credential_file() {
    let f = Fixture::with_fakes("codex-login", &[("codex", FAKE_CODEX)]);
    let incoming = f.path.join("incoming-CODEX_HOME");
    let default = f.home.join(".codex");
    for dir in [&incoming, &default] {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("auth.json"), b"existing credential").unwrap();
    }
    let f = f
        .with_var("CODEX_HOME", incoming.clone())
        .with_var("OPENAI_API_KEY", "fake-key")
        .with_var("CODEX_API_KEY", "fake-codex-key")
        .with_var("CODEX_ACCESS_TOKEN", "fake-token");
    f.ok(&["codex", "add", "work"]);
    f.ok(&["codex", "add", "personal"]);
    assert!(!f.root.join("codex/work/auth.json").exists());

    let output = f.run(&["codex", "login", "work"]);
    assert_eq!(
        output.status.code(),
        Some(17),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"native output\n");
    assert_eq!(
        fs::read(f.root.join("codex/work/auth.json")).unwrap(),
        b"fixture credential\n"
    );
    f.ok(&["codex", "home", "work"]);
    assert!(!f.root.join("codex/personal/auth.json").exists());
    for dir in [incoming, default] {
        assert_eq!(
            fs::read(dir.join("auth.json")).unwrap(),
            b"existing credential"
        );
    }

    let missing = f
        .command()
        .env("PATH", &f.home)
        .args(["codex", "login", "work"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("codex_unavailable"));
}

#[test]
fn home_and_login_reject_foreign_or_redirected_state() {
    let f = Fixture::with_fakes("codex-ownership", &[("codex", FAKE_CODEX)]);
    f.ok(&["codex", "add", "work"]);
    let parent = f.root.join("codex");
    let work = parent.join("work");
    let foreign = parent.join("foreign");
    fs::create_dir(&foreign).unwrap();
    private(&foreign);
    f.fails(&["codex", "add", "foreign"], "collision");
    f.fails(&["codex", "home", "foreign"], "ownership");
    assert_eq!(fs::read_dir(&foreign).unwrap().count(), 0);

    let external_auth = f.home.join("auth.json");
    fs::write(&external_auth, b"external credential").unwrap();
    symlink(&external_auth, work.join("auth.json")).unwrap();
    f.fails(&["codex", "login", "work"], "unsafe_path");
    assert_eq!(fs::read(&external_auth).unwrap(), b"external credential");
    fs::remove_file(work.join("auth.json")).unwrap();
    fs::hard_link(&external_auth, work.join("auth.json")).unwrap();
    f.fails(&["codex", "home", "work"], "unsafe_path");

    fs::rename(&work, parent.join("moved")).unwrap();
    symlink(parent.join("moved"), &work).unwrap();
    f.fails(&["codex", "login", "work"], "unsafe_path");
    f.fails(&["codex", "home", "moved"], "ownership");
}

#[test]
fn codex_and_claude_can_use_the_same_name() {
    let f = Fixture::with_fakes("codex-coexist", &[]);
    f.ok(&["add", "work"]);
    let registry = f.root.join("registry.json");
    let before = fs::read(&registry).unwrap();
    f.ok(&["codex", "add", "work"]);
    assert_eq!(fs::read(&registry).unwrap(), before);
    assert_eq!(
        f.ok(&["where", "work"]).stdout,
        format!("{}\n", f.root.join("profiles/work").display()).as_bytes()
    );
    f.ok(&["remove", "work", "--purge", "--yes"]);
    f.ok(&["codex", "home", "work"]);
}

#[test]
fn concurrent_adds_publish_only_one_home() {
    let f = Fixture::with_fakes("codex-concurrent", &[]);
    let mut add = f.command();
    add.args(["codex", "add", "work"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let first = add.spawn().unwrap();
    let second = add.output().unwrap();
    let first = first.wait_with_output().unwrap();
    let (success, collision) = if first.status.success() {
        (first, second)
    } else {
        (second, first)
    };
    assert!(
        success.status.success(),
        "{}",
        String::from_utf8_lossy(&success.stderr)
    );
    assert_eq!(collision.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&collision.stderr).contains("collision"));
    let work = f.root.join("codex/work");
    assert_eq!(success.stdout, format!("{}\n", s(&work)).as_bytes());
    assert_eq!(fs::read_dir(f.root.join("codex")).unwrap().count(), 1);
}

const PLUGIN_CODEX: &str = r#"#!/usr/bin/python3
import json,os,pathlib,shutil,sys
assert os.getcwd()=='/'
assert all(key not in os.environ for key in ('OPENAI_API_KEY','CODEX_API_KEY','CODEX_ACCESS_TOKEN'))
assert sys.argv[1:3]==['-c','cli_auth_credentials_store = "file"']
args=sys.argv[3:]
market_root=os.environ['FAKE_MARKET_ROOT']
if args[:1]==['-c']:
    market_root=json.loads(args[1].split('source=',1)[1][:-1])
    args=args[2:]
assert args[0]=='plugin'
pid='demo@tools'
home=pathlib.Path(os.environ['CODEX_HOME'])
versions=home/'plugins/cache/tools/demo'
current=next(versions.iterdir(),None) if versions.exists() else None
version_file=pathlib.Path(os.environ.get('FAKE_MARKET_ROOT'))/'version'
version=version_file.read_text().strip() if version_file.exists() else '1.0'
cache=versions/version
row={'pluginId':pid,'version':version,'installed':True}
with (home/'calls').open('a') as calls:
    calls.write(' '.join(args)+'\n')
if args[1]=='list':
    print(json.dumps({'installed':[dict(row,version=current.name)] if current else [],'available':[row] if '--available' in args else []}))
elif args[1:3]==['marketplace','list']:
    if os.environ.get('FAKE_MARKET_LIST_FAIL'):
        sys.exit(9)
    print(json.dumps({'marketplaces':[{
        'name':'tools',
        'marketplaceRoot':market_root,
        'marketplaceSource':({'sourceType':'git','source':'example/tools'}
            if os.environ.get('FAKE_GIT_UPGRADE') else {'sourceType':'local','source':market_root}),
    }]}))
elif args[1:3]==['marketplace','add']:
    print(json.dumps({'name':'tools'}))
elif args[1:3]==['marketplace','upgrade']:
    current.rename(cache)
    if os.environ['FAKE_GIT_UPGRADE']=='modified':
        (cache/'plugin.json').write_text('modified')
    print(json.dumps({'selectedMarketplaces':['tools'],'errors':[]}))
elif args[1]=='add':
    assert args[2]==pid
    cache.mkdir(parents=True)
    (cache/'plugin.json').write_text(json.dumps({'name':'demo'}))
    print(json.dumps(row))
elif args[1]=='remove':
    assert args[2]==pid
    shutil.rmtree(current)
    print(json.dumps({'pluginId':pid}))
else:
    sys.exit(2)
"#;

#[test]
fn managed_native_plugins_target_verified_homes_and_sync_future_profiles() {
    let f = Fixture::with_fakes("codex-plugin", &[("codex", PLUGIN_CODEX)]);
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    let f = f
        .with_var("FAKE_MARKET_ROOT", marketplace)
        .with_var("OPENAI_API_KEY", "fixture")
        .with_var("CODEX_ACCESS_TOKEN", "fixture");
    for name in ["work", "personal"] {
        f.ok(&["codex", "add", name]);
    }
    let target = |name| {
        f.root
            .join("codex")
            .join(name)
            .join("plugins/cache/tools/demo/1.0")
    };
    let selected = [
        "plugin",
        "install",
        "codex:demo@tools",
        "--all-repos",
        "--profile",
        "codex:work",
        "--yes",
    ];
    f.ok(&selected);
    f.ok(&selected);
    assert!(target("work").exists());
    assert!(!target("personal").exists());
    let calls = fs::read_to_string(f.root.join("codex/work/calls")).unwrap();
    assert_eq!(
        calls
            .lines()
            .filter(|line| line.starts_with("plugin add "))
            .count(),
        1
    );

    f.ok(&[
        "plugin",
        "install",
        "codex:demo@tools",
        "--all-repos",
        "--all-profiles",
        "--yes",
    ]);
    assert!(target("personal").exists());
    f.ok(&["codex", "add", "later"]);
    let listed = f.json(&["plugin", "list", "--managed", "--json"]);
    let rules = listed["data"]["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 2);
    assert!(
        rules
            .iter()
            .flat_map(|rule| rule["targets"].as_array().unwrap())
            .any(|entry| {
                entry["target"]["profile"]["label"] == "codex:later"
                    && entry["status"]["installed"].is_null()
            })
    );
    f.ok(&["plugin", "sync", "--yes"]);
    assert!(target("later").exists());

    let first = rules[0]["id"].as_str().unwrap();
    f.ok(&["plugin", "uninstall", first, "--yes"]);
    assert!(target("work").exists());
    f.ok(&["plugin", "uninstall", "codex:demo@tools", "--yes"]);
    for name in ["work", "personal", "later"] {
        assert!(!target(name).exists());
    }
}

#[test]
fn managed_catalog_skips_absent_provider_targets_and_keeps_successful_installs() {
    let f = Fixture::with_fakes("codex-provider", &[("codex", PLUGIN_CODEX)]);
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    f.ok(&["codex", "add", "work"]);
    f.json(&[
        "plugin",
        "install",
        s(&marketplace),
        "--all-repos",
        "--all-profiles",
        "--yes",
        "--json",
    ]);
    let cache = f.root.join("codex/work/plugins/cache/tools/demo/1.0");
    assert!(cache.is_dir());

    f.ok(&["add", "work"]);
    let output = f.run(&["plugin", "sync", "--yes", "--json"]);
    assert!(!output.status.success());
    let report = common::parsed(&output);
    let targets = report["data"]["rules"][0]["targets"].as_array().unwrap();
    assert!(targets.iter().any(|target| {
        target["target"]["kind"] == "claude"
            && target["status"]["failure"]
                .as_str()
                .unwrap()
                .contains("claude")
    }));
    assert!(cache.is_dir());
    assert_eq!(
        fs::read_to_string(f.root.join("codex/work/calls"))
            .unwrap()
            .lines()
            .filter(|line| line.starts_with("plugin add "))
            .count(),
        1
    );
}

#[test]
fn codex_marketplace_upgrade_records_only_the_checked_package() {
    for mode in ["exact", "modified"] {
        let f = Fixture::with_fakes("codex-upgrade", &[("codex", PLUGIN_CODEX)]);
        let marketplace = f.path.join("marketplace");
        fs::create_dir(&marketplace).unwrap();
        let f = f
            .with_var("FAKE_MARKET_ROOT", &marketplace)
            .with_var("FAKE_GIT_UPGRADE", mode);
        f.ok(&["codex", "add", "work"]);
        f.ok(&[
            "plugin",
            "install",
            "codex:demo@tools",
            "--all-repos",
            "--all-profiles",
            "--yes",
        ]);
        fs::write(marketplace.join("version"), "2.0").unwrap();
        let checked = f.json(&["plugin", "check", "--json"]);
        let before = &checked["data"]["rules"][0]["targets"][0]["status"];
        let result = f.run(&["plugin", "update", "--managed", "--yes"]);
        let listed = f.json(&["plugin", "list", "--managed", "--json"]);
        let rule = &listed["data"]["rules"][0];
        let after = &rule["targets"][0]["status"];
        assert!(
            f.root
                .join("codex/work/plugins/cache/tools/demo/2.0")
                .is_dir()
        );
        if mode == "exact" {
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
            assert_eq!(after["installed"]["revision"], before["candidate"]);
            assert_eq!(rule["codex_revision"], before["candidate"]);
            assert!(after["failure"].is_null() && after["candidate"].is_null());
        } else {
            assert!(!result.status.success());
            assert_eq!(after["installed"], before["installed"]);
            assert!(after["failure"].as_str().unwrap().contains("changed"));
        }
        let calls = fs::read_to_string(f.root.join("codex/work/calls")).unwrap();
        assert_eq!(calls.matches("plugin add ").count(), 1);
    }
}

#[test]
fn managed_codex_adopts_a_verified_provider_upgrade_before_syncing_new_homes() {
    let f = Fixture::with_fakes("codex-adopt", &[("codex", PLUGIN_CODEX)]);
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    f.ok(&["codex", "add", "work"]);
    f.ok(&[
        "plugin",
        "install",
        "codex:demo@tools",
        "--all-repos",
        "--all-profiles",
        "--yes",
    ]);
    let versions = f.root.join("codex/work/plugins/cache/tools/demo");
    fs::rename(versions.join("1.0"), versions.join("2.0")).unwrap();
    fs::write(marketplace.join("version"), "2.0").unwrap();

    let checked = f.json(&["plugin", "check", "--json"]);
    let rule = &checked["data"]["rules"][0];
    assert!(rule["codex_revision"].as_str().unwrap().starts_with("1.0+"));
    assert!(
        rule["targets"][0]["status"]["candidate"]
            .as_str()
            .unwrap()
            .starts_with("2.0+")
    );
    f.ok(&["plugin", "update", "--managed", "--yes"]);
    let calls = fs::read_to_string(f.root.join("codex/work/calls")).unwrap();
    assert_eq!(
        calls
            .lines()
            .filter(|line| line.starts_with("plugin add "))
            .count(),
        1
    );

    f.ok(&["codex", "add", "later"]);
    f.ok(&["plugin", "sync", "--yes"]);
    assert!(
        f.root
            .join("codex/later/plugins/cache/tools/demo/2.0")
            .is_dir()
    );
    assert!(
        f.root
            .join("codex/work/plugins/cache/tools/demo/2.0")
            .is_dir()
    );
}

const PORTABLE_CODEX: &str = r#"#!/bin/sh
mkdir -p .agents/skills/demo
echo 'fixture skill' > .agents/skills/demo/SKILL.md
echo '{"version":2,"skills":{"demo":{"sourceType":"local","source":"fixture"}}}' > skills-lock.json
"#;
#[test]
fn qualified_codex_install_rejects_an_overlapping_portable_catalog() {
    let f = Fixture::with_fakes(
        "codex-alias",
        &[("codex", PLUGIN_CODEX), ("bunx", PORTABLE_CODEX)],
    );
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    assert!(
        std::process::Command::new("/usr/bin/git")
            .args(["init", "-q", s(&f.path)])
            .status()
            .unwrap()
            .success()
    );
    f.ok(&["codex", "add", "work"]);
    f.ok(&[
        "plugin",
        "install",
        s(&marketplace),
        "--skills",
        "--skill",
        "demo",
        "--agent",
        "codex",
        "--here",
        "--yes",
    ]);
    let output = f.run(&[
        "plugin",
        "install",
        "codex:demo@tools",
        "--all-repos",
        "--all-profiles",
        "--yes",
        "--json",
    ]);
    assert!(!output.status.success());
    let report = common::parsed(&output);
    assert!(
        report["data"]["rules"][0]["targets"][0]["status"]["failure"]
            .as_str()
            .unwrap()
            .contains("overlapping target")
    );
    let failed_lookup = f
        .command()
        .env("FAKE_MARKET_LIST_FAIL", "1")
        .args(["plugin", "sync", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(!failed_lookup.status.success());
    let report = common::parsed(&failed_lookup);
    let targets = report["data"]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|rule| rule["targets"].as_array().unwrap());
    assert!(
        targets
            .filter_map(|target| target["status"]["failure"].as_str())
            .any(|failure| failure.contains("marketplace list failed"))
    );
    let calls = fs::read_to_string(f.root.join("codex/work/calls")).unwrap();
    assert!(!calls.lines().any(|line| line.starts_with("plugin add ")));
}

#[test]
fn sync_resolves_a_provider_that_was_unavailable_at_install() {
    let f = Fixture::with_fakes("codex-retry", &[("codex", PLUGIN_CODEX)]);
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    f.ok(&["codex", "add", "work"]);
    let executable = f.bin.join("codex");
    let disabled = f.bin.join("codex.disabled");
    fs::rename(&executable, &disabled).unwrap();
    let output = f.run(&[
        "plugin",
        "install",
        s(&marketplace),
        "--all-repos",
        "--all-profiles",
        "--yes",
        "--json",
    ]);
    assert!(!output.status.success());
    let report = common::parsed(&output);
    assert!(
        report["data"]["rules"][0]["targets"][0]["status"]["failure"]
            .as_str()
            .unwrap()
            .contains("codex_unavailable")
    );
    fs::rename(disabled, executable).unwrap();
    f.ok(&["plugin", "sync", "--yes"]);
    assert!(
        f.root
            .join("codex/work/plugins/cache/tools/demo/1.0")
            .is_dir()
    );
}

#[test]
fn portable_install_rechecks_an_overlapping_native_receipt_without_provenance() {
    let f = Fixture::with_fakes(
        "codex-native-first",
        &[("codex", PLUGIN_CODEX), ("bunx", PORTABLE_CODEX)],
    );
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    let status = std::process::Command::new("/usr/bin/git")
        .args(["init", "-q", s(&f.path)])
        .status()
        .unwrap();
    assert!(status.success());
    f.ok(&["codex", "add", "work"]);
    let native = f
        .command()
        .env("FAKE_MARKET_LIST_FAIL", "1")
        .args([
            "plugin",
            "install",
            "codex:demo@tools",
            "--all-repos",
            "--all-profiles",
            "--yes",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(native.status.success());
    let report = common::parsed(&native);
    let receipt = &report["data"]["rules"][0]["targets"][0]["status"]["installed"];
    assert!(receipt["provenance"].is_null());

    let portable = [
        "plugin",
        "install",
        s(&marketplace),
        "--skills",
        "--skill",
        "demo",
        "--agent",
        "codex",
        "--here",
        "--yes",
        "--json",
    ];
    for unavailable in [true, false] {
        let mut command = f.command();
        if unavailable {
            command.env("FAKE_MARKET_LIST_FAIL", "1");
        }
        let output = command.args(portable).output().unwrap();
        assert!(!output.status.success());
        let report = common::parsed(&output);
        let failure = report["data"]["rules"][0]["targets"][0]["status"]["failure"]
            .as_str()
            .unwrap();
        assert!(
            failure.contains(if unavailable {
                "marketplace list failed"
            } else {
                "overlapping target"
            }),
            "{failure}"
        );
        assert!(!f.path.join(".agents/skills/demo").exists());
    }
}

#[test]
fn codex_marketplace_receipt_does_not_create_an_update_or_hide_edits() {
    let f = Fixture::with_fakes("codex-receipt", &[("codex", PLUGIN_CODEX)]);
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    f.ok(&["codex", "add", "work"]);
    f.ok(&[
        "plugin",
        "install",
        "codex:demo@tools",
        "--all-repos",
        "--all-profiles",
        "--yes",
    ]);
    let cache = f.root.join("codex/work/plugins/cache/tools/demo/1.0");
    let receipt = cache.join(".codex-marketplace-install.json");
    fs::write(&receipt, r#"{"source_type":"git","source":"https://github.com/example/tools.git","ref_name":null,"sparse_paths":[],"revision":"0123456789012345678901234567890123456789"}"#).unwrap();
    let checked = f.json(&["plugin", "check", "--json"]);
    let status = &checked["data"]["rules"][0]["targets"][0]["status"];
    assert!(status["candidate"].is_null());
    assert_eq!(status["observed_revision"], status["installed"]["revision"]);
    assert!(receipt.exists());

    // Roost 0.3.5 included the receipt bytes in both the target and the shared pin.
    let path = f.root.join("managed-plugins.json");
    let mut db: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let legacy = "1.0+roost1.99c2c692536f5a81";
    let rule = &mut db["rules"][0];
    rule["codex_revision"] = legacy.into();
    rule["targets"][0]["status"]["installed"]["revision"] = legacy.into();
    fs::write(&path, serde_json::to_vec(&db).unwrap()).unwrap();
    let migrated = f.json(&["plugin", "check", "--json"]);
    let rule = &migrated["data"]["rules"][0];
    assert_eq!(rule["codex_revision"], status["installed"]["revision"]);
    assert_eq!(
        rule["targets"][0]["status"]["installed"],
        status["installed"]
    );
    assert!(rule["targets"][0]["status"]["candidate"].is_null());
    fs::write(cache.join("plugin.json"), "edited").unwrap();
    let failed = f.run(&["plugin", "check", "--json"]);
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stdout).contains("content changed"));
}
