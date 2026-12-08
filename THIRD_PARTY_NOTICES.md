# Third-party notices

riff.o's own code and its example song *Open Road* are licensed under MIT or Apache-2.0 (see the README). The following parts come from elsewhere and keep their own licenses.

## GeneralUser GS (sound set)

`assets/soundfont/GeneralUser-GS.sf2`, version 2.0.3, by S. Christian Collins. It is embedded in the app as its default General MIDI sound set. License: [assets/soundfont/LICENSE-GeneralUser-GS.txt](assets/soundfont/LICENSE-GeneralUser-GS.txt), which allows use and redistribution in software projects.

## alphaTab test files

The Guitar Pro test files in `crates/riffo-formats/tests/fixtures/` come from the public test suite of [alphaTab](https://github.com/CoderLine/alphaTab) and are used only by the tests. They are covered by the Mozilla Public License 2.0: [crates/riffo-formats/tests/fixtures/LICENSE-MPL-2.0](crates/riffo-formats/tests/fixtures/LICENSE-MPL-2.0). The JSON files in `tests/reference/` are readings of those files made with alphaTab, for comparison.

## Rust crates

riff.o is built on open-source Rust crates (egui/eframe, cpal, rustysynth, lopdf, roxmltree, zip, reqwest and others), each under its own license, mostly MIT and/or Apache-2.0. `Cargo.lock` lists the exact versions; `cargo tree` or `cargo about` can produce a full license report for a release build.
