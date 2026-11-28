use clap::{ArgGroup, Args, CommandFactory, Parser, Subcommand, ValueEnum, error::ErrorKind};
use clap_complete::engine::ArgValueCompleter;
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};

const RECIPES: &str = "First login:\n  roost add work\n  roost run work auth login\n  roost status work\n\nConcurrent sessions (separate terminals):\n  roost run work --name client-a\n  roost run work --name client-b\n  roost run work --resume client-a\n  roost run work --continue\n  roost run work --resume client-a --fork-session\n\nProfiles select configuration contexts, not proven account identities.\nDefault aliases pass through the caller environment.\nClear an owned manager token before relying on native browser login:\n  roost token work --clear\n\nClaude subcommands run with this project's selected profile (picker if none):\n  roost agents, attach, auth, auto-mode, import, kill, logs, mcp,\n  respawn, setup-token, stop, ultrareview\n  roost run NAME <subcommand> uses NAME instead\n  roost mcp works with Codex profiles too.\n";

#[derive(Parser)]
#[command(name="roost", about="Manage Claude and Codex profiles", disable_version_flag=true, disable_help_subcommand=true, after_help=RECIPES)]
struct Cli {
    #[arg(short = 'v', long)]
    version: bool,
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand, Debug)]
pub enum Action {
    /// Create an owned profile or a pass-through default alias
    Add {
        name: String,
        #[arg(long, conflicts_with = "copy_default")]
        link_default: bool,
        #[arg(long)]
        copy_default: bool,
        #[arg(long, requires = "copy_default")]
        source: Option<PathBuf>,
        #[arg(long, requires = "copy_default")]
        yes: bool,
        /// Do not subscribe the new profile to default sets
        #[arg(long, conflicts_with = "link_default")]
        no_sets: bool,
    },
    /// Register an upstream profile at its unchanged real directory
    Register {
        name: String,
        #[arg(long)]
        path: PathBuf,
    },
    /// Restore retained owned data or refresh verified launchers
    Reuse { name: String },
    /// List registration metadata; token presence is not login validity
    #[command(alias = "ls")]
    List {
        #[arg(long)]
        retained: bool,
        /// Add bounded status probes (login, auth method, Claude directory)
        #[arg(long)]
        full: bool,
        #[arg(long)]
        json: bool,
    },
    /// Print the selected absolute configuration directory
    #[command(alias = "path")]
    Where { name: String },
    /// Launch a Claude or Codex profile; use codex:NAME to select Codex explicitly
    Run {
        #[arg(long)]
        allow_auth_env: bool,
        #[arg(add = ArgValueCompleter::new(crate::completion::profile_names))]
        name: String,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        arguments: Vec<OsString>,
    },
    /// Ask native Claude for supported login status
    Status {
        #[arg(long)]
        allow_auth_env: bool,
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Set a manager token using hidden input, explicit stdin, or clear it
    Token {
        name: String,
        #[arg(long, conflicts_with = "clear")]
        stdin: bool,
        #[arg(long)]
        clear: bool,
    },
    /// Remove owned launchers/registration; retain data unless explicitly purged
    #[command(alias = "rm")]
    Remove {
        name: String,
        #[arg(long)]
        purge: bool,
        /// Skip the confirmation (purge, or deleting an upstream profile's Desktop folder)
        #[arg(long)]
        yes: bool,
    },
    /// Delegate to the existing shared Claude updater
    Update,
    /// Print PATH instructions; apply edits one user destination
    SetupPath {
        #[arg(long)]
        shell: Option<String>,
        #[arg(long)]
        apply: bool,
    },
    /// Print a shell script that enables Roost tab completion
    Completions {
        #[arg(value_enum)]
        shell: CompletionShell,
    },
    #[command(skip)]
    Complete { words: Vec<OsString> },
    /// Inspect installation/storage/launcher safety without repairing anything
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Manage shared sets of skills, instructions and plugins
    #[command(disable_help_subcommand = true)]
    Set {
        #[command(subcommand)]
        action: SetAction,
    },
    /// Show help for Roost or one manager command
    Help { command: Option<String> },
    /// Experimental, Linux and macOS: start Claude Desktop with this profile's own Desktop
    /// data folder (sign-in) and configuration; detached unless --foreground.
    /// Without NAME, choose the profile from a picker. --link NAME makes NAME's
    /// Desktop borrow the existing Claude Desktop data folder in place; --close NAME
    /// asks NAME's running Desktop to quit
    Desktop {
        /// Stay attached with Desktop's console output, for debugging
        #[arg(long, conflicts_with_all = ["link", "unlink"])]
        foreground: bool,
        /// Linux only: ask NAME's running Claude Desktop to quit (SIGTERM, waits up to 10 seconds)
        #[arg(long, requires = "name", conflicts_with_all = ["foreground", "link", "unlink", "replace", "yes"])]
        close: bool,
        /// Let NAME's Desktop use the existing Claude Desktop data folder in place
        #[arg(long, requires = "name", conflicts_with = "unlink")]
        link: bool,
        /// Stop NAME borrowing the existing Claude Desktop data folder
        #[arg(long, requires = "name", conflicts_with_all = ["replace", "yes"])]
        unlink: bool,
        /// With --link: delete NAME's own Roost Desktop folder (after confirmation)
        #[arg(long, requires = "link")]
        replace: bool,
        /// With --replace: skip the confirmation
        #[arg(long, requires = "replace")]
        yes: bool,
        name: Option<String>,
    },
    /// Install and manage plugins and portable skills
    #[command(disable_help_subcommand = true)]
    Plugin {
        #[command(subcommand)]
        action: PluginAction,
    },
    /// Register and list repositories for managed skill installs
    #[command(disable_help_subcommand = true)]
    Project {
        #[command(subcommand)]
        action: ProjectAction,
    },
    /// Manage named private Codex homes
    #[command(disable_help_subcommand = true)]
    Codex {
        #[command(subcommand)]
        action: CodexAction,
    },
    #[command(skip)]
    Version,
    #[command(skip)]
    Internal {
        root: PathBuf,
        root_id: String,
        registration_id: String,
        arguments: Vec<OsString>,
    },
    #[command(name = "__managed-plugin-check", hide = true)]
    ManagedPluginCheck { root: PathBuf, root_id: String },
    /// Select a profile for this project (NAME, or choose with a picker) and launch it; manager options precede NAME
    Switch {
        #[arg(long)]
        allow_auth_env: bool,
        /// Only record the selection
        #[arg(long)]
        no_launch: bool,
        /// Clear this project's selection
        #[arg(long)]
        forget: bool,
        #[arg(add = ArgValueCompleter::new(crate::completion::profile_names))]
        name: Option<String>,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        arguments: Vec<OsString>,
    },
    /// Bare `roost`: launch the profile selected for this project.
    #[command(skip)]
    Launch {
        shortcut: bool,
        allow_auth_env: bool,
        arguments: Vec<OsString>,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum CompletionShell {
    Bash,
    Zsh,
    Fish,
}

#[derive(Subcommand, Debug)]
pub enum CodexAction {
    /// Create a private Codex home with file-based credential storage
    Add { name: String },
    /// Print the absolute path of a Codex home for T3 Code or CODEX_HOME
    Home { name: String },
    /// Open Codex's native sign-in for this home
    Login { name: String },
}

/// `roost set ...` subcommands.
#[derive(Subcommand, Debug)]
pub enum SetAction {
    /// List sets, their items and subscribed profiles
    List {
        #[arg(long)]
        json: bool,
    },
    /// Create an empty set; an existing set is kept as it is (--default still marks it)
    Create {
        set: String,
        /// Subscribe profiles created later with roost add
        #[arg(long)]
        default: bool,
    },
    /// Delete a set and its subscriptions; links leave at the next launch
    Delete { set: String },
    /// Mark a set default for new profiles, or unmark it with --off
    Default {
        set: String,
        #[arg(long)]
        off: bool,
    },
    /// Add one item to a set
    Add {
        set: String,
        #[command(flatten)]
        item: Box<ItemArgs>,
    },
    /// Drop one item from a set
    Drop {
        set: String,
        #[command(flatten)]
        item: Box<ItemArgs>,
    },
    /// Subscribe a profile to sets
    Subscribe {
        name: String,
        #[arg(required = true)]
        sets: Vec<String>,
    },
    /// Unsubscribe a profile from sets
    Unsubscribe {
        name: String,
        #[arg(required = true)]
        sets: Vec<String>,
    },
}

/// `roost plugin ...` subcommands.
#[derive(Subcommand, Debug)]
pub enum PluginAction {
    /// List shared store plugins or managed installs and their target status
    List {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        managed: bool,
    },
    /// Share a Claude plugin through sets or install for selected targets
    ///
    /// Use PLUGIN[@MARKETPLACE] with --set SET to share a Claude plugin with
    /// profiles subscribed to that set. Use --no-set to install it into the
    /// shared store without adding it to any set.
    ///
    /// For direct installs, choose profiles and repositories. Roost loads
    /// Claude plugins on CLI launches that match those targets. Native Codex
    /// plugins require all repositories in the selected Codex profiles. Pass
    /// --all-repos or choose All repositories in the picker. Use --skills
    /// --skill NAME to install portable skills into selected Git checkouts.
    Install(InstallArgs),
    /// Check managed installs for updates without changing installed files
    Check {
        source: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Retry failed installs and apply rules to new eligible targets
    Sync {
        source: Option<String>,
        #[arg(long)]
        yes: bool,
        /// Allow Codex plugins alongside matching standalone skills
        #[arg(long)]
        allow_duplicate_skills: bool,
        #[arg(long)]
        json: bool,
    },
    /// Remove a managed install and its unreferenced, Roost-owned artifacts
    Uninstall {
        source: String,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Manage marketplaces known to the plugin store
    #[command(disable_help_subcommand = true)]
    Marketplace {
        #[command(subcommand)]
        action: MarketplaceAction,
    },
    /// Share a Claude plugin with profiles subscribed to a set
    ///
    /// Roost installs the plugin in its shared store. At launch, Claude profiles
    /// subscribed to the selected sets get the plugin. Use --no-set to install it
    /// into the store only.
    #[command(hide = true)]
    Add {
        #[arg(value_name = "PLUGIN[@MARKETPLACE]")]
        plugin: String,
        /// Add the plugin to this set (repeatable)
        #[arg(long = "set", value_name = "SET", conflicts_with = "no_set")]
        sets: Vec<String>,
        /// Install without adding the plugin to any set
        #[arg(long)]
        no_set: bool,
    },
    /// Update shared store plugins, or apply checked updates to managed installs
    Update {
        #[arg(value_name = "PLUGIN")]
        plugin: Option<String>,
        #[arg(long)]
        managed: bool,
        #[arg(long, requires = "managed")]
        yes: bool,
        #[arg(long, requires = "managed")]
        json: bool,
    },
    /// Turn the daily launch-time plugin update on or off
    AutoUpdate {
        #[arg(long, conflicts_with = "off", required_unless_present = "off")]
        on: bool,
        #[arg(long)]
        off: bool,
    },
    /// Remove a plugin from every set, then uninstall it from the store
    Remove {
        #[arg(value_name = "PLUGIN")]
        plugin: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum ProjectAction {
    /// Register a repository checkout for managed skills
    Add {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// List registered repository checkouts
    List {
        #[arg(long)]
        json: bool,
    },
}

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    clap::ValueEnum,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Agent {
    Claude,
    Codex,
}

#[derive(Args, Debug)]
#[command(group(ArgGroup::new("store_scope").args(["sets", "no_set"]).conflicts_with_all([
    "here", "repo", "all_repos", "profile", "all_profiles", "agent", "skills", "skill",
    "dry_run", "yes", "json", "allow_duplicate_skills",
])))]
pub struct InstallArgs {
    pub source: String,
    /// Share a Claude plugin with profiles subscribed to this set (repeatable)
    #[arg(long = "set", value_name = "SET")]
    pub sets: Vec<String>,
    /// Install a Claude plugin into the shared store only
    #[arg(long)]
    pub no_set: bool,
    /// Use the repository containing the current directory
    #[arg(long, conflicts_with_all = ["repo", "all_repos"])]
    pub here: bool,
    /// Select a Git repository checkout (repeatable)
    #[arg(long, conflicts_with = "all_repos")]
    pub repo: Vec<PathBuf>,
    /// Use all repositories, or all registered checkouts for portable skills
    #[arg(long)]
    pub all_repos: bool,
    /// Select a Claude or Codex profile (repeatable)
    #[arg(long, conflicts_with_all = ["all_profiles", "skills"])]
    pub profile: Vec<String>,
    /// Include all compatible profiles and profiles added later
    #[arg(long, conflicts_with = "skills")]
    pub all_profiles: bool,
    /// Select a coding agent (repeatable)
    #[arg(long)]
    pub agent: Vec<Agent>,
    /// Install portable skills into the checkout
    #[arg(long, requires = "skill")]
    pub skills: bool,
    /// Select a skill by name (repeatable), or '*' for every skill
    #[arg(long, requires = "skills")]
    pub skill: Vec<String>,
    /// Show the planned targets without writing files
    #[arg(long)]
    pub dry_run: bool,
    /// Apply the resolved targets without a terminal confirmation
    #[arg(long)]
    pub yes: bool,
    /// Allow Codex plugins alongside matching standalone skills
    #[arg(long, conflicts_with = "skills")]
    pub allow_duplicate_skills: bool,
    #[arg(long)]
    pub json: bool,
}

/// `roost plugin marketplace ...` subcommands.
#[derive(Subcommand, Debug)]
pub enum MarketplaceAction {
    /// Add a marketplace to the plugin store (passed to Claude unchanged)
    Add { source: String },
    /// Remove a marketplace from the plugin store (refused while a set uses its plugins)
    Remove { name: String },
}

/// Exactly one set item.
#[derive(Args, Debug)]
#[group(required = true, multiple = false)]
pub struct ItemArgs {
    /// A skill directory, linked under skills/ by its name
    #[arg(long, value_name = "DIR")]
    pub skill: Option<PathBuf>,
    /// A directory whose every child directory is a skill
    #[arg(long, value_name = "DIR")]
    pub skills_from: Option<PathBuf>,
    /// An instruction fragment (.md file), linked under rules/
    #[arg(long, value_name = "FILE")]
    pub instruction: Option<PathBuf>,
    /// A directory whose every child .md file is an instruction fragment
    #[arg(long, value_name = "DIR")]
    pub instructions_from: Option<PathBuf>,
    /// A subagent definition (.md file), linked under agents/
    #[arg(long, value_name = "FILE")]
    pub agent: Option<PathBuf>,
    /// A directory whose every child .md file is a subagent definition
    #[arg(long, value_name = "DIR")]
    pub agents_from: Option<PathBuf>,
    /// A custom command (.md file), linked under commands/
    #[arg(long, value_name = "FILE")]
    pub command: Option<PathBuf>,
    /// A directory whose every child .md file is a custom command
    #[arg(long, value_name = "DIR")]
    pub commands_from: Option<PathBuf>,
    /// An output style (.md file), linked under output-styles/
    #[arg(long, value_name = "FILE")]
    pub output_style: Option<PathBuf>,
    /// A directory whose every child .md file is an output style
    #[arg(long, value_name = "DIR")]
    pub output_styles_from: Option<PathBuf>,
    /// A settings fragment (.json with hooks, statusLine or outputStyle), merged
    /// into settings.json
    #[arg(long, value_name = "FILE")]
    pub setting: Option<PathBuf>,
    /// A directory whose every child .json file is a settings fragment
    #[arg(long, value_name = "DIR")]
    pub settings_from: Option<PathBuf>,
    /// A plugin installed in the plugin store
    #[arg(long, value_name = "PLUGIN@MARKETPLACE")]
    pub plugin: Option<String>,
}

impl Action {
    pub fn json(&self) -> bool {
        matches!(
            self,
            Self::List { json: true, .. }
                | Self::Status { json: true, .. }
                | Self::Doctor { json: true }
                | Self::Set {
                    action: SetAction::List { json: true }
                }
                | Self::Plugin {
                    action: PluginAction::List { json: true, .. }
                        | PluginAction::Install(InstallArgs { json: true, .. })
                        | PluginAction::Check { json: true, .. }
                        | PluginAction::Sync { json: true, .. }
                        | PluginAction::Update { json: true, .. }
                        | PluginAction::Uninstall { json: true, .. }
                }
                | Self::Project {
                    action: ProjectAction::Add { json: true, .. }
                        | ProjectAction::List { json: true }
                }
        )
    }
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Add { name, .. }
            | Self::Register { name, .. }
            | Self::Reuse { name }
            | Self::Where { name }
            | Self::Status { name, .. }
            | Self::Token { name, .. }
            | Self::Remove { name, .. }
            | Self::Desktop {
                name: Some(name), ..
            }
            | Self::Set {
                action: SetAction::Subscribe { name, .. } | SetAction::Unsubscribe { name, .. },
            }
            | Self::Codex {
                action:
                    CodexAction::Add { name } | CodexAction::Home { name } | CodexAction::Login { name },
            } => Some(name),
            Self::Run { name, .. }
            | Self::Switch {
                name: Some(name), ..
            } => Some(
                name.strip_prefix("codex:")
                    .or_else(|| name.strip_prefix("claude:"))
                    .unwrap_or(name),
            ),
            _ => None,
        }
    }
}

fn usage(message: impl Into<String>) -> clap::Error {
    Cli::command().error(ErrorKind::InvalidValue, message.into())
}

pub fn parse() -> std::result::Result<Action, clap::Error> {
    parse_from(std::env::args_os().collect())
}

fn parse_from(args: Vec<OsString>) -> std::result::Result<Action, clap::Error> {
    if args.get(1).is_some_and(|v| v == "__roost_complete") {
        return Ok(Action::Complete {
            words: args.into_iter().skip(2).collect(),
        });
    }
    if args.get(1).is_some_and(|v| v == "__roost_launch_v1") {
        if args.len() < 6 || args[5] != "--" {
            return Err(usage(
                "invalid internal launcher binding; refresh with roost reuse NAME",
            ));
        }
        let id = |index: usize| -> std::result::Result<String, clap::Error> {
            let v = args[index]
                .to_str()
                .ok_or_else(|| usage("invalid launcher identity"))?;
            if v.len() != 32
                || !v
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(usage("invalid launcher identity"));
            }
            Ok(v.into())
        };
        return Ok(Action::Internal {
            root: args[2].clone().into(),
            root_id: id(3)?,
            registration_id: id(4)?,
            arguments: args[6..].to_vec(),
        });
    }
    // Public run has one boundary: only switches before NAME are manager switches.
    // Clap's normal trailing arguments can still consume a known switch after NAME.
    if args.get(1).is_some_and(|v| v == "run") {
        let ([allow_auth_env], index) = manager_prefix(&args, RUN_FLAGS)?;
        let value = args.get(index).ok_or_else(|| usage("run requires NAME"))?;
        return Ok(Action::Run {
            allow_auth_env,
            name: profile_name(value, "run")?,
            arguments: claude_tail(&args[index + 1..]),
        });
    }
    if let Some(action) = parse_launch(&args)? {
        return Ok(action);
    }
    if args.get(1).is_some_and(|v| v == "switch") {
        return parse_switch(&args);
    }
    // Desktop forwards nothing, so even a lone `--` is refused.
    if args.get(1).is_some_and(|v| v == "desktop") && args[2..].iter().any(|v| v == "--") {
        return Err(usage("roost desktop takes no argument tail"));
    }
    let cli = Cli::try_parse_from(args)?;
    if cli.version {
        if cli.command.is_some() {
            return Err(usage("--version cannot be combined with a command"));
        }
        return Ok(Action::Version);
    }
    Ok(cli.command.unwrap_or(Action::Help { command: None }))
}

/// Claude subcommands `roost` forwards to the selected profile as if after `--`;
/// why a fixed list, and which names are left out, is in docs/adr/0004.
pub const CLAUDE_SUBCOMMANDS: [&str; 12] = [
    "agents",
    "attach",
    "auth",
    "auto-mode",
    "import",
    "kill",
    "logs",
    "mcp",
    "respawn",
    "setup-token",
    "stop",
    "ultrareview",
];

pub(crate) const RUN_FLAGS: [&str; 1] = ["--allow-auth-env"];
pub(crate) const SWITCH_FLAGS: [&str; 3] = ["--allow-auth-env", "--no-launch", "--forget"];

/// Bare `roost`: only an optional leading `--allow-auth-env`, then nothing, `--`
/// and an opaque tail, or an allowlisted Claude subcommand and its arguments. Anything
/// else is a command or switch for clap.
fn parse_launch(args: &[OsString]) -> std::result::Result<Option<Action>, clap::Error> {
    let allow_auth_env = args.get(1).is_some_and(|v| v == "--allow-auth-env");
    let index = if allow_auth_env { 2 } else { 1 };
    let arguments = match args.get(index) {
        None => vec![],
        Some(v) if v == "--" => args[index + 1..].to_vec(),
        Some(v) if CLAUDE_SUBCOMMANDS.iter().any(|c| v == *c) => args[index..].to_vec(),
        Some(_) if allow_auth_env => {
            return Err(usage(
                "--allow-auth-env launches the selected profile; pass other Claude arguments after --",
            ));
        }
        Some(_) => return Ok(None),
    };
    Ok(Some(Action::Launch {
        shortcut: args.get(index).is_some_and(|v| v != "--"),
        allow_auth_env,
        arguments,
    }))
}

/// Manager switches before NAME, shared by `run` and `switch`: each flag at most
/// once, and `--help` goes back to clap. Returns the flags and NAME's index.
pub(crate) fn manager_prefix<const N: usize>(
    args: &[OsString],
    flags: [&str; N],
) -> std::result::Result<([bool; N], usize), clap::Error> {
    let mut set = [false; N];
    let mut index = 2;
    while let Some(value) = args.get(index) {
        if value == "--help" || value == "-h" {
            return Cli::try_parse_from([
                OsString::from("roost"),
                args[1].clone(),
                OsString::from("--help"),
            ])
            .map(|_| unreachable!());
        }
        let Some(flag) = flags.iter().position(|f| value == *f) else {
            break;
        };
        if set[flag] {
            return Err(usage(format!("{} may be supplied only once", flags[flag])));
        }
        set[flag] = true;
        index += 1;
    }
    Ok((set, index))
}

fn profile_name(value: &OsStr, command: &str) -> std::result::Result<String, clap::Error> {
    let name = value
        .to_str()
        .ok_or_else(|| usage("profile NAME must be ASCII"))?;
    if name.starts_with('-') {
        return Err(usage(format!(
            "unknown {command} manager option; manager options precede NAME"
        )));
    }
    Ok(name.into())
}

/// The tail after NAME belongs to Claude, minus one leading `--`.
fn claude_tail(tail: &[OsString]) -> Vec<OsString> {
    tail.strip_prefix(&[OsString::from("--")][..])
        .unwrap_or(tail)
        .to_vec()
}

/// `switch` shares run's single boundary: manager switches precede NAME and the
/// tail after NAME (one optional `--` consumed) belongs to Claude.
fn parse_switch(args: &[OsString]) -> std::result::Result<Action, clap::Error> {
    let ([allow_auth_env, no_launch, forget], index) = manager_prefix(args, SWITCH_FLAGS)?;
    if [allow_auth_env, no_launch, forget]
        .into_iter()
        .filter(|v| *v)
        .count()
        > 1
    {
        return Err(usage(
            "--allow-auth-env, --no-launch and --forget cannot be combined",
        ));
    }
    let name = match args.get(index) {
        None => None,
        Some(_) if forget => {
            return Err(usage("switch --forget takes no NAME or Claude arguments"));
        }
        // No NAME: the picker chooses; the tail after `--` belongs to Claude.
        Some(value) if value == OsStr::new("--") => None,
        Some(value) => Some(profile_name(value, "switch")?),
    };
    // Without NAME a `--` (if any) is at `index` and was the one separator.
    if no_launch && args.len() > index + usize::from(name.is_some()) {
        return Err(usage("switch --no-launch takes no Claude arguments"));
    }
    let tail = args.get(index + 1..).unwrap_or_default();
    let arguments = if name.is_some() {
        claude_tail(tail)
    } else {
        tail.to_vec()
    };
    Ok(Action::Switch {
        allow_auth_env,
        no_launch,
        forget,
        name,
        arguments,
    })
}

pub(crate) fn command() -> clap::Command {
    Cli::command()
}

pub fn help(command: Option<&str>) -> crate::Result<String> {
    if command == Some("mcp") {
        return Ok("roost mcp runs the selected Claude or Codex profile's MCP command (picker if none).\nUse roost mcp --help for native help, or roost run NAME mcp to target a named profile.\n".into());
    }
    if let Some(name) = command.filter(|c| CLAUDE_SUBCOMMANDS.contains(c)) {
        return Ok(format!(
            "{name} is a Claude subcommand: roost {name} runs it with this project's selected\nprofile (picker if none). roost run NAME {name} --help shows Claude's help for it.\n"
        ));
    }
    let app = Cli::command();
    let mut selected = match command {
        None => app,
        Some(name) => app
            .get_subcommands()
            .find(|c| c.get_name() == name || c.get_all_aliases().any(|a| a == name))
            .cloned()
            .ok_or_else(|| crate::Error::new("usage", format!("unknown manager command {name}")))?,
    };
    let mut output = Vec::new();
    selected
        .write_long_help(&mut output)
        .map_err(|e| crate::Error::new("io", e.to_string()))?;
    let mut output = String::from_utf8(output).expect("clap help is UTF-8");
    output.push('\n');
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(values: &[&str]) -> Action {
        parse_from(values.iter().map(OsString::from).collect()).unwrap()
    }
    #[test]
    fn run_boundary_preserves_claude_switches_and_one_separator() {
        let Action::Run {
            allow_auth_env,
            arguments,
            ..
        } = parse(&[
            "roost",
            "run",
            "--allow-auth-env",
            "Work",
            "--",
            "--",
            "--help",
            "--allow-auth-env",
            "",
        ])
        else {
            panic!()
        };
        assert!(allow_auth_env);
        assert_eq!(arguments, vec!["--", "--help", "--allow-auth-env", ""]);
    }
    #[test]
    fn claude_subcommands_launch_the_selected_profile() {
        for (values, auth) in [
            (&["roost", "agents", "--json"][..], false),
            (&["roost", "--allow-auth-env", "mcp", "list"][..], true),
        ] {
            let Action::Launch {
                allow_auth_env,
                arguments,
                ..
            } = parse(values)
            else {
                panic!("{values:?}")
            };
            assert_eq!(allow_auth_env, auth);
            assert_eq!(arguments, values[values.len() - 2..]);
        }
        // Roost keeps its own commands that share a name with Claude's.
        for command in Cli::command().get_subcommands() {
            for name in std::iter::once(command.get_name()).chain(command.get_all_aliases()) {
                assert!(
                    !CLAUDE_SUBCOMMANDS.contains(&name),
                    "{name} is a Roost command"
                );
            }
        }
        assert!(help(Some("agents")).unwrap().contains("Claude subcommand"));
        // The help recipe lists exactly the allowlisted subcommands.
        let (_, list) = RECIPES.split_once("(picker if none):").unwrap();
        let (list, _) = list.split_once("roost run NAME").unwrap();
        let mut listed: Vec<&str> = list
            .split([',', ' ', '\n'])
            .filter(|w| !w.is_empty() && *w != "roost")
            .collect();
        listed.sort();
        assert_eq!(listed, CLAUDE_SUBCOMMANDS);
    }
    #[test]
    fn desktop_takes_an_optional_name_and_no_forwarded_tail() {
        let Action::Desktop {
            foreground, name, ..
        } = parse(&["roost", "desktop", "Work"])
        else {
            panic!()
        };
        assert!(!foreground);
        assert_eq!(name.as_deref(), Some("Work"));
        assert!(matches!(
            parse(&["roost", "desktop", "Work", "--foreground"]),
            Action::Desktop {
                foreground: true,
                ..
            }
        ));
        // Without NAME the picker chooses.
        assert!(matches!(
            parse(&["roost", "desktop"]),
            Action::Desktop {
                foreground: false,
                name: None,
                ..
            }
        ));
        assert!(matches!(
            parse(&["roost", "desktop", "--foreground"]),
            Action::Desktop {
                foreground: true,
                name: None,
                ..
            }
        ));
        for values in [
            vec!["roost", "desktop", "--"],
            vec!["roost", "desktop", "Work", "--", "--flag"],
            vec!["roost", "desktop", "Work", "extra"],
        ] {
            assert!(parse_from(values.iter().map(OsString::from).collect()).is_err());
        }
    }
    #[test]
    fn desktop_link_and_unlink_need_name_and_reject_meaningless_combinations() {
        assert!(matches!(
            parse(&["roost", "desktop", "--link", "Work"]),
            Action::Desktop {
                link: true,
                unlink: false,
                replace: false,
                yes: false,
                foreground: false,
                close: false,
                name: Some(_),
            }
        ));
        assert!(matches!(
            parse(&["roost", "desktop", "Work", "--link", "--replace", "--yes"]),
            Action::Desktop {
                link: true,
                replace: true,
                yes: true,
                ..
            }
        ));
        assert!(matches!(
            parse(&["roost", "desktop", "--unlink", "Work"]),
            Action::Desktop {
                unlink: true,
                link: false,
                ..
            }
        ));
        for values in [
            vec!["roost", "desktop", "--link"],
            vec!["roost", "desktop", "--unlink"],
            vec!["roost", "desktop", "--link", "--unlink", "Work"],
            vec!["roost", "desktop", "--link", "--foreground", "Work"],
            vec!["roost", "desktop", "--unlink", "--foreground", "Work"],
            vec!["roost", "desktop", "--unlink", "--replace", "Work"],
            vec!["roost", "desktop", "--unlink", "--yes", "Work"],
            vec!["roost", "desktop", "--replace", "Work"],
            vec!["roost", "desktop", "--yes", "Work"],
            vec!["roost", "desktop", "--link", "--yes", "Work"],
            vec!["roost", "desktop", "--link", "Work", "--", "x"],
        ] {
            let error = parse_from(values.iter().map(OsString::from).collect()).unwrap_err();
            assert_eq!(error.exit_code(), 2, "{values:?}");
        }
    }
    #[test]
    fn desktop_close_needs_name_and_stands_alone() {
        assert!(matches!(
            parse(&["roost", "desktop", "--close", "Work"]),
            Action::Desktop {
                close: true,
                link: false,
                foreground: false,
                name: Some(_),
                ..
            }
        ));
        for values in [
            vec!["roost", "desktop", "--close"],
            vec!["roost", "desktop", "--close", "--link", "Work"],
            vec!["roost", "desktop", "--close", "--unlink", "Work"],
            vec!["roost", "desktop", "--close", "--replace", "Work"],
            vec!["roost", "desktop", "--close", "--foreground", "Work"],
            vec!["roost", "desktop", "--close", "--yes", "Work"],
        ] {
            let error = parse_from(values.iter().map(OsString::from).collect()).unwrap_err();
            assert_eq!(error.exit_code(), 2, "{values:?}");
        }
    }
    #[test]
    fn switch_name_is_optional_and_a_separator_starts_the_tail() {
        let switch = |values: &[&str]| match parse(values) {
            Action::Switch {
                no_launch,
                name,
                arguments,
                ..
            } => (no_launch, name, arguments),
            other => panic!("{other:?}"),
        };
        assert_eq!(switch(&["roost", "switch"]), (false, None, vec![]));
        assert_eq!(
            switch(&["roost", "switch", "--no-launch"]),
            (true, None, vec![])
        );
        assert_eq!(
            switch(&["roost", "switch", "--", "--", "-p"]),
            (false, None, vec!["--".into(), "-p".into()])
        );
        for values in [
            vec!["roost", "switch", "--no-launch", "--"],
            vec!["roost", "switch", "--forget", "--"],
        ] {
            assert!(parse_from(values.iter().map(OsString::from).collect()).is_err());
        }
    }
    #[test]
    fn run_and_switch_share_the_manager_prefix() {
        let error = |values: &[&str]| {
            parse_from(values.iter().map(OsString::from).collect())
                .unwrap_err()
                .to_string()
        };
        for command in ["run", "switch"] {
            let twice = error(&[
                "roost",
                command,
                "--allow-auth-env",
                "--allow-auth-env",
                "w",
            ]);
            assert!(
                twice.contains("--allow-auth-env may be supplied only once"),
                "{twice}"
            );
            let unknown = error(&["roost", command, "--bogus", "w"]);
            assert!(
                unknown.contains(&format!("unknown {command} manager option")),
                "{unknown}"
            );
            let help = parse_from(["roost", command, "-h"].map(OsString::from).to_vec());
            assert_eq!(help.unwrap_err().kind(), ErrorKind::DisplayHelp);
        }
        assert!(error(&["roost", "run"]).contains("run requires NAME"));
    }
    #[test]
    fn invalid_combinations_are_rejected() {
        for values in [
            vec!["roost", "add", "work", "--yes"],
            vec!["roost", "token", "work", "--stdin", "--clear"],
            vec!["roost", "add", "work", "--source", "."],
        ] {
            assert!(parse_from(values.iter().map(OsString::from).collect()).is_err());
        }
    }
}
