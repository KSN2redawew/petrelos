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
#[test]
fn counter() {
    let data = include_bytes!("apps/Counter.apk");
    let mut app = start(data, Store::default());
    has(&app, "Count 0");
    tap(&mut app, 120., 72.);
    tap(&mut app, 120., 72.);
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
    for (x, y) in [
        (45., 168.),
        (135., 168.),
        (315., 72.),
        (225., 168.),
        (225., 216.),
    ] {
        tap(&mut app, x, y)
    }
    has(&app, "15");
}
#[test]
fn todo() {
    let mut app = start(include_bytes!("apps/Todo.apk"), Store::default());
    tap(&mut app, 40., 72.);
    assert!(app.wants_keyboard());
    app.text("Buy teax");
    app.backspace();
    tap(&mut app, 40., 120.);
    has(&app, "Buy tea");
    has(&app, "Tasks 1");
    tap(&mut app, 40., 168.);
    has(&app, "Done Buy tea");
    has(&app, "Tasks 0");
    assert!(app.back());
    assert!(!app.wants_keyboard());
}
#[test]
fn stopwatch() {
    let mut app = start(include_bytes!("apps/Stopwatch.apk"), Store::default());
    app.tick(500);
    tap(&mut app, 90., 72.);
    assert_eq!(app.next_wake(), Some(1500));
    assert!(!app.tick(1499));
    assert!(app.tick(1500));
    has(&app, "Seconds 1");
    tap(&mut app, 90., 120.);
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
    tap(&mut app, 45., 72.);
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
    app.touch(Touch::Down, 50., 72.);
    app.touch(Touch::Up, 50., 72.);
    assert!(!app.finished());
    assert!(app.toast().unwrap().contains("Camera.open"));
    has(&app, "Camera");
    app.touch(Touch::Down, 50., 120.);
    app.touch(Touch::Up, 50., 120.);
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
        tap(&mut app, 45., 72.);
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
