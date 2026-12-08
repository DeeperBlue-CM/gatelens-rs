# GateLens RS

GateLens is an experimental offline Rust client for the first Guild Wars. The Windows playtest follows a warrior from Ascalon to Lakeside County, through a three-enemy encounter and back to Van for the reward. The client handles terrain, picking, animation, combat and local saves. This is an unofficial reconstruction.

## Build and test

On 64-bit Windows, install Rust with the MSVC toolchain and the Visual Studio C++ build tools. Development was tested with Rust 1.89.0. The dependency versions are pinned in `Cargo.lock`.

```powershell
cargo test --locked --workspace
cargo build --locked --release
```

The public tests use code and synthetic inputs. Four additional terrain tests require the private map identified by the loader. With the data directory configured, run `cargo test --locked -p gatelens-rs -- --ignored` to exercise those tests.

## Run with local data

Gameplay requires the prepared v9 resource set. Set `GATELENS_DATA` to its root, or place the directories below next to the executable. A stock game installation by itself does not have this layout.

| Directory | Expected contents |
| --- | --- |
| `assets/` | `terrain-113021.ffna` and `ground-113021.png` |
| `warrior-assets/`, `ascalon-assets/` | Character model, equipment and their resource manifests |
| `warrior-textures/` | Character atlases and their assembly manifest |
| `weapon-models/`, `weapon-textures/` | Weapon models and diffuse textures |
| `art/` | Models `43045.bin`, `112483.bin`, `112545.bin`, `82023.bin`, `9097.bin` and images `82021.png`, `8957.png`, `9077.png`, `31186.png` |

The nine files in `art/` were embedded in the private v9 binary. The source build reads and verifies the local files at runtime. Use privately held resources you are authorized to use. The repository contains source code only.

```powershell
$env:GATELENS_DATA = (Resolve-Path .\local-data).Path
.\target\release\gatelens-rs.exe
```

Click terrain to move. Hold the right mouse button to look around. Press **G** to travel toward the current objective and **F** to interact nearby. Click an enemy name to approach and attack, or use **Tab** to select a target and **Space** to engage. Press **Esc** to stop attacking. The default profile and log directory is `%LOCALAPPDATA%\GateLens`. Use `--profile PATH` for a separate save.

## Provenance

The Rust code combines public format research with local observations of the original client. This includes native-analysis-exposed animation and format work. The encounter positions and combat values are reconstructed. Game names and data belong to their respective owners.

The map and model readers draw on format research by Jonathan Bjørn Greve and archive documentation from build-wars. See the [GuildWarsMapBrowser project](https://github.com/Jonathan-Greve/GuildWarsMapBrowser), the [gw-dat project](https://github.com/build-wars/gw-dat), and the [reference notices](notices/).
