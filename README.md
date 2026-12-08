# riff.o

Learn songs on guitar, bass and ukulele. Open a tab, loop the hard bars, slow them down, speed them back up, and keep track of what you've learned.

riff.o is a native desktop app written in Rust (no web view). It works offline: once a song is imported, everything stays on your computer.

## Features

- **Bring your own tabs.** Import Guitar Pro files (`.gp3` `.gp4` `.gp5` `.gpx` `.gp`), MusicXML (`.musicxml` `.xml` `.mxl`), PDF tabs exported from notation software, or plain-text tabs. Or paste a link from your favorite online tab source (see [Importing from a link](#importing-from-a-link)).
- **Practice tools.** A–B loop, tempo from 25 % to 150 %, speed trainer (start slow and speed up every few clean loops), metronome, count-in, and a play-along mode that mutes your own part.
- **Progress.** Pick the part you're learning, mark bars as learned, rate how each run went, and follow your practice log, streak and level over time.
- **Tuner.** Chromatic or by tuning (presets, or the open song's own), from your computer's microphone or an audio interface, with reference notes.
- **Mixer.** Mute, solo and volume per track, and a choice of guitar tone. Uses the built-in General MIDI sound set, or any SoundFont (`.sf2`) you load.
- **Export.** Save any song as a Guitar Pro 7/8 file (`.gp`).
- **Example song.** *Open Road*, a short original rock song with guitar, bass and drum tracks, is built in so you can try everything straight away.

## Importing from a link

Paste the address of a song page from your favorite online tab source. riff.o reads the song from the page and saves a copy in your library for offline practice.

It works best with sources that come **with a player**: those pages carry the full notation (every track, real rhythm, tempo and sections). Plain-text tab pages carry no rhythm, so riff.o guesses the timing from the spacing and marks the song *Approx. rhythm*.

Some sources only offer their files to signed-in users. In that case riff.o opens the page in your browser; download the file there and riff.o picks it up from your Downloads folder.

Supported sources can change without notice when a site changes how it serves its pages. Importing from a file always works.

## Your tabs, your responsibility

riff.o is a practice tool. It does not host, sell or share tabs, and it ships no tabs other than its own example song.

- Tabs and songs belong to their authors and rights holders. Only import material you have the right to use, for your own personal practice.
- When you import from a website, you are using that website: follow its terms of use.
- Imported songs are stored only on your computer. riff.o has no accounts and no telemetry, and it never uploads your library anywhere.
- riff.o is an independent project. It is not affiliated with, endorsed by or sponsored by any tab website or notation software maker. Guitar Pro is a trademark of Arobas Music; MusicXML is a trademark of MakeMusic, Inc. Other names belong to their owners and are used only to describe file compatibility.

If you believe something in this repository infringes your rights, please open an issue or use the contact in [SECURITY.md](SECURITY.md), and it will be looked at promptly.

## Build and run

You need Rust (stable). Then:

```bash
cargo run -p riffo --release   # start the app
cargo test --workspace         # run the tests
```

On macOS the tuner asks for microphone access the first time you open it.

## Project layout

```
crates/riffo-core/     song model, instruments, library, practice log, tunings, settings, example song
crates/riffo-formats/  Guitar Pro 3–8, MusicXML, PDF and text-tab readers; Guitar Pro export; link import
crates/riffo-audio/    sequencer, SoundFont synth (rustysynth), audio in/out (cpal), pitch detection
crates/riffo-render/   tab layout and drawing
app/                   the desktop app (eframe/egui): home, player, progress, tuner
assets/                app icon and the built-in General MIDI sound set
```

## Testing hooks

- `RIFFO_LIBRARY=<dir>` uses another library folder, so your own songs stay untouched.
- `RIFFO_SCREENSHOT=out.png RIFFO_OPEN=demo|home|tuner|<file> [RIFFO_PART=n]` opens the app, saves a screenshot and quits.
- `cargo run -p riffo-audio --example render_wav -- out.wav [sounds.sf2]` renders the example song to a WAV file.

## License

riff.o is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. Unless you explicitly state otherwise, any contribution you submit for inclusion in this project shall be dual licensed as above, without any additional terms or conditions.

Parts that come from elsewhere keep their own licenses; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
