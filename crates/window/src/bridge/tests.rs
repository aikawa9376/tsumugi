#[test]
fn a_new_home_chat_that_cannot_be_opened_says_why_and_that_it_can_be_asked_for_again() {
    assert_eq!(
        super::new_chat_failed("Ada", "no such profile"),
        "Could not open a new Home Chat for Ada: no such profile. Try New Home Chat again."
    );
    assert_eq!(
        super::new_chat_reserved("Ada"),
        "Ada's Home Chat is in a turn; it switches to a new Home Chat when this turn ends"
    );
}

use tokio::sync::mpsc::UnboundedSender;
use tsumugi_core::host::Link;
use tsumugi_core::zoom::Step;
use tsumugi_protocol::Event;
use tsumugi_protocol::testing::snapshot;
use tsumugi_protocol::{ConfigFile, ConfigWork, FileText, SPOKEN, WorkSnapshot, agree};

use super::*;
#[tokio::test]
async fn system_usage_only_redraws_meters() {
    use std::cell::Cell;
    #[derive(Clone, Default)]
    struct Watch {
        signals: Cell<Option<(Signal<Readings>, Signal<Samples>)>>,
        meters: Cell<usize>,
        panels: Cell<usize>,
    }
    #[component]
    fn Subscriber(meter: bool) -> Element {
        let watch = use_context::<Rc<Watch>>();
        let (readings, samples) = watch.signals.get().unwrap();
        if meter {
            let _ = samples.read();
            watch.meters.set(watch.meters.get() + 1);
        } else {
            let _ = readings.read();
            watch.panels.set(watch.panels.get() + 1);
        }
        rsx! { div {} }
    }
    #[component]
    fn Frame() -> Element {
        let watch = use_context::<Rc<Watch>>();
        watch
            .signals
            .set(Some((use_signal(Readings::new), use_signal(Samples::new))));
        rsx! { Subscriber {meter:true} Subscriber {meter:false} }
    }
    let watch = Rc::new(Watch::default());
    let mut dom = VirtualDom::new(Frame).with_root_context(watch.clone());
    dom.rebuild_in_place();
    let (readings, samples) = watch.signals.get().unwrap();
    let id = EnvironmentId::new("remote");
    let mut source = Readings::from([
        (id.clone(), DetailsWork::default()),
        (EnvironmentId::unbound(), DetailsWork::default()),
    ]);
    for step in 0..6 {
        let work = source.get_mut(&id).unwrap();
        match step {
            0 => work.system = Some(Default::default()),
            1 => work.system.as_mut().unwrap().cpu = Some(0.5),
            2 => {
                work.sessions.insert("s".into(), Default::default());
            }
            3 => {
                work.repositories.insert("/repo".into(), vec![]);
            }
            4 => work.system.as_mut().unwrap().host_processes = Some(Default::default()),
            _ => {
                source.remove(&id);
            }
        }
        watch.meters.set(0);
        watch.panels.set(0);
        dom.in_runtime(|| {
            assert_eq!(
                same_readings_without_system(source.iter(), &readings.peek()),
                matches!(step, 1 | 4)
            );
            publish_readings(|| source.iter(), readings, samples);
            assert!(readings.peek().values().all(|d| d.system.is_none()));
            assert_eq!(samples.peek().get(&id), source.get(&id).map(|d| &d.system));
        });
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        assert_eq!(watch.meters.get(), usize::from(!matches!(step, 2 | 3)));
        assert_eq!(watch.panels.get(), usize::from(!matches!(step, 1 | 4)));
    }
}

/// A work host holding `work`, which answers hello as one does.
struct Answering {
    work: WorkSnapshot,
    events: UnboundedSender<Event>,
}

impl HostLink for Answering {
    fn send(&self, request: Request) {
        if let Request::Hello { versions } = request {
            let version = agree(SPOKEN, &versions).expect("a version both speak");
            let _ = self.events.send(Event::Welcome { version });
            let _ = self
                .events
                .send(Event::Snapshot(Box::new(self.work.clone())));
        }
    }
}

/// The window as `AppCtx` runs it, without Dioxus: each message stepped,
/// its effects run, and every event a host sends back stepped in turn.
struct Window {
    view: ViewState,
    links: Links<Answering>,
    events: Vec<(EnvironmentId, Events)>,
    drawn: Vec<Effect>,
}

/// The work of a host that read these settings.
fn work_reading(settings: &str) -> WorkSnapshot {
    let config = ConfigWork {
        settings: Some(ConfigFile {
            path: "/c/settings.toml".into(),
            text: FileText::Read {
                text: settings.into(),
            },
        }),
        ..ConfigWork::default()
    };
    snapshot().with(|w| w.config = config).build()
}

/// A host holding `work`, and the events it sends back.
fn answering(work: WorkSnapshot) -> (Answering, Events) {
    let (sent, events) = tokio::sync::mpsc::unbounded_channel();
    let link = Answering { work, events: sent };
    (link, Events::Local(events))
}

impl Window {
    /// A window opened on a host that read these settings.
    fn open(settings: &str) -> Self {
        let own = EnvironmentId::default();
        let (link, events) = answering(work_reading(settings));
        let mut window = Self {
            view: ViewState::default(),
            links: Links::new(own.clone(), link),
            events: vec![(own.clone(), events)],
            drawn: Vec::new(),
        };
        window.dispatch(Msg::Opened {
            home: Default::default(),
            environment: own,
        });
        window
    }

    /// The window links to `environment` too, whose host holds `work`.
    fn link(&mut self, environment: EnvironmentId, work: WorkSnapshot) {
        let (link, events) = answering(work);
        self.links.add(environment.clone(), || link);
        self.events.push((environment, events));
    }

    fn dispatch(&mut self, msg: Msg) {
        let drawn = pump(&mut self.view, &self.links, &mut self.events, [msg]);
        self.drawn.extend(drawn);
    }
}

#[test]
fn each_environment_s_host_is_greeted_through_its_own_link_and_its_work_kept_as_its_own() {
    let mut window = Window::open("zoom = 1.25\n");
    let there = EnvironmentId::new("there");
    window.link(there.clone(), work_reading("zoom = 2.0\n"));
    window.dispatch(Msg::EnvironmentOpened {
        environment: there.clone(),
        name: "There".into(),
    });
    assert_eq!(
        window.view.hosts.work(&there),
        Some(&work_reading("zoom = 2.0\n"))
    );
    assert_eq!(
        window.view.hosts.own().work,
        Some(work_reading("zoom = 1.25\n"))
    );
    assert_eq!(
        window.view.hosts.get(&there).map(|h| &h.link),
        Some(&Link::Ready {
            version: *SPOKEN.iter().max().unwrap()
        })
    );
}

#[test]
fn a_work_host_starts_in_the_work_instance_its_route_names_with_its_sockets_named() {
    let to = work_host(
        "/w/host/host.sock".into(),
        std::path::Path::new("/w/felis/daemon.sock"),
        "work",
    );
    assert_eq!(to.program, crate::panes::tsumugi_program());
    assert_eq!(to.args, ["host"]);
    let named = |name: &str| {
        to.env
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(named("TSUMUGI_WORK_INSTANCE"), Some(Some("work".into())));
    assert_eq!(
        named("TSUMUGI_INSTANCE"),
        Some(Some("work".into())),
        "an instance apart from its routing would set the routing aside"
    );
    assert_eq!(
        named("TSUMUGI_HOST"),
        Some(Some("/w/host/host.sock".into()))
    );
    assert_eq!(
        named("TSUMUGI_DAEMON"),
        Some(Some("/w/felis/daemon.sock".into()))
    );
    assert_eq!(
        named("TSUMUGI_ENVIRONMENT"),
        Some(None),
        "the window's own environment is not handed down"
    );
}

#[test]
#[cfg_attr(windows, ignore = "written with Unix paths")]
fn the_window_s_own_work_host_is_started_with_its_routing_named_as_an_added_one_s_is() {
    let route = Route::bound(
        &tsumugi_connect::environments::Binding {
            environment: "own".into(),
            name: "Own".into(),
            target: tsumugi_connect::Target::Local,
            scope: Some("scope-a".into()),
            client: "client".into(),
            work_instance: Some("work".into()),
        },
        "client",
        std::path::Path::new("/state"),
        crate::link::Toward::own(),
    );
    let Ok(crate::link::Toward::Local {
        host,
        terminal,
        work,
    }) = route.toward
    else {
        panic!("a local route");
    };
    let env = work_host(host, &terminal, &work).env;
    assert!(
        env.contains(&("TSUMUGI_WORK_INSTANCE".into(), Some("work".into()))),
        "{env:?}"
    );
    assert!(
        env.contains(&(
            "TSUMUGI_HOST".into(),
            Some("/state/tsumugi/instances/work/host/host.sock".into())
        )),
        "{env:?}"
    );
}

#[test]
fn each_request_goes_to_the_link_of_its_environment_and_one_to_none_is_dropped() {
    #[derive(Default)]
    struct Recording(std::cell::RefCell<Vec<Request>>);
    impl HostLink for Recording {
        fn send(&self, request: Request) {
            self.0.borrow_mut().push(request);
        }
    }
    let mut links = Links::new(EnvironmentId::new("here"), Recording::default());
    links.add(EnvironmentId::new("there"), Recording::default);
    let mut local = Vec::new();
    let gone = EnvironmentId::new("gone");
    links.add(gone.clone(), Recording::default);
    links.remove(&gone);
    run(
        vec![
            Effect::Host {
                environment: EnvironmentId::new("there"),
                request: Request::Relist,
            },
            Effect::Host {
                environment: EnvironmentId::new("here"),
                request: Request::Snapshot,
            },
            Effect::Reveal {
                environment: gone.clone(),
                path: "/w/a.rs".into(),
            },
            Effect::Open {
                environment: gone,
                target: "/w/a.rs".into(),
            },
            Effect::Host {
                environment: EnvironmentId::new("nowhere"),
                request: Request::ReadAgain,
            },
        ],
        &links,
        |effect| local.push(effect),
    );
    let sent = |environment: &str| {
        links
            .get(&EnvironmentId::new(environment))
            .unwrap()
            .0
            .borrow()
            .clone()
    };
    assert_eq!(sent("here"), vec![Request::Snapshot]);
    assert_eq!(sent("there"), vec![Request::Relist]);
    assert!(local.is_empty());
}

/// A task an overlay's handler starts through the window, as a picker
/// does when Enter resumes a conversation and closes it.
#[tokio::test]
async fn work_started_from_an_overlay_outlives_the_overlay() {
    use std::cell::Cell;

    #[derive(Clone)]
    struct Asked {
        window: ScopeId,
        done: Rc<Cell<bool>>,
    }

    #[component]
    fn Overlay(onmount: EventHandler<()>) -> Element {
        let asked = use_context::<Asked>();
        use_hook(move || {
            as_from(asked.window, || {
                let done = asked.done.clone();
                spawn(async move {
                    tokio::task::yield_now().await;
                    done.set(true);
                });
            });
            onmount.call(());
        });
        rsx! { div {} }
    }

    #[component]
    fn Frame() -> Element {
        let done = use_context::<Rc<Cell<bool>>>();
        use_context_provider(|| Asked {
            window: current_scope_id(),
            done,
        });
        let mut open = use_signal(|| true);
        rsx! {
            if open() {
                Overlay { onmount: move |_| open.set(false) }
            }
        }
    }

    let done = Rc::new(Cell::new(false));
    let mut dom = VirtualDom::new(Frame).with_root_context(done.clone());
    dom.rebuild_in_place();
    for _ in 0..4 {
        let _ =
            tokio::time::timeout(std::time::Duration::from_millis(50), dom.wait_for_work()).await;
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
    assert!(done.get());
}

#[test]
fn a_local_environment_s_files_open_here_while_a_remote_one_is_shown_too() {
    let (here, there) = (EnvironmentId::new("here"), EnvironmentId::new("there"));
    let remote = |environment: &EnvironmentId| *environment == there;
    let window = tsumugi_core::content::WindowId::default();
    let action = tsumugi_core::viewers::ViewerAction::ZoomIn;
    // (effect, refused)
    let cases = [
        (
            Effect::Open {
                environment: here.clone(),
                target: "/w/a.rs".into(),
            },
            false,
        ),
        (
            Effect::Reveal {
                environment: here.clone(),
                path: "/w/a.rs".into(),
            },
            false,
        ),
        (
            Effect::Viewer {
                environment: here.clone(),
                window,
                action,
            },
            false,
        ),
        (
            Effect::Open {
                environment: there.clone(),
                target: "https://a.dev".into(),
            },
            false,
        ),
        (
            Effect::Open {
                environment: there.clone(),
                target: "/w/a.rs".into(),
            },
            true,
        ),
        (
            Effect::Reveal {
                environment: there.clone(),
                path: "/w/a.rs".into(),
            },
            true,
        ),
        (
            Effect::Viewer {
                environment: there.clone(),
                window,
                action,
            },
            true,
        ),
        (
            Effect::OpenPort {
                environment: here.clone(),
                port: 3000,
                url: "http://localhost:3000".into(),
            },
            false,
        ),
        // Forwarded, not refused.
        (
            Effect::OpenPort {
                environment: there.clone(),
                port: 3000,
                url: "http://localhost:3000".into(),
            },
            false,
        ),
    ];
    for (effect, want) in cases {
        assert_eq!(refused(&effect, remote).is_some(), want, "{effect:?}");
    }
}

#[test]
fn an_opened_window_greets_the_host_and_holds_the_work() {
    let window = Window::open("zoom = 1.25\n");
    assert_eq!(
        window.view.hosts.own().link,
        Link::Ready {
            version: *SPOKEN.iter().max().unwrap()
        }
    );
    assert!(window.view.hosts.own().work.is_some());
    assert_eq!(window.view.config.settings.zoom, 1.25);
    assert_eq!(window.drawn, vec![Effect::Zoom(1.25)]);
}

#[test]
fn the_zoom_keys_redraw_the_window_and_never_reach_the_host() {
    let mut window = Window::open("");
    window.dispatch(Msg::Zoom(Step::In));
    window.dispatch(Msg::Zoom(Step::In));
    window.dispatch(Msg::Zoom(Step::Reset));
    assert_eq!(
        window.drawn,
        vec![Effect::Zoom(1.1), Effect::Zoom(1.25), Effect::Zoom(1.0)]
    );
    assert_eq!(window.view.chrome.zoom, 1.0);
}

#[test]
fn effects_handed_before_anything_runs_them_run_first_and_in_order_once_it_is_there() {
    let ran = Rc::new(std::cell::RefCell::new(Vec::new()));
    let run_all = |handoff: &mut Handoff<u8>| {
        while let Some((run, effect)) = handoff.next_waiting() {
            run(effect);
        }
    };
    let mut handoff = Handoff::default();
    assert!(handoff.hand(1).is_none());
    assert!(handoff.hand(2).is_none());
    handoff.over(Rc::new({
        let ran = ran.clone();
        move |effect| ran.borrow_mut().push(effect)
    }));
    assert!(
        handoff.hand(3).is_none(),
        "waits behind those handed before"
    );
    run_all(&mut handoff);
    let (run, effect) = handoff.hand(4).expect("nothing waits, so it runs now");
    run(effect);
    run_all(&mut handoff);
    assert_eq!(*ran.borrow(), [1, 2, 3, 4]);
}

#[test]
fn matching_appearance_is_checked_again_only_after_a_change_or_reconnection() {
    use crate::client_settings::{Preferences, Written};
    use tsumugi_core::settings::Settings;
    let id = EnvironmentId::new("here");
    let mut written = Written::default();
    let mut settings = Settings::default();
    let prefs = Preferences::of(&settings);
    let work = work_reading("").config;
    assert!(written.needs_check(&id, &work, &prefs));
    assert!(!written.needs_check(&id, &work, &prefs));
    let changed = work_reading("# edited").config;
    assert!(written.needs_check(&id, &changed, &prefs));
    settings.light_theme.push('x');
    let next = Preferences::of(&settings);
    assert!(written.needs_check(&id, &changed, &next));
    assert!(!written.needs_check(&id, &changed, &next));
    written.forget_check(&id);
    assert!(written.needs_check(&id, &changed, &next));
}

#[tokio::test]
async fn a_git_ask_cannot_fall_back_to_the_same_path_after_unlinking() {
    let there = EnvironmentId::new("there");
    let mut links = Links::new(EnvironmentId::new("here"), "/w");
    links.add(there.clone(), || "/w");
    links.remove(&there);
    let answer = ask_link(&links, &there, |_| std::future::ready(Answer::Done)).await;
    assert!(matches!(answer, Answer::Failed { .. }));
}
