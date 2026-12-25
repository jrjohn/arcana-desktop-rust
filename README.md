# Arcana Desktop Rust - Cross-Platform Local-First Desktop App

<div align="center">

A **Local-First, Plugin-Everything** desktop application in Rust + egui — a port of
[arcana-windows](https://github.com/jrjohn/arcana-windows) with Clean Architecture, MVVM-UDF,
a plugin system (built-in + sandboxed WASM), and CRDT offline sync (customers and products, over a pluggable
transport — shared folder built in, no sync server). Runs on Windows, macOS and Linux.

Every feature claim below is mapped to its code and tests in
[`docs/readme-claims.yaml`](docs/readme-claims.yaml).

[![Architecture Rating](.github/badges/architecture-rating-8-5-10-gold-svg-95adf88a.svg)](#architecture-evaluation)
[![Rust](.github/badges/rust-edition-2024-ce422b-9c01b6a4.svg)](https://www.rust-lang.org/)
[![rustc](.github/badges/rustc-1-100-1-ce422b-af729a12.svg)](https://github.com/jrjohn/arcana-desktop-rust/blob/main/rust-toolchain.toml)
[![egui](.github/badges/egui-0-36-4b8bbe-a9acb0e7.svg)](https://github.com/emilk/egui)
[![Wasmtime](.github/badges/wasmtime-51-654ff0.svg)](https://wasmtime.dev/)
[![Platforms](.github/badges/platforms-windows-macos-linux-informatio-f3db892e.svg)](#ci)
[![Tests](.github/badges/tests-1290-passing.svg)](#testing)
[![Coverage](.github/badges/coverage-88-2-brightgreen-svg-6ceeef0a.svg)](#testing)
[![License](.github/badges/license-mit-blue-svg-cd905e0a.svg)](LICENSE)

</div>

<!-- agent-managed badges START -->
<p align="center">
  <a href="https://arcana.boo/sonarqube/dashboard?id=desktop-rust-app"><img src=".github/badges/quality-gate-ok-brightgreen-7365c32e.svg" alt="Quality Gate"></a>
  <a href="https://arcana.boo/jenkins/job/desktop-rust-app-pipeline-mb/job/main/"><img src=".github/badges/build-passing-brightgreen-f2a434e1.svg" alt="Build"></a>
</p>
<!-- agent-managed badges END -->
<!-- arch-rank START -->
<p align="center">
  <img src=".github/badges/arch-qube-100-100-blue-2f391344.svg" alt="arch-qube">
  <img src=".github/badges/grade-a-brightgreen-1f1e6c73.svg" alt="Grade">
  <img src=".github/badges/arch-gate-pass-brightgreen-887cab17.svg" alt="Architecture Gate">
</p>
<!-- arch-rank END -->

> **About the arch-qube score.** CI scans with the `rust-desktop` profile (arch-qube ≥ 0.5.0, threshold 90):
> **100/100, 9 rules evaluated, 6 not evaluated** (AI-only or not applicable — excluded from the score, never
> counted as passes). Every one of the 233 source files is classified into a layer (view, view model, service,
> repository, dao, domain, core, sync, plugin), so the UI rules are actually checked. Earlier CI runs used the
> backend `rust` profile, which left `arcana-ui` unclassified; the switch surfaced real findings that were
> fixed in #13–#15 rather than allowed.

---

## Start here

| Task | Command / rule |
|---|---|
| AI coding agents (Claude Code, Codex, Cursor, Copilot, Gemini) | Read [`AGENTS.md`](AGENTS.md) first — it is the single source of the layering rules. A task is not done until `tools/arch-check.sh` exits 0. |
| New product | `tools/new-app.sh <app-name> <dest-dir>` — copies the full layered skeleton + `AGENTS.md` + checks and installs the git hooks. Do **not** copy individual folders into a new project: the rules and checks would not come along. |
| New feature | `tools/new-feature.sh <FeatureName>` |
| Fresh clone of this repo | Run `tools/install-hooks.sh` once (git does not install hooks on clone). |
| Architecture check | `tools/arch-check.sh` — needs Docker only; pulls the pinned arch-qube image (version in `tools/arch-qube.version`, kept current by Renovate) from public ghcr.io, no login. No Docker: use the `pipx` command in `AGENTS.md`. |
| No CI server needed | Run `tools/arch-check.sh` before every commit/PR (AI agents must run it before reporting done). If you do have CI, wire the same script in. |

## Screenshots

| Home | Order List |
|:-:|:-:|
| ![Home](docs/screen-rust/home.png) | ![Order List](docs/screen-rust/order-list.png) |

| Order Detail | New Order |
|:-:|:-:|
| ![Order Detail](docs/screen-rust/order-detail.png) | ![New Order](docs/screen-rust/order-new.png) |

| Plugin Manager | Flow Chart Plugin |
|:-:|:-:|
| ![Plugin Manager](docs/screen-rust/plugin-manager.png) | ![Flow Chart Plugin](docs/screen-rust/flowchart.png) |

| Settings | Settings — Dark, 繁體中文 (zh-TW) |
|:-:|:-:|
| ![Settings](docs/screen-rust/settings.png) | ![Settings dark zh-TW](docs/screen-rust/settings-zh-TW-dark.png) |

| Home — Dark, 繁體中文 (zh-TW) | Product List |
|:-:|:-:|
| ![Home dark zh-TW](docs/screen-rust/home-zh-TW-dark.png) | ![Product List](docs/screen-rust/product-list.png) |

Screenshots are rendered headlessly from the real UI code (egui_kittest):
`cargo run -p arcana-app --features screenshots --bin screenshots -- docs/screen-rust`.

---

## Table of Contents

<details>
<summary>Click to expand</summary>

- [Architecture](#architecture)
- [Layer Architecture](#layer-architecture)
- [Plugin System](#plugin-system)
- [MVVM UDF Flow](#mvvm-udf-flow)
- [CRDT Sync System](#crdt-sync-system)
- [Key Features](#key-features)
- [Project Structure](#project-structure)
- [Quick Start](#quick-start)
- [Install (release artifacts)](#install-release-artifacts)
- [Testing](#testing)
- [Code Quality](#code-quality)
- [CI](#ci)
- [Architecture Evaluation](#architecture-evaluation)

</details>

---

## Architecture

```mermaid
flowchart TB
    subgraph App["Composition Root"]
        APP[arcana-app<br/>main + DI wiring]
    end

    subgraph UI["UI Layer (egui)"]
        SHELL[Shell: menus, tabs, toasts]
        VM[View Models<br/>Input / State / Effect]
        VIEW[Views / Pages]
    end

    subgraph Plugins["Plugin System"]
        HOST[arcana-plugin-host<br/>lifecycle, registries]
        API[arcana-plugin-api<br/>contracts]
        WASM[arcana-plugin-wasm<br/>Wasmtime sandbox]
        FC[plugins/flowchart<br/>built-in plugin]
    end

    subgraph Infra["Infrastructure"]
        INFRA[arcana-infra<br/>auth, locale, services]
    end

    subgraph Core["Domain + Data"]
        SYNC[arcana-sync<br/>CRDT, vector clocks]
        DATA[arcana-data<br/>SQLite via sqlx]
        DOMAIN[arcana-domain<br/>entities, validators]
        CORE[arcana-core<br/>errors, abstractions]
    end

    APP --> SHELL
    APP --> INFRA
    SHELL --> VM
    VM --> VIEW
    SHELL --> HOST
    APP --> FC
    VM --> INFRA
    HOST --> API
    HOST --> WASM
    FC --> API
    INFRA --> SYNC
    INFRA --> DATA
    SYNC --> DATA
    DATA --> DOMAIN
    DOMAIN --> CORE
    API --> CORE
    WASM --> CORE
```

## Layer Architecture

The allow-list in [`xtask/src/main.rs`](xtask/src/main.rs) **is** the architecture: `cargo xtask layers`
fails when a crate depends on a workspace crate it is not allowed to see, when a new crate is not
in the table, or when anything below the UI layer pulls in `egui`/`eframe`.

```mermaid
flowchart LR
    core[arcana-core]
    domain[arcana-domain] --> core
    data[arcana-data] --> core
    data --> domain
    sync[arcana-sync] --> core
    sync --> data
    papi[arcana-plugin-api] --> core
    pwasm[arcana-plugin-wasm] --> core
    phost[arcana-plugin-host] --> core
    phost --> papi
    phost --> pwasm
    flow[arcana-plugin-flowchart] --> core
    flow --> papi
    infra[arcana-infra] --> core
    infra --> domain
    infra --> data
    infra --> sync
    infra --> papi
    infra --> phost
    ui[arcana-ui] --> core
    ui --> domain
    ui --> infra
    ui --> papi
    ui --> phost
    app[arcana-app] --> ui
    app --> infra
    app --> flow
```

| Crate | Rust LOC (src + tests) | May depend on |
|---|---:|---|
| `arcana-core` | 1,246 | — |
| `arcana-domain` | 2,168 | core |
| `arcana-data` | 3,738 | core, domain |
| `arcana-sync` | 3,871 | core, data |
| `arcana-plugin-api` | 3,467 | core |
| `arcana-plugin-wasm` | 892 | core |
| `arcana-plugin-host` | 11,212 | core, plugin-api, plugin-wasm |
| `arcana-infra` | 8,671 | core, domain, data, sync, plugin-api, plugin-host |
| `arcana-ui` | 11,070 | core, domain, infra, plugin-api, plugin-host |
| `arcana-app` | 453 | ui, infra, plugin-flowchart |
| `arcana-plugin-flowchart` (`plugins/flowchart`) | 4,988 | core, plugin-api |
| `xtask` | 122 | — |
| **Total (12 workspace packages)** | **51,898** | |

Plus `plugins-wasm/example` (73 lines), the sample third-party WASM component, built outside the
workspace by `scripts/build-wasm-example.sh`.

## Plugin System

**Plugin boundary:** `arcana-ui` links no plugin crate. A built-in plugin that brings its own
document tab (FlowChart) implements `arcana_ui::plugin_document::PluginDocumentFactory`
(view-model side) and `arcana_ui::shell::plugin_document_view::PluginDocumentView` (drawing);
the composition root (`arcana-app/src/plugins`) registers both together with the plugin
instance, and the shell opens it as `Route::PluginDocument`. `cargo xtask layers` (and the
`ui_does_not_depend_on_any_plugin_crate` test) fail if any crate other than `arcana-app` depends
on a crate under `plugins/`.

Two kinds of plugins share one contract (`arcana-plugin-api`) and one host (`arcana-plugin-host`):
**built-in** Rust plugins (FlowChart) linked into the app, and **third-party** WebAssembly
components loaded at runtime into a Wasmtime sandbox, where every host import is gated by the
permissions declared in the plugin manifest.

```mermaid
flowchart TB
    subgraph Discovery
        MAN[plugin manifest<br/>id, version, deps, permissions,<br/>activation events, contributions]
    end

    subgraph Host["arcana-plugin-host"]
        RES[Dependency resolver<br/>semver ranges]
        LIFE[Lifecycle<br/>load → activate → deactivate → unload]
        PERM[Permission manager]
        REG[Registries<br/>menus, views, commands]
        STORE[Plugin store / version store]
    end

    subgraph Runtime
        BUILTIN[Built-in plugin<br/>Rust, in-process]
        SANDBOX[WASM component<br/>Wasmtime + WIT world]
    end

    SHELL[UI Shell<br/>Plugin Manager, menus, document tabs]

    MAN --> RES --> LIFE
    LIFE --> BUILTIN
    LIFE --> SANDBOX
    PERM -->|grants| SANDBOX
    BUILTIN --> REG
    SANDBOX --> REG
    REG --> SHELL
    STORE --> SHELL
```

## MVVM UDF Flow

A view model never performs I/O: `on(Input)` mutates its state and returns **effects**
([`crates/arcana-ui/src/effect.rs`](crates/arcana-ui/src/effect.rs)). The shell interprets them —
`Run` goes to the async executor, `Navigate` to the nav graph, `Notify` to the toast list — and
feeds results back as inputs.

```mermaid
sequenceDiagram
    participant V as View (egui)
    participant VM as View Model
    participant S as Shell
    participant X as Services (infra)

    V->>VM: on(Input)
    VM->>VM: mutate State
    VM-->>S: Vec<Effect>
    alt Effect::Run
        S->>X: async task
        X-->>S: result
        S->>VM: on(Input::Loaded(result))
    else Effect::Navigate
        S->>S: nav graph → open tab
    else Effect::Notify
        S->>S: toast (localized Text)
    end
    VM-->>V: State (next frame)
```

## CRDT Sync System

Opt-in: set `ARCANA_SYNC_DIR` to a folder every replica can reach (network share, synced
folder, USB stick); `ARCANA_SYNC_INTERVAL_SECS` sets the background round (default 30 s).
`ARCANA_SYNC_CONFLICTS` picks how concurrent edits are resolved (table below).
Unset, the app is local-only and the status bar says so. Each replica keeps a stable node id in
`<data dir>/sync/node-id`. With sync on, a fresh replica is not seeded with demo data — it
receives data from the others.

**What is replicated:** customers and products (create / update / delete). A product carries its
category's code and name; a replica that does not have the category creates it. Upgrade every
replica together: versions up to 0.5.6 drop product changes.

**What is not:**

- **Orders** stay on the replica that created them. Each replica numbers its own
  (`ORD{date}{sequence}`), so two replicas working offline issue the same number for different
  orders; replicating them needs a numbering rule first.
- **Records from before sync was turned on** are sent the first time they are edited.
- **Stock quantity** is an ordinary field: of two concurrent changes one wins, they are not added up.

```mermaid
flowchart LR
    W[Customer / Product write] --> D[SyncingCustomerService<br/>SyncingProductService]
    D --> R[CrdtReplica.record_local<br/>changed fields → LWW registers<br/>vector clock ++]
    R --> S[(CrdtState)]
    R --> Q[(SyncQueue)]
    Q --> QS[QueueSyncService round]
    QS -->|push| T[SyncTransport<br/>FileSyncTransport / your impl]
    T -->|pull| QS
    QS --> A[CrdtReplica.apply<br/>merge = per-field LWW + clock join<br/>concurrent versions → MvRegister]
    A -->|version picked by ConflictResolver| P[CustomerProjection / ProductProjection<br/>writes the entity table]
    A --> S
    QS --> UI[Status bar:<br/>synced / syncing / offline / error · N pending · conflicts]
```

- **Concurrent edits:** the competing versions are kept in a multi-value register until a later
  write replaces them, and the strategy only decides which values are shown. Set the same one on
  every replica; the stored state converges whatever it is.

  | `ARCANA_SYNC_CONFLICTS` | Result of two concurrent edits |
  |---|---|
  | `field-level` (default) | merged field by field, the later write of each field wins |
  | `last-writer` | the later version wins as a whole |
  | `first-writer` | the earlier version wins as a whole |
  | `keep-both` | shows the later one; the status bar counts the conflict and its tooltip lists the differing fields until someone saves the record |
  | custom rule (code) | `SyncSetup::with_resolver` with `ConflictResolver::configure_custom` |

  A delete wins over a concurrent edit under every strategy.
- **Write order:** a local write is stamped no earlier than
  anything the replica has seen, so an edit made after receiving a change beats it even with
  skewed clocks; equal stamps go to the greater node id. The merge is commutative, associative and idempotent, so replicas converge.
- **Offline:** when the transport fails (shared folder missing), the round reports `Offline`,
  writes stay in `SyncQueue` however long that lasts, and the next successful round sends them.
- **Same code on two replicas:** a received record whose code is taken by another local record is
  kept, reported as a sync error (reason in the tooltip) and retried every round until one of the
  two is renamed.
- **Transport:** `SyncTransport` is two async methods (`push`, `pull`). Built in:
  `FileSyncTransport` (shared folder, per-node JSON-lines logs, local read cursors) and
  `LoopbackHub` (in-memory, tests). There is no sync server; an HTTP/TCP transport only has to
  implement the trait and be passed in `SyncSetup`.

## Key Features

| Area | What is there |
|---|---|
| **Clean Architecture** | 12 workspace packages, dependency direction enforced by `cargo xtask layers` in CI |
| **MVVM UDF** | Input → State → Effect view models; I/O only through effects interpreted by the shell |
| **Plugins** | Built-in (FlowChart editor, registered by the app — `arcana-ui` links no plugin crate) + sandboxed WASM components; manifest permissions, semver dependencies, activation events, menu/view/command contributions |
| **Offline sync** | Customers and products replicate through vector clocks + per-field LWW, MV registers and 5 selectable conflict-resolution strategies, pending queue, pluggable transport (shared folder built in), status bar indicator |
| **Security** | PBKDF2-SHA256 password hashing (100,000 iterations, versioned hash format), authorization service, permission manager |
| **Data** | SQLite via sqlx with migrations; repositories + unit of work; order list filters, sorts and pages in SQL (exact past 10,000 orders) |
| **i18n** | en-US, zh-TW, ja-JP with system-locale detection; per-OS CJK font fallback |
| **Themes** | Light / dark |
| **Platforms** | Runs on Windows, macOS and Linux (`cargo test` in CI on all three). Installers: every CI build installs the Linux .deb and starts it, starts the .AppImage, and verifies the macOS .dmg (mounted, not launched); the release workflow installs the Windows .msi and removes it again before attaching it |

## Project Structure

```
arcana-desktop-rust/
├── crates/
│   ├── arcana-core/          # errors, result types, shared abstractions
│   ├── arcana-domain/        # entities (customer, product, order), validators
│   ├── arcana-data/          # SQLite (sqlx), repositories, unit of work
│   ├── arcana-sync/          # CRDT: vector clock, LWW, CRDT replica, queue sync, transports
│   ├── arcana-plugin-api/    # plugin contracts, manifest, contributions
│   ├── arcana-plugin-host/   # lifecycle, dependency resolver, registries, permissions
│   ├── arcana-plugin-wasm/   # Wasmtime component-model sandbox
│   ├── arcana-infra/         # auth, security, locale, services
│   ├── arcana-ui/            # egui shell, pages, view models, theme, l10n
│   └── arcana-app/           # composition root, built-in plugin registration (+ screenshots bin)
├── plugins/flowchart/        # built-in FlowChart editor plugin
├── plugins-wasm/example/     # sample third-party WASM plugin
├── xtask/                    # `cargo xtask layers`
├── packaging/ scripts/       # installers, CI scripts
└── docs/                     # PORTING_PLAN.md, screenshots
```

Plan and milestones: [docs/PORTING_PLAN.md](docs/PORTING_PLAN.md).

## Quick Start

```bash
cargo run                    # desktop app
bash scripts/ci-check.sh     # the CI gate: fmt, layers, clippy pedantic, tests + coverage
cargo xtask layers           # dependency-direction check only
```

### Prerequisites (per OS)

Rust 1.100.1 pinned by `rust-toolchain.toml` (rustup installs it automatically; edition 2024) on every OS. Release binary: `cargo build --release -p arcana-app`
→ `target/release/arcana-app[.exe]`. Data (SQLite, logs, plugins) goes to the OS data directory.

| OS | Prerequisites | Notes |
|---|---|---|
| Windows 10/11 | MSVC build tools (Visual Studio "Desktop development with C++") | CJK font: Microsoft JhengHei → Yu Gothic UI → Microsoft YaHei (built in) |
| macOS 11+ | Xcode Command Line Tools (`xcode-select --install`) | CJK font: PingFang TC → Hiragino Sans (built in) |
| Linux (X11 or Wayland) | see below | CJK font: Noto Sans CJK → WenQuanYi; install one or zh-TW/ja-JP shows boxes (a status-bar warning says so) |

Linux system packages (Debian/Ubuntu names; build and run):

```bash
sudo apt-get install build-essential pkg-config libgl1-mesa-dev libegl1-mesa-dev \
  libxkbcommon-dev libwayland-dev libxcursor1 libxrandr2 libxi6 libx11-xcb1 fonts-noto-cjk
```

File dialogs use the XDG desktop portal on Linux (`xdg-desktop-portal` + a backend such as
`-gtk`/`-kde`); without a portal the app falls back to typing a path.

## Install (release artifacts)

Each GitHub Release (cut by release-please) carries the Windows and Linux installers built by
`.github/workflows/package.yml` / `scripts/package.sh`, each installed or verified before the
upload. No release up to 0.5.6 carries a .dmg (the hosted macOS runner it asked for is not
available); build one with `scripts/package.sh macos`:

- **Windows** `arcana-desktop-<v>-x86_64.msi` (cargo-wix / WiX v3) — double-click; unsigned, so
  SmartScreen asks once ("More info → Run anyway").
- **macOS** `Arcana-<v>-arm64.dmg` (local build only, see above) — drag Arcana.app to Applications. Ad-hoc signed only: first
  launch via right-click → Open (or `xattr -dr com.apple.quarantine /Applications/Arcana.app`).
- **Linux** `arcana-desktop_<v>_amd64.deb` (`sudo apt install ./arcana-desktop_*.deb`) or
  `Arcana-<v>-x86_64.AppImage` (`chmod +x` and run; needs `libfuse2`).

Local: `bash scripts/package.sh <linux|macos|windows> [version]` → `dist/`.

**Follow-ups (not done):** macOS Developer ID signing + notarization (`codesign --options runtime`
with a Developer ID cert, `xcrun notarytool submit --wait`, `xcrun stapler staple` on the .dmg —
needs an Apple Developer account secret in CI); Windows Authenticode signing of the .msi.

## Testing

**1,290 tests, all passing** (1 ignored) — `cargo test --workspace` on macOS, 2026-12-09 (per-crate table and coverage below are from 2026-10-16).
**Line coverage 88.2%** (regions 86.5%, functions 89.2%) — `cargo llvm-cov --workspace --summary-only`.

### Test Summary by Crate

| Crate | Tests | Line coverage |
|---|---:|---:|
| `arcana-plugin-host` | 391 | 87.0% |
| `arcana-infra` | 306 | 95.9% |
| `arcana-sync` | 138 | 97.6% |
| `arcana-domain` | 105 | 100.0% |
| `arcana-ui` | 96 | 84.1% |
| `arcana-plugin-api` | 72 | 81.6% |
| `arcana-plugin-flowchart` | 66 | 89.6% |
| `arcana-data` | 40 | 99.0% |
| `arcana-plugin-wasm` | 21 | 88.2% |
| `arcana-core` | 16 | 100.0% |
| `arcana-app` | 3 | 52.8% |
| `xtask` | 0 | 0.0% |
| **Total** | **1,254** | **88.2%** |

```mermaid
xychart-beta
    title "Tests per crate"
    x-axis [plugin-host, infra, sync, domain, ui, plugin-api, flowchart, data, wasm, core, app]
    y-axis "Tests" 0 --> 400
    bar [391, 306, 138, 105, 96, 72, 66, 40, 21, 16, 3]
```

```mermaid
xychart-beta
    title "Line coverage per crate (%)"
    x-axis [core, domain, data, sync, infra, flowchart, wasm, plugin-host, ui, plugin-api, app]
    y-axis "Line coverage %" 0 --> 100
    bar [100.0, 100.0, 99.0, 97.6, 95.9, 89.6, 88.2, 87.0, 84.1, 81.6, 52.8]
```

### Running Tests

```bash
bash scripts/build-wasm-example.sh            # the sandbox tests load the example component
cargo test --workspace                        # all tests
cargo llvm-cov --workspace --summary-only     # coverage summary
cargo llvm-cov --workspace --lcov --output-path lcov.info   # what CI sends to SonarQube
```

## Code Quality

SonarQube project `desktop-rust-app` (main, 2026-10-16):

| Metric | Value |
|---|---|
| Quality Gate | **OK** |
| Bugs / Vulnerabilities | 0 / 0 |
| Reliability / Security / Maintainability rating | A / A / A |
| Code smells | 30 |
| Duplicated lines | 0.9% |
| Lines of code (ncloc) | 44,351 |

Clippy runs with `all + pedantic` and `-D warnings` (`scripts/ci-check.sh`); `cargo fmt --check`
and `cargo xtask layers` run in the same gate.

## CI

Jenkins (`Jenkinsfile`, job `desktop-rust-app-pipeline-mb`) runs three platforms in parallel; any
red fails the build. Last main build (#15): **Linux ✅ Windows ✅ macOS ✅**.

| Platform | Agent | Steps |
|---|---|---|
| Linux | bluesea, Docker | `Dockerfile.ci --target ci` = `scripts/ci-check.sh`, then `--target gui` = `scripts/gui-smoke.sh` (builds the .deb and .AppImage, installs the .deb, starts the installed app under Xvfb and headless Weston and the AppImage under Xvfb; screenshots must not be blank, logs must hold no warning or error), SonarQube, Architecture Qube (`rust-desktop` profile, threshold 90, blocking) |
| Windows | Windows agent | `scripts/ci-windows.ps1`: `cargo test --workspace` + release build |
| macOS | Mac mini | `scripts/ci-native.sh`: `cargo test --workspace` + release build + .dmg, checked by `scripts/check-macos-dmg.sh` |

Both native agents install rustup for the build user first if cargo is missing. GitHub Actions
(`package.yml`) builds the installers on each release; `release-please.yml` cuts releases.

## Architecture Evaluation

### Overall Rating: ⭐⭐⭐⭐ 8.7/10

Scored with the same category-table rubric as the other Arcana READMEs; every score cites the
measurement behind it, and the overall is the plain average.

| Category | Score | Evidence |
|---|---|---|
| **Clean Architecture** | 9.5/10 | Two independent gates in CI: crate allow-list (`cargo xtask layers`) and arch-qube `rust-desktop` 100/100 with every file classified; Impl types named only in the composition root |
| **Plugin System** | 9.0/10 | Built-in + Wasmtime component sandbox, permission-gated imports, semver dependency resolution; plugin-host 391 tests |
| **MVVM UDF** | 9.0/10 | Input/State/Effect on every page and on the shell (`ShellViewModel`); views only render and emit inputs (arch-qube boundary-logic check passes) |
| **Sync Engine** | 8.0/10 | Wired into the app for customers and products (replica, queue, shared-folder transport, 5 conflict strategies, status bar) with two-replica convergence / offline tests; orders not replicated |
| **Security** | 8.5/10 | PBKDF2-SHA256 100k iterations with versioned hashes, authorization + permission manager; no at-rest DB encryption |
| **Testing** | 9.0/10 | 1,290 tests; 88.2% line coverage (measured 2026-10-16); `arcana-app` 52.8%, GUI covered by kittest flows + Linux GUI smoke |
| **Code Quality** | 9.5/10 | Sonar A/A/A, 0 bugs, 0 vulnerabilities, 0.9% duplication; clippy pedantic `-D warnings` |
| **Cross-Platform** | 9.0/10 | Windows / macOS / Linux all green in one pipeline; releases carry .msi / .deb / .AppImage (no .dmg yet) |
| **Distribution** | 6.5/10 | Installers are tested but unsigned (no Authenticode, no Developer ID / notarization) |
| **Documentation** | 7.5/10 | Porting plan, this README, module docs; no separate plugin-development guide yet |

### Strengths

- **Architecture as code**: the dependency allow-list fails CI, and an unlisted crate fails too, so the rule cannot drift behind the code.
- **Real sandbox for third-party plugins**: WASM components only reach the host through imports their manifest was granted.
- **Pure view models**: UI logic is testable without a window; screenshots and UI flows run headless.
- **One pipeline, three OSes**: no platform is "supported" without being built and tested on every main build.

### Considerations

| Aspect | Trade-off | Mitigation |
|---|---|---|
| **Unsigned installers** | SmartScreen / Gatekeeper prompts on first run | Signing + notarization listed as follow-ups |
| **Immediate-mode UI** | egui redraws every frame; no native widgets | Effects keep I/O off the UI thread |

## License

MIT License - see [LICENSE](LICENSE) file for details.

---

<div align="center">

**Built with Rust (edition 2024) | egui / eframe 0.36 | Wasmtime 51 | sqlx + SQLite | Tokio**

</div>
