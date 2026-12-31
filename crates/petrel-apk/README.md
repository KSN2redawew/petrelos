<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# petrel-apk

This crate interprets a subset of DEX in Rust. It reads an APK from memory and
emits drawing commands. It has no Android runtime, native library loader, JNI
bridge, device bindings or host I/O API. The example alone reads local APKs and
writes PNGs.

## Try it on a PC

Run from the workspace root with the workspace toolchain.

```sh
cargo test --offline -p petrel-apk --all-targets
cargo build --offline -p petrel-apk --example apk
apps=crates/petrel-apk/tests/apps
target/debug/examples/apk info "$apps/Counter.apk"
target/debug/examples/apk run "$apps/Counter.apk" 120 72 120 72 --out counter.png
target/debug/examples/apk run "$apps/Calculator.apk" 45 168 135 168 315 72 225 168 225 216
```

The counter should say **Count 2**. The calculator should show **15** after
entering **12 + 3 =**. The example uses a 360 × 640 point screen at density 2,
prints visible text and errors, and writes the last frame to `frame.png` unless
given `--out`. Its bitmap font covers basic Latin capitals, digits and a few
symbols. It draws lower case as capitals.

## Embedding

1. Call `Apk::read(bytes)`. Inspect `info()` and `problems()`. Metadata uses
   English with a default-language fallback and a target of 320 dpi. An
   unsupported launcher icon leaves the picture empty.
2. Call `App::start(apk, screen, store, measure)`. Width, height, touch
   coordinates, text sizes and drawing coordinates use density-independent
   points. Density is the ratio of pixels to points. Colours are ARGB and
   pictures contain row-major RGBA8 bytes. Supply a `Box<dyn Measure + Send>`
   whose widths match the host font. The app can move to a worker thread.
3. Draw `frame()` in order. `Clip` pushes a rectangular clip and `Pop` restores
   the previous clip. Forward touch sequences, committed text and backspace.
   The frame updates synchronously. Check `wants_keyboard()` for text focus.
   `back()` returns whether the app remains open.
4. Drive `tick(now_ms)` with elapsed milliseconds since startup, starting at
   zero. It reports whether it rebuilt the frame. `next_wake()` is an absolute
   deadline on the same timeline. Call `pause()` and `resume()` on visibility
   changes. Java time uses this clock, including UTC date formatting.
5. Read `title()`, drain `toast()` and check `finished()` and `problems()`.
   A startup failure returns an error directly. A later unhandled error stops
   execution and adds a diagnostic. `store()` clones preferences and private
   file bytes. Keep a separate store per package. A file name is a map key.

## Scope and limits

* ZIP uses the central directory, CRC32 and stored or raw deflated entries.
  ZIP64, encryption and split archives are unsupported. The archive budget
  counts compressed and expanded bytes and names together up to 128 MiB.
  XML and resource tables have separate limits. Resources include string
  pools, references, simple style bags, dimensions, colours and PNG pictures.
  Some XML selectors, solid shapes and filled vector paths render. Selection
  considers language and density only. There is no complete theme engine.
* DEX versions 035–040 and multiple classes files share a class table. The
  reader checks table ranges, code widths, branch destinations, switch data
  and catch targets. Register access and many operand checks happen during
  execution. This is a partial verifier. It does not authenticate APKs, check
  DEX signatures or validate every annotation, debug record or register type.
* The interpreter supports ordinary moves, constants, fields, arithmetic,
  conversions, wide values, arrays, branches, both switches, class initializers,
  casts, the five ordinary invocation families and exception handlers.
  It does not implement invoke-polymorphic, invoke-custom, const-method-handle
  or const-method-type. The fixtures use d8-desugared lambdas. Wide words,
  invalid casts, interface inheritance, exception types and class loading
  differ from a full Java VM in some cases.
* The budget is 500,000 steps per host event including nested calls, 24
  nested calls, 64 MiB of charged app allocations, 4,096 queued callbacks,
  48 levels of layout and 8 MiB of frame commands. The heap counter is
  cumulative. There is no garbage collector. Long-running apps can exhaust
  it. Parser buffers, Rust allocator overhead, temporary values and host
  copies have separate costs. The heap budget does not cap process RSS.
  Tests exercise malformed input and resource limits. They do not establish
  that every hostile input is safe. Use process isolation for untrusted apps.
* Java support includes strings and builders, primitive boxes, numeric parsing,
  common math, lists, maps, sets, iterators, comparator sorting, random values,
  a few printf conversions, numeric UTC date patterns, and a small regular
  expression matcher. Strings use Rust UTF-8 internally. Unpaired surrogates
  are lossy. Collection equality, sorted map order, locale, regex groups,
  reflection, concurrent classes and functional interfaces are incomplete.
  Weak references keep their referents. Thread and timer work shares the
  event queue. A blocking loop consumes its execution budget.
* Application and activity startup, explicit in-app intents, a back stack,
  basic bundle extras, preferences, byte streams, handlers, timers, simple
  dialogs, menu lists and toasts are implemented in part. Views include
  linear and frame containers, selected relative rules, simple table rows,
  scrolling, text and input, buttons and toggles, progress and seek controls,
  images, array-backed lists and spinners. Spinners cycle on tap. Layout
  weights, complex constraints, grid layout, custom adapters, text selection,
  IME composition, styles and accessibility are incomplete. Custom views can
  draw primitives, text, line paths and bitmaps and receive single-pointer
  events. Gesture detection handles down and tap only.
* A missing implementation generally stops at the first unsupported call.
  Dispatch covers selected overloads and some XML attributes are ignored.
  There is no emulated package manager, audio, power service, storage
  permission, camera, external activity or network access.

### Calls with deliberately limited effects

| Calls | Behaviour |
| --- | --- |
| monitor-enter and monitor-exit | Check for null. No locking on the single interpreter thread. |
| Object constructor, base Activity and Application lifecycle hooks, base View.onDraw | Empty unless the app overrides the hook. |
| View.onTouchEvent and SimpleOnGestureListener defaults | Return false. |
| Log.v, d, i, w, e | Discard the message and return zero. |
| TypedArray.recycle, in-memory stream flush and close | No buffer pool or external handles to release. |
| Window flags, ArrayAdapter.setDropDownViewResource | Remember the value. No system window manager or separate drop-down styling. |
| Handler, Timer, TimerTask, Bundle and Paint constructors | Use the object's initial state. No thread creation or paint flag processing. |

## PC measurements

Measured with the example at density 2. All six packages yield a label,
version, minimum SDK, permissions and launcher activity. Five yield PNG icons.
The real APKs are external test inputs and are absent from this crate.

| Package and version | Observed result |
| --- | --- |
| org.billthefarmer.shorty 1.16 | Form renders. Selecting Stop updates the radio group. Menu opens Lookup, Help, About, Dark theme and Use VLC. Create stops at Activity.getPackageManager. |
| org.bobstuff.bobball 1.17 | Main menu and Single Player setup render. Tapping the player count changes it from 1 to 2. Start stops at Build.VERSION.SDK_INT. Gameplay was not reached. |
| org.billthefarmer.crossword 1.26 | Inflates views and vector icons. Startup stops at the system resource android:id/action_bar. |
| org.billthefarmer.siggen 1.37 | Reaches getSystemService(power) during startup. No signal is generated. |
| org.billthefarmer.diary 1.106 | Startup stops on an unsupported Pattern character class. The XML launcher icon is also unsupported. |
| com.gluege.nightlight 1.0.0 | Startup stops at LayoutInflater.setFactory2. |

## Fixtures

Run `bash crates/petrel-apk/tests/apps/rebuild.sh` with a JDK, d8 and Python 3.
The android package contains compile-time signatures only. Only classes from
the test package go into d8. Each runnable fixture embeds the same small DEX
and a binary manifest selecting a different activity. Sample is manifest-only.
Engine is for direct interpreter tests. These unsigned archives target this
reader. They are not installation packages for a phone.

The PC tests cover a calculator, a persistent counter, a to-do list, a
stopwatch, a moving target, a countdown, file isolation, a scrolling sorted
list and an unsupported camera call. Lower-level tests cover parsing,
branches, try/catch/finally, interface dispatch, wide arithmetic, limits,
dates and pattern matching.
