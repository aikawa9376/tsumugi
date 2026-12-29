use std::sync::mpsc;

use eframe::egui;
use tsumugi_core::{
    effect::Effect,
    host::{Hosts, Readings},
    msg::Msg,
    state::ViewState,
    update::step,
};
use tsumugi_model::{EnvironmentId, paths};
use tsumugi_protocol::{Event, Request, Told};
use tsumugi_window_shared::link::{Link, Route, Toward};

#[derive(Default)]
pub struct State {
    pub view: ViewState,
    pub hosts: Hosts,
    pub readings: Readings,
    link: Option<Link>,
    events: Option<mpsc::Receiver<Event>>,
    pub problem: Option<String>,
}

pub fn allowed(request: &Request) -> bool {
    matches!(
        request,
        Request::Hello { .. } | Request::Watch(_) | Request::Snapshot | Request::ReadAgain
    )
}

impl State {
    pub fn open(ctx: egui::Context) -> std::io::Result<Self> {
        let mut state = Self::default();
        let route = Route::selected(&paths::instance_state().join("execution.toml"));
        let (host, terminal) = match route.toward {
            Ok(Toward::Local { host, terminal, .. }) => (host, terminal),
            other => {
                state.problem = Some(
                    other
                        .err()
                        .unwrap_or_else(|| "The preview supports local hosts only".into()),
                );
                return Ok(state);
            }
        };
        let (link, mut events) = Link::observe(host, terminal, route.scope);
        let mut connection = link.watch_connection();
        let (tx, rx) = mpsc::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        std::thread::Builder::new()
            .name("egui host events".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let mut failure = None;
                    loop {
                        tokio::select! {
                            event = events.recv() => {
                                let Some(event) = event else { break };
                                if let Event::Told(Told::Failure { text }) = &event {
                                    if failure.as_ref() == Some(text) { continue; }
                                    failure = Some(text.clone());
                                } else {
                                    failure = None;
                                }
                                if tx.send(event).is_err() { break; }
                            }
                            change = connection.changed() => if change.is_err() { break; },
                        }
                        ctx.request_repaint();
                    }
                });
            })?;
        state.link = Some(link);
        state.events = Some(rx);
        state.dispatch(Msg::Opened {
            home: paths::home(),
            environment: route.environment,
        });
        state.publish();
        Ok(state)
    }

    pub fn connected(&self) -> bool {
        self.link.as_ref().and_then(Link::writable_epoch).is_some()
    }

    pub fn receive(&mut self) {
        while let Some(event) = self.events.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match &event {
                Event::Snapshot(_) => self.problem = None,
                Event::Told(Told::Failure { text }) => self.problem = Some(text.clone()),
                Event::Refused { .. } => self.problem = Some("Incompatible work host".into()),
                _ => {}
            }
            self.dispatch(Msg::Host {
                environment: self.view.hosts.environment.clone(),
                event,
            });
        }
    }

    pub fn dispatch(&mut self, msg: Msg) {
        for effect in step(&mut self.view, msg) {
            match effect {
                Effect::Host {
                    environment,
                    request,
                } if self.can_send(&environment, &request) => {
                    if let Some(link) = &self.link {
                        link.send(request);
                    }
                }
                Effect::Host { request, .. } => unsupported(&request),
                other => unsupported(&other),
            }
        }
    }

    fn can_send(&self, environment: &EnvironmentId, request: &Request) -> bool {
        self.link.is_some() && environment == &self.view.hosts.environment && allowed(request)
    }

    pub fn publish(&mut self) {
        let hosts = &self.view.hosts;
        if !hosts.same_but_details(&self.hosts) {
            self.hosts = hosts.without_details();
        }
        if !hosts.same_readings(&self.readings) {
            self.readings = hosts.readings();
        }
    }
}

fn unsupported(effect: &impl std::fmt::Debug) {
    let debug = format!("{effect:?}");
    let name = debug.split([' ', '(', '{']).next().unwrap_or("unknown");
    eprintln!("Preview skipped {name}");
}
