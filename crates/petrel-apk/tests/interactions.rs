// SPDX-License-Identifier: GPL-3.0-or-later
use petrel_apk::*;
struct Font;
impl Measure for Font {
    fn width(&self, t: &str, s: f32, _: bool) -> f32 {
        t.len() as f32 * s * 0.5
    }
}
fn start(data: &[u8], store: Store) -> App {
    fn send<T: Send>() {}
    send::<App>();
    App::start(
        Apk::read(data.to_vec()).unwrap(),
        Screen {
            width: 360.,
            height: 640.,
            density: 2.,
            dark: false,
        },
        store,
        Box::new(Font),
    )
    .unwrap()
}
fn has(app: &App, label: &str) {
    assert!(
        app.frame()
            .iter()
            .any(|d| matches!(d,Draw::Text{text,..} if text==label)),
        "missing {label}: {:?} {:?}",
        app.problems(),
        app.frame()
    )
}
fn tap(app: &mut App, x: f32, y: f32) {
    app.touch(Touch::Down, x, y);
    app.touch(Touch::Up, x, y);
    assert!(app.problems().is_empty(), "{:?}", app.problems());
}
/// Where the text with this label is, or else the first one that starts with it.
fn place(app: &App, label: &str) -> (f32, f32) {
    let texts = || {
        app.frame().iter().filter_map(|d| match d {
            Draw::Text {
                x, baseline, text, ..
            } => Some((x + 2., baseline - 4., text)),
            _ => None,
        })
    };
    let found = texts()
        .find(|t| t.2 == label)
        .or_else(|| texts().find(|t| t.2.starts_with(label)));
    let (x, y, _) = found.unwrap_or_else(|| panic!("missing {label}: {:?}", app.frame()));
    (x, y)
}
fn press(app: &mut App, label: &str) {
    let (x, y) = place(app, label);
    tap(app, x, y);
}
#[test]
fn counter() {
    let data = include_bytes!("apps/Counter.apk");
    let mut app = start(data, Store::default());
    has(&app, "Count 0");
    press(&mut app, "Increment");
    press(&mut app, "Increment");
    has(&app, "Count 2");
    app.pause();
    app.resume();
    let mut next = start(data, app.store());
    has(&next, "Count 2");
    assert!(!next.back());
    assert!(next.finished());
}
#[test]
fn calculator() {
    let mut app = start(include_bytes!("apps/Calculator.apk"), Store::default());
    for key in ["7", "8", "C", "7", "+", "8", "="] {
        // The result is above the keys, and may read the same.
        let rows = app.frame().iter().filter_map(|d| match d {
            Draw::Text {
                x, baseline, text, ..
            } if text == key => Some((*x, *baseline)),
            _ => None,
        });
        let (x, y) = rows.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        tap(&mut app, x + 2., y - 4.);
    }
    has(&app, "15");
}
#[test]
fn todo() {
    let mut app = start(include_bytes!("apps/Todo.apk"), Store::default());
    tap(&mut app, 40., 44.);
    assert!(app.wants_keyboard());
    app.text("Buy teax");
    app.backspace();
    press(&mut app, "Add");
    has(&app, "Buy tea");
    has(&app, "Tasks 1");
    press(&mut app, "Buy tea");
    has(&app, "Done Buy tea");
    has(&app, "Tasks 0");
    assert!(app.back());
    assert!(!app.wants_keyboard());
}
#[test]
fn stopwatch() {
    let mut app = start(include_bytes!("apps/Stopwatch.apk"), Store::default());
    app.tick(500);
    press(&mut app, "Start");
    assert_eq!(app.next_wake(), Some(1500));
    assert!(!app.tick(1499));
    assert!(app.tick(1500));
    has(&app, "Seconds 1");
    press(&mut app, "Stop");
    assert_eq!(app.next_wake(), None);
    assert!(!app.tick(5000));
    has(&app, "Seconds 1");
}
#[test]
fn target() {
    let mut app = start(include_bytes!("apps/Target.apk"), Store::default());
    has(&app, "Score 0");
    tap(&mut app, 60., 120.);
    has(&app, "Score 1");
    tap(&mut app, 60., 120.);
    has(&app, "Score 1");
    tap(&mut app, 240., 280.);
    has(&app, "Score 2");
}
#[test]
fn files() {
    let data = include_bytes!("apps/Files.apk");
    let mut app = start(data, Store::default());
    has(&app, "Empty");
    press(&mut app, "Write");
    has(&start(data, app.store()), "Read 42");
    has(&start(data, Store::default()), "Empty");
}
#[test]
fn countdown() {
    let mut app = start(include_bytes!("apps/Countdown.apk"), Store::default());
    assert_eq!(app.next_wake(), Some(0));
    assert!(app.tick(0));
    has(&app, "Left 2000");
    assert!(app.tick(1000));
    has(&app, "Left 1000");
    assert!(app.tick(2000));
    has(&app, "Finished");
    assert_eq!(app.next_wake(), None)
}
#[test]
fn unsupported() {
    let mut app = start(include_bytes!("apps/Unsupported.apk"), Store::default());
    let (x, y) = place(&app, "Camera");
    app.touch(Touch::Down, x, y);
    app.touch(Touch::Up, x, y);
    assert!(!app.finished());
    assert!(app.toast().unwrap().contains("Camera.open"));
    has(&app, "Camera");
    let (x, y) = place(&app, "Continue");
    app.touch(Touch::Down, x, y);
    app.touch(Touch::Up, x, y);
    has(&app, "Still here");
    assert!(
        app.problems()
            .iter()
            .any(|e| e.contains("android/hardware/Camera.open"))
    )
}
#[test]
fn scrolling_adapter() {
    let mut app = start(include_bytes!("apps/Rows.apk"), Store::default());
    tap(&mut app, 45., 24.);
    assert_eq!(app.title(), "Row 1");
    app.touch(Touch::Down, 50., 300.);
    app.touch(Touch::Move, 50., 60.);
    app.touch(Touch::Up, 50., 60.);
    tap(&mut app, 45., 24.);
    assert_eq!(app.title(), "Row 6");
}
#[test]
fn pressure() {
    let mut app = start(include_bytes!("apps/Pressure.apk"), Store::default());
    for _ in 0..100 {
        press(&mut app, "Allocate");
    }
    has(&app, "Round 100");
}
#[test]
fn workers() {
    let mut a = start(include_bytes!("apps/Workers.apk"), Store::default());
    a.tick(0);
    assert!(!a.tick(99));
    assert!(a.tick(100), "{:?}", a.problems());
    has(&a, "Entered 42");
    a.tick(101);
    has(&a, "Received 42");
    assert_ne!(a.title(), "Done 25042");
    for i in 102..130 {
        a.tick(i);
    }
    assert_eq!(a.title(), "Done 25042");
    assert_eq!(a.next_wake(), None);
    assert!(a.problems().is_empty());
}
#[test]
fn picture_versions() {
    fn picture(a: &App) -> Picture {
        a.frame()
            .iter()
            .find_map(|d| {
                if let Draw::Picture { picture, .. } = d {
                    Some(picture.clone())
                } else {
                    None
                }
            })
            .unwrap()
    }
    let mut a = start(include_bytes!("apps/Surface.apk"), Store::default());
    let red = picture(&a);
    a.tick(16);
    assert_eq!(red.identity, picture(&a).identity);
    a.tick(32);
    let blue = picture(&a);
    assert_ne!(red.identity, blue.identity);
    assert_eq!(&red.rgba[..4], &[255, 0, 0, 255]);
    assert_eq!(&blue.rgba[..4], &[0, 0, 255, 255]);
}
