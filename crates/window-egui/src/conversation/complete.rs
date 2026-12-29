use eframe::egui::{self, Key, Modifiers, Ui};
use tsumugi_core::{complete, tree};
use tsumugi_model::Agent;
use tsumugi_protocol::WorkSnapshot;

pub fn token(text: &str) -> Option<(&str, &str)> {
    let at = text.trim_end_matches(|c: char| !c.is_whitespace()).len();
    let (before, word) = text.split_at(at);
    (word.starts_with('@') || before.is_empty() && word.starts_with(['/', '$']))
        .then_some((before, word))
}
#[derive(Default)]
pub struct Menu {
    query: String,
    revision: u64,
    words: Vec<String>,
    at: usize,
}
impl Menu {
    pub fn refresh(
        &mut self,
        text: &str,
        work: Option<&WorkSnapshot>,
        place: &tree::Place,
        agent: Agent,
        revision: u64,
    ) {
        if self.query == text && self.revision == revision {
            return;
        }
        self.revision = revision;
        if self.query != text {
            self.at = 0;
            text.clone_into(&mut self.query);
        }
        self.words.clear();
        let Some((_, word)) = token(text) else { return };
        if let Some(needle) = word.strip_prefix('@') {
            let files = work
                .and_then(|w| w.place.of(&place.worktree))
                .map(|p| p.files.as_slice())
                .unwrap_or_default();
            self.words = complete::candidates(
                tree::listed(work),
                tree::listed_projects(work),
                Some(place),
                files,
            )
            .into_iter()
            .filter(|c| c.word.starts_with(needle))
            .take(8)
            .map(|c| format!("@{}", c.word))
            .collect();
        } else if let Some(read) = work.and_then(|w| w.prompt.commands.as_ref())
            && read.agent == agent
            && read.dir == place.worktree
        {
            self.words = read
                .commands
                .iter()
                .map(|c| {
                    if c.name.starts_with('$') {
                        c.name.clone()
                    } else {
                        format!("/{}", c.name)
                    }
                })
                .filter(|w| w.starts_with(word))
                .take(8)
                .collect();
        }
        self.at = self.at.min(self.words.len().saturating_sub(1));
    }
    fn pick(&mut self, text: &mut String) {
        if let Some((before, _)) = token(text)
            && let Some(word) = self.words.get(self.at)
        {
            *text = format!("{before}{word} ");
        }
        self.words.clear();
    }
    pub fn show(&mut self, ui: &Ui, text: &mut String, id: egui::Id) {
        let n = self.words.len();
        if n == 0 {
            return;
        }
        let mut pick = ui.ctx().input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.at = (self.at + 1) % n
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.at = (self.at + n - 1) % n
            }
            i.consume_key(Modifiers::NONE, Key::Tab)
        });
        egui::Area::new(id.with("suggestions"))
            .order(egui::Order::Foreground)
            .fixed_pos(ui.min_rect().left_top() - egui::vec2(0., n as f32 * 24. + 14.))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    for (i, word) in self.words.iter().enumerate() {
                        if ui.selectable_label(i == self.at, word.as_str()).clicked() {
                            self.at = i;
                            pick = true;
                        }
                    }
                });
            });
        if pick {
            self.pick(text);
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
    }
}
