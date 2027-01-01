//! Neovim as a reader of what a console shows: the text in a buffer that
//! cannot be changed, its colours kept, for moving, searching, selecting and
//! copying with the user's own Vim keys.

use rmpv::Value;
use tsumugi_term::{Rgb, UnderlineStyle};

use crate::embed::{Embedded, Error, Event, Launch};
use crate::{Role, Theme};

/// The name the console's reader runs under, so its configuration, plugins
/// and state are found in folders of their own, apart from the everyday
/// Neovim's and the prompt's.
pub(crate) const CONSOLE_APPNAME: &str = "tsumugi/console/nvim";

const SHOW: &str = include_str!("../lua/show.lua");

/// A stretch of a line drawn in one colour: the line counted from 0, the
/// bytes it covers, and how it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub fg: String,
    pub bg: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underline_style: Option<UnderlineStyle>,
    pub underline_color: Option<Rgb>,
}

/// The text and colours the reader was given last.
pub(crate) struct Held {
    cols: usize,
    lines: Vec<String>,
    marks: Vec<Mark>,
}

impl Held {
    fn marks_from(&self, line: usize) -> &[Mark] {
        &self.marks[self.marks.partition_point(|m| m.line < line)..]
    }

    /// Lines to remove at the head and the first line to replace after that.
    fn change(&self, next: &Self) -> (usize, usize) {
        let n = self.lines.len();
        if self.cols != next.cols || n > next.lines.len() {
            return (0, 0);
        }
        let mut from = self
            .lines
            .iter()
            .zip(&next.lines)
            .take_while(|(a, b)| a == b)
            .count();
        let mut removed = 0;
        if n == next.lines.len() && from + 1 < n && self.lines[1..n - from].contains(&next.lines[0])
        {
            let kept = overlap(&self.lines, &next.lines);
            if kept > from {
                removed = n - kept;
                from = kept;
            }
        }
        let mut old = self.marks_from(removed).iter().peekable();
        let mut new = next.marks.iter().peekable();
        while let (Some(a), Some(b)) = (old.peek(), new.peek()) {
            if a.line - removed != b.line || !a.same_look_and_range(b) {
                break;
            }
            old.next();
            new.next();
        }
        if let Some(m) = old.next() {
            from = from.min(m.line - removed);
        }
        if let Some(m) = new.next() {
            from = from.min(m.line);
        }
        (removed, from)
    }

    fn payload(&self, from: usize) -> (Value, Value) {
        let lines = Value::Array(
            self.lines[from..]
                .iter()
                .map(|l| Value::from(l.as_str()))
                .collect(),
        );
        let marks = Value::Array(
            self.marks_from(from)
                .iter()
                .map(|m| {
                    Value::Array(vec![
                        Value::from(m.line as u64),
                        Value::from(m.start as u64),
                        Value::from(m.end as u64),
                        Value::from(m.group()),
                        Value::from(m.fg.as_str()),
                        Value::from(m.bg.as_deref().unwrap_or("")),
                        Value::from(m.bold),
                        Value::from(m.italic),
                        Value::from(m.underline_key()),
                        Value::from(m.underline_color.map(Rgb::hex).unwrap_or_default()),
                    ])
                })
                .collect(),
        );
        (lines, marks)
    }
}

// Longest suffix of the old history that starts the new one. KMP keeps
// repeated lines (including runs of blanks) from making this quadratic.
fn overlap(old: &[String], new: &[String]) -> usize {
    if old[1..] == new[..new.len() - 1] {
        return old.len() - 1;
    }
    let mut prefix = vec![0; new.len()];
    let advance = |mut matched: usize, line: &str, prefix: &[usize]| {
        while matched > 0 && new[matched] != line {
            matched = prefix[matched - 1];
        }
        matched + usize::from(new[matched] == line)
    };
    for i in 1..new.len() {
        prefix[i] = advance(prefix[i - 1], &new[i], &prefix);
    }
    old[1..]
        .iter()
        .fold(0, |matched, line| advance(matched, line, &prefix))
}

impl Mark {
    fn same_look_and_range(&self, other: &Self) -> bool {
        self.start == other.start
            && self.end == other.end
            && self.fg == other.fg
            && self.bg == other.bg
            && self.bold == other.bold
            && self.italic == other.italic
            && self.underline_style == other.underline_style
            && self.underline_color == other.underline_color
    }

    fn underline_key(&self) -> &'static str {
        crate::ui::UNDERLINES
            .into_iter()
            .find_map(|(kind, key)| (Some(kind) == self.underline_style).then_some(key))
            .unwrap_or("")
    }

    /// The highlight group the mark is drawn with, one for each look.
    fn group(&self) -> String {
        format!(
            "TsumugiConsole_{}_{}_{}{}_{}_{}",
            self.fg.trim_start_matches('#'),
            self.bg.as_deref().unwrap_or("none").trim_start_matches('#'),
            u8::from(self.bold),
            u8::from(self.italic),
            self.underline_key(),
            self.underline_color
                .map(Rgb::hex)
                .unwrap_or_default()
                .trim_start_matches('#')
        )
    }
}

impl Embedded {
    /// Start `program` as a reader of a console `cols` × `rows`.
    pub async fn spawn_reader(
        program: &str,
        args: &[&str],
        cols: u16,
        rows: u16,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        Self::spawn_reader_themed(program, args, cols, rows, None, events).await
    }

    /// Start `program` as [`Embedded::spawn_reader`] does, given the
    /// colorscheme as `theme` has it.
    pub async fn spawn_reader_themed(
        program: &str,
        args: &[&str],
        cols: u16,
        rows: u16,
        theme: Option<Theme>,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let launch = Launch {
            appname: CONSOLE_APPNAME,
            defaults: "tsumugi.reader_defaults",
            setup: "tsumugi.reader",
            role: Role::Reader,
            theme,
        };
        Self::spawn_with(program, args, cols, rows, launch, events).await
    }

    /// Show `lines` at their source width `cols` with `marks` in line order
    /// on `background`. With `follow`, the
    /// cursor goes to `cursor`, a line and a byte counted from 0; otherwise
    /// it stays where the user left it.
    pub async fn show(
        &self,
        lines: Vec<String>,
        marks: Vec<Mark>,
        cols: usize,
        cursor: (usize, usize),
        follow: bool,
        background: &str,
    ) -> Result<(), Error> {
        let mut held = self.held.lock().await;
        let now = Held { lines, marks, cols };
        // Until Neovim has taken it, what it shows is not known.
        let (removed, from) = held.take().map_or((0, 0), |old| old.change(&now));
        let (lines, marks) = now.payload(from);
        let cursor = Value::Array(vec![
            Value::from(cursor.0 as u64),
            Value::from(cursor.1 as u64),
        ]);
        self.exec(
            SHOW,
            vec![
                lines,
                marks,
                cursor,
                Value::from(follow),
                Value::from(background),
                Value::from(from as u64),
                Value::from(removed as u64),
            ],
        )
        .await?;
        *held = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::mpsc;

    use super::*;

    #[tokio::test]
    async fn a_configuration_is_told_it_runs_in_the_reader_as_it_is_read() {
        let config = crate::embed::UserConfig::new(
            "vim.g.seen = tostring(vim.g.tsumugi) .. ' ' .. tostring(vim.g.tsumugi_role)",
        );
        let args = config.args();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let e = Embedded::spawn_reader(&crate::program(), &args, 30, 4, |_| {})
            .await
            .expect("nvim on PATH");
        assert!(e.settles("g:seen", rmpv::Value::from("true reader")).await);
    }

    async fn start() -> (Embedded, mpsc::UnboundedReceiver<Event>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let e = Embedded::spawn_reader(&crate::program(), &["--clean"], 30, 4, move |ev| {
            let _ = tx.send(ev);
        })
        .await
        .expect("nvim on PATH");
        (e, rx)
    }

    #[test]
    fn a_full_history_hands_over_only_the_new_line_and_its_colour() {
        let history = |start: usize| Held {
            cols: 30,
            lines: (start..start + 10_000).map(|n| n.to_string()).collect(),
            marks: (0..10_000).map(|n| mark(n, "#123456")).collect(),
        };
        let old = history(0);
        let mut new = history(1);
        let (drop, from) = old.change(&new);
        assert_eq!((drop, from), (1, 9999));
        let (lines, marks) = new.payload(from);
        assert_eq!(lines, Value::Array(vec!["10000".into()]));
        let marks = marks.as_array().unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].as_array().unwrap()[0], Value::from(9999));
        new.marks[500].bold = true;
        assert_eq!(old.change(&new), (1, 500));
        new.cols += 1;
        assert_eq!(old.change(&new), (0, 0));
        let mut shorter = history(0);
        shorter.lines.pop();
        shorter.marks.pop();
        assert_eq!(old.change(&shorter), (0, 0));
    }

    #[test]
    fn repeated_lines_keep_the_longest_overlap() {
        let old = lines(&["a", "b", "a", "b", "a", "c"]);
        let new = lines(&["a", "b", "a", "c", "d", "e"]);
        assert_eq!(overlap(&old, &new), 4);
    }

    #[tokio::test]
    async fn losing_the_head_keeps_the_view_selection_and_surviving_colours() {
        let (e, _rx) = start().await;
        let red = "#ff0000";
        let blue = "#0000ff";
        let text = |start: usize| (start..start + 12).map(|n| format!("line {n}")).collect();
        e.show(
            text(0),
            vec![mark(0, red), mark(1, blue), mark(6, red)],
            30,
            (6, 1),
            true,
            "#101010",
        )
        .await
        .unwrap();
        e.input("Vj").await.unwrap();
        assert!(e.settles("line('.')", 8.into()).await);
        let top = e.eval("getline(line('w0'))").await;
        e.exec("vim.cmd('highlight clear')", vec![]).await.unwrap();
        e.show(text(2), vec![mark(4, red)], 30, (11, 0), false, "#101010")
            .await
            .unwrap();
        assert_eq!(e.eval("getline('.')").await, "line 7".into());
        assert_eq!(e.eval("getline(line('w0'))").await, top);
        assert_eq!(
            e.selection(false).await.unwrap().as_deref(),
            Some("line 6\nline 7\n")
        );
        let fg = |colour| format!("synIDattr(hlID('{}'), 'fg#')", mark(0, colour).group());
        assert_eq!(e.eval(&fg(red)).await, red.into());
        assert_eq!(e.eval(&fg(blue)).await, "".into());
        let marked = "map(nvim_buf_get_extmarks(0, \
                      nvim_create_namespace('tsumugi_console'), 0, -1, {}), 'v:val[1]')";
        assert_eq!(e.eval(marked).await, Value::Array(vec![Value::from(4)]));
    }

    #[tokio::test]
    async fn the_reader_keeps_the_supplied_text_and_colour_allocations() {
        let (e, _rx) = start().await;
        let text = lines(&["one"]);
        let marks = vec![mark(0, "#ff0000")];
        let addresses = (text.as_ptr(), marks.as_ptr());
        e.show(text, marks, 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        let held = e.held.lock().await;
        let held = held.as_ref().unwrap();
        assert_eq!((held.lines.as_ptr(), held.marks.as_ptr()), addresses);
    }

    #[tokio::test]
    async fn underline_changes_refresh_the_reader_highlight() {
        let (e, _rx) = start().await;
        let mut m = mark(0, "#ffffff");
        m.underline_style = Some(tsumugi_term::UnderlineStyle::Curly);
        for blue in [1, 2] {
            m.underline_color = Some(tsumugi_term::Rgb::new(0, 0, blue));
            e.show(lines(&["x"]), vec![m.clone()], 30, (0, 0), true, "#101010")
                .await
                .unwrap();
            let look = format!("nvim_get_hl(0, {{'name': '{}'}})", m.group());
            assert_eq!(
                e.eval(&format!("{look}.undercurl")).await,
                Value::from(true)
            );
            assert_eq!(e.eval(&format!("{look}.sp")).await, Value::from(blue));
        }
    }

    fn mark(line: usize, fg: &str) -> Mark {
        Mark {
            line,
            start: 0,
            end: 1,
            fg: fg.into(),
            bg: None,
            bold: false,
            italic: false,
            underline_style: None,
            underline_color: None,
        }
    }

    #[tokio::test]
    async fn only_what_changed_is_handed_over_and_the_text_and_colours_above_stay() {
        let (e, _rx) = start().await;
        let first = [mark(0, "#ff0000"), mark(2, "#00ff00")];
        e.show(
            lines(&["a", "b", "c", "d"]),
            first.to_vec(),
            30,
            (3, 0),
            true,
            "#101010",
        )
        .await
        .unwrap();
        let held = |lines: &[&str], marks: &[Mark]| Held {
            cols: 30,
            lines: lines.iter().map(|l| l.to_string()).collect(),
            marks: marks.to_vec(),
        };
        let was = held(&["a", "b", "c", "d"], &first);
        assert_eq!(was.change(&held(&["a", "b", "c", "x"], &first)).1, 3);
        assert_eq!(was.change(&held(&["a", "b", "c", "d"], &first)).1, 4);
        let recoloured = [mark(0, "#ff0000"), mark(1, "#0000ff")];
        assert_eq!(was.change(&held(&["a", "b", "c", "d"], &recoloured)).1, 1);
        e.show(
            lines(&["a", "B", "c"]),
            recoloured.to_vec(),
            30,
            (2, 0),
            false,
            "#101010",
        )
        .await
        .unwrap();
        assert_eq!(e.eval("join(getline(1, '$'), ',')").await, "a,B,c".into());
        let marked = "join(map(nvim_buf_get_extmarks(0, \
                      nvim_create_namespace('tsumugi_console'), 0, -1, {}), 'v:val[1]'), ',')";
        assert_eq!(e.eval(marked).await, "0,1".into());
    }

    async fn wait(rx: &mut mpsc::UnboundedReceiver<Event>, done: impl Fn(&Event) -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(ev) = rx.recv().await {
                if done(&ev) {
                    return;
                }
            }
        })
        .await
        .expect("timed out");
    }

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|l| l.to_string()).collect()
    }

    #[tokio::test]
    async fn it_keeps_its_configuration_and_state_apart_from_the_prompt_s() {
        let (e, _rx) = start().await;
        for kind in ["config", "data", "state"] {
            let path = e.stdpath(kind).await;
            // Neovim keeps data and state in `<name>-data` on Windows.
            let name = if cfg!(windows) && kind != "config" {
                "nvim-data"
            } else {
                "nvim"
            };
            let folder = std::path::Path::new("tsumugi/console").join(name);
            assert!(
                std::path::Path::new(&path).ends_with(folder),
                "{kind}: {path}"
            );
        }
    }

    #[tokio::test]
    async fn double_brackets_ask_the_window_for_the_next_and_the_previous_window() {
        for (keys, action) in [("]]", "window.next"), ("[[", "window.prev")] {
            let (e, mut rx) = start().await;
            e.show(lines(&["a", "b"]), vec![], 30, (0, 0), true, "#101010")
                .await
                .unwrap();
            e.input(keys).await.unwrap();
            wait(&mut rx, |ev| *ev == Event::Action(action.to_string())).await;
        }
    }

    async fn start_configured(init: &str) -> (Embedded, crate::embed::UserConfig) {
        let config = crate::embed::UserConfig::new(init);
        let args = config.args();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let e = Embedded::spawn_reader(&crate::program(), &args, 30, 4, |_| {})
            .await
            .expect("nvim on PATH");
        (e, config)
    }

    #[tokio::test]
    async fn saving_the_configuration_asks_for_a_restart() {
        let config = crate::embed::UserConfig::new("");
        let args = config.args();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let _e = Embedded::spawn_reader(&crate::program(), &args, 30, 4, move |ev| {
            let _ = tx.send(ev);
        })
        .await
        .unwrap();
        crate::embed::save_until_told(&mut rx, || config.write("vim.g.read = 2")).await;
    }

    #[tokio::test]
    async fn where_one_reader_was_can_be_put_in_the_next_shown_the_same() {
        let ten: Vec<String> = (1..=10).map(|n| n.to_string()).collect();
        let (old, _rx) = start().await;
        old.show(ten.clone(), vec![], 30, (9, 0), true, "#101010")
            .await
            .unwrap();
        old.input("5kl").await.unwrap();
        assert!(old.settles("line('.')", Value::from(5)).await);
        let view = old.view().await.unwrap();
        let was = old.eval("[line('w0'), line('.'), col('.')]").await;
        old.quit().await.unwrap();
        let (next, mut rx) = start().await;
        next.show(ten, vec![], 30, (9, 0), false, "#101010")
            .await
            .unwrap();
        next.set_view(&view).await.unwrap();
        assert_eq!(next.eval("[line('w0'), line('.'), col('.')]").await, was);
        // The window is told where it shows from, for the images over it.
        wait(&mut rx, |ev| *ev == Event::Scrolled { top: 3, left: 0 }).await;
    }

    #[tokio::test]
    async fn the_user_s_configuration_changes_what_tsumugi_only_suggests() {
        let (e, _config) = start_configured(
            r#"
            vim.o.report = 2
            vim.o.showmode = true
            "#,
        )
        .await;
        assert!(
            e.settles(
                "[&report, &showmode]",
                Value::from(vec![Value::from(2), Value::from(1)])
            )
            .await
        );
    }

    #[tokio::test]
    async fn the_user_s_configuration_cannot_change_what_the_window_relies_on() {
        let (e, _config) = start_configured(
            r#"
            vim.o.number = true
            vim.o.laststatus = 2
            vim.o.foldenable = true
            vim.o.foldmethod = "indent"
            vim.o.conceallevel = 2
            vim.o.winbar = "bar"
            vim.keymap.set("n", ":", ":")
            vim.api.nvim_create_autocmd("FileType", {
              pattern = "tsumugi-console",
              callback = function()
                vim.wo.wrap = true
                vim.bo.modifiable = true
                vim.keymap.set("n", ":", ":", { buffer = true })
              end,
            })
            "#,
        )
        .await;
        let held = "[&number, &laststatus, &wrap, &modifiable, &foldenable, &conceallevel, \
                    &winbar, maparg(':', 'n')]";
        let want = Value::from(vec![
            Value::from(0),
            Value::from(0),
            Value::from(0),
            Value::from(0),
            Value::from(0),
            Value::from(0),
            Value::from(""),
            Value::from("<Nop>"),
        ]);
        assert!(e.settles(held, want.clone()).await);
        e.exec("vim.wo.number = true; vim.wo.signcolumn = 'yes'", vec![])
            .await
            .unwrap();
        assert!(
            e.settles(
                "[&number, &signcolumn]",
                Value::from(vec![Value::from(0), Value::from("no")])
            )
            .await
        );
    }

    #[tokio::test]
    async fn the_window_s_keys_scroll_it_whatever_the_user_mapped_them_to() {
        let (e, _config) = start_configured(
            r#"
            vim.keymap.set("n", "<C-e>", "<Nop>")
            vim.keymap.set("n", "<C-y>", "<Nop>")
            "#,
        )
        .await;
        let text: Vec<String> = (1..=10).map(|n| n.to_string()).collect();
        e.show(text, vec![], 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        e.press("3<C-e>").await.unwrap();
        assert!(e.settles("line('w0')", Value::from(4)).await);
        e.press("2<C-y>").await.unwrap();
        assert!(e.settles("line('w0')", Value::from(2)).await);
    }

    /// Windows, tabs, and whether the console's buffer is the one shown.
    const LAYOUT: &str = "[winnr('$'), tabpagenr('$'), bufnr() == g:tsumugi_buf]";

    fn alone() -> Value {
        Value::from(vec![Value::from(1), Value::from(1), Value::from(1)])
    }

    #[tokio::test]
    async fn a_window_or_a_tab_opened_in_it_closes_at_once() {
        let (e, _rx) = start().await;
        e.show(lines(&["one", "two"]), vec![], 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        // As a plugin or a mapping of the user's would open them.
        for cmd in ["split", "vnew", "tabnew", "help"] {
            e.exec(&format!("vim.cmd('{cmd}')"), vec![]).await.unwrap();
            assert!(
                e.settles(LAYOUT, alone()).await,
                "{cmd}: {}",
                e.eval(LAYOUT).await
            );
        }
    }

    /// Opens a floating window over the text, focused, as a picker of a
    /// plugin's would, and keeps it in `g:float`.
    const FLOAT: &str = "vim.g.float = vim.api.nvim_open_win(vim.api.nvim_create_buf(false, true), \
                         true, { relative = 'editor', row = 0, col = 0, width = 10, height = 1 })";

    #[tokio::test]
    async fn a_floating_window_opened_in_it_stays_open_and_focused() {
        let (e, _rx) = start().await;
        e.show(lines(&["one", "two"]), vec![], 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        e.exec(FLOAT, vec![]).await.unwrap();
        // Long enough for what closes windows to have run.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            e.eval("[nvim_win_is_valid(g:float), win_getid() == g:float]")
                .await,
            Value::from(vec![Value::from(true), Value::from(1)])
        );
    }

    #[tokio::test]
    async fn a_console_refresh_leaves_the_focused_picker_its_own_buffer() {
        let (e, _rx) = start().await;
        e.show(lines(&["one", "two"]), vec![], 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        e.exec(FLOAT, vec![]).await.unwrap();
        let picker = e.eval("bufnr()").await;
        e.show(
            lines(&["one", "two", "three"]),
            vec![],
            30,
            (2, 0),
            false,
            "#101010",
        )
        .await
        .unwrap();
        assert_eq!(e.eval("win_getid() == g:float").await, Value::from(1));
        assert_eq!(e.eval("bufnr()").await, picker);
        assert_eq!(
            e.eval("getbufline(g:tsumugi_buf, 3)[0]").await,
            Value::from("three")
        );
    }

    #[tokio::test]
    async fn a_split_opened_beside_a_floating_window_closes_and_the_float_stays() {
        let (e, _rx) = start().await;
        e.show(lines(&["one", "two"]), vec![], 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        e.exec(FLOAT, vec![]).await.unwrap();
        e.exec("vim.cmd('noautocmd wincmd p'); vim.cmd('split')", vec![])
            .await
            .unwrap();
        let layout = "[len(filter(nvim_tabpage_list_wins(0), \
                      {_, w -> nvim_win_get_config(w).relative == ''})), \
                      nvim_win_is_valid(g:float), bufnr() == g:tsumugi_buf]";
        assert!(
            e.settles(
                layout,
                Value::from(vec![Value::from(1), Value::from(true), Value::from(1)])
            )
            .await,
            "{}",
            e.eval(layout).await
        );
    }

    #[tokio::test]
    async fn the_keys_it_denies_are_denied_in_its_buffer_alone() {
        let (e, _rx) = start().await;
        e.show(lines(&["one"]), vec![], 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        let global = "luaeval('#vim.tbl_filter(function(m) return vim.tbl_contains(\
                      {\":\", \"Q\", \"gQ\", \"ZZ\", \"ZQ\", \"<C-W>\"}, m.lhs) end, \
                      vim.api.nvim_get_keymap(\"n\"))')";
        assert_eq!(e.eval(global).await, Value::from(0));
        assert_eq!(e.eval("maparg(':', 'n')").await, Value::from("<Nop>"));
    }

    #[tokio::test]
    async fn its_keys_neither_arrange_windows_nor_run_commands_nor_quit() {
        let (e, _rx) = start().await;
        e.show(lines(&["one", "two"]), vec![], 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        let keys = [
            "<C-w>s",
            "<C-w>v",
            "<C-w>q",
            ":let g:ran = 1<CR>",
            "Vj:<C-u>let g:ran = 1<CR>",
            "gQlet g:ran = 1<CR>visual<CR>",
            "Qlet g:ran = 1<CR>visual<CR>",
            "ZZ",
            "ZQ",
        ];
        // Typed and taken before the call returns, as `input` is not; a key
        // that fails, as `s` does on text that cannot change, may fail it.
        let typed = "vim.api.nvim_feedkeys(vim.keycode(...), 'xt', false)";
        for keys in keys {
            let taken =
                tokio::time::timeout(Duration::from_secs(2), e.exec(typed, vec![keys.into()]))
                    .await;
            assert!(taken.is_ok(), "{keys}: still waiting for keys");
            assert_eq!(e.eval(LAYOUT).await, alone(), "{keys}");
            assert_eq!(e.eval("exists('g:ran')").await, Value::from(0), "{keys}");
            assert_eq!(e.eval("reg_recording()").await, Value::from(""), "{keys}");
        }
        // Searching stays.
        e.exec(typed, vec!["gg/two<CR>".into()]).await.unwrap();
        assert_eq!(e.eval("line('.')").await, Value::from(2));
    }

    #[tokio::test]
    async fn the_text_is_shown_with_the_cursor_where_asked_and_cannot_be_changed() {
        let (e, mut rx) = start().await;
        e.show(
            lines(&["one", "two", "three"]),
            vec![],
            30,
            (2, 0),
            true,
            "#101010",
        )
        .await
        .unwrap();
        wait(&mut rx, |_| e.state().screen().text()[2] == "three").await;
        e.input("xdd").await.unwrap();
        e.input("k").await.unwrap();
        wait(&mut rx, |_| {
            e.state().screen().cursor.is_some_and(|c| c.row == 1)
        })
        .await;
        assert_eq!(e.state().screen().text()[..3], ["one", "two", "three"]);
    }

    #[tokio::test]
    async fn plain_text_takes_the_colour_scheme_s_colour_again_as_the_theme_changes() {
        let (e, _rx) = start().await;
        e.set_light(false).await.unwrap();
        e.show(lines(&["one"]), vec![], 30, (0, 0), true, "#ffffff")
            .await
            .unwrap();
        e.set_light(true).await.unwrap();
        assert!(e.settles("&background", Value::from("light")).await);
        let fg = |group: &str| format!("synIDattr(hlID('{group}'), 'fg#')");
        let normal = e.eval(&fg("Normal")).await;
        assert!(e.settles(&fg("TsumugiConsole"), normal).await);
    }

    #[tokio::test]
    async fn the_reader_restores_only_colours_still_in_use_after_a_repaint_and_a_trim() {
        let (e, _rx) = start().await;
        let red = mark(0, "#ff0000");
        let blue = mark(1, "#0000ff");
        let green = mark(2, "#00ff00");
        let text = lines(&["a", "b", "c"]);
        let first = [red.clone(), blue.clone(), green.clone()];
        e.show(text.clone(), first.to_vec(), 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        let next = [red.clone(), mark(1, "#ff0000"), green.clone()];
        e.show(text.clone(), next.to_vec(), 30, (0, 0), false, "#101010")
            .await
            .unwrap();
        e.exec("vim.cmd('highlight clear')", vec![]).await.unwrap();
        e.show(
            text[..1].to_vec(),
            next[..1].to_vec(),
            30,
            (0, 0),
            false,
            "#101010",
        )
        .await
        .unwrap();
        let fg = |m: &Mark| format!("synIDattr(hlID('{}'), 'fg#')", m.group());
        assert_eq!(e.eval(&fg(&red)).await, Value::from("#ff0000"));
        assert_eq!(e.eval(&fg(&blue)).await, Value::from(""));
        assert_eq!(e.eval(&fg(&green)).await, Value::from(""));
    }

    #[tokio::test]
    async fn changing_the_colour_scheme_restores_marks_even_on_a_quiet_console() {
        let (e, _rx) = start().await;
        let mark = Mark {
            line: 0,
            start: 0,
            end: 1,
            fg: "#123456".into(),
            bg: None,
            bold: false,
            italic: false,
            underline_style: None,
            underline_color: None,
        };
        let fg = format!("synIDattr(hlID('{}'), 'fg#')", mark.group());
        e.show(lines(&["x"]), vec![mark], 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        e.exec("vim.cmd('colorscheme default')", vec![])
            .await
            .unwrap();
        assert_eq!(e.eval(&fg).await, Value::from("#123456"));
    }

    #[tokio::test]
    async fn marks_keep_their_colours_after_the_colour_scheme_is_loaded_again() {
        let (e, _rx) = start().await;
        let mark = Mark {
            line: 0,
            start: 0,
            end: 3,
            fg: "#ff0000".into(),
            bg: None,
            bold: false,
            italic: false,
            underline_style: None,
            underline_color: None,
        };
        e.show(
            lines(&["one"]),
            vec![mark.clone()],
            30,
            (0, 0),
            true,
            "#101010",
        )
        .await
        .unwrap();
        e.exec("vim.cmd('highlight clear')", vec![]).await.unwrap();
        e.show(
            lines(&["one"]),
            vec![mark.clone()],
            30,
            (0, 0),
            true,
            "#101010",
        )
        .await
        .unwrap();
        let fg = format!("synIDattr(hlID('{}'), 'fg#')", mark.group());
        assert!(e.settles(&fg, Value::from("#ff0000")).await);
    }

    #[tokio::test]
    async fn the_console_s_background_is_the_reader_window_s_and_leaves_the_colour_scheme_s() {
        let (e, _config) =
            start_configured("vim.api.nvim_set_hl(0, 'Normal', { bg = '#123456' })").await;
        e.show(lines(&["one"]), vec![], 30, (0, 0), true, "#101010")
            .await
            .unwrap();
        let bg = |group: &str| format!("synIDattr(hlID('{group}'), 'bg#')");
        assert!(e.settles(&bg("Normal"), Value::from("#123456")).await);
        let drawn = e.eval("matchstr(&winhighlight, 'Normal:\\zs[^,]*')").await;
        let drawn = drawn.as_str().unwrap_or_default().to_string();
        assert!(!drawn.is_empty());
        assert!(e.settles(&bg(&drawn), Value::from("#101010")).await);
    }

    #[tokio::test]
    async fn new_text_keeps_the_cursor_where_the_user_left_it() {
        let (e, mut rx) = start().await;
        e.show(lines(&["a", "b", "c"]), vec![], 30, (2, 0), true, "#101010")
            .await
            .unwrap();
        e.input("gg").await.unwrap();
        e.show(
            lines(&["a", "b", "c", "d"]),
            vec![],
            30,
            (3, 0),
            false,
            "#101010",
        )
        .await
        .unwrap();
        wait(&mut rx, |_| e.state().screen().text()[3] == "d").await;
        assert_eq!(e.state().screen().cursor.map(|c| c.row), Some(0));
    }

    #[tokio::test]
    async fn a_yank_is_told_with_its_text() {
        let (e, mut rx) = start().await;
        e.show(
            lines(&["hello world", "next"]),
            vec![],
            30,
            (0, 0),
            true,
            "#101010",
        )
        .await
        .unwrap();
        e.input("wyiw").await.unwrap();
        wait(&mut rx, |ev| {
            *ev == Event::Yank {
                text: "world".into(),
                lines: 1,
            }
        })
        .await;
        e.input("Vjy").await.unwrap();
        wait(&mut rx, |ev| {
            *ev == Event::Yank {
                text: "hello world\nnext\n".into(),
                lines: 2,
            }
        })
        .await;
    }

    #[tokio::test]
    async fn where_the_text_is_scrolled_to_is_told() {
        let (e, mut rx) = start().await;
        let ten: Vec<String> = (1..=10).map(|n| n.to_string()).collect();
        e.show(ten, vec![], 30, (9, 0), true, "#101010")
            .await
            .unwrap();
        // Four rows end at the tenth line.
        wait(&mut rx, |ev| *ev == Event::Scrolled { top: 6, left: 0 }).await;
        e.input("gg").await.unwrap();
        wait(&mut rx, |ev| *ev == Event::Scrolled { top: 0, left: 0 }).await;
    }

    #[test]
    fn each_look_has_a_group_of_its_own() {
        let m = |fg: &str, bold| Mark {
            line: 0,
            start: 0,
            end: 1,
            fg: fg.into(),
            bg: None,
            bold,
            italic: false,
            underline_style: None,
            underline_color: None,
        };
        assert_ne!(m("#ff0000", false).group(), m("#ff0000", true).group());
        assert_ne!(m("#ff0000", false).group(), m("#00ff00", false).group());
        assert_eq!(m("#ff0000", false).group(), m("#ff0000", false).group());
    }
}
