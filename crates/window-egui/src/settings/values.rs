//! The settings shown: the work settings of the environment edited with this
//! computer's preferences over them, and the way a change is saved.
use super::widgets::Change;
use crate::{client::State, forms::parts::Pending};
use eframe::egui::Ui;
use tsumugi_core::{config::Config, msg::Msg, settings::Settings};
use tsumugi_model::EnvironmentId;
use tsumugi_protocol::{Ask, ConfigWork, FileText};
use tsumugi_window_shared::client_settings::{self, Preferences};

#[derive(Default)]
pub struct Values {
    pub now: Settings,
    /// The files `now` was made of.
    read: Option<ConfigWork>,
    /// The preferences last taken from this computer's file.
    preferred: Option<Preferences>,
    /// Why the settings file cannot be had.
    pub unreadable: Option<String>,
    failed: Option<String>,
    /// The settings file still to be sent.
    queued: Option<String>,
    /// The one last sent, which the next expects the host to hold.
    sent: Option<FileText>,
    pending: Pending,
}

impl Values {
    /// Takes in what the host and this computer hold, when the files changed.
    pub fn take(&mut self, state: &State, env: &EnvironmentId) {
        // Changed by hand or in another window.
        let chosen = &state.preferences.chosen;
        if self.preferred != *chosen {
            self.preferred = chosen.clone();
            if let Some(chosen) = chosen {
                chosen.apply(&mut self.now);
            }
        }
        let Some(files) = state.view.hosts.work(env).map(|w| &w.config) else {
            return;
        };
        let same = |read: &ConfigWork| {
            read.settings == files.settings && read.configured == files.configured
        };
        if self.read.as_ref().is_some_and(same) || self.pending.busy() || self.queued.is_some() {
            return;
        }
        self.read = Some(files.clone());
        self.sent = None;
        let config = Config::of_work(files);
        self.unreadable = config.settings_error;
        self.now = config.settings;
        match client_settings::load() {
            Ok(preferences) => preferences.apply(&mut self.now),
            Err(error) => self.failed = Some(error),
        }
    }

    /// Makes `changes`, shows them at once and keeps them: this computer's
    /// preferences in its file, the rest in the host's settings.
    pub fn change(
        &mut self,
        state: &State,
        env: &EnvironmentId,
        changes: Vec<Change>,
        out: &mut Vec<Msg>,
    ) {
        if changes.is_empty() {
            return;
        }
        let mut next = self.now.clone();
        for change in changes {
            change(&mut next);
        }
        if next == self.now {
            return;
        }
        let preferences = Preferences::of(&next);
        if preferences != Preferences::of(&self.now) {
            self.failed = client_settings::save(&next).err();
            if self.failed.is_some() {
                return;
            }
            if next.panel != self.now.panel {
                out.push(Msg::PanelChosen(next.panel.clone()));
            }
            let looks = next.appearance != self.now.appearance
                || next.light_theme != self.now.light_theme
                || next.dark_theme != self.now.dark_theme;
            self.now = next;
            if looks && let Some(files) = &self.read {
                match client_settings::appearance_written(files, &preferences) {
                    Ok(Some((text, _))) => self.queued = Some(text),
                    Ok(None) => {}
                    Err(error) => self.failed = Some(error),
                }
            }
            return;
        }
        if !writable(state, env) {
            self.failed = Some(
                "Reconnect to the work machine before editing this environment's work settings"
                    .into(),
            );
            return;
        }
        match toml::to_string_pretty(&next) {
            Ok(text) => {
                self.failed = None;
                self.queued = Some(text);
                self.now = next;
            }
            Err(error) => self.failed = Some(error.to_string()),
        }
    }

    /// Sends what waits, one save at a time.
    pub fn flush(&mut self, state: &State, env: &EnvironmentId) {
        if self.pending.busy() && !self.pending.done() && !self.pending.busy() {
            // Refused: show what the file still holds.
            (self.queued, self.sent, self.read) = (None, None, None);
        }
        if self.pending.busy() {
            return;
        }
        let Some(text) = self.queued.take() else {
            return;
        };
        let held = self.read.as_ref().and_then(|r| r.settings.as_ref());
        let held = held.map(|file| file.text.clone());
        let expected = self.sent.take().or(held).unwrap_or(FileText::Missing);
        self.sent = Some(FileText::Read { text: text.clone() });
        self.pending
            .send(state, env, Ask::SaveSettingsChecked { text, expected });
        if !self.pending.busy() {
            (self.sent, self.read) = (None, None);
        }
    }

    pub fn status(&self, ui: &mut Ui, theme: &crate::theme::Theme) {
        if let Some(error) = &self.unreadable {
            crate::forms::parts::failed(ui, theme, error);
        }
        if let Some(error) = &self.failed {
            let error = format!("Could not keep the settings: {error}");
            crate::forms::parts::failed(ui, theme, &error);
        }
        self.pending.status(ui, theme);
    }
}

/// Whether the work settings of `env` can be saved from this window.
pub fn writable(state: &State, env: &EnvironmentId) -> bool {
    *env == state.view.hosts.environment && state.connected()
}
