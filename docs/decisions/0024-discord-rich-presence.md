# ADR 0024: Discord Rich Presence

- Status: **accepted in direction** by the owner on 2026-11-18; the defaults, the wording of the card and the idle time below are the builder's and wait for the owner's review of the card in Discord.
- Date: 2026-11-18
- Decided by: project owner (the direction): "in settings, add a discord rich presence toggle", shown a VS Code card as the model; "Settings lets you select what you want visible, it can also be just Idling...".
- Evidence: Discord's developer documentation, read on 2026-11-18 (docs.discord.com: "RPC" for the pipe, the frames and `SET_ACTIVITY`; "Gateway Events", Activity Object, for the card's fields); `settings.rs`, `settings_ui.rs`, `git.rs` and `session.rs` as built.
- Changes: ADR 0007 decision 2: `[discord]` joins the sections a folder's own file sets only once the folder is trusted. ADR 0023 decision 4: the Settings panel gets a Discord page.
- Markers: [V] verified (run, or read from the source named); [U] unverified; [choice] the builder's choice, for the owner to overturn.

## Context

- **What the owner asked for.** Atoma Code on the user's Discord profile, as editors show there: the app's name, the folder, the file with line and column, how long the app has run, a `View Repository` button, the language's logo as the big picture and the Atoma Code logo as the small one (swapped by the owner the same day, after seeing the card: "the language image is supposed to be the small icon"; decision 2). A toggle in Settings, and a choice of what is shown.
- **How Discord takes it.** The Discord desktop app listens on a local pipe (`\\?\pipe\discord-ipc-0` to `-9` on Windows, a Unix socket of the same name under `XDG_RUNTIME_DIR`, `TMPDIR`, `TMP`, `TEMP` or `/tmp` elsewhere). A program sends a handshake with the id of an application registered with Discord, then `SET_ACTIVITY` commands. Each frame is a 4-byte opcode, a 4-byte length and JSON [V: Discord's RPC page; the byte order is little-endian in its example].
- **What it costs the user.** The card is public to whoever can see the user's profile. It carries the folder's name, the file's name and the repository's address.

## Decision

1. **Off by default** [choice]. `[discord] presence = true` turns it on. Nothing is sent to Discord, and no thread is started, until then.

2. **The user picks what the card shows.** Six more keys, each on by default once the card is on [choice]:

   | Key | Default | What it shows |
   |---|---|---|
   | `[discord] presence` | false | The card itself. |
   | `[discord] folder` | true | `In <folder>`. |
   | `[discord] file` | true | `Working on <file>`. Without it: `Working in <language>`, or `Working on a file`. |
   | `[discord] position` | true | `:<line>:<column>` after the file's name. |
   | `[discord] language` | true | The language's logo as the small picture, a badge on the Atoma Code logo, which is always the big one (amended 2026-11-18 by the owner; it was the other way round). Without it, or for a file whose language has no logo: the Atoma Code logo alone. |
   | `[discord] repository` | true | The `View Repository` button. |
   | `[discord] elapsed` | true | The time since Atoma Code started. |

   - **`Idling...`** shows when no file is open, and after 10 minutes with no change of the folder, the file or the caret (the owner, 2026-11-18: "auto idles after 10m of no interaction with the code"; it was 5 minutes, the builder's choice). Typing moves the caret, so it counts; scrolling alone doesn't. The caret counts whether or not `position` shows it.
   - The Settings panel has a **Discord** page with the seven toggles.

3. **A folder's own `[discord]` waits for trust**, as its fonts do (ADR 0007). A repository someone cloned must not be able to switch the card on. In a trusted folder it applies, so a user can keep one project off the card from that folder's file.

4. **The repository's address is made safe before it leaves.** `View Repository` needs the folder's `origin` remote, which git gives only in a trusted folder (ADR 0014). `presence::repo_url` turns it into `https://host/path`:
   - It takes `https://`, `ssh://` and `git@host:path` remotes, and nothing else: a folder on disk, `http://` and `file://` give no button.
   - **A user name, a password or a token in the remote is dropped**, and so are a query and a fragment [V: test `a_remote_becomes_a_link_without_its_secrets`].
   - An ssh remote's port is dropped; the path is kept, less a final `.git`. For a host whose web address is not its ssh address spelled with `https`, the button leads nowhere [U: which hosts].
   - The remote is asked once, when the folder's git starts. One changed later shows at the next open of the folder.

5. **No new dependency, no `unsafe`, no async runtime.** `presence.rs` opens the pipe with `std::fs::OpenOptions` (a Unix socket elsewhere) and writes the frames itself, with `serde_json`. One worker thread owns the pipe (ADR 0009); the window hands it a card only when the card differs from the one before.
   - **Rejected: a Discord RPC crate.** The protocol in use is a handshake and one command: about 40 lines. A crate would add a dependency for them.

6. **The worker.**
   - It connects when there is a card to show, trying Discord's ten pipes in turn. While Discord isn't running it tries again every 15 s, and says nothing.
   - At most one update goes out every 15 s; the newest card wins. Discord's documentation names no limit today; 15 s is the one its older RPC pages named [U: today's limit].
   - Turning the card off clears it at once: a `SET_ACTIVITY` with no activity, then the pipe is closed [V: Discord's documentation does not say how a card is cleared; the Discord app on the development machine answered the command with `"data": null`, 2026-11-18].
   - On quit nothing is sent: the pipe closes with the process, and Discord drops the card [U].
   - A refusal by Discord is written to Output › Atoma Code once, and so is each connection.

7. **Discord's side is the owner's.** The card's name and pictures come from the application registered with Discord (id `1572659930601623705`, named "Atoma Code"), not from the app.
   - The id is public by design; it is a constant in `presence.rs`.
   - The pictures are that application's art assets, found by key: `atoma-code` for the logo, and `luau`, `rust`, `python`, `javascript`, `typescript`, `go`, `c`, `cpp`, `csharp`, `java`, `html`, `css`, `json`, `yaml`, `toml`, `markdown`, `shell` for the languages `icons.rs` knows. The owner uploads them; nothing is in the repository, so it carries no other project's logo.
   - A key with no uploaded picture shows no picture [V: before any upload, Discord's answer to the card kept `large_text` and `small_text` and dropped both pictures, 2026-11-18]. With no big picture, Discord shows the application's icon in its place and no small one [V: the owner's screenshot, 2026-11-18, while the application had one art asset, `atoma-mark-discord`].
   - Discord took the card as built: its answer named the application "Atoma Code", type Playing, with the details, the state, the timer and the button [V: `real_discord_takes_the_card_and_clears_it`, run against the Discord app on the development machine, 2026-11-18]. How the card looks on a profile was not seen.

## Not decided here

- Problem counts on the card, words of the user's own, a setting for the idle time.
- Discord in a browser: it has no pipe.
- macOS and Linux: the code compiles for them and nobody has run it against Discord there [U].

## Consequences

- A fork that keeps the id shows as "Atoma Code" in Discord. `README.md` already asks a fork for a name of its own; it should register its own application too.
- A Discord that never answers a command holds the worker thread, not the window (a pipe's read has no time limit in `std`). The card then stays as it was until the app closes.
