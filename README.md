# Roost

![Roost: friendly birds sharing one perch, each with its own profile](docs/banner.png)

Roost manages profiles for Claude and Codex. It can give a T3 Code provider its own Codex home folder for a work account. For Claude, it can create profiles, register existing ones, remember which profile each project uses, share settings and plugins, and start Claude Desktop per profile.

Roost runs on macOS and Linux. Desktop support is experimental. On Windows, use a Linux Roost and Claude installation in WSL 2. WSL and real-account acceptance remain unverified.

Terms such as profile, account, owned, registered upstream, selected profile and shared set are defined in the [glossary](GLOSSARY.md).

## Install from a release

Choose the archive for your system and download it alongside `SHA256SUMS`. Run `uname -m` to check your architecture. For older releases that provide only source archives, use the source build instructions below. [Roost releases](https://github.com/rmkr/roost/releases)

| System | Architecture | Archive suffix |
| --- | --- | --- |
| macOS | Apple silicon (`arm64`) | `aarch64-apple-darwin.tar.gz` |
| macOS | Intel (`x86_64`) | `x86_64-apple-darwin.tar.gz` |
| Linux | `aarch64` | `aarch64-unknown-linux-gnu.tar.gz` |
| Linux | `x86_64` | `x86_64-unknown-linux-gnu.tar.gz` |

The release workflow tests macOS 15 and Ubuntu 22.04. Linux binaries target glibc and are tested with glibc 2.35. Mac binaries ship without Developer ID signing or notarization. If macOS blocks the download from running, use the source build instructions below.

Download both files to an empty directory, set `archive` to the filename you chose, then verify and extract it.

```sh
archive=roost-vX.Y.Z-aarch64-apple-darwin.tar.gz
awk -v name="$archive" '$2 == name' SHA256SUMS | shasum -a 256 -c &&
  tar -xzf "$archive" && ./roost --version
```

Place the `roost` executable in a directory on your PATH. Check for an existing `roost` first so you avoid overwriting an unrelated executable.

## Build from source

Use Rust/Cargo 1.97.0 and the native C linker/toolchain. From a selected tested checkout:

```sh
cargo test --locked
cargo install --path . --locked --bin roost
roost --version
```

Keep Cargo's normal collision protection: do not force-overwrite an unrelated `roost` executable. Cargo owns its installation root/bin; Roost's profile storage and generated-launcher PATH are separate. Check which executable your shell resolves before use.

For Codex profiles, install the Codex CLI. For Claude profiles, install Claude Code 2.1.280 or later on PATH and run `roost doctor` to check the installation.

## Use a Codex work profile in T3 Code

Create the profile and sign in with your work ChatGPT account. The last command prints the absolute path to the profile's home folder.

```sh
roost codex add work
roost codex login work
roost codex home work
```

1. In T3 Code, open **Settings → Providers**. Add a Codex provider or edit your work provider.
2. Choose **Use existing CLI**. Paste the path from `roost codex home work` into **CODEX_HOME path**. Leave **Shadow home path** empty.
3. Give the provider a name such as **ChatGPT - Work**. Enable it and select it when you start a new thread.

The home path selects the profile. You can rename the provider in T3 Code and keep using the same account.

## First Claude profile and login

```sh
roost add work
roost run work auth login
roost status work
roost run work --name client-a
```

Claude owns browser authorization, credentials and refresh. Use its manual URL/code flow when automatic browser opening is unavailable. Profile selection does not prove account identity; keyless Console sign-ins are outside the isolation promise. Clear an owned manager token with `roost token work --clear` before relying on native browser login.

Start concurrent conversations in separate terminals and use native resume/continue/fork:

```sh
roost run work --name client-b
roost run work --resume client-a
roost run work --continue
roost run work --resume client-a --fork-session
```

Run's manager options precede the profile name. Arguments after NAME belong to Claude; one optional initial `--` is consumed. Generated launchers forward every caller argument literally.

## A profile per project

Each project remembers its selected Claude or Codex profile. Inside a git repository the project is the repository, so all its worktrees share one selection; elsewhere it is the current directory.

```sh
roost                    # launch this project's selected profile
roost -- --help          # pass --help to the selected CLI
roost agents             # same as roost -- agents
roost switch             # pick a profile, remember it here, launch it
roost switch codex:work  # select the work Codex profile here and launch it
roost run claude:work     # launch the work Claude profile once
roost switch --no-launch work
roost switch --forget
```

Bare `roost` opens an arrow-key picker when the project has no selection, or its selected profile was removed. Up/Down or k/j move, Enter chooses, and Ctrl-C, Esc or `q` cancel (exit 130). The choice is remembered. Without a terminal there is no picker: bare `roost` fails and names `roost switch NAME` and `roost run NAME`. `roost run NAME` launches without changing the selection. The picker labels each provider. For named commands, use `codex:NAME` or `claude:NAME` when both providers have the same profile name. An unqualified name prefers an active Claude profile. A selected Codex profile opens in the current directory using its Roost home and file-based sign-in. Roost clears inherited `OPENAI_API_KEY`, `CODEX_API_KEY`, and `CODEX_ACCESS_TOKEN` for that launch unless you pass `--allow-auth-env`.

When using a Claude profile, these subcommands can skip the `--`: `agents`, `attach`, `auth`, `auto-mode`, `import`, `kill`, `logs`, `mcp`, `respawn`, `setup-token`, `stop` and `ultrareview`, so `roost agents` runs `claude agents` with the selected profile, or picks one first, and names that profile on stderr. Claude's `doctor`, `plugin`, `update` and `rm` share a name with Roost commands and stay Roost's; reach them with `roost -- doctor` or `roost run NAME rm ID`.

`roost mcp` works with Claude and Codex profiles. For commands that start with `codex mcp` or `claude mcp`, use `roost mcp` and keep the remaining arguments as written. These commands register Browser MCP in the `work` Codex profile.

```sh
roost switch --no-launch codex:work
roost mcp add browsermcp -- npx @browsermcp/mcp@latest
roost mcp list
```

## Listing profiles

```sh
roost ls
roost ls --full
roost ls --retained
roost list --json
```

`roost ls` (an alias of `list`) prints an aligned table: `@` marks this project's selection, followed by Profile, Kind, Token, Launchers, Sets and Last used, and a summary line naming any columns hidden to fit the terminal. It is colored on a terminal (unless `NO_COLOR` is set) and plain when piped. Default `ls` reads metadata only. `--full` adds Login, Auth and Claude dir columns from bounded `claude auth status` probes run in parallel. Token presence is not login validity.

## Shared sets

A shared set is a named list of items that owned profiles subscribe to. Roost links each item into the subscribed profile at every launch; it never copies, owns or edits the sources, which stay in directories you manage.

| Item | Placed in an owned profile as |
| --- | --- |
| `--skill DIR`, `--skills-from DIR` | link under `skills/` |
| `--instruction FILE`, `--instructions-from DIR` | link under `rules/` (one topic per `.md` file) |
| `--agent FILE`, `--agents-from DIR` | link under `agents/` |
| `--command FILE`, `--commands-from DIR` | link under `commands/` |
| `--output-style FILE`, `--output-styles-from DIR` | link under `output-styles/` |
| `--setting FILE`, `--settings-from DIR` | merged into the profile's `settings.json` |
| `--plugin PLUGIN@MARKETPLACE` | injected from the [plugin store](#plugin-store) |

A `*-from DIR` item covers every child of that directory (skill directories, or `.md`/`.json` files), so new files are picked up at the next launch. A worked layout:

```text
~/.agents/
  skills/           one directory per skill
  instructions/     commits.md, subagents.md, ...
  agents/           reviewer.md, ...
  settings/         statusline.json, atuin.json, ...
  statusline-command.sh
```

```sh
roost set create core --default
roost set add core --skills-from ~/.agents/skills
roost set add core --instructions-from ~/.agents/instructions
roost set add core --agents-from ~/.agents/agents
roost set add core --settings-from ~/.agents/settings
roost set subscribe personal core
roost set list
```

A default set is subscribed to every owned profile created later by `roost add` (`--no-sets` skips it); `roost add NAME --copy-default --source DIR` from an owned profile copies that profile's subscriptions instead. Use `roost set default core --off`, `set drop`, `set unsubscribe` and `set delete` to undo; links Roost created leave at the profile's next launch.

A settings fragment is a small JSON file for one concern, containing only `hooks`, `statusLine` or `outputStyle`. For example, `~/.agents/settings/statusline.json`:

```json
{
  "statusLine": {
    "type": "command",
    "command": "~/.agents/statusline-command.sh"
  }
}
```

Hooks from all fragments are combined with the profile's own hooks. If a profile sets its own, different `statusLine` or `outputStyle` (for example with `/config`), that value wins and Roost stops managing the key there. Roost writes `settings.json` only when the result changes, keeps every other key, and skips with a warning if the file changed underneath it.

Rules worth knowing:

- Content already in a profile always wins; Roost only adds and removes links and entries it recorded.
- Two subscribed sets providing the same name, or two fragments setting the same `statusLine`/`outputStyle`, are refused at subscribe time; a conflict found at launch warns and skips that item.
- `set add` refuses a missing source. A source that disappears later is skipped with a warning at launch, and its link is removed.
- A problem during reconciliation warns and the launch continues.
- Only owned profiles receive linked items and settings. Registered upstream profiles receive plugins only, and default aliases receive nothing. A profile's `CLAUDE.md` and Claude's `skills/synced` and `plugins/synced` are never touched.

If you also run plain `claude`, you can keep `~/.claude/CLAUDE.md` as a list of `@~/.agents/instructions/...` imports of the same fragments; Claude loads a fragment imported there and linked into `rules/` only once.

## Plugin store

### Install for repositories and profiles

Use `roost plugin install` to manage one source across compatible Roost profiles or a list of repositories.

```sh
# Native plugins in all compatible Roost profiles
roost plugin install mattpocock/skills --all-repos --all-profiles

# One native Claude plugin, visible when Work runs in this repository
roost plugin install claude:mattpocock-skills@claude-plugins-official --here --profile claude:work

# Project skills for Claude and Codex in two checkouts
roost plugin install mattpocock/skills --skills --skill grill-me \
  --repo ~/Code/roost --repo ~/Code/another-repo --agent claude --agent codex
```

Repeat `--repo`, `--profile`, `--agent`, or `--skill` to select multiple targets where supported. Use `--dry-run` to preview a rule. In scripts, pass explicit scope flags and `--yes` to apply. Managed commands support `--json`.

Claude receives native plugins from the shared store when the repo and profile match a Roost CLI launch. `roost desktop` loads only the all-repositories rules, because one Desktop window can open many repositories. Claude Desktop opened from its own icon does not go through Roost and gets no shared plugins. Codex installs native plugins into the selected Roost Codex homes, where they are available across repositories, including from T3. Pass `--all-repos` or pick **All repositories** for native Codex plugins. To target a repo subset for Codex, use portable skills. Portable skills require Bun and write to the selected checkouts' skill directories and `skills-lock.json`.

| Command | Purpose |
| --- | --- |
| `roost project add PATH` | Register a Git checkout for future installs. All-repo skills rules include newly registered checkouts on sync. |
| `roost project list` | List registered checkouts. Register each linked worktree that should receive its own skill files. |
| `roost plugin list --managed` | Show each rule's scope and its installed, pending, failed, or update status. |
| `roost plugin sync` | Retry pending or failed targets and enroll new eligible Codex homes or checkouts. Portable skills use the saved revision. Native Codex targets stay pending if the provider cannot reproduce the selected revision. |
| `roost plugin check` | Check managed sources for updates and cache the results. |
| `roost plugin update --managed [SOURCE]` | Review and apply a checked update to existing targets. |
| `roost plugin uninstall SOURCE` | Remove managed rules and artifacts that Roost installed and still owns. Use a rule ID from `plugin list --managed` to remove one scope. |

Roost CLI launches can check for updates in the background and offer a cached update at a later terminal launch. A check reports local skill edits as conflicts. Provider-native updates may also occur when running the provider directly.

### Share Claude plugins through sets

Shared plugins are installed once into a Roost-owned plugin store (`<root>/plugin-store/`, a Claude config directory with no account) using Claude's own installer, then injected into subscribed profiles at launch through `CLAUDE_CODE_PLUGIN_DIRS`. Nothing is written into the profiles. See [ADR 0001](docs/adr/0001-shared-plugins-injected-at-launch.md).

```sh
roost plugin marketplace add OWNER/REPO
roost plugin marketplace remove NAME
roost plugin install PLUGIN@MARKETPLACE --set core
roost plugin install PLUGIN --no-set
roost plugin list
roost plugin update            # all store plugins, or name one
roost plugin auto-update --on
roost plugin remove PLUGIN
```

Repeat `--set` to share a plugin through multiple sets. Use `--no-set` to install it into the store without adding it to a set. Existing scripts can still use `roost plugin add` with the same flags and terminal prompt.

`marketplace add` passes SOURCE to `claude plugin marketplace add` unchanged. `marketplace remove` runs `claude plugin marketplace remove` in the store and refreshes Roost's record of installed plugins; it refuses while any set still uses a plugin from that marketplace (`roost plugin remove` it first). To change a marketplace's SOURCE, remove it and add it again. Injected plugins appear in Claude as `name@inline`, and Claude does not update them itself: use `roost plugin update`, or `auto-update --on` to update at most once a day at launch (short timeout; failure warns and still launches). A profile can turn one off with `"<name>@inline": false` in its own settings. `roost plugin remove` drops the plugin from every set and uninstalls it; profiles lose it at their next launch. `roost doctor` reports a store plugin that is also installed natively in an owned profile.

Marketplace and install use your own git credentials; marketplaces hosted on claude.ai (organization libraries) cannot be added to the store. `roost update` still only runs `claude update`.

## Claude Desktop (experimental, Linux and macOS)

`roost desktop` starts Claude Desktop with a profile's configuration and its own Desktop data folder, so each profile has its own Desktop sign-in. It relies on Electron's undocumented `--user-data-dir`, which a Desktop update may break; `roost doctor` checks that the data actually landed in the profile's folder. See [ADR 0002](docs/adr/0002-desktop-per-profile-via-user-data-dir.md).

On macOS, Roost starts the executable inside `~/Applications/Claude.app` or `/Applications/Claude.app` directly, so a new profile receives its own environment and data folder. It uses the installed, signed app without copying or modifying it. On Linux, `claude-desktop` must be on PATH. Set `ROOST_DESKTOP_APP` to an absolute executable path (or Claude.app path on macOS) to select another installation; an invalid override fails without falling back.

To keep work and personal Desktop sign-ins separately:

```sh
roost add work
roost add personal
roost desktop work          # sign in to your work account in this window
roost desktop personal      # sign in to your personal account in this window
```

Each profile reuses its own Desktop data folder on later launches. Desktop sign-in is separate from CLI sign-in. On macOS this is experimental. The initial multi-account workflow was reported working in manual use; automated tests use fake apps, and broader authentication callback and Keychain behavior still need acceptance testing. Concurrent Cowork and computer use across macOS profiles are unverified.

```sh
roost desktop                  # picker, then launch
roost desktop work             # launch work's Desktop, detached
roost desktop --foreground work
roost desktop --close work     # Linux only; on macOS quit from the app
roost desktop --link work      # work borrows the existing Desktop folder
roost desktop --link --replace work
roost desktop --unlink work
```

- Desktop starts detached; Roost waits up to 2 seconds for early failure, then exits. `--foreground` stays attached with Desktop's output, for debugging.
- The picker shows each profile's Desktop state (`running`, `signed in`, `—`). On Linux, `x` closes the highlighted profile's running Desktop.
- On Linux, `--close` asks the profile's running Desktop to quit (SIGTERM, up to 10 seconds) after verifying the process; it never force-kills. On macOS, quit the profile's Desktop from its own window or menu; Roost does not signal bare PIDs from lock files or quit every instance by bundle ID.
- Launching a profile whose Desktop is already running is refused. Different profiles' Desktops can run at once. On Linux, only the first to use Cowork gets it; the other cannot use Cowork until both are closed. Roost warns when another Desktop is running; on macOS, the warning notes the unverified concurrent Cowork and computer-use behavior.
- `--link NAME` lets one owned or upstream profile use the existing, already signed-in folder (`~/Library/Application Support/Claude` on macOS; `$XDG_CONFIG_HOME/Claude` or `~/.config/Claude` on Linux) in place. Roost never copies, moves or deletes it, and the default alias then shares the same instance. If NAME already has its own Roost Desktop folder, `--link --replace` deletes that folder after confirmation (`--yes` skips it).
- The default alias starts the installed Desktop with its usual folder.

Desktop folders live in Roost's storage, not inside profiles. `remove` keeps an owned profile's folder; `remove --purge` deletes it; removing an upstream registration deletes its Roost Desktop folder after confirmation. A borrowed folder is never touched.

## Fish and other shells

```sh
roost setup-path --shell fish
roost setup-path --shell fish --apply
roost-work
```

Default PATH setup prints instructions. Explicit apply edits one user startup block/snippet; Fish uses `roost-path.fish` and `fish_add_path --path` without universal-variable changes. Restart the shell afterward. Bash, Zsh and POSIX sh recipes are also available on Unix. Adding Cargo's executable bin directory to PATH remains a separate installation step.

## Shell tab completion

With `roost` on your PATH, run the line for your shell to enable completion in the current session. Add the same line to your shell's startup file to enable it in future sessions. In Zsh, put it after `compinit`.

| Shell | Enable completion |
| --- | --- |
| Bash | `eval "$(roost completions bash)"` |
| Zsh | `source <(roost completions zsh)` |
| Fish | `roost completions fish \| source` |

Press Tab to complete Roost commands and flags. After `roost run` or `roost switch`, Tab offers active profiles from the current `ROOST_DIR` (or `~/.roost`). Type `claude:` or `codex:` to narrow the list to one provider. After arguments pass through to Claude or Codex, your shell resumes its normal completion behavior.

## Storage and existing profiles

On macOS, a writable command such as `roost run codex:NAME mcp list` upgrades verified storage, Codex home, and plugin-store markers to use volume UUIDs. Run it once after upgrading Roost, while the current markers still match. Read-only commands such as `roost list` leave markers as they are. If a legacy marker already fails ownership validation, preserve it for recovery. Older Roost builds cannot read upgraded markers.

Storage defaults to `~/.roost`; `ROOST_DIR` selects the entire manager root. It does not change your home, default-copy source or Cargo root. Names are ASCII, case-insensitive for manager lookup, and keep their stored spelling.

```sh
roost register work --path /absolute/upstream-home/.ccm/profiles/work
roost list --json
roost where work
roost remove work
roost list --retained
roost reuse work
```

Registration preserves upstream ownership: Roost does not write/clear borrowed tokens, repair borrowed permissions, change upstream launchers or purge upstream data. Claude still writes its own state when launched. Selections, last-use times and set subscriptions are kept in Roost's own storage, never in upstream data. Ordinary removal retains owned profile data/tokens and subscriptions (so `reuse` restores them) and clears project selections naming the profile; explicit `remove NAME --purge` deletes verified owned data only, after acknowledging quiet writers. Purge is not logout or credential revocation.

Set owned manager tokens with hidden terminal input or explicit `roost token work --stdin`; never put token values on the command line. Isolated launches reject known inherited auth/provider overrides by default. Deliberate `roost run --allow-auth-env work` preserves caller auth and suppresses manager-token injection, while retaining filesystem/token safety checks. Default aliases are pass-through.

`roost update` delegates to the shared `claude update`. To upgrade Roost, install the next release using the same method you used for the current version. Compatible state stays intact; unsupported schemas are refused. End Roost operations before replacement, then verify version/doctor and refresh relocated bindings with reuse. `cargo uninstall roost-claude` removes the Cargo executable and retains profile data, launchers and PATH edits.

## Cut a release

1. Bump the package version in `Cargo.toml` and `Cargo.lock`, then merge the change into `main`.
2. Fetch `origin/main`. Tag the merged commit with the matching `vMAJOR.MINOR.PATCH` version and push the tag.
3. Check the Release workflow for that tag. It publishes the GitHub Release after all four builds pass. If an upload fails, rerun the workflow to finish the draft.

To rehearse packaging without publishing, run the Release workflow manually from Actions and download its build artifacts.

## Further reading

- [Specification](.scratch/rust-port/spec.md): exact command grammar and behavior, including the workflow UX amendments.
- [Implementation record](.scratch/rust-port/implementation.md): evidence and remaining acceptance gates.
- ADRs: [plugin store](docs/adr/0001-shared-plugins-injected-at-launch.md), [Desktop per profile](docs/adr/0002-desktop-per-profile-via-user-data-dir.md), [shared settings](docs/adr/0003-shared-settings-written-into-owned-profiles.md).
- [Glossary](GLOSSARY.md), [workflow UX design](.scratch/workflow-ux/design.md) and the completed planning maps for [the Rust port](.scratch/rust-port/map.md) and [workflow UX](.scratch/workflow-ux/map.md).
