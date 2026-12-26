//! This computer served as a work machine, managed from its desktop: the
//! services, pairing other computers and forgetting them.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use dioxus::prelude::*;
use tsumugi_connect::serving::{self as services, Asking, Client, Serving, ThisComputer};

use crate::components::{
    Button, ConfirmInline, Select, SettingGroup, SettingRow, SettingsError, Toggle,
};

/// How often the pane asks the gateway again, so a request a client just
/// sent shows without the operator reaching for a button.
const LOOK_AGAIN: Duration = Duration::from_secs(3);

/// The start of a fingerprint, as the CLI shows it.
pub(crate) fn short(fingerprint: &str) -> &str {
    fingerprint.get(..16).unwrap_or(fingerprint)
}

/// A computer's name, marked when it is this computer reaching its own
/// gateway.
fn named(name: &str, this_computer: bool) -> String {
    match this_computer {
        true => format!("{name} (this computer)"),
        false => name.to_string(),
    }
}

fn asking_hint(request: &Asking) -> String {
    let paired = match request.paired {
        true => "Paired already; pairing again keeps it paired. ",
        false => "",
    };
    format!(
        "{paired}Type the code it shows. Key {}",
        short(&request.fingerprint)
    )
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// How long ago `then` was, as a person reads it, both in seconds since the
/// Unix epoch.
fn since(then: u64, now: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    let ago = now.saturating_sub(then);
    let (count, unit) = match ago {
        0..MINUTE => return "just now".into(),
        MINUTE..HOUR => (ago / MINUTE, "minute"),
        HOUR..DAY => (ago / HOUR, "hour"),
        _ => (ago / DAY, "day"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

fn remaining_at(seconds: Option<u64>, elapsed: Duration) -> Option<u64> {
    seconds.map(|secs| secs.saturating_sub(elapsed.as_secs()))
}

fn format_remaining(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m {}s", seconds / 60, seconds % 60)
    }
}

fn copy(text: &str, mut error: Signal<Option<String>>, mut notice: Signal<Option<String>>) {
    error.set(None);
    notice.set(None);
    match crate::clipboard::copy_to_clipboard(text) {
        Ok(()) => notice.set(Some("Copied to clipboard.".into())),
        Err(_) => error.set(Some("Could not copy to the clipboard.".into())),
    }
}

fn qr_code(address: &str) -> Element {
    match crate::qr::svg_path(address) {
        Ok((_, svg)) => rsx! {
            div { class: "serving-qr", role: "img", aria_label: "Connection QR code", dangerous_inner_html: svg }
        },
        Err(_) => {
            rsx! { SettingsError { "Could not create a QR code. Copy the address instead." } }
        }
    }
}

#[component]
fn TailcatAddress(
    enabled: ReadSignal<bool>,
    error: Signal<Option<String>>,
    notice: Signal<Option<String>>,
) -> Element {
    let mut address = use_signal(|| None::<String>);
    let mut revealed = use_signal(|| false);
    use_future(move || async move {
        let here = ThisComputer::current();
        loop {
            let current = here.tailcat_address(*enabled.peek());
            if *address.peek() != current {
                revealed.set(false);
                address.set(current);
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        }
    });
    rsx! {
        if address.read().is_some() {
            SettingRow { label: "Tailcat address", hint: "The address and QR code contain a secret. Keep them out of screenshots, screen sharing and shared clipboards.",
                Button { onclick: move |_| {
                    if let Some(text) = address.read().as_deref() { copy(text, error, notice); }
                }, "Copy address" }
                Button { onclick: move |_| revealed.toggle(),
                    if revealed() { "Hide" } else { "Show QR & address" }
                }
            }
            if revealed() {
                if let Some(text) = address.read().as_deref() {
                    div { class: "serving-addresses",
                        {qr_code(text)}
                        code { class: "serving-detail", "{text}" }
                    }
                }
            }
        } else if enabled() {
            SettingRow { label: "Tailcat address", hint: "Waiting for the tunnel to publish its address…" }
        }
    }
}

#[component]
fn LanAddress(
    addresses: Vec<String>,
    error: Signal<Option<String>>,
    notice: Signal<Option<String>>,
) -> Element {
    let mut selected = use_signal(String::new);
    let mut show = use_signal(|| false);
    let Some(first) = addresses.first() else {
        return rsx! { SettingRow { label: "Local address", hint: "No local address available." } };
    };
    let address = addresses
        .iter()
        .find(|a| **a == *selected.read())
        .unwrap_or(first);
    rsx! {
        SettingRow { label: "Local address", hint: "Choose an address on the same network as the other device.",
            Select {
                label: "Local address",
                class: "serving-select",
                value: address.clone(),
                choices: addresses.iter().map(|a| (a.clone(), a.clone())).collect::<Vec<_>>(),
                onchange: move |value| selected.set(value),
            }
            Button { onclick: {
                let address = address.clone();
                move |_| copy(&address, error, notice)
            }, "Copy" }
            Button { onclick: move |_| show.toggle(), if show() { "Hide" } else { "Show QR" } }
        }
        if show() {
            div { class: "serving-addresses", {qr_code(address)} }
        }
    }
}

#[component]
pub(crate) fn ServingPane() -> Element {
    let here = use_hook(ThisComputer::current);
    // None until the gateway was first asked.
    let mut serving = use_signal(|| None::<Option<Serving>>);
    let mut revoking = use_signal(|| None::<String>);
    let refresh = use_signal(|| std::rc::Rc::new(tokio::sync::Notify::new()));
    let mut remaining = use_signal(|| None::<u64>);
    let mut asking = use_signal(Vec::<Asking>::new);
    let mut clients = use_signal(Vec::<Client>::new);
    let mut codes = use_signal(HashMap::<u64, String>::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut notice = use_signal(|| None::<String>);
    let mut tailcat = use_resource(services::tailcat_status);
    // What turning it on asks for; once on, the gateway tells what it does.
    let mut advertise = use_signal(|| true);
    use_future({
        let here = here.clone();
        move || {
            let here = here.clone();
            async move {
                let wake = refresh();
                loop {
                    let now = here.serving().await;
                    let sampled = Instant::now();
                    let seconds = now.as_ref().and_then(|status| status.open_remaining_secs);
                    let waiting = match &now {
                        Some(now) if now.pairing => here.asking().await.unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    // Set only when changed: drawing the pane again while
                    // nothing changed would disturb what is being typed.
                    if *asking.peek() != waiting {
                        asking.set(waiting);
                    }
                    if serving.peek().as_ref() != Some(&now) {
                        serving.set(Some(now));
                    }
                    match here.clients() {
                        Ok(paired) if *clients.peek() != paired => clients.set(paired),
                        Ok(_) => {}
                        Err(why) => error.set(Some(why)),
                    }
                    let poll = tokio::time::sleep(LOOK_AGAIN);
                    tokio::pin!(poll);
                    loop {
                        let left = remaining_at(seconds, sampled.elapsed());
                        if *remaining.peek() != left {
                            remaining.set(left);
                        }
                        tokio::select! {
                            _ = &mut poll => break,
                            _ = wake.notified() => break,
                            _ = tokio::time::sleep(Duration::from_secs(1)), if left.is_some() => {}
                        }
                    }
                }
            }
        }
    });
    let on = matches!(&*serving.read(), Some(Some(_)));
    let remaining = remaining();
    let pairing =
        matches!(&*serving.read(), Some(Some(now)) if now.pairing) && remaining != Some(0);
    let enabled = matches!(&*tailcat.read(), Some(Ok(status)) if status.enabled);
    rsx! {
        // Above the groups, so what was just done is seen without scrolling.
        if let Some(why) = error() { SettingsError { "{why}" } }
        if let Some(text) = notice() { p { class: "settings-agent-note", role: "status", "{text}" } }
        SettingGroup { title: "Accept connections",
            SettingRow { label: "Serve this computer",
                hint: if on { "Turning it off stops the agents and sessions paired computers started here. Your own work here keeps running." } else { "Paired computers can run agents and sessions here. It keeps serving across logins and restarts." },
                match &*serving.read() {
                    None => rsx! { span { class: "settings-hint", "Checking…" } },
                    Some(None) => rsx! {
                        Button { kind: "primary", disabled: busy(), onclick: {
                            let here = here.clone();
                            move |_| {
                                busy.set(true); error.set(None); notice.set(None);
                                let here = here.clone();
                                spawn(async move {
                                    match here.serve(advertise()).await {
                                        Ok(notes) if notes.is_empty() => {}
                                        Ok(notes) => notice.set(Some(notes.join(" "))),
                                        Err(why) => error.set(Some(why)),
                                    }
                                    refresh().notify_one();
                                    busy.set(false);
                                });
                            }
                        }, if busy() { "Starting…" } else { "Turn on" } }
                    },
                    Some(Some(_)) => rsx! {
                        Button { disabled: busy(), onclick: move |_| {
                            busy.set(true); error.set(None); notice.set(None);
                            spawn(async move {
                                if let Err(why) = services::disable().await { error.set(Some(why)); }
                                tailcat.restart();
                                refresh().notify_one();
                                busy.set(false);
                            });
                        }, if busy() { "Stopping…" } else { "Turn off" } }
                    },
                }
            }
            SettingRow { label: "Announce on this network", hint: "Computers on the same network find this one without typing its address. Off, they pair with its address alone.",
                Toggle {
                    disabled: busy(),
                    checked: match &*serving.read() { Some(Some(now)) => now.announcing, _ => advertise() },
                    onchange: {
                        let here = here.clone();
                        move |announce: bool| {
                            advertise.set(announce);
                            if !on { return; }
                            busy.set(true); error.set(None); notice.set(None);
                            let here = here.clone();
                            spawn(async move {
                                if let Err(why) = here.serve(announce).await { error.set(Some(why)); }
                                refresh().notify_one();
                                busy.set(false);
                            });
                        }
                    },
                }
            }
            match &*tailcat.read() {
                Some(Ok(status)) => rsx! {
                    SettingRow { label: "Internet (Tailcat)",
                        hint: status.problem.clone().unwrap_or_else(|| "Paired phones can connect over the internet.".into()),
                        Toggle { checked: status.enabled, disabled: busy(), label: "Internet (Tailcat)",
                            onchange: move |enabled| {
                                busy.set(true); error.set(None); notice.set(None);
                                spawn(async move {
                                    match services::set_tailcat(enabled).await {
                                        Ok(notes) if notes.is_empty() => {}
                                        Ok(notes) => notice.set(Some(notes.join(" "))),
                                        Err(why) => error.set(Some(why)),
                                    }
                                    tailcat.restart();
                                    refresh().notify_one();
                                    busy.set(false);
                                });
                            },
                        }
                    }
                },
                Some(Err(why)) => rsx! {
                    SettingRow { label: "Internet (Tailcat)", hint: why.clone() }
                },
                None => rsx! {
                    SettingRow { label: "Internet (Tailcat)", hint: "Checking…" }
                },
            }
            if !busy() {
                TailcatAddress { enabled, error, notice }
            }
        }
        if on {
            SettingGroup { title: "Pair a computer",
                SettingRow { label: if pairing {
                        remaining.map_or_else(|| "Waiting for requests".to_owned(), |secs| format!("Waiting for requests · expires in {}", format_remaining(secs)))
                    } else { "Allow pairing".to_owned() },
                    hint: if pairing { "On the other device, select this computer or enter its address." } else { "Accept pairing requests for the next ten minutes." },
                    if pairing {
                        Button { title: "Extend pairing by ten minutes", onclick: {
                            let here = here.clone();
                            move |_| {
                                let here = here.clone();
                                spawn(async move {
                                    error.set(here.extend_pairing(remaining.unwrap_or_default()).await.err());
                                    refresh().notify_one();
                                });
                            }
                        }, "Extend" }
                        Button { onclick: {
                            let here = here.clone();
                            move |_| { let here = here.clone(); spawn(async move { error.set(here.close_pairing().await.err()); refresh().notify_one(); }); }
                        }, "Stop" }
                    } else {
                        Button { kind: "primary", onclick: {
                            let here = here.clone();
                            move |_| { let here = here.clone(); notice.set(None); spawn(async move { error.set(here.open_pairing().await.err()); refresh().notify_one(); }); }
                        }, "Allow pairing" }
                    }
                }
                if pairing && asking.read().is_empty() {
                    SettingRow { label: "No request yet", hint: "A request shows here as soon as the other computer asks." }
                }
                for request in asking.read().iter().filter(|_| pairing).cloned() {
                    SettingRow { key: "{request.id}", label: named(&request.name, request.this_computer), hint: asking_hint(&request),
                        // Kept on every key, so Pair is enabled as soon as a code is typed.
                        input { class: "settings-command", r#type: "text", aria_label: "Code shown on {request.name}", placeholder: "Code", autocomplete: "off", spellcheck: false,
                            value: codes.read().get(&request.id).cloned().unwrap_or_default(),
                            oninput: move |e| { codes.write().insert(request.id, e.value()); },
                        }
                        Button { onclick: {
                            let here = here.clone();
                            move |_| { let here = here.clone(); spawn(async move { error.set(here.refuse(request.id).await.err()); refresh().notify_one(); }); }
                        }, "Refuse" }
                        Button { kind: "primary", disabled: codes.read().get(&request.id).is_none_or(|code| code.trim().is_empty()), onclick: {
                            let here = here.clone();
                            let name = request.name.clone();
                            move |_| {
                                let (here, name) = (here.clone(), name.clone());
                                let code = codes.peek().get(&request.id).cloned().unwrap_or_default();
                                error.set(None);
                                spawn(async move {
                                    match here.approve(request.id, &code).await {
                                        Ok(()) => notice.set(Some(format!("Paired {name}. Pairing is closed now; allow it again to pair another computer."))),
                                        Err(why) => error.set(Some(format!("Not paired: {why}. If {name} still asks, it shows a new code."))),
                                    }
                                    refresh().notify_one();
                                    codes.write().remove(&request.id);
                                });
                            }
                        }, "Pair" }
                    }
                }
            }
        }
        SettingGroup { title: "Paired computers",
            if clients.read().is_empty() {
                SettingRow { label: "None yet", hint: "" }
            }
            for client in clients.read().clone() {
                SettingRow { key: "{client.fingerprint}", label: named(&client.name, client.this_computer), hint: format!("Paired {} · Key {}", since(client.paired_at, now()), short(&client.fingerprint)),
                    Button { kind: "danger", onclick: {
                        let fingerprint = client.fingerprint.clone();
                        move |_| revoking.set(Some(fingerprint.clone()))
                    }, "Revoke…" }
                }
                if revoking().as_ref() == Some(&client.fingerprint) {
                    ConfirmInline {
                        question: "Revoke access for {client.name}?",
                        confirm: "Revoke",
                        onkeep: move |()| revoking.set(None),
                        onconfirm: {
                            let here = here.clone();
                            let client = client.clone();
                            move |_| {
                                revoking.set(None);
                                let (here, client) = (here.clone(), client.clone());
                                spawn(async move {
                                    match here.revoke(&client.fingerprint).await {
                                        Ok(()) => notice.set(Some(format!("{} can no longer connect.", client.name))),
                                        Err(why) => error.set(Some(why)),
                                    }
                                    refresh().notify_one();
                                });
                            }
                        },
                        p { class: "settings-agent-note", "This disconnects the device. It will need to pair again." }
                    }
                }
            }
        }
        if let Some(Some(now)) = &*serving.read() {
            SettingGroup { title: "How to reach it",
                LanAddress { addresses: now.addresses.clone(), error, notice }
                SettingRow { label: "This computer's key", hint: "Paired computers check it every time they connect.",
                    Button { onclick: {
                        let key = now.server.clone();
                        move |_| copy(&key, error, notice)
                    }, "Copy" }
                    code { class: "serving-detail", title: "{now.server}", "{short(&now.server)}" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_ticks_count_from_the_sample_and_stop_at_zero() {
        assert_eq!(remaining_at(Some(10), Duration::from_millis(1920)), Some(9));
        assert_eq!(remaining_at(Some(10), Duration::from_secs(12)), Some(0));
        assert_eq!(remaining_at(None, Duration::from_secs(1)), None);
    }

    #[test]
    fn remaining_time_shows_minutes_and_seconds() {
        assert_eq!(format_remaining(582), "9m 42s");
        assert_eq!(format_remaining(60), "1m 0s");
        assert_eq!(format_remaining(1), "1s");
        assert_eq!(format_remaining(0), "0s");
    }

    #[test]
    fn a_pairing_is_dated_by_how_long_ago_it_was() {
        let now = 10 * 24 * 60 * 60;
        assert_eq!(since(now - 5, now), "just now");
        assert_eq!(since(now - 60, now), "1 minute ago");
        assert_eq!(since(now - 3 * 60 * 60, now), "3 hours ago");
        assert_eq!(since(now - 2 * 24 * 60 * 60, now), "2 days ago");
        assert_eq!(since(now + 5, now), "just now", "a clock set back");
    }

    #[test]
    fn this_computer_reaching_its_own_gateway_is_marked() {
        assert_eq!(named("mac", true), "mac (this computer)");
        assert_eq!(named("mac", false), "mac");
    }

    #[test]
    fn a_fingerprint_is_shown_by_its_start() {
        assert_eq!(short("0123456789abcdef0123"), "0123456789abcdef");
        assert_eq!(short("0123"), "0123");
    }
}
