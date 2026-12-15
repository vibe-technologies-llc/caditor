# CLAUDE.md

## Project

caditor is a parametric CAD application for Linux and Windows, written in Rust (edition 2024)
with wgpu for rendering, on its own B-rep kernel and constraint solver. Licensed AGPL-3.0-only.
User experience and never losing the user's work outrank everything else; see
`.claude/rules/ux.md` and `.claude/rules/reliability.md`.

## Commands

```sh
cargo run -p caditor
cargo xtask check [--changed] [--windows]
cargo xtask fmt | lint [--windows] | test [-- <nextest args>] | deny
cargo nextest run -p <crate> <test_name>
packaging/build-release.sh --snapshot
```

`cargo xtask check` is the gate before a push: `rust-formatter --check`, clippy, `cargo deny` and
the tests, each the line CI runs, one line of output per step with the rest kept under
`target/xtask/` (`-v` streams it). `--changed` narrows lint and test to the packages changed since
`origin/master` (`--since <rev>` picks another base) and those depending on them, plus the
conventions tests (`xtask.md`). `--locked` and `--keep-going` pass through.

`rust-formatter` formats `.rs` and `.toml` and replaces `cargo fmt`. `cargo xwin` lints the Windows
build from Linux; its wine tests cannot rename over an open file (journals rely on it), so Windows
CI is the real check. Offscreen render tests skip without a GPU adapter unless
`CADITOR_REQUIRE_GPU=1`. Tests run under cargo-nextest (`cargo install cargo-nextest --locked`,
`.config/nextest.toml`), one process per test, binaries overlapping; plain `cargo test --workspace`
still passes but runs the binaries one after another. Build profiles and what a test build compiles:
`build.md`. Interface screenshots: the `ui-screenshots` skill. CI, cargo-deny and fuzzing: `ci.md`.

## Architecture

The Cargo workspace is `crates/*`; dependencies point one way, listed here by what each crate uses
inside the workspace.

| Crate | Role | Uses |
| --- | --- | --- |
| `caditor-geometry` | f64 math vocabulary: `glam` aliases, `Maths` (the pure-Rust `libm` trig the kernel uses), `Plane`, `Ray`, `Aabb`, rigid transforms. | none |
| `caditor-expression` | `Quantity` (mm and degrees with a `Dimension`) and expressions over parameters. | none |
| `caditor-sketch` | 2D sketches on a `Plane`: entities, constraints and its own solver; the unit-free dimension layout the canvas and drawing export share. | expression, geometry |
| `caditor-kernel` | Own B-rep kernel (no truck, no OpenCascade): curves, surfaces, topology, tessellation, naming, profiles, booleans, blends, shells, patterns, hidden lines. | geometry |
| `caditor-lettering` | Letter outlines in the bundled Inter: font reading, kerning, merging a glyph's overlapping contours, one-line layout; shared by SVG import and sketch text. | geometry, kernel |
| `caditor-step` | STEP (ISO 10303-21, AP214) writing and reading of kernel solids. | expression, kernel, geometry |
| `caditor-zstd` | Safe wrapper over the pure-Rust zstd port; one of the three crates with `unsafe`. | none |
| `caditor-windows` | Safe wrappers over the Win32 calls nothing else offers safely; a crate with `unsafe`, empty off Windows. | none |
| `caditor-wayland` | Safe Wayland protocol work on winit's own connection (files dragged onto the window, the window's `xdg-foreign` export for portal dialogs); the third crate with `unsafe`, empty off Unix. | none |
| `caditor-document` | The parametric model: parameters, feature tree, transactions, undo, recompute worker. | expression, geometry, kernel, lettering, sketch, zstd |
| `caditor-file` | Persistence: binary container, version history, recovery journal, preferences, DXF/SVG/STEP and STL/OBJ/3MF mesh import, reference picture decoding, STL/3MF/OBJ/glTF/STEP/PNG and DXF/SVG drawing export. | document and everything it uses, step, zstd (windows on Windows) |
| `caditor-checks` | Generators and invariant checks shared by `cargo test` and the fuzz targets: random documents, sketches and profiles, soundness of solids, seeded property suites. | document, expression, file, geometry, kernel, sketch, step |
| `caditor-cloud` | Cloud services behind one `Provider` abstraction (Fusion 360 first): OAuth with PKCE, a rustls transport, project listing and design conversion to STEP. | none |
| `caditor-ai` | Pure-Rust streaming LLM client for Anthropic Claude, Google Gemini, OpenAI GPT and custom OpenAI-compatible endpoints on the workspace's rustls transport. | none |
| `caditor-notices` | Release tool: writes `THIRD-PARTY-NOTICES.txt` from `cargo metadata` and the font licences. | none |
| `caditor-xtask` | The check runner behind `cargo xtask`: CI's format, clippy, deny and test lines, narrowed to what changed. | none |
| `caditor-render` | wgpu viewport, camera, GPU picking, reference pictures, image export; no winit or document dependency. | geometry (windows on Windows) |
| `caditor-desktop` | The desktop around the window, apart from the app so its D-Bus code compiles beside the model crates: file dialogs through the XDG portal or rfd, the desktop's contrast and motion settings, opening the browser, showing a file in its folder, the window's Wayland export for portal dialogs, the system keyring. | ai, cloud (wayland on Unix, windows on Windows) |
| `caditor-ui` | The interface's foundation, apart from the app so it compiles beside the model crates: theme and contrast checks, fonts and icon glyphs, the widget kit, dialog parts, panel layout, canvas chrome and the scene palette. | lettering, render |
| `caditor` | The winit/egui application: UI, commands, sketch editing, file workflow, Home and the cloud manager; the headless MCP server. | ai, cloud, desktop, document, expression, file, geometry, kernel, lettering, render, sketch, ui (wayland on Unix, windows on Windows; checks as a dev-dependency) |

Platform code is a `cfg(unix)`/`cfg(windows)` pair behind one interface; Windows specifics are in
`windows.md`.

Invariants across crates:

- The world is Z-up and model data is f64; conversion to f32 happens only at the GPU boundary.
  Display mesh normals, a display attribute, are packed in the kernel (`kernel-tessellation.md`).
- Entities, constraints, parameters and features have stable IDs (`EntityId`, `ConstraintId`,
  `ParameterId`, `FeatureId`) from a per-container counter: never reused, never positional.
  Generated topology is named from the feature that made it (`FaceName`, `EdgeName`). Anything
  referencing model geometry keeps this property, since positional naming is the root of FreeCAD's
  topological naming failures.
- The document changes only through `Document::apply` of a `Transaction`; the UI returns `Action`s
  and never mutates the model directly.
- Kernel operations are valid or an error, never a bad solid or a panic.

## Releases

A `v<version>` tag builds (`release.yml`) a `.tar.zst` with installer on Ubuntu 22.04, a `.deb`, an
`.rpm` and an AppImage from that archive, and a per-user MSI on Windows, and publishes a GitHub
release. `packaging/` (and `packaging/windows/` for WiX) holds the sources and scripts;
`docs/RELEASING.md` has the choices and steps.

## Roadmap

`docs/ROADMAP.md` indexes what remains; entries sit beside it by kind: `FEATURES.md`, `BUGS.md`
(wrong results and refusals), `PERFORMANCE.md`, `PLATFORMS.md`, `CHECKS.md`, `DECISIONS.md`. Check
them before new work. They list only what remains: the change implementing an entry deletes it, a
new finding goes into its kind's file, a resolved decision is removed once recorded in the rules
file covering it.

## Skills

`.claude/skills/ui-screenshots`: render the interface headlessly or capture the running app, to see a
UI change before and after.

## Rules

Design detail lives in `.claude/rules/`, each file loading only for its `paths:`. A change making a
rule false updates it in the same commit; a change to what the user sees updates its page of the
user guide (`crates/caditor/guide/`, `app.md`). `conventions_tests.rs` fails on a source file no
rule's `paths:` covers, a rules file with nothing under its title and one missing from this table.

| File | Covers |
| --- | --- |
| `ux.md`, `reliability.md` | UX requirements and the FreeCAD failure modes to avoid; crash and data-loss policy (always loaded). |
| `rust-style.md`, `dependencies.md`, `ci.md` | Formatting, imports, collections, `unsafe`; dependency declaration; CI, cargo-deny, fuzzing. |
| `build.md` | Build profiles, what a test build compiles and why, the nextest runner, its groups and overrides. |
| `expression.md`, `zstd.md`, `windows.md`, `wayland.md` | Quantities, units and the expression language; the zstd wrapper's `unsafe` boundary; Windows: the Win32 boundary, files, app and MSI; the Wayland boundary and files dropped on Wayland. |
| `sketch.md`, `sketch-solver.md` | Sketch entities, constraints and operations; the solver, DOF and conflict diagnosis. |
| `kernel.md`, `kernel-tessellation.md`, `kernel-naming.md`, `kernel-profile.md`, `kernel-intersect.md`, `kernel-operations.md`, `kernel-hidden-lines.md` | Kernel base (the geometry crate, tolerances, curves, surfaces, topology); tessellation; topology names and references; profile regions; intersections; extrude, revolve, booleans, blends, shells, patterns; vector hidden lines, silhouettes and a body's outer outline. |
| `lettering.md` | The letter outlines crate: Inter's faces, kerning, overlap merging, line layout in cap heights. |
| `step-write.md`, `step-read.md` | STEP writing; the Part 21 parser and `read_step`. |
| `document.md`, `document-recompute.md` | Transactions, undo, model parameters, every feature kind; recompute caching, failure containment, the worker. |
| `file-format.md`, `file-journal.md`, `file-import-export.md` | Container, version history, atomic saving; recovery journal, storage worker, preferences; DXF, SVG, STEP and mesh import, model, image and drawing export, parameter files. |
| `drawings.md` | Technical drawings: the model's drawings, standard views from hidden lines, the ISO sheet and title block, PDF, SVG and DXF sheet export, the Drawings panel. |
| `cloud.md` | Home, the opt-out cloud services and the Fusion 360 import: the `Provider` abstraction, Autodesk sign-in and conversion, the service, the manager. |
| `checks.md` | The checks crate: seeded property suites, the generators it shares with the fuzz targets, coverage floors. |
| `notices.md` | The third-party notices file: which crates and fonts it lists, where the texts come from, how packages install it. |
| `xtask.md` | The check runner (`cargo xtask`): its tasks, kept output, and how `--changed` picks packages. |
| `mcp.md` | The headless MCP server (`caditor mcp`): JSON-RPC reader, session, tools, references, files and resources. |
| `assistant.md` | In-editor AI assistant chat UI, `caditor-ai` streaming clients, local CLI wrappers, keyring API keys and the live loopback MCP bridge. |
| `render.md` | Frames, devices, graphics settings, precision, depth, picking, navigation. |
| `app.md`, `app-look.md`, `app-modelling.md`, `app-files.md`, `app-input.md`, `app-sketching.md`, `app-tests.md` | App shell, `Model` and `Action`s, the user guide; theme, widgets, panels, feature tree; modelling tools; file workflow and preferences; input, commands and keymap; sketch editing; the headless UI test harness. |
