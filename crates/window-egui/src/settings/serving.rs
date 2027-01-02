//! This computer served as a work machine: the services, pairing other
//! computers and forgetting them.
use super::widgets::Cx;
use crate::forms::parts::{self, Weight, button, failed, note, section, switch};
use eframe::egui::{self, Color32, RichText, Sense, Ui, vec2};
use std::{collections::HashMap, sync::mpsc, time::Instant};
use tsumugi_connect::serving::{
    self as services, Asking, Client, Serving, TailcatStatus, ThisComputer,
};
use tsumugi_window_shared::serving::{
    LOOK_AGAIN, asking_hint, format_remaining, named, now, remaining_at, short, since,
};

/// What the gateway said when it was last looked at.
struct Look {
    serving: Option<Serving>,
    asking: Vec<Asking>,
    clients: Result<Vec<Client>, String>,
    tailcat: Result<TailcatStatus, String>,
}

enum Told {
    Looked(Box<Look>),
    /// Something asked for was done, with what there is to say of it.
    Did(Result<Option<String>, String>),
}

pub struct Served {
    here: ThisComputer,
    answers: (mpsc::Sender<Told>, mpsc::Receiver<Told>),
    look: Option<(Instant, Box<Look>)>,
    /// When the last look was asked for, and whether it has yet to answer.
    looked: Option<Instant>,
    looking: bool,
    busy: bool,
    said: Option<Result<String, String>>,
    /// What turning it on asks for; once on, the gateway tells what it does.
    advertise: bool,
    codes: HashMap<u64, String>,
    revoking: Option<String>,
    revealed: bool,
    address: Option<String>,
    chosen: String,
    qr: bool,
}

impl Default for Served {
    fn default() -> Self {
        Self {
            here: ThisComputer::current(),
            answers: mpsc::channel(),
            look: None,
            looked: None,
            looking: false,
            busy: false,
            said: None,
            advertise: true,
            codes: HashMap::new(),
            revoking: None,
            revealed: false,
            address: None,
            chosen: String::new(),
            qr: false,
        }
    }
}

fn joined(notes: Vec<String>) -> Option<String> {
    (!notes.is_empty()).then(|| notes.join(" "))
}

/// The code of `text`, black on white with its quiet border.
fn qr_code(ui: &mut Ui, theme: &crate::theme::Theme, text: &str) {
    let Ok(code) = tsumugi_window_shared::qr::encode(text) else {
        failed(
            ui,
            theme,
            "Could not create a QR code. Copy the address instead.",
        );
        return;
    };
    let cells = code.size() + 8;
    let pixel = ui.ctx().pixels_per_point();
    let cell = (288. * pixel / cells as f32).floor().max(1.) / pixel;
    let side = cell * cells as f32;
    let (rect, r) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Connection QR code"));
    ui.painter().rect_filled(rect, 0., Color32::WHITE);
    for y in 0..code.size() {
        for x in 0..code.size() {
            if code.get_module(x, y) {
                let at = vec2((x + 4) as f32, (y + 4) as f32) * cell;
                let module = egui::Rect::from_min_size(rect.min + at, vec2(cell, cell));
                ui.painter().rect_filled(module, 0., Color32::BLACK);
            }
        }
    }
}

impl Served {
    fn receive(&mut self) {
        while let Ok(told) = self.answers.1.try_recv() {
            match told {
                Told::Looked(look) => {
                    self.looking = false;
                    let address = self
                        .here
                        .tailcat_address(look.tailcat.as_ref().is_ok_and(|t| t.enabled));
                    if address != self.address {
                        (self.revealed, self.address) = (false, address);
                    }
                    if let Err(why) = &look.clients {
                        self.said = Some(Err(why.clone()));
                    }
                    self.look = Some((Instant::now(), look));
                }
                Told::Did(done) => {
                    self.busy = false;
                    self.said = match done {
                        Ok(said) => said.map(Ok),
                        Err(why) => Some(Err(why)),
                    };
                    // Looked at again at once.
                    self.looked = None;
                }
            }
        }
    }

    fn look_again(&mut self, ui: &Ui, cx: &Cx<'_, '_>) {
        let due = self.looked.is_none_or(|at| at.elapsed() >= LOOK_AGAIN);
        if due && !self.looking {
            (self.looking, self.looked) = (true, Some(Instant::now()));
            let here = self.here.clone();
            cx.spawn(ui, &self.answers.0, async move {
                let serving = here.serving().await;
                let asking = match &serving {
                    Some(serving) if serving.pairing => here.asking().await.unwrap_or_default(),
                    _ => Vec::new(),
                };
                Told::Looked(Box::new(Look {
                    serving,
                    asking,
                    clients: here.clients(),
                    tailcat: services::tailcat_status().await,
                }))
            });
        }
    }

    /// Does `work`, and says what came of it.
    fn act(
        &mut self,
        ui: &Ui,
        cx: &Cx<'_, '_>,
        work: impl Future<Output = Result<Option<String>, String>> + Send + 'static,
    ) {
        (self.busy, self.said) = (true, None);
        cx.spawn(ui, &self.answers.0, async move { Told::Did(work.await) });
    }

    fn copy(&mut self, ui: &Ui, text: &str) {
        ui.ctx().copy_text(text.to_owned());
        self.said = Some(Ok("Copied to clipboard.".into()));
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_, '_>) {
        let theme = cx.theme();
        self.receive();
        self.look_again(ui, cx);
        // A second apart, for the time pairing has left.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
        match &self.said {
            Some(Ok(said)) => parts::card_note(ui, theme, said),
            Some(Err(why)) => parts::card_failed(ui, theme, why),
            None => {}
        }
        let serving = self.look.as_ref().map(|(_, l)| l.serving.clone());
        let tailcat = self.look.as_ref().map(|(_, l)| l.tailcat.clone());
        let on = matches!(serving, Some(Some(_)));
        let busy = self.busy;
        section(ui, theme, "Accept connections");
        let says = if on {
            "Turning it off stops the agents and sessions paired computers started here. Your own work here keeps running."
        } else {
            "Paired computers can run agents and sessions here. It keeps serving across logins and restarts."
        };
        let (mut turn_on, mut turn_off) = (false, false);
        parts::row(
            ui,
            theme,
            "Serve this computer",
            says,
            |ui| match &serving {
                None => note(ui, theme, "Checking…"),
                Some(None) => {
                    let label = if busy { "Starting…" } else { "Turn on" };
                    turn_on = button(ui, theme, Weight::Primary, label, !busy);
                }
                Some(Some(_)) => {
                    let label = if busy { "Stopping…" } else { "Turn off" };
                    turn_off = button(ui, theme, Weight::Plain, label, !busy);
                }
            },
        );
        if turn_on {
            let (here, advertise) = (self.here.clone(), self.advertise);
            self.act(
                ui,
                cx,
                async move { here.serve(advertise).await.map(joined) },
            );
        }
        if turn_off {
            self.act(ui, cx, async { services::disable().await.map(|()| None) });
        }
        let announcing = match &serving {
            Some(Some(serving)) => serving.announcing,
            _ => self.advertise,
        };
        let mut announce = announcing;
        parts::row(
            ui,
            theme,
            "Announce on this network",
            "Computers on the same network find this one without typing its address. Off, they pair with its address alone.",
            |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    switch(ui, theme, "Announce on this network", &mut announce)
                });
            },
        );
        if announce != announcing {
            self.advertise = announce;
            if on {
                let here = self.here.clone();
                self.act(
                    ui,
                    cx,
                    async move { here.serve(announce).await.map(|_| None) },
                );
            }
        }
        let internet = "Internet (Tailcat)";
        match &tailcat {
            Some(Ok(status)) => {
                let says = status.problem.as_deref();
                let says = says.unwrap_or("Paired phones can connect over the internet.");
                let mut enabled = status.enabled;
                parts::row(ui, theme, internet, says, |ui| {
                    ui.add_enabled_ui(!busy, |ui| switch(ui, theme, internet, &mut enabled));
                });
                if enabled != status.enabled {
                    self.act(ui, cx, async move {
                        services::set_tailcat(enabled).await.map(joined)
                    });
                }
            }
            Some(Err(why)) => parts::row(ui, theme, internet, why, |_| {}),
            None => parts::row(ui, theme, internet, "Checking…", |_| {}),
        }
        if !busy {
            let enabled = matches!(&tailcat, Some(Ok(status)) if status.enabled);
            self.tailcat_address(ui, cx, enabled);
        }
        if on {
            self.pairing(ui, cx);
        }
        self.clients(ui, cx);
        if let Some(Some(serving)) = &serving {
            section(ui, theme, "How to reach it");
            self.lan_address(ui, cx, &serving.addresses);
            let mut copy = false;
            parts::row(
                ui,
                theme,
                "This computer's key",
                "Paired computers check it every time they connect.",
                |ui| {
                    copy = button(ui, theme, Weight::Plain, "Copy", true);
                    let key = RichText::new(short(&serving.server)).monospace().size(12.);
                    ui.label(key).on_hover_text(&serving.server);
                },
            );
            if copy {
                self.copy(ui, &serving.server);
            }
        }
    }

    fn tailcat_address(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>, enabled: bool) {
        let theme = cx.theme();
        let Some(address) = self.address.clone() else {
            if enabled {
                let waiting = "Waiting for the tunnel to publish its address…";
                parts::row(ui, theme, "Tailcat address", waiting, |_| {});
            }
            return;
        };
        let (mut copy, mut toggle) = (false, false);
        let show = if self.revealed {
            "Hide"
        } else {
            "Show QR & address"
        };
        parts::row(
            ui,
            theme,
            "Tailcat address",
            "The address and QR code contain a secret. Keep them out of screenshots, screen sharing and shared clipboards.",
            |ui| {
                toggle = button(ui, theme, Weight::Plain, show, true);
                copy = button(ui, theme, Weight::Plain, "Copy address", true);
            },
        );
        if copy {
            self.copy(ui, &address);
        }
        self.revealed ^= toggle;
        if self.revealed {
            parts::card_item(ui, theme, |ui| {
                qr_code(ui, theme, &address);
                ui.label(RichText::new(&address).monospace().size(12.));
            });
        }
    }

    fn lan_address(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>, addresses: &[String]) {
        let theme = cx.theme();
        let Some(first) = addresses.first() else {
            let none = "No local address available.";
            parts::row(ui, theme, "Local address", none, |_| {});
            return;
        };
        let address = addresses
            .iter()
            .find(|a| **a == self.chosen)
            .unwrap_or(first);
        let mut chosen = address.clone();
        let (mut copy, mut toggle) = (false, false);
        let show = if self.qr { "Hide" } else { "Show QR" };
        parts::row(
            ui,
            theme,
            "Local address",
            "Choose an address on the same network as the other device.",
            |ui| {
                toggle = button(ui, theme, Weight::Plain, show, true);
                copy = button(ui, theme, Weight::Plain, "Copy", true);
                let options = addresses.iter().map(|a| (a.clone(), a.clone()));
                parts::select(ui, theme, &mut false, "address", &mut chosen, options);
            },
        );
        if copy {
            self.copy(ui, &chosen);
        }
        self.qr ^= toggle;
        if self.qr {
            parts::card_item(ui, theme, |ui| {
                qr_code(ui, theme, &chosen);
            });
        }
        self.chosen = chosen;
    }

    fn pairing(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        let Some((at, look)) = &self.look else {
            return;
        };
        let Some(serving) = &look.serving else {
            return;
        };
        let remaining = remaining_at(serving.open_remaining_secs, at.elapsed());
        let pairing = serving.pairing && remaining != Some(0);
        let asking = if pairing {
            look.asking.clone()
        } else {
            Vec::new()
        };
        section(ui, theme, "Pair a computer");
        let label = if !pairing {
            "Allow pairing".to_owned()
        } else if let Some(seconds) = remaining {
            let left = format_remaining(seconds);
            format!("Waiting for requests · expires in {left}")
        } else {
            "Waiting for requests".to_owned()
        };
        let says = if pairing {
            "On the other device, select this computer or enter its address."
        } else {
            "Accept pairing requests for the next ten minutes."
        };
        let (mut allow, mut extend, mut stop) = (false, false, false);
        parts::row(ui, theme, &label, says, |ui| {
            if pairing {
                stop = button(ui, theme, Weight::Plain, "Stop", true);
                extend = button(ui, theme, Weight::Plain, "Extend", true);
            } else {
                allow = button(ui, theme, Weight::Primary, "Allow pairing", true);
            }
        });
        if allow || extend || stop {
            let here = self.here.clone();
            self.act(ui, cx, async move {
                let done = if allow {
                    here.open_pairing().await
                } else if extend {
                    here.extend_pairing(remaining.unwrap_or_default()).await
                } else {
                    here.close_pairing().await
                };
                done.map(|()| None)
            });
        }
        if pairing && asking.is_empty() {
            let says = "A request shows here as soon as the other computer asks.";
            parts::row(ui, theme, "No request yet", says, |_| {});
        }
        for request in asking {
            let id = request.id;
            let name = named(&request.name, request.this_computer);
            let code = self.codes.entry(id).or_default();
            let (mut approve, mut refuse) = (false, false);
            parts::row(ui, theme, &name, &asking_hint(&request), |ui| {
                let ready = !code.trim().is_empty();
                approve = button(ui, theme, Weight::Primary, "Pair", ready);
                refuse = button(ui, theme, Weight::Plain, "Refuse", true);
                let response = ui.add(
                    egui::TextEdit::singleline(code)
                        .id_salt(("code", id))
                        .hint_text("Code")
                        .desired_width(120.)
                        .margin(egui::Margin::ZERO)
                        .frame(parts::boxed(theme)),
                );
                response.widget_info(|| {
                    let label = format!("Code shown on {}", request.name);
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, label)
                });
            });
            let code = code.clone();
            let here = self.here.clone();
            if refuse {
                self.act(ui, cx, async move { here.refuse(id).await.map(|()| None) });
            } else if approve {
                self.codes.remove(&id);
                let name = request.name.clone();
                self.act(ui, cx, async move {
                    match here.approve(id, &code).await {
                        Ok(()) => Ok(Some(format!(
                            "Paired {name}. Pairing is closed now; allow it again to pair another computer."
                        ))),
                        Err(why) => Err(format!(
                            "Not paired: {why}. If {name} still asks, it shows a new code."
                        )),
                    }
                });
            }
        }
    }

    fn clients(&mut self, ui: &mut Ui, cx: &Cx<'_, '_>) {
        let theme = cx.theme();
        let clients = self.look.as_ref().and_then(|(_, l)| l.clients.clone().ok());
        let clients = clients.unwrap_or_default();
        section(ui, theme, "Paired computers");
        if clients.is_empty() {
            parts::row(ui, theme, "None yet", "", |_| {});
        }
        for client in clients {
            let name = named(&client.name, client.this_computer);
            let says = format!(
                "Paired {} · Key {}",
                since(client.paired_at, now()),
                short(&client.fingerprint)
            );
            let mut revoke = false;
            parts::row(ui, theme, &name, &says, |ui| {
                revoke = button(ui, theme, Weight::Danger, "Revoke…", true);
            });
            if revoke {
                self.revoking = Some(client.fingerprint.clone());
            }
            if self.revoking.as_ref() != Some(&client.fingerprint) {
                continue;
            }
            let (mut confirm, mut keep) = (false, false);
            parts::card_item(ui, theme, |ui| {
                egui::Frame::new()
                    .stroke((1., theme.var("--fail")))
                    .corner_radius(8.)
                    .inner_margin(12.)
                    .show(ui, |ui| {
                        let asks = format!("Revoke access for {}?", client.name);
                        ui.label(RichText::new(asks).font(crate::theme::bold(13.)));
                        note(
                            ui,
                            theme,
                            "This disconnects the device. It will need to pair again.",
                        );
                        ui.horizontal(|ui| {
                            confirm = button(ui, theme, Weight::Danger, "Revoke", true);
                            keep = button(ui, theme, Weight::Plain, "Keep", true);
                        });
                    });
            });
            if keep || confirm {
                self.revoking = None;
            }
            if confirm {
                let here = self.here.clone();
                self.act(ui, cx, async move {
                    here.revoke(&client.fingerprint).await?;
                    Ok(Some(format!("{} can no longer connect.", client.name)))
                });
            }
        }
    }
}
