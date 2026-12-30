//! This computer's preferences and key bindings, taken in again as their
//! files change, and the zoom the window is drawn at.
use crate::client::State;
use eframe::egui;
use std::{sync::mpsc, time::Duration};
use tsumugi_connect::environments::Catalog;
use tsumugi_core::{chrome::follow_setting, msg::Msg, zoom};
use tsumugi_protocol::{Ask, ConfigFile};
use tsumugi_window_shared::{
    client_keys,
    client_settings::{self, Cache, Poll, Written},
};

/// How often the files are looked at, off the window's thread.
const LOOK: Duration = Duration::from_millis(500);

#[derive(Clone, PartialEq)]
struct Read {
    keys: ConfigFile,
    chosen: Option<client_settings::Preferences>,
    catalog: Option<Catalog>,
}

impl Read {
    fn of(poll: &mut Poll, catalog: &mut Cache<Catalog>) -> Self {
        poll.begin();
        let path = Catalog::path();
        Self {
            keys: client_keys::cached_at(&mut poll.keys, &client_keys::path()),
            chosen: poll.chosen(),
            catalog: catalog.read(&[&path], || Catalog::load(&path)).ok(),
        }
    }
}

#[derive(Default)]
pub struct Preferences {
    changed: Option<mpsc::Receiver<Read>>,
    /// What the files hold, once this computer has preferences.
    pub chosen: Option<client_settings::Preferences>,
    pub(super) written: Written,
}

impl State {
    /// Takes the preferences in, now and whenever their files change.
    pub fn follow_preferences(&mut self, ctx: egui::Context) -> std::io::Result<()> {
        let mut poll = Poll::default();
        let mut catalog = Cache::default();
        let first = Read::of(&mut poll, &mut catalog);
        self.prefer(first.clone());
        let (send, changed) = mpsc::channel();
        self.preferences.changed = Some(changed);
        let follow = move || {
            let mut last = first;
            loop {
                std::thread::sleep(LOOK);
                let now = Read::of(&mut poll, &mut catalog);
                if now != last {
                    if send.send(now.clone()).is_err() {
                        return;
                    }
                    last = now;
                    ctx.request_repaint();
                }
            }
        };
        let thread = std::thread::Builder::new().name("egui preferences".into());
        thread.spawn(follow).map(|_| ())
    }

    pub fn receive_preferences(&mut self) {
        let changed = self.preferences.changed.as_ref();
        let last = changed.and_then(|changed| changed.try_iter().last());
        if let Some(read) = last {
            self.prefer(read);
        }
    }

    fn prefer(&mut self, read: Read) {
        if let Some(catalog) = &read.catalog {
            self.follow_catalog_with(catalog);
        }
        if self.view.config.keys.as_ref() != Some(&read.keys) {
            self.dispatch(Msg::KeysRead(read.keys));
        }
        if let Some(chosen) = &read.chosen
            && self.view.config.settings.panel != chosen.panel
        {
            self.dispatch(Msg::PanelChosen(chosen.panel.clone()));
        }
        self.preferences.chosen = read.chosen;
        self.keep_preferences();
    }

    /// Puts the preferences over the settings a host sent.
    pub fn keep_preferences(&mut self) {
        let Some(chosen) = &self.preferences.chosen else {
            return;
        };
        let mut next = self.view.config.settings.clone();
        chosen.apply(&mut next);
        follow_setting(&mut self.view.chrome, next.zoom);
        if next != self.view.config.settings {
            self.view.config.settings = next;
            self.revision = self.revision.wrapping_add(1);
        }
        self.write_appearance();
    }

    /// The appearance chosen here written into each host's work settings when
    /// those name another, asked once for each text the host last read.
    fn write_appearance(&mut self) {
        let Some(chosen) = self.preferences.chosen.clone() else {
            return;
        };
        let (links, written) = (&self.links, &mut self.preferences.written);
        let connected = |env| {
            let link = links.as_ref().and_then(|links| links.get(env));
            link.and_then(|link| link.writable_epoch()).is_some()
        };
        let asks: Vec<_> = self
            .view
            .hosts
            .each()
            .filter_map(|(env, host)| {
                let work = host.work.as_ref()?;
                if !connected(env) || !written.needs_check(env, &work.config, &chosen) {
                    return None;
                }
                let (text, expected) = client_settings::appearance_written(&work.config, &chosen)
                    .ok()
                    .flatten()?;
                Some((env.clone(), text, expected))
            })
            .collect();
        for (env, text, expected) in asks {
            if self.preferences.written.due(&env, &chosen) {
                self.ask_in(
                    &env,
                    Ask::SaveSettingsChecked { text, expected },
                    |answer| {
                        if let Some(error) = tsumugi_window_shared::link::failure(answer) {
                            eprintln!("The appearance was not written: {error}");
                        }
                        Vec::new()
                    },
                );
            }
        }
    }
}

/// The zoom of the window: the user's, with what an unscaled high-resolution
/// display adds.
#[derive(Default)]
pub struct Scaling {
    drawn_at: Option<f32>,
}

impl Scaling {
    pub fn show(&mut self, ctx: &egui::Context, state: &State) {
        let now = ctx.pixels_per_point();
        // The monitor's size is told in the points of the frame before, so
        // it is read once two frames were drawn at the same scale.
        if self.drawn_at.replace(now).is_some_and(|was| was != now) {
            ctx.request_repaint();
            return;
        }
        let (size, system) = ctx.input(|i| {
            let viewport = i.viewport();
            (viewport.monitor_size, viewport.native_pixels_per_point)
        });
        let user = state.view.chrome.zoom;
        let level = size.map_or(user, |size| {
            let [width, height] = [size.x, size.y].map(|side| (side * now).round() as u32);
            let automatic = state.view.config.settings.auto_scale;
            zoom::for_display(user, automatic, width, height, system.unwrap_or(1.).into())
        });
        if (ctx.zoom_factor() - level as f32).abs() > 1e-4 {
            ctx.set_zoom_factor(level as f32);
        }
    }
}

#[test]
fn a_fresh_snapshot_rechecks_the_same_appearance() {
    let mut state = State::default();
    let env = state.view.hosts.environment.clone();
    let snapshot = tsumugi_protocol::testing::snapshot().build();
    let chosen = client_settings::Preferences::of(&state.view.config.settings);
    let check = |state: &mut State| {
        state
            .preferences
            .written
            .needs_check(&env, &snapshot.config, &chosen)
    };
    assert!(check(&mut state));
    assert!(!check(&mut state));
    state.dispatch(Msg::Host {
        environment: env.clone(),
        event: tsumugi_protocol::Event::Snapshot(Box::new(snapshot.clone())),
    });
    assert!(check(&mut state));
}
