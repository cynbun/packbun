<p align="center">
  <img src="docs/banner.png" alt="Packbun: check, update, convert and fix Minecraft modpacks" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-1c1a22?style=flat-square&logo=windows&logoColor=ff6f91" alt="Windows">
  <img src="https://img.shields.io/badge/Linux-1c1a22?style=flat-square&logo=linux&logoColor=ff6f91" alt="Linux">
  <img src="https://img.shields.io/badge/made_with-Rust-ff6f91?style=flat-square&labelColor=1c1a22" alt="Made with Rust">
  <img src="https://img.shields.io/badge/installer-8_MB-ff6f91?style=flat-square&labelColor=1c1a22" alt="8 MB installer">
  <img src="https://img.shields.io/badge/license-MIT-ff6f91?style=flat-square&labelColor=1c1a22" alt="MIT">
</p>

<p align="center">
  Drop in a <b>.mrpack</b>, a <b>CurseForge .zip</b> or an <b>instance folder</b>.<br>
  See what's wrong, what's outdated and what's missing, and write the result to a copy.
</p>

<p align="center">
  <img src="docs/overview.png" alt="Packbun with a modpack open" width="90%">
</p>

## What it does

### Installed packs

Packbun finds the packs your launchers already have: Modrinth App, Prism, PolyMC, MultiMC, CurseForge, ATLauncher, GDLauncher, FTB App, Technic and the Minecraft Launcher. Open one, or go straight to its logs.

### Problems

Missing or wrong dependencies, mods that break each other, duplicates (also copies bundled inside other jars), jars for the wrong loader or Minecraft version, and known bad combinations like OptiFine with Sodium or two minimaps.

### Updates and suggestions

Pick which updates you want. Suggestions are performance mods you don't have, add-ons and fixes for the ones you do, shaders and resource packs, each checked live for your loader and version. Whatever a mod needs comes along.

<table>
  <tr>
    <td width="50%"><img src="docs/updates.png" alt="The updates page with boxes to pick from"></td>
    <td width="50%"><img src="docs/review.png" alt="The dialog that shows what changes and where it's written"></td>
  </tr>
  <tr>
    <td valign="top"><b>Updates.</b> They stay on the pack's loader and Minecraft version. Betas only if you want them.</td>
    <td valign="top"><b>Nothing happens silently.</b> Every change ends in this dialog. The default is a copy, and your original stays as it is.</td>
  </tr>
</table>

### Crash reader

Give it a crash report, a log, or just an installed pack. It points at the mods most likely involved and says why. With the [Crash Assistant](https://modrinth.com/mod/crash-assistant) mod in the pack it also knows how the session ended, reads the saved error output, and lists which mods changed since the last session that ended normally. The mclo.gs links Crash Assistant gives you can be pasted in.

<p align="center">
  <img src="docs/crash.png" alt="The crash reader" width="80%">
</p>

### Servers

Builds a server pack: server-side mods, configs, start scripts and the loader. It also gives you good start settings for any server of that pack, based on the loader, Minecraft version and memory, and explains where to put them at home, on a rented machine or in a hosting panel.

<p align="center">
  <img src="docs/server.png" alt="Server pack page with start settings" width="80%">
</p>

### And

- **Clean up**: duplicates, disabled files, leftovers, bundled jars that could be downloads, client-only marks, and Java and memory advice.
- **Minecraft upgrade**: which mods are ready for another version or loader.
- **Convert** between Modrinth and CurseForge, or turn an instance into either.
- **Install** a pack into a folder, also as a Prism instance.
- **Compare** two versions of a pack and save the changelog. Save the mod list as Markdown, a web page, CSV, text or JSON.
- **Identify** loose jars by their hash.
- All of it also works in a terminal as `packbun`. See [Commands](#commands).

It runs on your computer. No account, no telemetry. It talks to the Modrinth and CurseForge APIs, their download servers, the Fabric, Quilt, Forge and NeoForge sites when a loader is needed, and mclo.gs when you paste one of its links. Launcher databases and account files are never opened.

## Install

Downloads are on the [releases page](https://github.com/cynbun/packbun/releases/latest).

### Windows

Run `packbun-<version>-setup.exe`. It installs for your user only, no admin needed, and can add the `packbun` command to your PATH.

Windows may say the publisher is unknown, because the program isn't signed. "More info" has a button to run it anyway.

### Windows, portable

Unzip `packbun-<version>-portable.zip` anywhere and run `packbun-gui.exe`. Because of the `portable.txt` file in that folder, settings and the download cache stay in a `packbun-data` folder right there.

To check a download, compare it with `SHA256SUMS.txt` on the release page.

### Linux

Build it from source (a Rust toolchain is all you need, nothing else to install for building):

```sh
git clone https://github.com/cynbun/packbun
cd packbun
sh installer/linux/package.sh
tar -xzf dist/packbun-*-linux-*.tar.gz -C dist
sh dist/packbun-*-linux-*/install.sh     # ~/.local/bin, menu entry, icon
```

File dialogs go through the desktop portal (`xdg-desktop-portal` with a backend; on Hyprland, `xdg-desktop-portal-hyprland` plus `xdg-desktop-portal-gtk`). On Wayland, dropping files on the window doesn't work because the windowing library can't do that there yet, so use the open buttons. The Linux side compiles and links but has not been run on a real desktop yet.

## The window

Changing a pack never happens in one click. Updates, additions, removals and clean-ups end in a dialog that lists what changes and where it's written. The default is a copy (`MyPack-edited.mrpack`), and Packbun keeps working on that copy; the sidebar says "(copy)". You can also pick "Change MyPack.mrpack itself", which keeps a backup next to it unless you untick that. If something else changed the file in the meantime, Packbun refuses and says so. For instance folders the copy gets the mods, packs and configs, not worlds, logs or screenshots, and changing the instance itself only ever deletes files you saw on the list.

Slow things run in the background, with progress and a Stop button at the bottom of the sidebar. Pack files are written to a temporary file first and only swapped in when complete.

Light, dark or same as the system is in Settings, along with offline mode and the cache. The window keeps its settings (theme, recent packs, extra folders) in `window.toml` in the OS config folder: `%APPDATA%\packbun\config` on Windows, `~/.config/packbun` on Linux. Set `PACKBUN_CONFIG_DIR` to move it.

It's built with [egui](https://github.com/emilk/egui) (eframe, OpenGL). Reasons: it's Rust like the rest, so the window calls the same functions as the command line instead of running it and reading its text; the same code runs on Windows, X11 and Wayland; and it needs no browser engine or GTK/Qt. The price is that widgets don't look native.

## CurseForge API key

Modrinth needs no key. CurseForge does. Without one, every command still works, skips the CurseForge part and tells you what it skipped.

1. Sign in at https://console.curseforge.com/ and create an API key (it's free).
2. Put it in the `CURSEFORGE_API_KEY` environment variable.

   Windows (PowerShell, permanent for your user):
   ```powershell
   [Environment]::SetEnvironmentVariable('CURSEFORGE_API_KEY', 'your-key', 'User')
   ```
   Linux/macOS (add to `~/.profile` or your shell's rc file):
   ```sh
   export CURSEFORGE_API_KEY='your-key'
   ```

The key is only sent to `api.curseforge.com`. It is never written to disk by packbun.

What needs the key: reading which files a CurseForge pack contains (its manifest only has numeric ids), CurseForge updates, `add cf:...`, CurseForge search, and matching files on CurseForge when converting to a CurseForge pack.

## Commands

Every command has `--help` with examples. Report commands take `--json` for scripts. These options work with every command:

| Option | What it does |
|---|---|
| `--offline` | No network. Uses what's cached. |
| `--refresh` | Ignore cached API answers. |
| `--no-cache` | Don't touch the cache. |
| `--mc 1.21.1` | Treat the pack as this Minecraft version. |
| `--loader fabric` | Treat the pack as this loader (fabric, quilt, forge, neoforge). |

Packs are given as a path: `MyPack.mrpack`, `MyPack.zip`, or a folder.

### new

Start an empty pack. The file extension picks the format (`.mrpack`, `.zip`, or a folder).

```sh
packbun new MyPack.mrpack --mc 1.21.1 --loader fabric
```

For Fabric and Quilt the newest stable loader is looked up; for Forge and NeoForge pass `--loader-version`.

### info

```sh
packbun info MyPack.mrpack
packbun info MyPack.mrpack --list --names   # every file, with project names from Modrinth/CurseForge
```

### check

```sh
packbun check MyPack.mrpack
packbun check ~/.local/share/PrismLauncher/instances/MyPack
```

Reads the metadata inside each jar (`fabric.mod.json`, `quilt.mod.json`, `META-INF/mods.toml`, `META-INF/neoforge.mods.toml`, plus jar-in-jar) and the dependency data on Modrinth and CurseForge. Jars the pack only links to are downloaded once and cached; `--no-download` skips that and checks from API data only.

It reports missing required dependencies, version ranges that aren't met, `breaks`/`incompatible` pairs, duplicate mod ids, a separate jar that's older than a copy bundled in another mod, jars for the wrong loader, Minecraft version mismatches, Modrinth-declared incompatibilities, and the built-in rules (see below). Exit code 1 when there are errors, so it works in CI.

### updates / update

```sh
packbun updates MyPack.mrpack                       # list only
packbun update MyPack.mrpack                        # everything, writes MyPack-updated.mrpack
packbun update MyPack.mrpack sodium lithium -o MyPack.mrpack   # just these, in place
packbun update MyPack.mrpack --dry-run
```

Stays on the pack's loader and Minecraft version. Release versions only, unless the mod is already on a beta or you pass `--allow-beta`.

### upgrade-check

Which mods already have a version for the next Minecraft version (or another loader)?

```sh
packbun upgrade-check MyPack.mrpack --to 1.21.4
packbun upgrade-check MyPack.zip --to 1.21.1 --to-loader neoforge
```

### recommend

```sh
packbun recommend MyPack.mrpack
packbun recommend MyPack.mrpack --only addons --limit 3 --mods 40
```

Sections: performance mods you don't have (only ones that exist for your loader and version), things that pair with what you have (Fresh Animations when ETF and EMF are present, for example), add-ons and fixes for your mods (searched on Modrinth, ranked by downloads), shaders when Iris or Oculus is in the pack (or a shader loader if not), and resource packs. `--only perf|pairings|addons|shaders|resourcepacks` shows one part.

### optimize

```sh
packbun optimize MyPack.mrpack
packbun optimize MyPack.mrpack --apply -o MyPack-optimized.mrpack
packbun optimize MyPack.mrpack --apply --remove-obsolete
```

Finds duplicates, disabled files, obsolete mods (Phosphor, Starlight on 1.20+...), client-only mods that aren't marked client-only, jars bundled in overrides that are on Modrinth and could be downloads, leftover logs and backups in overrides, big resource packs, and missing performance mods. Also prints Java version, memory and GC flag advice for the pack size. `--apply` writes a copy with the safe fixes.

### search

```sh
packbun search "create addon" --loader neoforge --mc 1.21.1
packbun search bsl --type shader
packbun search "" --type resourcepack --mc 1.21.1 --limit 20   # most downloaded
```

`--type mod|resourcepack|shader|datapack|modpack`, `--source modrinth|curseforge|both`.

### add / remove

```sh
packbun add MyPack.mrpack sodium iris complementary-reimagined
packbun add ./instance cf:238222          # CurseForge project id or slug (needs the key)
packbun remove MyPack.mrpack optifabric
```

`add` takes Modrinth slugs or ids, or a search term (it tells you which project it picked). Required dependencies come along unless you pass `--no-deps`. Both change the pack in place unless you give `-o`. `remove` warns when something else depends on what you remove.

### convert

```sh
packbun convert MyPack.mrpack --to curseforge          # writes MyPack-curseforge.zip
packbun convert MyPack.zip --to modrinth -o MyPack.mrpack
packbun convert ./instance --to modrinth               # folder -> pack
```

Modrinth to CurseForge: each file is fingerprinted and looked up on CurseForge. Files that aren't on CurseForge, or every file when there's no API key, are copied into the pack's overrides, and you get a licence warning listing them. Redistributing someone's mod inside a pack needs their permission or a licence that allows it, so check before you publish.

CurseForge to Modrinth: needs the API key to find out what the manifest's ids are. Files are matched on Modrinth by sha1. The rest go into overrides, or keep their CurseForge download link with `--keep-cf-urls`; Modrinth won't accept such a pack for upload, but it works in launchers. Files whose authors only allow downloads through the CurseForge app are listed and left out.

Overrides (configs and so on) and the loader version are kept.

### server-pack

```sh
packbun server-pack MyPack.mrpack -o server/
packbun server-pack MyPack.mrpack -o MyPack-server.zip --memory 8G
```

Leaves out client-only mods (from the pack's side info, Modrinth data, the jar's own environment field, and a built-in list), resource packs and shaders. Adds `start.sh`, `start.bat` with good Java flags, a README that explains them, and the loader: the Fabric server launcher, or the Forge/NeoForge installer, which the start script runs on first launch. `--no-loader` skips the download. You still have to accept the Minecraft EULA yourself.

### server-flags

```sh
packbun server-flags MyPack.mrpack --memory 8G
packbun server-flags MyPack.mrpack --memory 24G --gc zgc
```

Prints the Java version, flags and start command for a server of this pack, why those, and how to use them: in a terminal, in `user_jvm_args.txt` (NeoForge and Forge 1.17+), or in a hosting panel. `server-pack` writes the same settings into its start scripts and README. The flags were checked against Java 8, 17, 21 and 25.

### install

```sh
packbun install MyPack.mrpack -o ./MyPack
packbun install MyPack.mrpack -o ./MyPack --prism     # Prism Launcher instance
packbun install MyPack.mrpack -o ./server --side server
```

Downloads every file (checking hashes) and writes a ready game folder with overrides applied.

### diff

```sh
packbun diff MyPack-1.0.mrpack MyPack-1.1.mrpack -o CHANGELOG.md
```

Markdown with added, removed and updated mods (with versions), loader and Minecraft changes, and changed config files.

### modlist

```sh
packbun modlist MyPack.mrpack --format md -o MODS.md
packbun modlist MyPack.mrpack --format html -o mods.html
```

Formats: `md`, `html`, `txt`, `csv`, `json`.

### scan

```sh
packbun scan ~/Downloads/*.jar
packbun scan ./instance
```

Looks up each jar or zip on Modrinth (sha1) and CurseForge (fingerprint) and shows what it is. For files that aren't found, it shows what the jar's own metadata says.

### instances

```sh
packbun instances                  # every pack the launchers here have installed
packbun instances --logs           # with their logs and crash reports
packbun instances D:/games/MultiMC/instances
```

Looks in the default places of the Modrinth App, Prism, PolyMC, MultiMC, CurseForge, ATLauncher, GDLauncher, the FTB App, Technic and the Minecraft Launcher, on Linux also their Flatpaks. Prism and MultiMC instance folders moved in their settings are followed. Portable launchers and moved Modrinth folders need a path. It reads folder names, small instance files and the first lines of logs, never launcher databases or account files. The folders it prints work with every other command.

### crash

```sh
packbun crash crash-reports/crash-2026-11-28_12.00.00-client.txt
packbun crash logs/latest.log --pack ./instance
```

Recognises Fabric's incompatible mod set messages, Forge/NeoForge missing dependency lists, duplicate mods, mixin failures, wrong Java version, out of memory, GPU driver crashes and missing classes. It then ranks the mods most likely involved, from the stack trace (jar names in Forge traces, mixin handler names, package names). With `--pack` it maps packages to the exact jar.

```sh
packbun crash ~/.local/share/PrismLauncher/instances/MyPack
```

Give an instance folder and it picks the log itself: a crash report or `hs_err_pid` file from the last session, otherwise `latest.log`. Packed logs (`.log.gz`) work too. If the pack has the [Crash Assistant](https://modrinth.com/mod/crash-assistant) mod, it also uses:

- `logs/stderr_stream.log`, which often holds the one line that explains a silent crash
- `local/crash_assistant/modlist_history`: which mod owns which mixin file, how the session ended, and which mods changed since the last session that ended normally

In the window you can also paste the mclo.gs links that Crash Assistant gives you. Packbun downloads those logs; it never uploads anything.

### cache

```sh
packbun cache          # where it is and how big
packbun cache clear
```

API answers are kept for a few hours to a few days, downloaded files by sha1 for good. The cache lives in the OS cache folder (`%LOCALAPPDATA%\packbun\cache` on Windows, `~/.cache/packbun` on Linux, `~/Library/Caches/packbun` on macOS). Set `PACKBUN_CACHE_DIR` to move it. A cache from when the tool was called Deckhand is taken over on the first start.

## The built-in rules

Conflicts, overlaps, obsolete mods, the performance mod list, pairings and the client-only fallback list are in [src/rules.toml](src/rules.toml). It's plain TOML with comments; add a block and rebuild. A test makes sure the file still parses.

## Renaming the tool

The name lives in one place, [src/brand.rs](src/brand.rs) (the `name!` macro, plus the environment variables). Window title, help text, report headers, the User-Agent and the cache and config folder names all come from there. To rename:

1. Change the strings in `src/brand.rs`. Put the current `DIR_NAME` into `OLD_DIR_NAME`, so the cache moves along.
2. Change `name`, `default-run`, the `[lib]` name and the two `[[bin]]` names in `Cargo.toml`.
3. Rename `installer/windows/packbun.iss` and change its `#define` lines, then the names in `installer/windows/build.ps1`, `installer/linux/*.sh` and `packbun.desktop`.
4. Draw a new `assets/logo-grid.txt`, run `assets/make-icons.ps1`, and change the name in this README.

## Building

You need a Rust toolchain (1.92 or newer; edition 2024) from https://rustup.rs. TLS is rustls and zip support is pure Rust. The window needs OpenGL 2.1 at run time; on Linux it loads the Wayland or X11 libraries your desktop already has.

```sh
cargo build --release                         # packbun and packbun-gui in target/release
cargo build --release --no-default-features   # only the command line
```

Windows installer and portable zip, with [Inno Setup 6](https://jrsoftware.org/isinfo.php): `powershell -ExecutionPolicy Bypass -File installer\windows\build.ps1`. Linux tarball: `sh installer/linux/package.sh`. `target/` is per OS; rebuild when the folder moves between Windows and Linux.

The banner is `docs/art/banner.html`, opened in a browser at 1280x400.

## Tests

```sh
cargo test
cargo clippy --all-targets -- -D warnings
```

The tests build small packs and jars in memory: reader/writer round trips for all three formats, version ranges (Fabric predicates and Maven ranges), the checks, conversion without network, crash log patterns, launcher instance files, Crash Assistant sessions, where a change may be written, and the murmur2 fingerprint against SMHasher's verification value.

For looking at the window from a script there is a development feature, `cargo run --features drive --bin packbun-gui`. It clicks, types and takes screenshots inside the window without the real mouse. The commands are at the top of [src/gui/drive.rs](src/gui/drive.rs). Release builds don't have it.

## Limits

- CurseForge packs can't be checked or converted without an API key; the manifest only has ids.
- `add` on a CurseForge pack with a Modrinth project puts the file in overrides. Use `cf:<id>` to add it as a CurseForge file.
- Quilt server packs get instructions instead of a downloaded loader.
- Recommendations come from Modrinth only.

## Who made this

Packbun is by [cynbun](https://github.com/cynbun): the idea, the look and the bunny, and every call on what it should do and how it should feel. Much of the code was written with an AI coding assistant (Claude) working from those decisions.

Not affiliated with Mojang, Microsoft, Modrinth, CurseForge or any launcher. MIT license, see [LICENSE](LICENSE).
