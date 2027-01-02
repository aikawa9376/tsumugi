use super::*;
use crate::chrome::menu;
use parts::Weight;

pub(super) fn icon_button(
    ui: &mut Ui,
    draw: &mut Draw<'_>,
    icon: Icon,
    name: &str,
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(height::COMPACT, height::COMPACT), Sense::click());
    let active = r.hovered() || r.has_focus();
    if active {
        ui.painter()
            .rect_filled(rect, radius::MD, draw.theme.var("--raised"));
    }
    draw.pictures.icon(
        ui,
        icon,
        Rect::from_center_size(rect.center(), vec2(16., 16.)),
        draw.theme.var(if active { "--text" } else { "--text-2" }),
    );
    a11y::button(&r, name);
    r.on_hover_text(name)
}

fn popup(button: &egui::Response, theme: &theme::Theme, add: impl FnOnce(&mut Ui)) {
    let frame = Frame::NONE
        .fill(theme.var("--raised"))
        .stroke((1., theme.var("--line-strong")))
        .corner_radius(radius::LG)
        .inner_margin(Margin::same(6));
    egui::Popup::from_toggle_button_response(button)
        .frame(frame)
        .width(180.)
        .show(|ui| {
            ui.set_min_width(180.);
            ui.spacing_mut().item_spacing.y = 0.;
            add(ui);
        });
}

fn item(ui: &mut Ui, theme: &theme::Theme, label: &str, key: Github, actions: &mut Vec<V>) {
    let (_, line) = ui.allocate_space(vec2(ui.available_width(), height::COMPACT));
    let r = menu::row(ui, theme, line, label, false, true);
    if label == "Close" {
        ui.painter().text(
            line.left_center() + vec2(8., 0.),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.),
            theme.var("--fail"),
        );
    } else {
        menu::row_label(ui, line, line.left() + 8. ..line.right() - 8., label, true);
    }
    if r.clicked() {
        actions.push(V::Github(key));
        ui.close();
    }
}

pub(super) struct Menu<'a> {
    pub thread: &'a Thread,
    pub is_pull: bool,
    pub reviewers: bool,
    pub can_merge: bool,
    pub selected: Option<usize>,
    pub feedback: Option<String>,
}

impl Menu<'_> {
    fn more(&self, ui: &mut Ui, theme: &theme::Theme, actions: &mut Vec<V>) {
        let stage = self.thread.pull_stage();
        if self.is_pull {
            let draft = draft_ready_label(stage);
            if let Some(label) = draft {
                item(ui, theme, label, Github::Ready, actions);
            }
            if self.reviewers {
                item(ui, theme, "Request reviewers", Github::Reviewers, actions);
            }
            if draft.is_some() || self.reviewers {
                divider(ui, theme);
            }
        }
        item(ui, theme, "Reply to selected", Github::Reply, actions);
        item(ui, theme, "React to selected", Github::React, actions);
        if self.is_pull {
            let resolved = self
                .selected
                .and_then(|i| self.thread.posts().nth(i))
                .and_then(|p| p.thread.as_ref())
                .is_some_and(|t| t.resolved);
            item(
                ui,
                theme,
                if resolved {
                    "Unresolve selected"
                } else {
                    "Resolve selected"
                },
                Github::Resolve,
                actions,
            );
        }
        if let Some(label) = close_reopen_label(self.is_pull, &self.thread.state, stage) {
            divider(ui, theme);
            item(ui, theme, label, Github::Close, actions);
        }
    }

    fn merge(&self, ui: &mut Ui, theme: &theme::Theme, actions: &mut Vec<V>) {
        for method in merge_methods(self.thread) {
            item(
                ui,
                theme,
                method.label(),
                Github::Merge(Some(method)),
                actions,
            );
        }
        divider(ui, theme);
        let auto = self.thread.merge.as_ref().and_then(|m| m.auto).is_some();
        item(
            ui,
            theme,
            if auto {
                "Cancel auto-merge"
            } else {
                "Enable auto-merge"
            },
            Github::AutoMerge,
            actions,
        );
    }

    pub(super) fn show(&self, ui: &mut Ui, draw: &mut Draw<'_>, actions: &mut Vec<V>) -> bool {
        let theme = draw.theme;
        let mut feedback = false;
        let mut buttons = Vec::with_capacity(6);
        if let Some(label) = self.feedback.as_deref() {
            buttons.push((label, None, None));
        }
        if self.is_pull && has_failing_checks(self.thread) {
            buttons.push((
                "Fix checks",
                Some(Github::FixChecks),
                Some((
                    Icon::AlertTriangle,
                    "--fail",
                    "Ask agent to fix failing checks",
                )),
            ));
        }
        if self.is_pull && has_unresolved_threads(self.thread) {
            buttons.push((
                "Fix threads",
                Some(Github::FixThreads),
                Some((
                    Icon::MessageQuestion,
                    "--wait",
                    "Ask agent to address review threads",
                )),
            ));
        }
        buttons.push(("Comment", Some(Github::Comment), None));
        if self.is_pull {
            buttons.push(("Review", Some(Github::Review), None));
        }
        if self.can_merge {
            buttons.push((
                "Merge",
                Some(Github::Merge(None)),
                Some((Icon::ChevronDown, "--accent", "Merge")),
            ));
        }

        let mut width = height::COMPACT;
        let buttons = buttons
            .into_iter()
            .map(|(label, key, icon)| {
                let primary = matches!(key, Some(Github::Merge(_))) || !self.is_pull;
                let font = if primary {
                    theme::bold(12.)
                } else {
                    FontId::proportional(12.)
                };
                let ink = if primary {
                    theme.accent
                } else {
                    theme.var("--text")
                };
                let text = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
                let w = text.size().x + 16. + if icon.is_some() { 18. } else { 0. };
                width += w + ui.spacing().item_spacing.x;
                (label, key, icon, primary, text, w)
            })
            .collect::<Vec<_>>();
        ui.add_space((ui.available_rect_before_wrap().width() - width - 1.).max(0.));
        for (label, key, icon, primary, text, w) in buttons {
            let r = if let Some((icon, color, name)) = icon {
                let (rect, r) = ui.allocate_exact_size(vec2(w, height::COMPACT), Sense::click());
                let (fill, stroke) = if primary {
                    let fill = theme.var("--accent-tint");
                    (
                        if r.hovered() {
                            fill.lerp_to_gamma(theme.accent, 0.14)
                        } else {
                            fill
                        },
                        (1., theme.accent.gamma_multiply(0.35)),
                    )
                } else {
                    (
                        theme.var(if r.hovered() {
                            "--line-strong"
                        } else {
                            "--select"
                        }),
                        (0., Color32::TRANSPARENT),
                    )
                };
                ui.painter().rect(
                    rect,
                    radius::MD,
                    fill,
                    if r.has_focus() {
                        (1., theme.accent)
                    } else {
                        stroke
                    },
                    StrokeKind::Inside,
                );
                let at = if primary {
                    rect.right_center() - vec2(14., 0.)
                } else {
                    rect.left_center() + vec2(14., 0.)
                };
                draw.pictures.icon(
                    ui,
                    icon,
                    Rect::from_center_size(at, vec2(12., 12.)),
                    theme.var(color),
                );
                ui.painter().galley(
                    rect.left_center() + vec2(if primary { 8. } else { 26. }, -text.size().y / 2.),
                    text,
                    theme.var("--text"),
                );
                a11y::button(&r, name);
                r
            } else {
                parts::compact_with_weight(
                    ui,
                    theme,
                    if primary {
                        Weight::Primary
                    } else {
                        Weight::Plain
                    },
                    label,
                    true,
                )
            };
            if matches!(key, Some(Github::Merge(_))) {
                popup(&r, theme, |ui| self.merge(ui, theme, actions));
            } else if r.clicked() {
                if let Some(key) = key {
                    actions.push(V::Github(key));
                } else {
                    feedback = true;
                }
            }
        }
        let more = icon_button(ui, draw, Icon::Dots, "More");
        popup(&more, theme, |ui| self.more(ui, theme, actions));
        feedback
    }
}
