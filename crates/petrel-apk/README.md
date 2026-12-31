<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# petrel-apk

Runs simple Android apps without Android. It reads an `.apk` from memory, interprets its DEX code, does the work of the parts of Android that the app calls, and returns a list of things to draw.

It has no unsafe code, and it cannot open files, start programs or use the network by itself. On the phone it also runs inside a locked process: see `crates/petrel-android`.

## What works

Tried with real apps from F-Droid, on a PC, in PetrelOS's own interface:

| App | |
|:--|:--|
| BobBall 1.17 | Works: menus, options, help, and the game itself |
| Crossword 1.26 | Works: finds words and anagrams, themes, menus |
| Shorty 1.16 | Opens. What it makes are shortcuts for Android's home screen, which PetrelOS does not have |
| Diary 1.106 | Does not start: it needs `java.io.File` |
| Signal Generator 1.37 | Does not start: it writes on bitmaps, and there is no sound anyway |
| NightLight light 1.0.0 | Does not start: it needs Google's AppCompat library to work |

So expect small apps that use Android's own controls. Apps with native code, AppCompat, Jetpack Compose, Google services, web pages, accounts or a camera do not work. An app that calls something missing says which part that is.

## What there is

- **Code**: DEX 035 to 040, several `classes.dex`, exceptions, class initialisers, threads that take turns, and a garbage collector. No `invoke-polymorphic`, `invoke-custom` or method handles.
- **Layout** (`layout.rs`): linear, frame, relative and table layouts, scrolling, weights, margins, padding and gravity, by Android's own rules. `onMeasure` of an app's own views is called, `onLayout` is not.
- **Controls** (`paint.rs`): text, fields, buttons, check boxes, radio buttons, switches, sliders, progress, pictures, lists, spinners, menus and dialogs. Lists take only an `ArrayAdapter`.
- **Drawing**: `Canvas` with rectangles, circles, lines, paths, text and pictures, on views, surfaces and in part on bitmaps.
- **Resources**: strings, colours, sizes, styles and themes in part, PNG and simple vector pictures and shapes.
- **Around it**: several activities, preferences, private files, timers, vibration and toasts.

## Limits

An app gets 64 MiB of memory, 24 nested calls, 48 nested views, 8 MiB for one frame, and a number of steps for each event that the host sets (`App::set_step_budget`). Archives may have 128 MiB when unpacked. Signatures of `.apk` files are not checked.

## Use

```rust
let apk = Apk::read(bytes)?;
let mut app = App::start(apk, screen, store, measure)?;
app.touch(Touch::Down, x, y);
app.tick(milliseconds);
for draw in app.frame() { /* .. */ }
```

All places are in points, 160 to the inch; colours are ARGB. `next_wake` says when the app wants its next `tick`. `store` has everything the app saved.

## Tests

```sh
cargo test --offline -p petrel-apk
cargo run --offline -p petrel-apk --example apk -- run some.apk 120 72 --out frame.png
```

`tests/apps/rebuild.sh` builds the small test apps, and needs a JDK, `d8` and Python 3. The `android` folder there only has signatures to compile against.
