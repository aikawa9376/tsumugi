//! The scrollbar of a live console. It lies in the padding beside the grid, so
//! it covers no text and no press on it is the program's.
use super::*;
use crate::{
    theme::Theme,
    tokens::{radius, space},
};

/// Where the thumb stands for a view some lines back in the scrollback.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Track {
    height: f32,
    thumb: f32,
    history: u32,
}

impl Track {
    /// `most` counts the lines kept with the `rows` on the screen; nothing
    /// when none of them is scrolled off it.
    fn new(height: f32, rows: u16, most: u32) -> Option<Self> {
        let history = most.saturating_sub(rows.into());
        (history > 0 && height > 0.).then(|| Self {
            height,
            thumb: (height * f32::from(rows) / most as f32)
                .max(space::XXL)
                .min(height),
            history,
        })
    }

    fn top(&self, back: u32) -> f32 {
        let back = back.min(self.history) as f32 / self.history as f32;
        (self.height - self.thumb) * (1. - back)
    }

    fn back(&self, top: f32) -> u32 {
        let travel = self.height - self.thumb;
        if travel <= 0. {
            return 0;
        }
        let back = 1. - (top / travel).clamp(0., 1.);
        (back * self.history as f32).round() as u32
    }
}

struct Held {
    /// How far into the thumb the pointer took it.
    at: f32,
    asked: u32,
}

#[derive(Default)]
pub(super) struct Bar {
    held: Option<Held>,
}

impl Bar {
    /// Takes the thumb at `y`, or brings its middle there when `y` is beside
    /// it; where the view has to go for that.
    fn press(&mut self, track: Track, y: f32, back: u32) -> Option<u32> {
        let at = y - track.top(back);
        let on = (0. ..=track.thumb).contains(&at);
        self.held = Some(Held {
            at: if on { at } else { track.thumb / 2. },
            asked: back,
        });
        if on { None } else { self.drag(track, y) }
    }

    /// Where the view has to go for a thumb held to follow the pointer.
    fn drag(&mut self, track: Track, y: f32) -> Option<u32> {
        let held = self.held.as_mut()?;
        let back = track.back(y - held.at);
        (std::mem::replace(&mut held.asked, back) != back).then_some(back)
    }
}

impl Entry {
    pub(super) fn scrollbar(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        pane: &Pane,
        theme: &Theme,
        size: Size,
    ) {
        let Some((track, back)) = self
            .display
            .previous
            .as_ref()
            .filter(|frame| !frame.alternate)
            .and_then(|frame| {
                let track = Track::new(rect.height(), frame.screen.rows(), frame.viewport_max)?;
                Some((track, frame.viewport))
            })
        else {
            self.bar = Bar::default();
            return;
        };
        let lane = Rect::from_min_size(
            rect.right_top() + vec2(space::XS, 0.),
            vec2(space::BASE, rect.height()),
        );
        let r = ui.interact(
            lane,
            ui.make_persistent_id("console-scrollbar"),
            egui::Sense::click_and_drag(),
        );
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ScrollBar, true, "Terminal scrollback")
        });
        if !r.is_pointer_button_down_on() {
            self.bar.held = None;
        } else if let Some(pos) = r.interact_pointer_pos() {
            let y = pos.y - lane.top();
            let (pressed, moved) = ui.input(|i| {
                (
                    i.pointer.primary_pressed(),
                    i.pointer.delta() != egui::Vec2::ZERO,
                )
            });
            let to = if pressed && self.bar.held.is_none() {
                self.bar.press(track, y, back)
            } else if moved {
                self.bar.drag(track, y)
            } else {
                // Output that comes in while the thumb is held still moves the
                // thumb, not the lines being read.
                None
            };
            if let Some(to) = to {
                self.selection = None;
                pane.set_viewport(to, None);
            }
        }
        if r.hovered() {
            self.scroll += ui.input(|i| i.smooth_scroll_delta().y) / size.cell_height as f32;
            let lines = self.scroll.trunc() as i32;
            self.scroll -= lines as f32;
            if lines != 0 {
                self.selection = None;
                pane.scroll(lines);
            }
        }
        let hot = r.hovered() || self.bar.held.is_some();
        if !hot && back == 0 && !ui.rect_contains_pointer(rect.union(lane)) {
            return;
        }
        let (width, colour) = if hot {
            (space::MD, "--text-3")
        } else {
            (space::SM, "--line-strong")
        };
        let thumb = Rect::from_center_size(
            lane.center_top() + vec2(0., track.top(back) + track.thumb / 2.),
            vec2(width, track.thumb),
        );
        ui.painter()
            .rect_filled(thumb, radius::SM, theme.var(colour));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_console_with_nothing_scrolled_off_has_no_scrollbar() {
        assert_eq!(Track::new(600., 24, 24), None);
        assert_eq!(Track::new(600., 24, 0), None);
        assert_eq!(Track::new(0., 24, 100), None);
    }

    #[test]
    fn the_thumb_runs_from_the_oldest_line_at_the_top_to_the_newest_at_the_bottom() {
        let track = Track::new(600., 24, 96).unwrap();
        assert_eq!(track.thumb, 150.);
        assert_eq!(track.top(0), 450.);
        assert_eq!(track.top(72), 0.);
        assert_eq!(track.top(9999), 0.);
        assert_eq!(track.back(450.), 0);
        assert_eq!(track.back(0.), 72);
        assert_eq!(track.back(-50.), 72);
        assert_eq!(track.back(9999.), 0);
    }

    #[test]
    fn a_long_scrollback_keeps_a_thumb_to_hold_and_every_line_within_reach() {
        let track = Track::new(600., 24, 10_024).unwrap();
        assert_eq!(track.thumb, space::XXL);
        for back in [0, 1, 4_999, 9_999, 10_000] {
            assert_eq!(track.back(track.top(back)), back);
        }
    }

    #[test]
    fn a_thumb_as_tall_as_its_track_stays_at_the_newest_line() {
        let track = Track::new(20., 24, 48).unwrap();
        assert_eq!(track.thumb, 20.);
        assert_eq!(track.back(5.), 0);
    }

    #[test]
    fn a_thumb_taken_anywhere_moves_only_with_the_pointer() {
        let track = Track::new(600., 24, 96).unwrap();
        let mut bar = Bar::default();
        assert_eq!(bar.press(track, 460., 0), None);
        assert_eq!(bar.drag(track, 460.), None);
        assert_eq!(bar.drag(track, 10.), Some(72));
        assert_eq!(bar.drag(track, 5.), None, "asked already");
    }

    #[test]
    fn a_press_beside_the_thumb_brings_its_middle_there_and_holds_it() {
        let track = Track::new(600., 24, 96).unwrap();
        let mut bar = Bar::default();
        assert_eq!(bar.press(track, 300., 0), Some(36));
        assert_eq!(bar.drag(track, 75.), Some(72));
    }

    #[test]
    fn nothing_moves_while_the_thumb_is_not_held() {
        let track = Track::new(600., 24, 96).unwrap();
        assert_eq!(Bar::default().drag(track, 300.), None);
    }
}
