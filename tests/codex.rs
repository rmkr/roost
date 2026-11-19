#![cfg(unix)]

mod common;
use common::{Fixture, private, s};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    process::{Command, Stdio},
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
        'marketplaceSource':{'sourceType':'local','source':market_root},
    }]}))
elif args[1:3]==['marketplace','add']:
    print(json.dumps({'name':'tools'}))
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

const GIT_MARKET_CODEX: &str = r#"#!/usr/bin/python3
import json,os,pathlib,shutil,subprocess,sys
args=sys.argv[3:]
home=pathlib.Path(os.environ['CODEX_HOME'])
config=home/'tools-source'
checkout=home/'.tmp/marketplaces/tools'
remote='https://github.com/example/tools.git'
source=config.read_text() if config.exists() else None
if args[:1]==['-c']:
    source=json.loads(args[1].split('source=',1)[1][:-1])
    args=args[2:]
market=checkout if source==remote else pathlib.Path(source) if source else None
installed=home/'installed-version'
pid='demo@tools'
def install_package(market):
    package=market/'package' if (market/'package').is_dir() else market
    version=(package/'version').read_text()
    dest=home/'plugins/cache/tools/demo'/version
    if dest.exists():
        shutil.rmtree(dest)
    shutil.copytree(package,dest)
    if (home/'provider-receipt').exists():
        shutil.copyfile(home/'provider-receipt',dest/'.codex-marketplace-install.json')
    installed.write_text(version)
    return {'pluginId':pid,'version':version}

if args[:3]==['plugin','marketplace','list']:
    if os.environ.get('FAIL_GIT_MARKETPLACE_LIST') and config.exists():
        sys.exit(1)
    rows=[{'name':'tools','marketplaceSource':{'sourceType':'git' if source==remote else 'local','source':source}}] if source else []
    print(json.dumps({'marketplaces':rows}))
elif args[:3]==['plugin','marketplace','add']:
    source=args[3]
    if source=='example/tools':
        if checkout.exists() and not config.exists():
            sys.exit("marketplace 'tools' is already added from a different source")
        if (home/'fail-register').exists():
            (home/'fail-register').unlink()
            sys.exit(1)
        source=remote
        if not checkout.exists():
            shutil.copytree(os.environ['FAKE_MARKET_ROOT'],checkout)
            (checkout/'.git').mkdir(exist_ok=True)
            (checkout/'.git/config').write_text('[remote "origin"]\n url = '+remote+'\n')
    config.write_text(source)
    print(json.dumps({'marketplaceName':'tools'}))
elif args[:3]==['plugin','marketplace','upgrade']:
    shutil.rmtree(checkout)
    shutil.copytree(os.environ['FAKE_MARKET_ROOT'],checkout)
    install_package(checkout)
    (home/'fail-install').write_text('')
    print(json.dumps({'errors':[],'selectedMarketplaces':['tools']}))
elif args[:2]==['plugin','list']:
    listed=market and not (market/'missing-plugin').exists()
    rows=[{'pluginId':pid,'version':installed.read_text(),'installed':True}] if listed and installed.exists() else []
    available=[{'pluginId':pid,'source':{'source':'local','path':str(market)}}] if listed and '--available' in args else []
    print(json.dumps({'installed':rows,'available':available}))
elif args[:2]==['plugin','add']:
    if (market/'missing-plugin').exists():
        sys.exit(1)
    if (home/'fail-install').exists():
        (home/'fail-install').unlink()
        sys.exit(1)
    if home.name=='fresh' and os.environ.get('REGISTER_LATE_PROFILE'):
        subprocess.run([os.environ['REGISTER_LATE_PROFILE'], 'codex', 'add', 'late'],
                       stdout=subprocess.DEVNULL, check=True)
    print(json.dumps(install_package(market)))
else:
    sys.exit(2)
"#;

#[test]
fn managed_codex_sync_does_not_install_in_profiles_added_after_approval() {
    let f = Fixture::with_fakes("codex-sync-approved", &[("codex", GIT_MARKET_CODEX)]);
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    fs::write(marketplace.join("version"), "1.0").unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    f.ok(&["codex", "add", "work"]);
    for source in ["example/tools", "https://github.com/example/tools.git"] {
        f.ok(&[
            "plugin",
            "install",
            source,
            "--agent",
            "codex",
            "--all-repos",
            "--all-profiles",
            "--yes",
        ]);
    }
    f.ok(&["codex", "add", "fresh"]);
    let output = f
        .command()
        .env("REGISTER_LATE_PROFILE", env!("CARGO_BIN_EXE_roost"))
        .args(["plugin", "sync", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:#}", common::parsed(&output));
    let late = f.root.join("codex/late");
    assert!(late.is_dir());
    assert!(!late.join("installed-version").exists());
    f.ok(&["plugin", "sync", "--yes"]);
    assert!(late.join("installed-version").exists());
}

#[test]
fn managed_codex_discloses_overlapping_skill_paths_and_asks_how_to_continue() {
    let f = Fixture::with_fakes("codex-duplicate-skills", &[("codex", GIT_MARKET_CODEX)]);
    let marketplace = f.path.join("marketplace");
    let bundled = marketplace.join("custom/engineering/bundled");
    fs::create_dir_all(&bundled).unwrap();
    fs::write(
        bundled.join("SKILL.md"),
        "---\nname: 'demo'\ndescription: Bundled demo\n---\n",
    )
    .unwrap();
    let manifest = marketplace.join(".codex-plugin");
    fs::create_dir(&manifest).unwrap();
    fs::write(manifest.join("plugin.json"), r#"{"skills":["./custom/"]}"#).unwrap();
    fs::write(marketplace.join("version"), "1.0").unwrap();
    let standalone = f.home.join(".agents/skills/renamed");
    fs::create_dir_all(&standalone).unwrap();
    let standalone_doc = "---\nname: demo\ndescription: Standalone demo\n---\n";
    fs::write(standalone.join("SKILL.md"), standalone_doc).unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    f.ok(&["codex", "add", "work"]);
    let output = f.run(&[
        "plugin",
        "install",
        "example/tools",
        "--agent",
        "codex",
        "--all-repos",
        "--all-profiles",
        "--yes",
        "--json",
    ]);
    assert!(!output.status.success());
    let report = common::parsed(&output);
    let failure = report["data"]["rules"][0]["targets"][0]["status"]["failure"]
        .as_str()
        .unwrap();
    assert!(
        failure.contains(s(&standalone.join("SKILL.md"))),
        "{failure}"
    );
    let installed = f.root.join("codex/work/installed-version");
    assert!(!installed.exists());

    // The configured checkout still bundles the skill even after upstream removes it.
    fs::remove_file(bundled.join("SKILL.md")).unwrap();
    let environment = f.command();
    let output = Command::new("/usr/bin/python3")
        .env_clear()
        .envs(
            environment
                .get_envs()
                .filter_map(|(key, value)| value.map(|value| (key, value))),
        )
        .args([
            "-c",
            r#"
import errno,os,pty,select,sys,time
pid,fd=pty.fork()
if pid==0:
    os.execv(sys.argv[1],[sys.argv[1],'plugin','sync','example/tools'])
deadline=time.monotonic()+10
output=b''
confirmed=False
selected=False
while time.monotonic()<deadline:
    if not select.select([fd],[],[],0.1)[0]:
        continue
    try:
        data=os.read(fd,8192)
    except OSError as exc:
        if exc.errno!=errno.EIO:
            raise
        break
    if not data:
        break
    output+=data
    if b'Continue? [y/N]' in output and not confirmed:
        os.write(fd,b'y\n')
        confirmed=True
    if b'Choose [S/b/c]' in output and not selected:
        os.write(fd,b'b\n')
        selected=True
else:
    os.kill(pid,9)
_,status=os.waitpid(pid,0)
sys.stdout.buffer.write(output)
sys.exit(os.waitstatus_to_exitcode(status))
"#,
            env!("CARGO_BIN_EXE_roost"),
        ])
        .output()
        .unwrap();
    let prompt = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{prompt}");
    assert!(
        prompt.contains("Keep standalone skills and skip this profile"),
        "{prompt}"
    );
    assert!(prompt.contains(s(&standalone.join("SKILL.md"))), "{prompt}");
    assert!(installed.exists());
    assert_eq!(
        fs::read_to_string(standalone.join("SKILL.md")).unwrap(),
        standalone_doc
    );
}

#[test]
fn managed_codex_checks_plugin_content_independently_of_marketplace_receipts() {
    let f = Fixture::with_fakes("codex-receipt", &[("codex", GIT_MARKET_CODEX)]);
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    fs::write(marketplace.join("version"), "1.0").unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    f.ok(&["codex", "add", "work"]);
    let work = f.root.join("codex/work");
    fs::write(work.join("provider-receipt"), r#"{"ref_name":"main"}"#).unwrap();
    f.ok(&[
        "plugin",
        "install",
        "example/tools",
        "--agent",
        "codex",
        "--all-repos",
        "--all-profiles",
        "--yes",
    ]);
    // Roost 0.3.0 included the receipt above in the stored revision.
    let records = f.root.join("managed-plugins.json");
    let mut db: serde_json::Value = serde_json::from_slice(&fs::read(&records).unwrap()).unwrap();
    let rule = &mut db["rules"][0];
    let legacy = "1.0+roost1.e6666f688833ed99";
    rule["codex_revision"] = legacy.into();
    rule["targets"][0]["status"]["installed"]["revision"] = legacy.into();
    fs::write(&records, serde_json::to_vec(&db).unwrap()).unwrap();

    let check = ["plugin", "check", "example/tools", "--json"];
    let checked = f.json(&check);
    let rule = &checked["data"]["rules"][0];
    let status = &rule["targets"][0]["status"];
    assert!(status["candidate"].is_null(), "{status:#}");
    assert_ne!(rule["codex_revision"], legacy);
    assert_eq!(rule["codex_revision"], status["installed"]["revision"]);

    // A recorded target repaired from its legacy pin must migrate the rule
    // and target together, otherwise check offers the canonical hash again.
    fs::write(&records, serde_json::to_vec(&db).unwrap()).unwrap();
    fs::write(
        marketplace.join(".codex-marketplace-install.json"),
        r#"{"ref_name":"main"}"#,
    )
    .unwrap();
    fs::remove_file(work.join("installed-version")).unwrap();
    let repaired = f.json(&["plugin", "sync", "example/tools", "--yes", "--json"]);
    let rule = &repaired["data"]["rules"][0];
    assert_ne!(rule["codex_revision"], legacy);
    assert_eq!(
        rule["codex_revision"],
        rule["targets"][0]["status"]["installed"]["revision"]
    );
    assert!(f.json(&check)["data"]["rules"][0]["targets"][0]["status"]["candidate"].is_null());

    let failed = f
        .command()
        .env("FAIL_GIT_MARKETPLACE_LIST", "1")
        .args(["plugin", "sync", "example/tools", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert!(
        common::parsed(&failed)["data"]["rules"][0]["targets"][0]["status"]["repair_failure"]
            .is_string()
    );
    let package = work.join("plugins/cache/tools/demo/1.0");
    let changed = package.join("unexpected");
    fs::write(&changed, "local drift").unwrap();
    let conflict = f.run(&["plugin", "sync", "example/tools", "--yes", "--json"]);
    assert!(!conflict.status.success());
    assert!(
        common::parsed(&conflict)["data"]["rules"][0]["targets"][0]["status"]["repair_failure"]
            .is_string()
    );
    fs::remove_file(changed).unwrap();

    let mut current: serde_json::Value =
        serde_json::from_slice(&fs::read(&records).unwrap()).unwrap();
    current["rules"][0]["targets"][0]["status"]["failure"] = "Previous update failed".into();
    fs::write(&records, serde_json::to_vec(&current).unwrap()).unwrap();
    let healthy = f.json(&["plugin", "sync", "example/tools", "--json"]);
    let status = &healthy["data"]["rules"][0]["targets"][0]["status"];
    assert!(status["repair_failure"].is_null());
    assert_eq!(status["failure"], "Previous update failed");

    fs::write(
        package.join(".codex-marketplace-install.json"),
        r#"{"ref_name":null}"#,
    )
    .unwrap();
    let checked = f.json(&check);
    let status = &checked["data"]["rules"][0]["targets"][0]["status"];
    assert!(status["candidate"].is_null(), "{status:#}");

    fs::write(marketplace.join("payload"), "real change, same version").unwrap();
    let checked = f.json(&check);
    let status = &checked["data"]["rules"][0]["targets"][0]["status"];
    assert!(status["candidate"].is_string(), "{status:#}");
    f.ok(&["plugin", "update", "--managed", "example/tools", "--yes"]);
    let checked = f.json(&check);
    let status = &checked["data"]["rules"][0]["targets"][0]["status"];
    assert!(status["candidate"].is_null(), "{status:#}");
}

#[test]
fn managed_codex_adopts_an_existing_plugin_after_restoring_its_marketplace() {
    let f = Fixture::with_fakes("codex-adopt-stale-market", &[("codex", GIT_MARKET_CODEX)]);
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    fs::write(marketplace.join("version"), "1.0").unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    f.ok(&["codex", "add", "personal"]);
    let personal = f.root.join("codex/personal");
    let cached = personal.join("plugins/cache/tools/demo/1.0");
    fs::create_dir_all(&cached).unwrap();
    fs::write(cached.join("version"), "1.0").unwrap();
    fs::write(personal.join("installed-version"), "1.0").unwrap();
    let orphan = personal.join(".tmp/marketplaces/tools");
    fs::create_dir_all(&orphan).unwrap();
    fs::write(
        orphan.join(".codex-marketplace-install.json"),
        br#"{"source_type":"git","source":"https://github.com/example/tools.git"}"#,
    )
    .unwrap();
    fs::write(personal.join("fail-install"), "").unwrap();
    let report = f.json(&[
        "plugin",
        "install",
        "example/tools",
        "--agent",
        "codex",
        "--all-repos",
        "--all-profiles",
        "--yes",
        "--json",
    ]);
    assert_eq!(
        report["data"]["rules"][0]["targets"][0]["status"]["installed"]["owned"],
        false
    );
    assert!(personal.join("fail-install").exists());
}

#[test]
fn managed_codex_recovers_an_unregistered_checkout_with_the_pinned_revision() {
    recover_unregistered_codex_checkout(true, "fail-register");
}

#[test]
fn managed_codex_retries_using_the_preserved_git_checkout() {
    recover_unregistered_codex_checkout(false, "fail-install");
}

fn recover_unregistered_codex_checkout(with_receipt: bool, fail_once: &str) {
    let f = Fixture::with_fakes("codex-stale-market", &[("codex", GIT_MARKET_CODEX)]);
    let marketplace = f.path.join("marketplace");
    fs::create_dir(&marketplace).unwrap();
    fs::write(marketplace.join("version"), "1.0").unwrap();
    let f = f.with_var("FAKE_MARKET_ROOT", &marketplace);
    f.ok(&["codex", "add", "work"]);
    let install = [
        "plugin",
        "install",
        "example/tools",
        "--agent",
        "codex",
        "--all-repos",
        "--all-profiles",
        "--yes",
        "--json",
    ];
    let rule = f.json(&install);
    let pinned = rule["data"]["rules"][0]["codex_revision"].as_str().unwrap();
    assert!(pinned.starts_with("1.0+"));

    f.ok(&["codex", "add", "personal"]);
    let personal = f.root.join("codex/personal");
    let orphan = personal.join(".tmp/marketplaces/tools");
    fs::create_dir_all(&orphan).unwrap();
    fs::write(orphan.join("version"), "1.0").unwrap();
    if with_receipt {
        fs::write(
            orphan.join(".codex-marketplace-install.json"),
            br#"{"source_type":"git","source":"https://github.com/example/tools.git","ref_name":"main"}"#,
        )
        .unwrap();
    } else {
        fs::create_dir(orphan.join(".git")).unwrap();
        fs::write(
            orphan.join(".git/config"),
            b"[remote \"origin\"]\n\turl = https://github.com/example/tools.git\n",
        )
        .unwrap();
    }

    // The checkout blocks registration, and upstream can no longer supply the pin.
    fs::write(marketplace.join("version"), "2.0").unwrap();
    if with_receipt {
        fs::write(marketplace.join("missing-plugin"), "").unwrap();
    }
    let sync = ["plugin", "sync", "example/tools", "--yes", "--json"];
    fs::write(personal.join(fail_once), "").unwrap();
    let failed = f.run(&sync);
    assert!(!failed.status.success());
    assert!(
        !personal.join(fail_once).exists(),
        "sync never reached {fail_once}"
    );
    if fail_once == "fail-register" {
        assert_eq!(fs::read_to_string(orphan.join("version")).unwrap(), "1.0");
    }
    let output = f.run(&sync);
    let report = common::parsed(&output);
    assert!(output.status.success(), "{report:#}");
    let target = report["data"]["rules"][0]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["target"]["profile"]["label"] == "codex:personal")
        .unwrap();
    assert_eq!(target["status"]["installed"]["revision"], pinned);
    assert_eq!(
        fs::read_to_string(personal.join("installed-version")).unwrap(),
        "1.0"
    );
    assert_eq!(
        fs::read_to_string(personal.join("tools-source")).unwrap(),
        "https://github.com/example/tools.git"
    );
    let (active, saved) = if with_receipt {
        ("1.0", "2.0")
    } else {
        ("2.0", "1.0")
    };
    assert_eq!(fs::read_to_string(orphan.join("version")).unwrap(), active);
    let backups = fs::read_dir(orphan.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(".roost-backup-tools.")
        })
        .collect::<Vec<_>>();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        fs::read_to_string(backups[0].join("version")).unwrap(),
        saved
    );
    if !with_receipt {
        fs::remove_file(personal.join("tools-source")).unwrap();
        fs::write(personal.join("fail-install"), "").unwrap();
        let report = f.json(&sync);
        let repaired = report["data"]["rules"][0]["targets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|target| target["target"]["profile"]["label"] == "codex:personal")
            .unwrap();
        assert_eq!(repaired["status"]["installed"]["revision"], pinned);
        assert_eq!(repaired["status"]["installed"]["owned"], true);
        assert!(personal.join("tools-source").exists());
        assert!(personal.join("fail-install").exists());
    }
    f.ok(&["plugin", "sync", "example/tools", "--json"]);

    // The original checkout may be the only copy that still contains the pin.
    // A repair interrupted after registration must retry the missing plugin.
    fs::remove_file(personal.join("installed-version")).unwrap();
    fs::write(personal.join("fail-install"), "").unwrap();
    assert!(!f.run(&sync).status.success());
    assert!(!personal.join("fail-install").exists());
    f.ok(&sync);
    assert_eq!(
        fs::read_to_string(personal.join("installed-version")).unwrap(),
        "1.0"
    );
}
