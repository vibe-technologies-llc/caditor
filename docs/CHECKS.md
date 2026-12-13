# caditor checks

Tests, CI and tooling that are missing or need attention.

Entries are tagged and ordered as `ROADMAP.md` describes.

- [medium · easy] The ignored `ui_tests::screenshots` run stops before its last scenes, on
  `master` at ecce176f as well. With the dark look, after the width is typed as 45 mm and saved,
  `Harness::edit_width("50 mm")` reads the expression back as "45 mm" and fails its assertion, so
  the history, history preview, unsaved and later scenes are never written; with `dark-200` the
  boolean failure scene finds no "Show where" on screen (the tree's failure card is out of view)
  and nothing after the empty model is written. Make each scene wait for or scroll to what it
  needs.
- [high · medium · blocked by: the Autodesk app (`DECISIONS.md`)] The Fusion 360 calls follow
  Autodesk's published documentation and are tested against JSON of the shapes it describes
  (`caditor-cloud`'s `fusion/tests.rs`), never against Autodesk's servers with a registered app.
  With one, run once a sign-in, a team hub with several projects, a nested folder, a conversion
  and a download of a large design, and keep any shape that differs as a test.
