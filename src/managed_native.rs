//! Native plugin operations on Roost's Claude store and owned Codex homes.

use crate::{
    Error, Result, launch,
    platform::{self, Directory},
    plugins,
    store::Store,
};
use serde_json::Value;
use std::{
    fs::{self, DirBuilder, File},
    io::Read,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub(crate) use plugins::{
    claude_check, claude_current, claude_install, claude_preview, claude_provenance, claude_remove,
    claude_update,
};

const CODEX_LOCK: &str = ".roost-plugin-lock";
const CODEX_MARKET_RECEIPT: &str = ".codex-marketplace-install.json";
const CODEX_MARKET_RECEIPT_LIMIT: usize = 16 * 1024;
const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const MUTATION_TIMEOUT: Duration = Duration::from_secs(130);
const CONTENT_LIMIT: u64 = 128 * 1024 * 1024;

#[derive(Debug)]
pub(crate) struct NativeInstall {
    pub id: String,
    pub revision: String,
    pub owned: bool,
    pub provenance: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CatalogSource {
    Github(String),
    Https(String),
    Local(PathBuf),
}

impl CatalogSource {
    pub(crate) fn remote(value: &str) -> Option<Self> {
        let github = value
            .strip_prefix("https://github.com/")
            .map(|path| path.strip_suffix(".git").unwrap_or(path))
            .unwrap_or(value);
        if let Some((owner, repo)) = github.split_once('/')
            && valid_part(owner)
            && valid_part(repo)
        {
            return Some(Self::Github(github.to_ascii_lowercase()));
        }
        let (host, path) = value.strip_prefix("https://")?.split_once('/')?;
        if !host.contains('.') || !host.split('.').all(valid_part) {
            return None;
        }
        path.split('/')
            .all(valid_part)
            .then(|| Self::Https(value.into()))
    }

    pub(crate) fn local(value: &str) -> Option<Self> {
        if !Path::new(value).is_absolute() || value.chars().any(char::is_control) {
            return None;
        }
        let path = fs::canonicalize(value).ok()?;
        path.to_str()
            .is_some_and(|text| !text.chars().any(char::is_control))
            .then_some(Self::Local(path))
    }

    pub(crate) fn is_git(&self) -> bool {
        !matches!(self, Self::Local(_))
    }

    pub(crate) fn arg(&self) -> &str {
        match self {
            Self::Github(value) | Self::Https(value) => value,
            Self::Local(path) => path.to_str().expect("validated marketplace path"),
        }
    }
}

pub(crate) enum Source<'a> {
    Id(&'a str),
    Catalog(CatalogSource),
}

pub(crate) fn valid_part(value: &str) -> bool {
    !value.starts_with('-')
        && !matches!(value, "." | "..")
        && (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(crate) fn split_id(id: &str) -> Result<(&str, &str)> {
    id.split_once('@')
        .filter(|(plugin, market)| valid_part(plugin) && valid_part(market))
        .ok_or_else(|| Error::new("usage", "Expected a safe PLUGIN@MARKETPLACE identifier"))
}

pub(crate) fn source_for<'a>(provider: &str, source: &'a str) -> Result<Source<'a>> {
    let source = source
        .strip_prefix(provider)
        .and_then(|suffix| suffix.strip_prefix(':'))
        .unwrap_or(source);
    if split_id(source).is_ok() {
        return Ok(Source::Id(source));
    }
    CatalogSource::remote(source)
        .or_else(|| CatalogSource::local(source))
        .map(Source::Catalog)
        .ok_or_else(|| {
            Error::new(
                "usage",
                "Expected PLUGIN@MARKETPLACE, OWNER/REPO, a credential-free HTTPS Git URL, or an absolute marketplace path",
            )
        })
}

#[derive(Debug)]
pub(crate) struct Marketplace {
    pub name: String,
    pub source: Option<CatalogSource>,
    pub location: Option<PathBuf>,
}

pub(crate) fn match_market<'a>(
    markets: &'a [Marketplace],
    source: &CatalogSource,
) -> Result<Option<&'a Marketplace>> {
    let mut found = markets.iter().filter(|m| m.source.as_ref() == Some(source));
    let first = found.next();
    if found.next().is_some() {
        return Err(Error::new(
            "collision",
            "The source matches multiple configured marketplaces",
        ));
    }
    Ok(first)
}

pub(crate) fn market_for_id<'a>(
    markets: &'a [Marketplace],
    source: Source<'_>,
    id: &str,
) -> Result<Option<&'a Marketplace>> {
    let (_, market) = split_id(id)?;
    let mut matches = markets.iter().filter(|m| m.name == market);
    let found = matches.next();
    if matches.next().is_some() {
        return Err(Error::new(
            "collision",
            "Several configured marketplaces have the plugin's marketplace name",
        ));
    }
    match source {
        Source::Id(expected) if expected == id => Ok(found),
        Source::Catalog(expected) if found.and_then(|m| m.source.as_ref()) == Some(&expected) => {
            Ok(found)
        }
        _ => Err(Error::new(
            "conflict",
            "The installed plugin no longer matches its marketplace source",
        )),
    }
}

pub(crate) fn unique_plugin(mut ids: Vec<String>) -> Result<String> {
    ids.sort();
    ids.dedup();
    match ids.as_slice() {
        [id] => Ok(id.clone()),
        [] => Err(Error::new(
            "not_found",
            "The marketplace offers no compatible native plugin",
        )),
        _ => Err(Error::new(
            "collision",
            format!("The marketplace offers several plugins: {}", ids.join(", ")),
        )
        .next("Add the marketplace to the target first, then use PLUGIN@MARKETPLACE")),
    }
}

pub(crate) fn require_id(expected: &str, actual: &str) -> Result<()> {
    if expected != actual {
        return Err(Error::new(
            "conflict",
            "The native plugin identifier changed since preview",
        ));
    }
    Ok(())
}

pub(crate) fn marketplace_provenance(markets: &[Marketplace], id: &str) -> Result<Option<String>> {
    Ok(market_for_id(markets, Source::Id(id), id)?
        .and_then(|market| market.source.as_ref())
        .map(|source| source.arg().to_owned()))
}

pub(crate) fn verify_provenance(
    provenance: Result<Option<String>>,
    verify_mode: impl FnOnce(Result<Option<&str>>) -> Result<()>,
) -> Result<Option<String>> {
    match provenance {
        Ok(provenance) => {
            verify_mode(Ok(provenance.as_deref()))?;
            Ok(provenance)
        }
        Err(error) if matches!(error.code, "cancelled" | "ownership") => Err(error),
        Err(error) => {
            verify_mode(Err(error))?;
            Ok(None)
        }
    }
}

pub(crate) fn scratch() -> Result<Scratch> {
    let parent = fs::canonicalize(std::env::temp_dir()).map_err(|e| {
        Error::io(
            "open native plugin scratch parent",
            &std::env::temp_dir(),
            e,
        )
    })?;
    let path = parent.join(format!("roost-native-{}", platform::random_id()?));
    DirBuilder::new()
        .mode(0o700)
        .create(&path)
        .map_err(|e| Error::io("create native plugin scratch directory", &path, e))?;
    Ok(Scratch(path))
}

pub(crate) struct Scratch(pub PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn run(
    mut command: Command,
    provider: &str,
    operation: &str,
    args: &[&str],
    listing: bool,
) -> Result<Vec<u8>> {
    let timeout = if listing {
        LIST_TIMEOUT
    } else {
        MUTATION_TIMEOUT
    };
    command.current_dir("/").args(args);
    let (output, exit) = launch::probe(command, "native_plugin", timeout).map_err(|error| {
        if error.code == "cancelled" {
            error
        } else {
            Error::new(
                "native_plugin",
                error.message.replace("Claude probe", operation),
            )
        }
    })?;
    if !exit.success() {
        let error = Error::new(
            "native_plugin",
            format!(
                "{provider} {operation} failed ({})",
                exit.code()
                    .map_or("terminated".into(), |n| format!("exit {n}")),
            ),
        );
        return Err(if provider == "Codex" {
            error.next("Check the marketplace and sign-in status in the selected Codex home")
        } else {
            error
        });
    }
    Ok(output)
}

pub(crate) fn json(output: &[u8], provider: &str, operation: &str) -> Result<Value> {
    serde_json::from_slice(output).map_err(|_| {
        Error::new(
            "native_plugin",
            format!("{provider} {operation} returned unrecognized JSON"),
        )
    })
}

pub(crate) fn valid_version(version: &str) -> bool {
    (1..=128).contains(&version.len())
        && !matches!(version, "." | "..")
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
}

/// Stable fingerprint of the provider version and installed content. Frame all
/// names and payloads unambiguously, and inspect links without following them.
pub(crate) fn revision(version: &str, directory: &Directory) -> Result<String> {
    package_revision(version, directory, PackageFingerprint::Original)
}

#[derive(Clone, Copy)]
enum PackageFingerprint {
    Original,
    Codex,
    StagedCodex,
}

fn package_revision(
    version: &str,
    directory: &Directory,
    fingerprint: PackageFingerprint,
) -> Result<String> {
    if !valid_version(version) {
        return Err(Error::new(
            "native_plugin",
            "The plugin has no verifiable version",
        ));
    }
    let mut hash = 0xcbf29ce484222325_u64;
    let mut left = CONTENT_LIMIT;
    hash_tree(directory, &mut hash, &mut left, 0, fingerprint)?;
    Ok(format!("{version}+roost1.{hash:016x}"))
}

pub(crate) fn reported_version(revision: &str) -> Option<&str> {
    revision.rsplit_once("+roost1.").map(|(version, _)| version)
}

fn matches_legacy_codex_revision(expected: &str, version: &str, cache: &Directory) -> Result<bool> {
    Ok(reported_version(expected) == Some(version)
        && cache
            .entry(CODEX_MARKET_RECEIPT)?
            .is_some_and(|entry| entry.is_file)
        && revision(version, cache)? == expected)
}

fn hash_bytes(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(0x100000001b3);
    }
}

fn hash_field(hash: &mut u64, bytes: &[u8]) {
    hash_bytes(hash, &(bytes.len() as u64).to_le_bytes());
    hash_bytes(hash, bytes);
}

fn hash_tree(
    directory: &Directory,
    hash: &mut u64,
    left: &mut u64,
    depth: usize,
    fingerprint: PackageFingerprint,
) -> Result<()> {
    let invalid = || {
        Error::new(
            "native_plugin",
            "The installed plugin tree cannot be verified",
        )
    };
    if depth > 64 {
        return Err(invalid());
    }
    let mut names = directory.entries()?;
    if depth == 0 && directory.entry(".git")?.is_some_and(|entry| entry.is_dir) {
        // Some Codex marketplace installs copy the checkout's history, index
        // and reflogs. These differ between independent copies of one plugin.
        names.retain(|name| name != ".git");
    }
    if depth == 0
        && !matches!(fingerprint, PackageFingerprint::Original)
        && directory
            .entry(CODEX_MARKET_RECEIPT)?
            .is_some_and(|entry| entry.is_file)
    {
        // A Git marketplace whose plugin lives at the checkout root can
        // copy this provider-generated receipt into the installed package.
        names.retain(|name| name != CODEX_MARKET_RECEIPT);
    }
    names.sort_unstable();
    hash_bytes(hash, &(names.len() as u64).to_le_bytes());
    for name in names {
        let entry = directory.entry(&name)?.ok_or_else(invalid)?;
        hash_field(hash, name.as_bytes());
        if entry.is_dir {
            hash_bytes(hash, b"d");
            hash_tree(
                &directory.child(&name, false)?,
                hash,
                left,
                depth + 1,
                fingerprint,
            )?;
        } else if entry.is_link {
            if matches!(fingerprint, PackageFingerprint::StagedCodex) {
                return Err(Error::new(
                    "unsupported",
                    "Codex cannot safely restage a selected plugin with symbolic links",
                ));
            }
            let link = directory.read_link(&name)?.ok_or_else(invalid)?;
            hash_bytes(hash, b"l");
            hash_field(hash, link.as_os_str().as_encoded_bytes());
        } else if entry.is_file {
            hash_bytes(hash, b"f");
            let file = directory.open_file(&name, false, false)?;
            let size = file.metadata().map_err(|_| invalid())?.len();
            *left = left.checked_sub(size).ok_or_else(invalid)?;
            let executable = platform::file_mode(&file)? & 0o111;
            hash_bytes(hash, &executable.to_le_bytes());
            hash_bytes(hash, &size.to_le_bytes());
            let mut file = file.take(size + 1);
            let mut buffer = [0; 8192];
            loop {
                let count = file.read(&mut buffer).map_err(|_| invalid())?;
                if count == 0 {
                    break;
                }
                hash_bytes(hash, &buffer[..count]);
            }
            if file.limit() != 1 {
                return Err(invalid());
            }
        } else {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(crate) fn require_revision(current: Option<&str>, expected: &str) -> Result<()> {
    if current != Some(expected) {
        return Err(installed_revision_conflict());
    }
    Ok(())
}

pub(crate) fn changed_revision(current: &str, candidate: String) -> Option<String> {
    (current != candidate).then_some(candidate)
}

fn installed_revision_conflict() -> Error {
    Error::new(
        "conflict",
        "The installed plugin changed since Roost recorded its revision",
    )
}

pub(crate) fn require_candidate(expected: &str, actual: &str, installed: bool) -> Result<()> {
    if expected != actual {
        return Err(Error::new(
            "conflict",
            if installed {
                "The provider installed a different revision than the one Roost checked"
            } else {
                "The upstream plugin revision changed since Roost checked it"
            },
        ));
    }
    Ok(())
}

struct Codex {
    home: Directory,
    target: Option<CodexTarget>,
}

pub(crate) struct CodexRevision {
    pub revision: String,
    pub matches_expected: bool,
}

struct CodexTarget {
    root: PathBuf,
    name: String,
    generation: String,
    lock: File,
}

struct CodexMarketplaceCheckout {
    directory: Directory,
}

fn marketplace_backup_prefix(name: &str) -> String {
    format!(".roost-backup-{name}.")
}

fn optional_child(parent: &Directory, name: &str) -> Result<Option<Directory>> {
    if parent.entry(name)?.is_some_and(|entry| entry.is_dir) {
        parent.child(name, false).map(Some)
    } else {
        Ok(None)
    }
}

impl CodexMarketplaceCheckout {
    fn find(parent: &Directory, name: &str, source: &CatalogSource) -> Result<Option<Self>> {
        let Some(directory) = optional_child(parent, name)? else {
            return Ok(None);
        };
        let receipt = match directory.entry(CODEX_MARKET_RECEIPT)? {
            Some(entry) if !entry.is_file => return Ok(None),
            _ => directory.read(CODEX_MARKET_RECEIPT, false, CODEX_MARKET_RECEIPT_LIMIT)?,
        };
        let recorded = if let Some(receipt) = &receipt {
            let Ok(record) = serde_json::from_slice::<Value>(receipt) else {
                return Ok(None);
            };
            if record["source_type"] != "git" {
                return Ok(None);
            }
            record["source"].as_str().and_then(CatalogSource::remote)
        } else {
            Self::git_origin(&directory)?
        };
        Ok((recorded.as_ref() == Some(source)).then_some(Self { directory }))
    }

    fn git_origin(checkout: &Directory) -> Result<Option<CatalogSource>> {
        // Recent Codex versions leave the Git checkout without a receipt.
        // Read only its own config, without includes or Git's URL rewrites.
        let Some(git_dir) = optional_child(checkout, ".git")? else {
            return Ok(None);
        };
        let Some(config) = git_dir.entry("config")?.filter(|entry| entry.is_file) else {
            return Ok(None);
        };
        let mut command = Command::new("git");
        git_dir.verify_namespace()?;
        command
            .current_dir("/")
            .env_clear()
            .args(["config", "--no-includes", "--file"])
            .arg(git_dir.path.join("config"))
            .args(["--null", "--get-all", "remote.origin.url"]);
        let output = match launch::probe(command, "native_plugin", LIST_TIMEOUT) {
            Ok((output, exit)) if exit.success() => output,
            Err(error) if error.code == "cancelled" => return Err(error),
            _ => return Ok(None),
        };
        git_dir.verify_namespace()?;
        if git_dir.entry("config")?.map(|entry| entry.identity) != Some(config.identity) {
            return Err(Error::new(
                "ownership",
                "The Codex marketplace Git config changed",
            ));
        }
        Ok(output
            .strip_suffix(&[0])
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(CatalogSource::remote))
    }

    fn register(
        &self,
        parent: &Directory,
        codex: &Codex,
        name: &str,
        source: &CatalogSource,
    ) -> Result<String> {
        // Codex refuses to register a remote if its checkout exists without a
        // matching config entry. Preserve it so a failed or interrupted add can
        // be retried, even if upstream has moved past the selected revision.
        let backup = format!(
            "{}{}",
            marketplace_backup_prefix(name),
            platform::random_id()?
        );
        codex.verify_home()?;
        if codex
            .marketplaces()?
            .iter()
            .any(|market| market.name == name || market.source.as_ref() == Some(source))
        {
            return Err(Error::new(
                "collision",
                "The Codex marketplace was configured during recovery",
            ));
        }
        let identity = self.directory.identity()?;
        parent.publish_new_entry(name, identity.clone(), &backup)?;
        let added = codex_added_market(codex, source);
        if added.is_err() && parent.entry(name)?.is_none() {
            parent.publish_new_entry(&backup, identity, name)?;
        }
        added
    }

    fn stage(&self, id: &str, expected: &str) -> Result<SelectedCodexPackage> {
        self.directory.verify_namespace()?;
        let source = CatalogSource::Local(self.directory.path.clone());
        let mut package = SelectedCodexPackage::stage(&source, id, expected)?;
        package.checkout = Some(self.directory.identity()?);
        Ok(package)
    }
}

impl CodexTarget {
    fn verify(home: &Directory, root: &Path, name: &str, generation: &str) -> Result<()> {
        let store = Store::open(root, false, crate::store::OpenMode::Read)?;
        if !store.pending() {
            let profile = store.codex_profile(name)?;
            if profile.path == home.path && profile.id == generation && profile.unbound.is_none() {
                return home.verify_namespace();
            }
        }
        Err(Error::new(
            "ownership",
            "The selected Codex home no longer matches its Roost generation",
        ))
    }
}

impl Codex {
    fn open(home: &Path, generation: &str) -> Result<Self> {
        let bad_home = || Error::new("ownership", "Expected a marker-verified Roost Codex home");
        let parent = home.parent().ok_or_else(bad_home)?;
        if parent.file_name().and_then(|n| n.to_str()) != Some("codex") {
            return Err(bad_home());
        }
        let root = parent.parent().ok_or_else(bad_home)?;
        let name = home
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(bad_home)?;
        let directory = Directory::open(home, true)?;
        CodexTarget::verify(&directory, root, name, generation)?;
        let lock = plugins::provider_lock(&directory, CODEX_LOCK, "Codex home", true)?
            .expect("waiting Codex lock");
        CodexTarget::verify(&directory, root, name, generation)?;
        Ok(Self {
            home: directory,
            target: Some(CodexTarget {
                root: root.into(),
                name: name.into(),
                generation: generation.into(),
                lock,
            }),
        })
    }

    fn scratch(scratch: &Scratch) -> Result<Self> {
        Ok(Self {
            home: Directory::open(&scratch.0, false)?,
            target: None,
        })
    }

    fn command(&self, operation: &str, args: &[&str], listing: bool) -> Result<Value> {
        self.command_with_override(operation, args, listing, None)
    }

    fn command_with_override(
        &self,
        operation: &str,
        args: &[&str],
        listing: bool,
        override_value: Option<&str>,
    ) -> Result<Value> {
        let mut command = launch::codex_command(&self.home.path, false)?;
        if let Some(value) = override_value {
            command.args(["-c", value]);
        }
        self.verify_home()?;
        let output = run(command, "Codex", operation, args, listing)?;
        json(&output, "Codex", operation)
    }

    fn verify_home(&self) -> Result<()> {
        if let Some(target) = &self.target {
            CodexTarget::verify(&self.home, &target.root, &target.name, &target.generation)?;
            if self.home.entry(CODEX_LOCK)?.map(|entry| entry.identity)
                != Some(platform::file_identity(&target.lock)?)
            {
                return Err(Error::new("ownership", "The Codex home lock was replaced"));
            }
        } else {
            self.home.verify_namespace()?;
        }
        Ok(())
    }

    fn marketplaces(&self) -> Result<Vec<Marketplace>> {
        self.marketplaces_with_override(None)
    }

    fn marketplaces_with_override(&self, override_value: Option<&str>) -> Result<Vec<Marketplace>> {
        let listing = self.command_with_override(
            "marketplace list",
            &["plugin", "marketplace", "list", "--json"],
            true,
            override_value,
        )?;
        let rows = listing["marketplaces"].as_array().ok_or_else(|| {
            Error::new(
                "native_plugin",
                "Codex did not report its configured marketplaces",
            )
        })?;
        Ok(rows
            .iter()
            .filter_map(|row| {
                let name = row["name"].as_str().filter(|s| valid_part(s))?.into();
                let metadata = &row["marketplaceSource"];
                let source = metadata["source"]
                    .as_str()
                    .and_then(|s| match metadata["sourceType"].as_str() {
                        Some("git")
                            if metadata["ref"].is_null()
                                && metadata["sparsePaths"].as_array().is_none_or(Vec::is_empty) =>
                        {
                            CatalogSource::remote(s)
                        }
                        Some("local") => CatalogSource::local(s),
                        _ => None,
                    });
                Some(Marketplace {
                    name,
                    source,
                    location: None,
                })
            })
            .collect())
    }

    fn add_marketplace(&self, source: &CatalogSource) -> Result<()> {
        self.command(
            "marketplace add",
            &["plugin", "marketplace", "add", source.arg(), "--json"],
            false,
        )?;
        Ok(())
    }

    fn catalog_ids(&self, name: &str) -> Result<Vec<String>> {
        let listing = self.catalog_listing(name)?;
        Ok(codex_rows(&listing, "installed")?
            .iter()
            .chain(codex_rows(&listing, "available")?)
            .filter_map(|row| {
                let id = row["pluginId"].as_str()?;
                (split_id(id).ok()?.1 == name).then(|| id.to_owned())
            })
            .collect())
    }

    fn catalog_listing(&self, name: &str) -> Result<Value> {
        self.command(
            "plugin list",
            &[
                "plugin",
                "list",
                "--marketplace",
                name,
                "--available",
                "--json",
            ],
            true,
        )
    }

    fn catalog_package(&self, id: &str) -> Result<PathBuf> {
        let (_, market) = split_id(id)?;
        let listing = self.catalog_listing(market)?;
        let mut matching = codex_rows(&listing, "available")?
            .iter()
            .filter(|row| row["pluginId"] == id);
        if let Some(row) = matching.next()
            && matching.next().is_none()
            && row["source"]["source"] == "local"
            && let Some(path) = row["source"]["path"].as_str().map(PathBuf::from)
            && path.is_absolute()
            && path.is_dir()
        {
            return Ok(path);
        }
        Err(Error::new(
            "duplicate_skills",
            "Codex did not report a local package to check for duplicate skills. Retry with --allow-duplicate-skills to install without this check.",
        ))
    }

    fn installed_row(&self, id: &str) -> Result<Option<Value>> {
        let (_, market) = split_id(id)?;
        let listing = self.command(
            "plugin list",
            &["plugin", "list", "--marketplace", market, "--json"],
            true,
        )?;
        let mut matching = codex_rows(&listing, "installed")?
            .iter()
            .filter(|row| row["pluginId"] == id);
        let row = matching.next();
        if matching.next().is_some() || row.is_some_and(|row| row["installed"] == false) {
            return Err(Error::new(
                "native_plugin",
                "Codex did not report a unique installed plugin",
            ));
        }
        Ok(row.cloned())
    }

    fn current(&self, id: &str) -> Result<Option<String>> {
        Ok(self.observe(id, None)?.map(|snapshot| snapshot.revision))
    }

    fn observe(&self, id: &str, expected: Option<&str>) -> Result<Option<CodexRevision>> {
        let (plugin, market) = split_id(id)?;
        let Some(row) = self.installed_row(id)? else {
            return Ok(None);
        };
        let verifiable = || {
            Error::new(
                "native_plugin",
                "Codex did not report a verifiable installed plugin version",
            )
        };
        let version = row["version"]
            .as_str()
            .filter(|v| valid_version(v))
            .ok_or_else(verifiable)?;
        let cache = self.cache(plugin, market, version)?;
        let revision = package_revision(version, &cache, PackageFingerprint::Codex)?;
        let matches_expected = if let Some(expected) = expected {
            expected == revision || matches_legacy_codex_revision(expected, version, &cache)?
        } else {
            false
        };
        Ok(Some(CodexRevision {
            revision,
            matches_expected,
        }))
    }

    fn require_revision(&self, id: &str, expected: &str) -> Result<String> {
        self.observe(id, Some(expected))?
            .filter(|active| active.matches_expected)
            .map(|active| active.revision)
            .ok_or_else(installed_revision_conflict)
    }

    fn existing_install(&self, id: &str, expected: Option<&str>) -> Result<Option<String>> {
        let active = self.observe(id, expected)?;
        if expected.is_some()
            && active
                .as_ref()
                .is_some_and(|active| !active.matches_expected)
        {
            return Err(installed_revision_conflict());
        }
        Ok(active.map(|active| active.revision))
    }

    fn confirm_skill_overlap(
        &self,
        selected: Option<&SelectedCodexPackage>,
        id: &str,
        confirm: Option<impl FnOnce(&[PathBuf]) -> Result<()>>,
    ) -> Result<()> {
        let Some(confirm) = confirm else {
            return Ok(());
        };
        let mut standalone = skill_paths(&self.home.path.join("skills"));
        if let Ok(home) = platform::home() {
            standalone.extend(skill_paths(&home.join(".agents/skills")));
        }
        if standalone.is_empty() {
            return Ok(());
        }
        let package = if let Some(selected) = selected {
            Path::new(selected.source.arg()).join("package")
        } else {
            self.catalog_package(id)?
        };
        let packaged = packaged_skill_paths(&package);
        let mut overlaps = standalone
            .into_iter()
            .filter_map(|(name, path)| {
                packaged
                    .iter()
                    .any(|(bundled, _)| bundled == &name)
                    .then_some(path)
            })
            .collect::<Vec<_>>();
        overlaps.sort_unstable();
        overlaps.dedup();
        confirm(&overlaps)
    }

    fn cache(&self, plugin: &str, market: &str, version: &str) -> Result<Directory> {
        self.home
            .child("plugins", false)?
            .child("cache", false)?
            .child(market, false)?
            .child(plugin, false)?
            .child(version, false)
    }

    fn install(&self, id: &str, owned: bool) -> Result<NativeInstall> {
        self.install_with_override(id, owned, None)
    }

    fn install_with_override(
        &self,
        id: &str,
        owned: bool,
        override_value: Option<&str>,
    ) -> Result<NativeInstall> {
        let receipt = self.command_with_override(
            "plugin add",
            &["plugin", "add", id, "--json"],
            false,
            override_value,
        )?;
        let verified = self.require_current(id)?;
        let version = receipt["version"].as_str().filter(|v| valid_version(v));
        if receipt["pluginId"] != id || version != reported_version(&verified) {
            return Err(Error::new(
                "native_plugin",
                "Codex's install receipt did not match the installed plugin",
            ));
        }
        Ok(NativeInstall {
            id: id.into(),
            revision: verified,
            owned,
            provenance: None,
        })
    }

    fn require_current(&self, id: &str) -> Result<String> {
        self.current(id)?.ok_or_else(|| {
            Error::new(
                "not_found",
                "The plugin was not found in the selected Codex home",
            )
        })
    }
}

fn skill_paths(root: &Path) -> Vec<(String, PathBuf)> {
    let mut paths = Vec::new();
    let mut pending = vec![(root.to_path_buf(), 0)];
    let mut visited = std::collections::HashSet::new();
    while let Some((directory, depth)) = pending.pop() {
        let Ok(canonical) = fs::canonicalize(&directory) else {
            continue;
        };
        if !visited.insert(canonical) {
            continue;
        }
        let path = directory.join("SKILL.md");
        if let Some(name) = skill_name(&path) {
            paths.push((name, path));
            continue;
        }
        if depth == 64 {
            continue;
        }
        for item in fs::read_dir(directory).into_iter().flatten().flatten() {
            if !item.file_name().to_string_lossy().starts_with('.') && item.path().is_dir() {
                pending.push((item.path(), depth + 1));
            }
        }
    }
    paths
}

fn read_skill_metadata(path: &Path, limit: u64) -> Option<Vec<u8>> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn skill_name(path: &Path) -> Option<String> {
    let bytes = read_skill_metadata(path, 64 * 1024)?;
    let mut lines = bytes.split(|byte| *byte == b'\n');
    if std::str::from_utf8(lines.next()?).ok()?.trim() != "---" {
        return None;
    }
    let mut header = String::new();
    for line in lines {
        let line = std::str::from_utf8(line).ok()?;
        if line.trim() == "---" {
            #[derive(serde::Deserialize)]
            struct SkillHeader {
                name: String,
            }
            let fields: SkillHeader = serde_yaml::from_str(&header).ok()?;
            let name = fields.name.trim();
            return (!name.is_empty()).then(|| name.to_owned());
        }
        header.push_str(line);
        header.push('\n');
    }
    None
}

fn packaged_skill_paths(package: &Path) -> Vec<(String, PathBuf)> {
    let legacy = package.join(".codex-plugin/plugin.json");
    let portable = package.join("plugin.json");
    let manifest = |path| {
        let bytes = read_skill_metadata(path, 1024 * 1024)?;
        serde_json::from_slice::<Value>(&bytes).ok()
    };
    let settings = manifest(&portable)
        .and_then(|manifest| manifest.pointer("/extensions/com.openai").cloned())
        .or_else(|| manifest(&legacy));
    let roots = match settings
        .as_ref()
        .and_then(|settings| settings.get("skills"))
    {
        Some(Value::String(path)) => vec![path.as_str()],
        Some(Value::Array(paths)) => paths.iter().filter_map(Value::as_str).collect(),
        _ => vec!["skills"],
    };
    roots
        .into_iter()
        .map(Path::new)
        .filter(|path| {
            path.components().all(|part| {
                matches!(
                    part,
                    std::path::Component::CurDir | std::path::Component::Normal(_)
                )
            })
        })
        .flat_map(|path| skill_paths(&package.join(path)))
        .collect()
}

fn codex_rows<'a>(listing: &'a Value, kind: &str) -> Result<&'a [Value]> {
    listing[kind].as_array().map(Vec::as_slice).ok_or_else(|| {
        Error::new(
            "native_plugin",
            "Codex's plugin listing did not contain the expected rows",
        )
    })
}

fn codex_added_market(codex: &Codex, source: &CatalogSource) -> Result<String> {
    codex.add_marketplace(source)?;
    let markets = codex.marketplaces()?;
    match_market(&markets, source)?
        .map(|market| market.name.clone())
        .ok_or_else(|| {
            Error::new(
                "native_plugin",
                "Codex did not register the requested marketplace",
            )
        })
}

fn codex_preview_catalog(source: &CatalogSource) -> Result<String> {
    let temporary = scratch()?;
    let candidate = Codex::scratch(&temporary)?;
    let name = codex_added_market(&candidate, source)?;
    unique_plugin(candidate.catalog_ids(&name)?)
}

pub(crate) fn codex_preview(source: &str) -> Result<String> {
    match source_for("codex", source)? {
        Source::Id(id) => Ok(id.to_owned()),
        Source::Catalog(source) => codex_preview_catalog(&source),
    }
}

fn require_catalog_id(codex: &Codex, id: &str) -> Result<()> {
    let (_, name) = split_id(id)?;
    require_id(id, &unique_plugin(codex.catalog_ids(name)?)?)
}

/// A private, per-install copy of the exact package Codex materialized during
/// the candidate check. A command-scoped marketplace override makes the real
/// provider install this tree while retaining its configured catalog for later
/// checks and updates.
struct SelectedCodexPackage {
    _temporary: Scratch,
    source: CatalogSource,
    override_value: String,
    revision: String,
    checkout: Option<platform::FileIdentity>,
}

impl SelectedCodexPackage {
    fn stage(catalog: &CatalogSource, id: &str, expected: &str) -> Result<Self> {
        let (plugin, market) = split_id(id)?;
        if market.contains('.') {
            return Err(Error::new(
                "unsupported",
                "Codex cannot override this marketplace name to restage the selected revision",
            ));
        }
        let temporary = scratch()?;
        let candidate = Codex::scratch(&temporary)?;
        require_id(market, &codex_added_market(&candidate, catalog)?)?;
        let installed = candidate.install(id, false)?;
        let version = reported_version(&installed.revision).expect("verified revision has version");
        let cache = candidate.cache(plugin, market, version)?;
        if installed.revision != expected
            && !matches_legacy_codex_revision(expected, version, &cache)?
        {
            require_candidate(expected, &installed.revision, false)?;
        }
        let row = candidate
            .installed_row(id)?
            .ok_or_else(|| Error::new("native_plugin", "Codex did not report the staged plugin"))?;

        let staged = candidate.home.create_dir(".roost-selected")?;
        let manifest = staged.create_dir(".agents")?.create_dir("plugins")?;
        let policy = serde_json::json!({
            "installation": row["installPolicy"].as_str().unwrap_or("AVAILABLE"),
            "authentication": row["authPolicy"].as_str().unwrap_or("ON_INSTALL"),
        });
        let bytes = serde_json::to_vec(&serde_json::json!({
            "name": market,
            "plugins": [{ "name": plugin, "source": "./package", "policy": policy }],
        }))
        .expect("serializable marketplace");
        manifest.write_new("marketplace.json", &bytes, 0o600)?;

        let package = staged.path.join("package");
        cache.verify_namespace()?;
        fs::rename(&cache.path, &package)
            .map_err(|e| Error::io("stage the verified Codex package", &cache.path, e))?;
        let package = staged.child("package", false)?;
        // Ignore provider Git metadata in revision comparisons, and keep it
        // out of the materialized package when installing from this snapshot.
        if package.entry(".git")?.is_some_and(|entry| entry.is_dir) {
            fs::remove_dir_all(package.path.join(".git"))
                .map_err(|e| Error::io("remove staged Git metadata", &package.path, e))?;
        }
        if package
            .entry(CODEX_MARKET_RECEIPT)?
            .is_some_and(|entry| entry.is_file)
        {
            package.remove(CODEX_MARKET_RECEIPT, false)?;
        }
        let actual = package_revision(version, &package, PackageFingerprint::StagedCodex)?;
        require_candidate(&installed.revision, &actual, false)?;
        let source = staged
            .path
            .to_str()
            .ok_or_else(|| Error::new("unsafe_path", "The Codex scratch path must be Unicode"))?;
        let quoted = serde_json::to_string(source).expect("serializable path");
        let override_value =
            format!(r#"marketplaces.{market}={{source_type="local",source={quoted}}}"#,);
        let selected = Self {
            _temporary: temporary,
            source: CatalogSource::Local(staged.path),
            override_value,
            revision: installed.revision,
            checkout: None,
        };
        // Confirm the installed Codex supports the override before touching the
        // real marketplace. Never fall back to an unpinned real plugin add.
        selected.verify_override(&candidate, id)?;
        let reproduced =
            candidate.install_with_override(id, false, Some(&selected.override_value))?;
        require_candidate(&selected.revision, &reproduced.revision, false)?;
        Ok(selected)
    }

    fn verify_override(&self, codex: &Codex, id: &str) -> Result<()> {
        let markets = codex.marketplaces_with_override(Some(&self.override_value))?;
        market_for_id(&markets, Source::Catalog(self.source.clone()), id)?;
        Ok(())
    }

    fn install(&self, codex: &Codex, id: &str) -> Result<NativeInstall> {
        self.verify_override(codex, id)?;
        let installed = codex.install_with_override(id, true, Some(&self.override_value))?;
        require_candidate(&self.revision, &installed.revision, true)?;
        Ok(installed)
    }
}

pub(crate) fn codex_install(
    home: &Path,
    generation: &str,
    source: &str,
    expected_id: &str,
    selected_revision: Option<&str>,
    verify_mode: impl FnOnce(Result<Option<&str>>) -> Result<()>,
    confirm_duplicates: Option<impl FnOnce(&[PathBuf]) -> Result<()>>,
) -> Result<NativeInstall> {
    let source = source_for("codex", source)?;
    let (_, name) = split_id(expected_id)?;
    if let Source::Id(id) = source {
        require_id(expected_id, id)?;
    }
    let codex = Codex::open(home, generation)?;
    if let Source::Id(id) = source {
        let current = codex.existing_install(id, selected_revision)?;
        let markets = codex.marketplaces();
        let provenance = verify_provenance(
            markets
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|markets| marketplace_provenance(markets, id)),
            verify_mode,
        )?;
        if let Some(revision) = current {
            return Ok(NativeInstall {
                id: id.into(),
                revision,
                owned: false,
                provenance,
            });
        }
        let catalog = markets
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|markets| market_for_id(markets, Source::Id(id), id))
            .map(|market| market.and_then(|market| market.source.as_ref()));
        let selected = selected_revision.map(|expected| {
            let catalog = catalog.as_ref().map_err(Clone::clone)?.ok_or_else(|| {
                    Error::new(
                        "unsupported",
                        "Codex cannot verify the selected revision without a known marketplace source",
                    )
            })?;
            SelectedCodexPackage::stage(catalog, id, expected)
        }).transpose()?;
        codex.confirm_skill_overlap(selected.as_ref(), id, confirm_duplicates)?;
        let mut installed = if let Some(selected) = selected {
            selected.install(&codex, id)?
        } else {
            codex.install(id, true)?
        };
        installed.provenance = provenance;
        return Ok(installed);
    }

    let Source::Catalog(source) = source else {
        unreachable!()
    };
    verify_mode(Ok(Some(source.arg())))?;
    let markets = codex.marketplaces()?;
    let configured = match_market(&markets, &source)?;
    let adopt_install = |revision| NativeInstall {
        id: expected_id.into(),
        revision,
        owned: false,
        provenance: Some(source.arg().to_owned()),
    };
    if let Some(market) = configured {
        require_id(name, &market.name)?;
        if selected_revision.is_none() {
            require_catalog_id(&codex, expected_id)?;
        }
        if let Some(revision) = codex.existing_install(expected_id, selected_revision)? {
            return Ok(adopt_install(revision));
        }
    } else if markets.iter().any(|market| market.name == name) {
        return Err(Error::new(
            "collision",
            "A different Codex marketplace already uses that name",
        ));
    }
    let checkout_parent = if source.is_git()
        && let Some(temp) = optional_child(&codex.home, ".tmp")?
    {
        optional_child(&temp, "marketplaces")?
    } else {
        None
    };
    let checkout = if let Some(parent) = &checkout_parent {
        CodexMarketplaceCheckout::find(parent, name, &source)?
    } else {
        None
    };
    let selected = selected_revision
        .map(|expected| {
            SelectedCodexPackage::stage(&source, expected_id, expected).or_else(|error| {
                if matches!(error.code, "conflict" | "not_found" | "native_plugin")
                    && let Some(parent) = &checkout_parent
                {
                    return stage_cached_codex_package(
                        parent,
                        checkout.as_ref(),
                        &source,
                        expected_id,
                        expected,
                    )?
                    .ok_or(error);
                }
                Err(error)
            })
        })
        .transpose()?;
    if configured.is_none() {
        if selected.is_none() {
            require_id(expected_id, &codex_preview_catalog(&source)?)?;
        }
        let added = match (&checkout_parent, checkout) {
            (Some(parent), Some(checkout)) => checkout.register(parent, &codex, name, &source)?,
            _ => codex_added_market(&codex, &source)?,
        };
        require_id(name, &added)?;
        if selected.is_none() {
            require_catalog_id(&codex, expected_id)?;
        }
    }
    let mut restored = false;
    if let Some(identity) = selected
        .as_ref()
        .and_then(|package| package.checkout.as_ref())
        && let Some(parent) = &checkout_parent
    {
        let active = CodexMarketplaceCheckout::find(parent, name, &source)?;
        if !codex.catalog_ids(name)?.iter().any(|id| id == expected_id) {
            let active = active.ok_or_else(checkout_changed)?.directory.identity()?;
            codex.verify_home()?;
            require_id(
                name,
                &match_market(&codex.marketplaces()?, &source)?
                    .ok_or_else(checkout_changed)?
                    .name,
            )?;
            restore_marketplace_checkout(parent, name, &source, &active, identity)?;
            restored = true;
        }
    }
    if configured.is_none() || restored {
        // Restoring a registration can make an existing plugin visible again.
        if let Some(revision) = codex.existing_install(expected_id, selected_revision)? {
            return Ok(adopt_install(revision));
        }
    }
    codex.confirm_skill_overlap(selected.as_ref(), expected_id, confirm_duplicates)?;
    let mut installed = match selected {
        Some(selected) => selected.install(&codex, expected_id)?,
        None => codex.install(expected_id, true)?,
    };
    installed.provenance = Some(source.arg().to_owned());
    Ok(installed)
}

fn marketplace_backups(parent: &Directory, name: &str) -> Result<Vec<String>> {
    let prefix = marketplace_backup_prefix(name);
    parent.matching_entries(|entry| {
        Ok(entry.is_some_and(|entry| {
            entry
                .strip_prefix(&prefix)
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        }))
    })
}

fn checkout_changed() -> Error {
    Error::new(
        "ownership",
        "The selected Codex marketplace checkout changed",
    )
}

fn restore_marketplace_checkout(
    parent: &Directory,
    name: &str,
    source: &CatalogSource,
    expected_active: &platform::FileIdentity,
    selected: &platform::FileIdentity,
) -> Result<()> {
    let current = CodexMarketplaceCheckout::find(parent, name, source)?
        .ok_or_else(checkout_changed)?
        .directory
        .identity()?;
    if &current != expected_active {
        return Err(checkout_changed());
    }
    if &current == selected {
        return Ok(());
    }
    let mut prior = None;
    for backup in marketplace_backups(parent, name)? {
        if parent
            .entry(&backup)?
            .is_some_and(|entry| entry.is_dir && entry.identity == *selected)
        {
            prior = Some(backup);
            break;
        }
    }
    let prior = prior.ok_or_else(checkout_changed)?;
    parent.exchange_entries(name, &current, &prior, selected)
}

fn stage_cached_codex_package(
    parent: &Directory,
    checkout: Option<&CodexMarketplaceCheckout>,
    source: &CatalogSource,
    id: &str,
    expected: &str,
) -> Result<Option<SelectedCodexPackage>> {
    let try_stage = |checkout: &CodexMarketplaceCheckout| match checkout.stage(id, expected) {
        Ok(package) => Ok(Some(package)),
        Err(error) if matches!(error.code, "conflict" | "not_found" | "native_plugin") => Ok(None),
        Err(error) => Err(error),
    };
    if let Some(checkout) = checkout
        && let Some(package) = try_stage(checkout)?
    {
        return Ok(Some(package));
    }
    let (_, name) = split_id(id)?;
    for backup in marketplace_backups(parent, name)? {
        if let Some(checkout) = CodexMarketplaceCheckout::find(parent, &backup, source)?
            && let Some(package) = try_stage(&checkout)?
        {
            return Ok(Some(package));
        }
    }
    Ok(None)
}

pub(crate) fn codex_provenance(home: &Path, generation: &str, id: &str) -> Result<Option<String>> {
    let codex = Codex::open(home, generation)?;
    marketplace_provenance(&codex.marketplaces()?, id)
}

pub(crate) fn codex_install_missing(
    home: &Path,
    generation: &str,
    source: &CatalogSource,
    id: &str,
    expected: Option<&str>,
) -> Result<bool> {
    let codex = Codex::open(home, generation)?;
    let marketplaces = codex.marketplaces()?;
    let Some(marketplace) = match_market(&marketplaces, source)? else {
        return Ok(true);
    };
    require_id(split_id(id)?.1, &marketplace.name)?;
    if expected.is_some() {
        Ok(codex.existing_install(id, expected)?.is_none())
    } else {
        Ok(codex.installed_row(id)?.is_none())
    }
}

pub(crate) fn codex_current(
    home: &Path,
    generation: &str,
    id: &str,
    expected: Option<&str>,
) -> Result<Option<CodexRevision>> {
    split_id(id)?;
    Codex::open(home, generation)?.observe(id, expected)
}

pub(crate) fn codex_check(
    home: &Path,
    generation: &str,
    source: &str,
    id: &str,
) -> Result<Option<String>> {
    let source = source_for("codex", source)?;
    let (current, catalog) = {
        let codex = Codex::open(home, generation)?;
        let current = codex.require_current(id)?;
        let markets = codex.marketplaces()?;
        let catalog = market_for_id(&markets, source, id)?
            .and_then(|m| m.source.clone())
            .ok_or_else(|| {
                Error::new(
                    "unsupported",
                    "Codex cannot reliably check updates for this marketplace",
                )
            })?;
        (current, catalog)
    };
    Ok(changed_revision(
        &current,
        codex_candidate(catalog, id, None)?.revision,
    ))
}

fn codex_candidate(
    catalog: CatalogSource,
    id: &str,
    expected: Option<&str>,
) -> Result<CodexRevision> {
    let temporary = scratch()?;
    let candidate = Codex::scratch(&temporary)?;
    candidate.add_marketplace(&catalog)?;
    market_for_id(&candidate.marketplaces()?, Source::Catalog(catalog), id)?;
    let installed = candidate.install(id, false)?;
    let (plugin, market) = split_id(id)?;
    let version = reported_version(&installed.revision).expect("verified revision has version");
    let matches_expected = if let Some(expected) = expected {
        expected == installed.revision
            || matches_legacy_codex_revision(
                expected,
                version,
                &candidate.cache(plugin, market, version)?,
            )?
    } else {
        false
    };
    Ok(CodexRevision {
        revision: installed.revision,
        matches_expected,
    })
}

pub(crate) fn codex_update(
    home: &Path,
    generation: &str,
    source: &str,
    id: &str,
    expected_revision: &str,
    expected_candidate: Option<&str>,
) -> Result<NativeInstall> {
    let source = source_for("codex", source)?;
    let codex = Codex::open(home, generation)?;
    let current = codex.require_revision(id, expected_revision)?;
    let markets = codex.marketplaces()?;
    let catalog = market_for_id(&markets, source, id)?.and_then(|m| m.source.as_ref());
    let installed_revision = |revision| NativeInstall {
        id: id.to_owned(),
        revision,
        owned: false,
        provenance: catalog.map(|source| source.arg().to_owned()),
    };
    let candidate = if let Some(expected) = expected_candidate {
        let catalog = catalog.cloned().ok_or_else(|| {
            Error::new(
                "unsupported",
                "Codex cannot verify a candidate for this marketplace",
            )
        })?;
        let candidate = codex_candidate(catalog, id, Some(expected))?;
        if !candidate.matches_expected {
            require_candidate(expected, &candidate.revision, false)?;
        }
        codex.require_revision(id, &current)?;
        Some(candidate.revision)
    } else {
        None
    };
    if candidate.as_deref() == Some(current.as_str()) {
        return Ok(installed_revision(current));
    }
    if catalog.is_some_and(CatalogSource::is_git) {
        let (_, market) = split_id(id)?;
        let upgraded = codex.command(
            "marketplace upgrade",
            &["plugin", "marketplace", "upgrade", market, "--json"],
            false,
        )?;
        if !upgraded["errors"].as_array().is_some_and(Vec::is_empty)
            || !upgraded["selectedMarketplaces"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|m| m == market))
        {
            return Err(Error::new(
                "native_plugin",
                "Codex did not upgrade the selected Git marketplace",
            ));
        }
        let refreshed = codex.require_current(id)?;
        if refreshed != current {
            // Codex can refresh active plugins as part of a marketplace
            // upgrade. Accept only the exact package selected by the check.
            if candidate.as_deref() != Some(refreshed.as_str()) {
                return Err(installed_revision_conflict());
            }
            return Ok(installed_revision(refreshed));
        }
    }
    // Ownership is decided on initial installation. Updating can also be
    // authorized for an artifact that Roost did not originally install.
    let mut installed = codex.install(id, false)?;
    installed.provenance = catalog.map(|source| source.arg().to_owned());
    if let Some(expected) = candidate {
        require_candidate(&expected, &installed.revision, true)?;
    }
    Ok(installed)
}

pub(crate) fn codex_remove(
    home: &Path,
    generation: &str,
    id: &str,
    expected_revision: &str,
) -> Result<()> {
    split_id(id)?;
    let codex = Codex::open(home, generation)?;
    let Some(active) = codex.observe(id, Some(expected_revision))? else {
        return Ok(());
    };
    if !active.matches_expected {
        return Err(installed_revision_conflict());
    }
    codex.command("plugin remove", &["plugin", "remove", id, "--json"], false)?;
    if codex.current(id)?.is_some() {
        return Err(Error::new(
            "native_plugin",
            "Codex still reports the plugin as installed after removal",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_a_marketplace_preserves_a_foreign_checkout() {
        let temporary = scratch().unwrap();
        let parent = Directory::open(&temporary.0, false).unwrap();
        let foreign = parent.create_dir("catalog").unwrap();
        foreign
            .write_new(
                CODEX_MARKET_RECEIPT,
                br#"{"source_type":"git","source":"other/catalog"}"#,
                0o600,
            )
            .unwrap();
        let backup = parent
            .create_dir(&format!(".roost-backup-catalog.{}", "a".repeat(32)))
            .unwrap();
        let source = CatalogSource::remote("owner/catalog").unwrap();
        let error = restore_marketplace_checkout(
            &parent,
            "catalog",
            &source,
            &foreign.identity().unwrap(),
            &backup.identity().unwrap(),
        )
        .unwrap_err();
        assert_eq!(error.code, "ownership");
        foreign.verify_namespace().unwrap();
        backup.verify_namespace().unwrap();
    }

    #[test]
    fn qualified_previews_need_no_provider_setup() {
        assert_eq!(
            claude_preview("claude:plug@catalog").unwrap(),
            "plug@catalog"
        );
        assert_eq!(codex_preview("codex:plug@catalog").unwrap(), "plug@catalog");
        assert!(codex_preview("codex:plug@..").is_err());

        let temporary = scratch().unwrap();
        let root = temporary.0.join("roost");
        let error = claude_install(&root, "plug@catalog", "other@catalog", |_| Ok(())).unwrap_err();
        assert_eq!(error.code, "conflict");
        assert!(!root.exists());
        let home = root.join("codex/work");
        let error = codex_install(
            &home,
            "invalid",
            "plug@catalog",
            "other@catalog",
            None,
            |_| Ok(()),
            None::<fn(&[PathBuf]) -> Result<()>>,
        )
        .unwrap_err();
        assert_eq!(error.code, "conflict");
        assert!(!home.exists());
    }

    #[test]
    fn codex_session_rechecks_the_generation_it_locked() {
        let temporary = scratch().unwrap();
        let root = temporary.0.join("roost");
        let store = Store::open(&root, true, crate::store::OpenMode::Mutate).unwrap();
        let home = store.add_codex_home("work").unwrap();
        let generation = store.codex_profile("work").unwrap().id;
        drop(store);

        assert!(Codex::open(&home, "codex:work:old").is_err());
        assert!(!home.join(CODEX_LOCK).exists());
        let codex = Codex::open(&home, &generation).unwrap();
        codex.verify_home().unwrap();

        fs::write(
            home.join(".roost-codex-generation"),
            platform::random_id().unwrap(),
        )
        .unwrap();
        let error = codex.verify_home().unwrap_err();
        assert_eq!(error.code, "ownership");
    }

    #[test]
    fn native_sources_separate_ids_from_catalogs() {
        assert!(matches!(
            source_for("claude", "claude:plug@catalog").unwrap(),
            Source::Id("plug@catalog")
        ));
        assert!(matches!(
            source_for("codex", "mattpocock/skills").unwrap(),
            Source::Catalog(CatalogSource::Github(repo)) if repo == "mattpocock/skills"
        ));
        assert_eq!(
            CatalogSource::remote("https://github.com/MattPocock/skills.git"),
            CatalogSource::remote("mattpocock/skills"),
        );
        for source in [
            "-option@catalog",
            "plugin@..",
            "../repo",
            "owner/repo@branch",
            "git@github.com:owner/repo.git",
            "https://user:secret@example.com/owner/repo",
            "https://example.com/owner/repo?token=secret",
            "https://example.com/owner/%2e%2e",
        ] {
            assert!(source_for("codex", source).is_err(), "{source}");
        }
    }

    #[test]
    fn revisions_match_equal_caches_and_detect_content_drift() {
        let first = scratch().unwrap();
        let second = scratch().unwrap();
        let first = Directory::open(&first.0, false).unwrap();
        let second = Directory::open(&second.0, false).unwrap();
        for directory in [&first, &second] {
            directory.write_new("file", b"abc", 0o600).unwrap();
            std::os::unix::fs::symlink("file", directory.path.join("link")).unwrap();
        }
        let git = second.create_dir(".git").unwrap();
        git.write_new("index", b"provider metadata", 0o600).unwrap();
        let original = revision("1.0.0", &first).unwrap();
        let copied = revision("1.0.0", &second).unwrap();
        assert_eq!(original, copied);
        fs::write(second.path.join("file"), b"abd").unwrap();
        let edited = revision("1.0.0", &second).unwrap();
        assert_ne!(original, edited);
        assert!(require_revision(Some(&edited), &original).is_err());
        assert!(package_revision("1.0.0", &first, PackageFingerprint::StagedCodex).is_err());
    }

    #[test]
    fn marketplace_source_cannot_remap_an_installed_id() {
        let markets = vec![Marketplace {
            name: "market".into(),
            source: CatalogSource::remote("owner/catalog"),
            location: None,
        }];
        assert!(market_for_id(&markets, Source::Id("plug@market"), "plug@market").is_ok());
        assert_eq!(
            marketplace_provenance(&markets, "plug@market")
                .unwrap()
                .as_deref(),
            Some("owner/catalog"),
        );
        assert!(
            market_for_id(
                &markets,
                source_for("codex", "another/catalog").unwrap(),
                "plug@market"
            )
            .is_err()
        );
        assert!(market_for_id(&markets, Source::Id("other@market"), "plug@market").is_err());
    }
}
