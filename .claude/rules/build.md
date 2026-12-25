---
paths:
  - "Cargo.toml"
  - "crates/*/Cargo.toml"
  - ".config/**"
  - ".cargo/config.toml"
---

# Builds and test runs

A full test run must leave the machine usable: it once froze a 16-core, 30 GB desktop. Each choice
below is measured; keep the measurements in mind before undoing one.

## Profiles (root `Cargo.toml`)

- `dev` keeps `debug = "line-tables-only"` for workspace crates and `debug = false` for every
  dependency (`[profile.dev.package."*"]`): backtraces still name our lines, while objects stay
  smaller and links faster and lighter.
- The workspace crates whose tests do heavy geometry computation (`caditor-geometry`,
  `caditor-kernel`, `caditor-sketch`) build at `opt-level = 3` in `dev` (`[profile.dev.package.*]`),
  while the orchestration and format crates (`caditor-expression`, `caditor-document`,
  `caditor-file`, `caditor-step`, `caditor-lettering`) build at `opt-level = 1`: dropping those five
  from 3 to 1 cut `caditor-document` lib from 42 s to 26 s and `caditor-file` lib from 56 s to 36 s
  on the test-build critical path while adding under a second across their 2,171 tests. Dependencies
  that tests spend their time in also build at `opt-level = 3`: `nalgebra`, `spade`, `robust`;
  `naga` (shader translation during `caditor-render`'s offscreen suite, cutting that binary from 50 s
  to 28 s); `egui`, `emath`, `epaint` and its glyph stack (`skrifa`, `read-fonts`, `font-types`,
  `harfrust`, `vello_cpu`, `vello_common`, `fearless_simd`, the Unicode tables); and the PNG encoder
  (`png`, `fdeflate`, `miniz_oxide`, `flate2`, `crc32fast`, `simd-adler32`). Unoptimised, font
  rasterising dominated every UI test; a crate topping a profile of the UI tests joins the list.
- Measured: unoptimised, the kernel suite took 100 s and the whole workspace 209 s; at level 1, 10 s
  and 54 s; level 3 cut the test run's CPU time by another third (1,630 s to 1,100 s) and a pipe
  along a helix measured through the MCP server from 70 s to 14 s, for about 26 s more on a clean
  rebuild of the workspace (110 s to 136 s) and about a second on an incremental one, with no more
  memory. Line tables instead of full debug info shrink the app's test binary from 1.5 GB to
  0.5 GB. Debug assertions and overflow checks stay on. The app crate (`caditor`) and the render
  crate stay at 0: the app's 340,000 lines would cost far more to optimise than its interface tests
  spend running, and their tests spend their time in egui and the GPU.
- Unix targets build with `-Csplit-debuginfo=unpacked` (`.cargo/config.toml`, `target.'cfg(unix)'`):
  the line tables stay in `.dwo` files beside the objects, which backtraces read, so the linker
  neither copies nor writes them. Touching the app and rebuilding its test binary took about 10, 10
  and 25 s against 18, 28 and 48 s without it, interleaved under load, the same CPU time, and the
  binary is 336 MB rather than 466 MB. It cannot be a profile setting: rustc refuses `unpacked` on
  Windows MSVC, which keeps its PDBs. Release builds carry no debug info, so it changes nothing
  there, and `cargo fuzz` sets `RUSTFLAGS`, which replaces it.

## Release builds

- `release` keeps `codegen-units = 1` and thin LTO for the speed of what ships, so each crate is one
  LLVM module optimised on one thread, and its LTO is one thread too: thin LTO works in parallel
  over the modules it is given, and the app crate is one. A release build is therefore bound by
  `caditor`: in `cargo build --release --timings` its lib unit (optimisation) and then its bin unit
  (LTO and link) run alone at the end. Only a crate boundary adds parallelism: a crate taken out of
  the app compiles beside the model crates and reaches LTO as a module of its own. What is left to
  split is in `docs/PERFORMANCE.md` (Builds).
- Measured clean, back to back on 16 threads under some load: before `caditor-ui` and
  `caditor-desktop` 389 s, the app's lib 180 s and its LTO and link 147 s; with them 342 s, 158 s
  and 121 s.
- The app's LLVM input is kept down by giving a generic helper called from many places a plain body
  that the generic shell calls (`rust-style.md`): each caller's closure type stamped out the whole
  body again, 108 copies of `field::field` and 85 of `feature_fields::expression_row_with`. With
  `field::shown_field`, `expression_row_with` taking `&dyn`, `menu_bar::shown_top_menu` and
  `shown_submenu`, `ribbon::explained_by` and `CommandFrame::invoke_declined`,
  `cargo llvm-lines --release -p caditor --lib` fell from 6.97 to 6.12 million lines, and a release
  rebuild of the app from about 340 s to 288 s (lib 192 to 162 s, LTO and link 146 to 124 s,
  means of rounds interleaved under load). Further de-monomorphising `caditor-ui`'s container and
  dialog shells (`widgets.rs`, `layout.rs`), `feature_fields::listing`, `field::NamedField`,
  `preferences::dialog` and `tree_row` cut dev LLVM IR on `caditor --lib` from 8.07 million lines
  (159,280 functions) to 7.27 million lines (147,361 functions). `cargo llvm-lines`
  (`cargo install cargo-llvm-lines`) lists the families worth the same treatment.

## What a test build compiles

- The app crate is compiled once per test build, in test mode. Nothing else needs it outside test
  mode: its bin target has `test = false` (`main.rs` has no tests), every lib sets
  `doctest = false` (no item can carry a doc comment, `rust-style.md`, so rustdoc would only parse
  340,000 lines for nothing), and the crash test that runs a child process lives in `caditor-file`
  (`tests/crash_flush.rs`, `file-journal.md`) beside the code it tests. An integration test under
  `crates/caditor/tests/` would bring back a second full compile of the app crate; put such a test
  in the lowest crate holding what it tests.

## Running tests (`.config/nextest.toml`)

- Tests run under cargo-nextest: one process per test, so a test's threads, statics and GPU device
  die with it, a hung test is reported and ended on its own, and the binaries' tests run side by
  side rather than one binary after another. Before the changes above, `cargo test --workspace`
  took 223 s and nextest 147 s; with them both take about 93 s, with no test past 25 s. `cargo test`
  still works and must keep passing; packagers (`packaging/arch/PKGBUILD`) and the named ignored
  runs (`.github/run-ignored.sh`, the seed and corpus writers, screenshots) use it.
- The `gpu` test group lets four tests at a time hold a device: the offscreen render tests, the
  interface screenshots and the import timing, so a run does not fight the desktop's compositor for
  the GPU. Those overrides carry `priority = 100` and the slowest CPU modules carry `priority = 50`
  so long GPU and kernel suites start at the beginning of a run instead of forming a solo tail at
  the end (bringing a 7,697-test workspace run from 147 s wall / 1,749 s CPU down to 92 s wall /
  1,356 s CPU alongside `naga` at level 3 and the test-harness speedups in `leaning_seam_tests`,
  `blended_corner_tests`, `conventions_tests` and `snap_index`).
- `slow-timeout` reports a test past a minute. A test that long holds back the whole run, since
  everything else finishes around it: split it into tests of a few cases each (the turned tori in
  `boolean/tests.rs` share `a_torus_and_its_turned_copies_combine`; the tapered box, pocket and
  boss of `blend/leaning_seam_tests.rs` take one test per pair of leanings, the longest 38 s where
  the whole sweep took 88 s), shrink its input while it pins the same property, or make it an
  ignored survey run in release by the `stress` job. Never weaken an assertion to make it faster.
- The `ci` profile never stops at the first failure and ends a test still running after twenty
  minutes (`ci.md`).
- Helper threads inside a test process come from the kernel's one budget (`kernel.md`), so tests
  that recompute and tessellate share the cores rather than each starting one thread per core.
