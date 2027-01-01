// SPDX-License-Identifier: GPL-3.0-or-later
//! The apps that use the internet, with fingers and a made-up internet.

use std::sync::Arc;

use crate::apps::{WEATHER, weather};
use crate::files::Asker;
use crate::tests::Phone;
use crate::{Key, Link, NetAnswer, NetCommand, Spot, WIDTH, Wifi};

const PLUS: (f32, f32) = (WIDTH - 62.0, 785.0);

impl Phone {
    /// Draws until nothing moves, and returns what was asked for.
    fn asks(&mut self) -> Vec<(Asker, NetCommand)> {
        self.rest();
        self.shell.net_commands()
    }

    fn tell(&mut self, asker: Asker, answer: NetAnswer) {
        assert!(self.shell.set_net(vec![(asker, answer)]));
        self.rest();
    }

    fn spell(&mut self, text: &str) {
        for letter in text.chars() {
            self.shell.write(Key::Char(letter));
            self.frames(2);
        }
    }

    fn says(&self, app: usize) -> String {
        self.shell.stage.text(app)
    }
}

fn spot(name: &str) -> Spot {
    Spot {
        name: name.to_owned(),
        region: "Example Land".to_owned(),
        latitude: 1.0,
        longitude: 2.0,
    }
}

fn joined(joined: bool) -> Wifi {
    Wifi {
        present: true,
        on: true,
        link: if joined {
            Link::Joined {
                name: "Example".to_owned(),
                bars: 3,
                address: String::new(),
            }
        } else {
            Link::None
        },
        ..Wifi::default()
    }
}

/// The weather app with one place, and the question for its weather.
fn with_a_place() -> (Phone, Asker) {
    let mut phone = Phone::new("home");
    phone.shell.set_net(Vec::new());
    phone.shell.stage.launch(WEATHER);
    assert_eq!(phone.asks(), [], "nothing is asked before there is a place");
    phone.tap(PLUS);
    phone.rest();
    phone.spell("Ex");
    let asked = phone.asks();
    let [(asker, NetCommand::Places(name))] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert_eq!(name, "Ex");
    phone.tell(
        *asker,
        NetAnswer::Places(Ok(vec![spot("Example"), spot("Other")])),
    );
    phone.tap((200.0, 248.0));
    let asked = phone.asks();
    let [(asker, NetCommand::Weather(1.0, 2.0))] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert_eq!(phone.says(WEATHER), "Example…");
    (phone, *asker)
}

#[test]
fn a_place_is_found_and_gets_its_weather() {
    let (mut phone, asker) = with_a_place();
    let report = Arc::new(weather::example(61, 5.0, 2));
    phone.tell(asker, NetAnswer::Weather(Ok(Arc::clone(&report))));
    assert_eq!(phone.says(WEATHER), "Example 5");
    assert_eq!(phone.asks(), [], "it is fresh");
    // Its page, with a finger on the hours, and the way back.
    phone.tap((200.0, 200.0));
    phone.rest();
    phone.swipe((100.0, 560.0), (300.0, 560.0), 0.3);
    phone.rest();
    phone.now += 1500.0;
    let asked = phone.asks();
    assert!(
        matches!(asked.as_slice(), [(_, NetCommand::Weather(..))]),
        "it is old: {asked:?}"
    );
    // It can be pulled away, and then its weather is not wanted any more.
    phone.swipe((5.0, 500.0), (350.0, 500.0), 0.1);
    phone.rest();
    phone.swipe((350.0, 200.0), (40.0, 200.0), 0.2);
    assert_eq!(
        phone.asks(),
        [(
            Asker {
                app: 0,
                number: asked[0].0.number
            },
            NetCommand::Cancel(asked[0].0.number)
        )]
    );
    assert_eq!(phone.says(WEATHER), "");
}

#[test]
fn what_fails_is_said_and_tried_again() {
    let (mut phone, asker) = with_a_place();
    phone.tell(
        asker,
        NetAnswer::Weather(Err("The server sleeps.".to_owned())),
    );
    assert_eq!(phone.says(WEATHER), "Example: The server sleeps.");
    assert_eq!(phone.asks(), [], "not at once");
    phone.now += 60.0;
    assert_eq!(phone.asks().len(), 1);
}

#[test]
fn without_a_connection_nothing_is_asked_until_there_is_one() {
    let (mut phone, asker) = with_a_place();
    phone.shell.set_wifi(joined(false));
    phone.tell(asker, NetAnswer::Weather(Err("No way.".to_owned())));
    phone.now += 600.0;
    assert_eq!(phone.asks(), []);
    phone.shell.set_wifi(joined(true));
    assert_eq!(phone.asks().len(), 1);
}

#[test]
fn only_the_last_search_counts() {
    let mut phone = Phone::new("home");
    phone.shell.set_net(Vec::new());
    phone.shell.stage.launch(WEATHER);
    phone.rest();
    phone.tap(PLUS);
    phone.rest();
    phone.spell("Ab");
    let first = phone.asks()[0].0;
    phone.spell("c");
    let asked = phone.asks();
    assert_eq!(asked[0].1, NetCommand::Cancel(first.number));
    assert_eq!(asked[1].1, NetCommand::Places("Abc".to_owned()));
    // One that was on its way already changes nothing.
    phone
        .shell
        .set_net(vec![(first, NetAnswer::Places(Ok(vec![spot("Wrong")])))]);
    phone.rest();
    phone.tap((200.0, 248.0));
    assert!(phone.asks().is_empty());
    assert_eq!(phone.says(WEATHER), "");
}
