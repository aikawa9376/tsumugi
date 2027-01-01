//! Searching what the daemon keeps of the session, over the pane's own
//! connection. A query opens a stream there, whose matches come newest first.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Pane, State, WriteRequest};
use felis_client_core::Connection;
use felis_client_core::viewport::{composed_row_for_line, viewport_for_hit};
use felis_protocol::codec::WireCodec;
use felis_protocol::messages::{
    ColSpan, ConnToDaemonMsg, GridMsg, ScrollDirection, SearchOptions, SearchSource,
    SearchToClientMsg, SearchToDaemonMsg, StreamId, ViewportAnchor,
};
use felis_transport::local::{ReadHalf, WriteHalf};

/// The most matches kept of one search.
pub(super) const MOST: usize = 10_000;

/// What to look for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub regex: bool,
    pub ignore_case: bool,
}

/// How a search stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub count: usize,
    /// The match gone to, counted from 1, the newest.
    pub at: Option<usize>,
    /// There are more than were kept.
    pub more: bool,
    pub done: bool,
    pub error: Option<String>,
    /// The program has the alternate screen, which keeps no scrollback.
    pub alternate: bool,
}

/// Columns of a row in view that a match covers, the end left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitSpan {
    pub row: u16,
    pub start: u16,
    pub end: u16,
    pub current: bool,
}

/// A match's parts, one for each row it is on. Their lines are counted from
/// the beginning of the history, so output does not move them.
type Hit = Vec<ColSpan>;

fn place(hit: &Hit) -> (i64, u16) {
    hit.first()
        .map_or((i64::MIN, 0), |s| (s.line_index, s.col_start))
}

/// Newest first.
#[derive(Default)]
struct Hits {
    list: Vec<Hit>,
    /// Lines of another generation are not the same ones.
    generation: u64,
    more: bool,
}

#[derive(Default)]
pub(super) struct Search {
    open: bool,
    /// What was last asked, unless it is nothing to send.
    query: Option<SearchToDaemonMsg>,
    /// Which search of this pane it is: what an earlier one finds is dropped.
    pub(super) number: u64,
    pub(super) stream: Option<(StreamId, u64)>,
    shown: Hits,
    /// Where a search made again comes in, while what it replaces is shown.
    again: Option<Hits>,
    current: Option<usize>,
    /// The line at the bottom of the view as the search began, unless live,
    /// and its generation.
    from: Option<(i64, u64)>,
    follow: bool,
    /// A move of the view was asked and has not come.
    moving: bool,
    done: bool,
    error: Option<String>,
    /// Where the history ended when last told. The daemon tells it with each
    /// match and with a view that is scrolled, but not with a live one.
    end: Option<ViewportAnchor>,
    stale: bool,
}

fn pushed(anchor: ViewportAnchor) -> i64 {
    i64::try_from(anchor.pushed).unwrap_or(i64::MAX)
}

/// The matches of one line, oldest first. One that wraps comes as a part for
/// each row, so there are as many more parts than matches.
fn matches(count: usize, spans: Vec<ColSpan>, pushed: i64) -> Vec<Hit> {
    let mut wraps = spans.len().saturating_sub(count);
    let mut hits: Vec<Hit> = Vec::with_capacity(count);
    for mut span in spans {
        span.line_index = span.line_index.saturating_add(pushed);
        let joins = wraps > 0
            && span.col_start == 0
            && hits
                .last()
                .and_then(|hit| hit.last())
                .is_some_and(|last| last.line_index + 1 == span.line_index);
        match hits.last_mut() {
            Some(hit) if joins => {
                wraps -= 1;
                hit.push(span);
            }
            _ => hits.push(vec![span]),
        }
    }
    hits
}

/// The daemon's reason in one line: a pattern's error comes with a drawing
/// of the pattern above it.
fn reason(detail: &str) -> String {
    let line = detail
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("the search failed");
    let line = line.strip_prefix("invalid regex: ").unwrap_or(line);
    let line = line.strip_prefix("error: ").unwrap_or(line);
    let mut chars = line.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

impl Search {
    fn take(&mut self, count: usize, spans: Vec<ColSpan>, anchor: ViewportAnchor) {
        self.end = Some(anchor);
        let first = self.again.is_none();
        let hits = self.again.as_mut().unwrap_or(&mut self.shown);
        if hits.generation != anchor.generation {
            // The lines were counted anew in the middle of the search.
            self.stale |= !hits.list.is_empty();
            hits.list.clear();
            hits.generation = anchor.generation;
            if first {
                self.current = None;
            }
        }
        for hit in matches(count, spans, pushed(anchor)).into_iter().rev() {
            if hits.list.len() == MOST {
                hits.more = true;
                self.finish();
                return;
            }
            let reached = self.from.is_none_or(|(line, generation)| {
                generation != anchor.generation || place(&hit).0 <= line
            });
            hits.list.push(hit);
            if first && self.current.is_none() && reached {
                self.current = Some(hits.list.len() - 1);
                self.follow = true;
            }
        }
    }

    fn finish(&mut self) {
        self.done = true;
        if let Some(again) = self.again.take() {
            let was = self
                .current
                .filter(|_| again.generation == self.shown.generation)
                .and_then(|at| self.shown.list.get(at))
                .map(place);
            self.current = was
                .and_then(|was| again.list.iter().position(|hit| place(hit) <= was))
                .or((!again.list.is_empty()).then_some(0));
            self.shown = again;
        } else if self.current.is_none() && !self.shown.list.is_empty() {
            self.current = Some(0);
            self.follow = true;
        }
    }

    fn fail(&mut self, why: String) {
        self.error = Some(why);
        self.shown = Hits::default();
        self.again = None;
        self.current = None;
        self.done = true;
    }

    /// The stream of a search that has all it keeps, to be told to stop.
    pub(super) fn surplus(&mut self) -> Option<StreamId> {
        self.stream.take_if(|_| self.done).map(|(id, _)| id)
    }
}

impl State {
    /// Where the history ends under the view as it is drawn.
    fn history_end(&self) -> Option<ViewportAnchor> {
        if self.shadow.viewport() > 0 {
            self.shadow.viewport_anchor()
        } else {
            self.search.end
        }
    }

    pub(super) fn search_match(&mut self, stream: StreamId, msg: SearchToClientMsg) {
        let SearchToClientMsg::Match {
            byte_spans,
            col_spans,
            anchor,
            ..
        } = msg;
        let search = &mut self.search;
        if search.stream != Some((stream, search.number)) || search.done {
            return;
        }
        match anchor {
            Some(anchor) => search.take(byte_spans.len(), col_spans, anchor),
            None => search.fail("This host's terminal is too old to search".into()),
        }
    }

    /// The one end of `stream`, with the daemon's reason when it failed.
    pub(super) fn search_ended(&mut self, stream: StreamId, error: Option<&str>) {
        let search = &mut self.search;
        let Some((_, number)) = search.stream.take_if(|(id, _)| *id == stream) else {
            return;
        };
        if number != search.number || search.done {
            return;
        }
        match error {
            Some(detail) => search.fail(reason(detail)),
            None => search.finish(),
        }
    }

    /// Follows the history as it grows, and notes what may have changed the
    /// matches. A scrolled view draws rows that were searched already.
    pub(super) fn search_moved(&mut self, msg: &GridMsg) {
        if !self.search.open {
            return;
        }
        let live = self.shadow.viewport() == 0;
        let search = &mut self.search;
        match msg {
            GridMsg::ViewportState { anchor, .. } => {
                search.moving = false;
                if let Some(anchor) = anchor {
                    search.stale |= search.end.is_some_and(|end| end != *anchor);
                    search.end = Some(*anchor);
                }
            }
            GridMsg::Size { .. } => {
                search.end = None;
                search.stale = true;
            }
            GridMsg::Scrolled {
                region_top,
                n_rows,
                direction,
                ..
            } if live => {
                if *region_top == 0
                    && *direction == ScrollDirection::Up
                    && !self.shadow.alt_screen()
                    && let Some(end) = &mut search.end
                {
                    end.pushed += u64::from(*n_rows);
                }
                search.stale = true;
            }
            GridMsg::RowDelta { .. } | GridMsg::ModeFlags { .. } | GridMsg::RehydrateEnd => {
                search.stale |= live;
            }
            _ => {}
        }
    }
}

impl Pane {
    /// Look for `query` in place of what was looked for before. No text
    /// finds nothing, and leaves the search open.
    pub fn search(&self, query: &SearchQuery) {
        let msg = SearchToDaemonMsg::Query {
            query: query.text.clone(),
            options: SearchOptions {
                regex: query.regex,
                case_insensitive: query.ignore_case,
            },
            source: SearchSource::Scrollback,
        };
        {
            let mut s = self.state.lock().unwrap();
            let view = i64::from(s.shadow.viewport());
            let last = i64::from(s.shadow.screen().rows()) - 1;
            let below = s
                .shadow
                .viewport_anchor()
                .map(|end| (pushed(end) - view + last, end.generation));
            let old = std::mem::take(&mut s.search);
            s.search = Search {
                open: true,
                number: old.number,
                stream: old.stream,
                end: old.end,
                from: if old.open { old.from } else { below },
                ..Search::default()
            };
            // A frame refused once its stream has a number would leave the
            // connection one behind the daemon.
            if !query.text.is_empty() {
                if WireCodec::validate(&msg).is_ok() {
                    s.search.query = Some(msg);
                } else {
                    s.search.error = Some("The text is too long to search for".into());
                }
            }
        }
        self.ask_search();
    }

    /// Ask the same again, when what was found may have changed.
    pub fn search_again(&self) {
        if !self.search_stale() {
            return;
        }
        self.state.lock().unwrap().search.again = Some(Hits::default());
        self.ask_search();
    }

    fn ask_search(&self) {
        let (number, msg) = {
            let mut s = self.state.lock().unwrap();
            let alternate = s.shadow.alt_screen();
            let search = &mut s.search;
            let msg = search.query.clone().filter(|_| !alternate);
            search.number += 1;
            search.stale = false;
            search.done = msg.is_none();
            (search.number, msg)
        };
        let asked = msg.is_some();
        if !self.queue(WriteRequest::Search(number, msg)) && asked {
            let mut s = self.state.lock().unwrap();
            s.search.again = None;
            s.search.done = true;
            s.search.stale = true;
        }
    }

    pub fn end_search(&self) {
        let number = {
            let mut s = self.state.lock().unwrap();
            if !s.search.open {
                return;
            }
            let number = s.search.number + 1;
            s.search = Search {
                number,
                stream: s.search.stream,
                ..Search::default()
            };
            number
        };
        self.queue(WriteRequest::Search(number, None));
    }

    /// Whether the screen changed since the search that is done.
    pub fn search_stale(&self) -> bool {
        let s = self.state.lock().unwrap();
        let search = &s.search;
        // A pattern that was refused would be refused again.
        search.stale
            && search.done
            && search.query.is_some()
            && search.error.is_none()
            && !s.shadow.alt_screen()
    }

    pub fn search_found(&self) -> Found {
        let s = self.state.lock().unwrap();
        let search = &s.search;
        Found {
            count: search.shown.list.len(),
            at: search.current.map(|at| at + 1),
            more: search.shown.more,
            done: search.done || search.again.is_some(),
            error: search.error.clone(),
            alternate: s.shadow.alt_screen(),
        }
    }

    /// Go to the next match towards the older ones, or the newer ones,
    /// around the end when there is no further one.
    pub fn search_step(&self, older: bool) {
        let mut s = self.state.lock().unwrap();
        let search = &mut s.search;
        let Some(last) = search.shown.list.len().checked_sub(1) else {
            return;
        };
        let all = search.done || search.again.is_some();
        search.current = Some(match (search.current, older) {
            (None, _) => 0,
            (Some(at), true) if at < last => at + 1,
            // Older ones are still to come.
            (Some(at), true) if !all => at,
            (Some(_), true) => 0,
            (Some(at), false) => at.checked_sub(1).unwrap_or(last),
        });
        search.follow = true;
    }

    /// Bring the match just gone to into view, clear of the `covered` rows
    /// at the top.
    pub fn follow_search(&self, covered: u16) {
        let mut s = self.state.lock().unwrap();
        if !s.search.follow {
            return;
        }
        let (Some(end), Some(hit)) = (
            s.history_end(),
            s.search.current.and_then(|at| s.search.shown.list.get(at)),
        ) else {
            return;
        };
        if s.search.shown.generation != end.generation {
            return;
        }
        let line = place(hit).0 - pushed(end);
        s.search.follow = false;
        let (view, rows) = (s.shadow.viewport(), s.shadow.screen().rows());
        if !s.search.moving
            && composed_row_for_line(line, view, rows).is_some_and(|row| row >= covered)
        {
            return;
        }
        let most = s.shadow.viewport_max().saturating_sub(u32::from(rows));
        let to = viewport_for_hit(line, rows, most);
        s.search.moving = to != view;
        // A key typed before the view comes has to lead back from it.
        s.jumped |= to > 0;
        drop(s);
        self.set_viewport(to, Some(end));
    }

    /// The matches in view, as the view is scrolled now.
    pub fn search_hits(&self) -> Vec<HitSpan> {
        let s = self.state.lock().unwrap();
        let hits = &s.search.shown;
        let Some(end) = s.history_end() else {
            return Vec::new();
        };
        if hits.generation != end.generation || s.shadow.alt_screen() {
            return Vec::new();
        }
        let (view, rows) = (s.shadow.viewport(), s.shadow.screen().rows());
        let top = pushed(end) - i64::from(view);
        let below = top + i64::from(rows);
        let newest = hits.list.partition_point(|hit| place(hit).0 >= below);
        hits.list[newest..]
            .iter()
            .enumerate()
            .take_while(|(_, hit)| hit.last().is_some_and(|span| span.line_index >= top))
            .flat_map(|(n, hit)| {
                let current = s.search.current == Some(newest + n);
                hit.iter().map(move |span| (current, span))
            })
            .filter_map(|(current, span)| {
                Some(HitSpan {
                    row: composed_row_for_line(span.line_index - pushed(end), view, rows)?,
                    start: span.col_start,
                    end: span.col_end,
                    current,
                })
            })
            .collect()
    }
}

type Wire = Connection<ReadHalf, WriteHalf>;

/// Tell the daemon to stop `stream`; `false` when the connection is lost.
pub(super) async fn cancel(conn: &mut Wire, stream: StreamId) -> bool {
    conn.driver.cancel_stream(stream);
    let msg = ConnToDaemonMsg::Cancel { stream_id: stream };
    let sent = tokio::time::timeout(Duration::from_secs(5), conn.writer.send(&msg)).await;
    matches!(sent, Ok(Ok(())))
}

/// Put search `number` in place of the one before it, or nothing without a
/// query; `false` when the connection is lost.
pub(super) async fn open(
    conn: &mut Wire,
    state: &Arc<Mutex<State>>,
    number: u64,
    query: Option<SearchToDaemonMsg>,
) -> bool {
    let old = state.lock().unwrap().search.stream.take();
    if let Some((old, _)) = old
        && !cancel(conn, old).await
    {
        return false;
    }
    // Another may have been asked while this one waited to be written.
    let wanted = state.lock().unwrap().search.number == number;
    let Some(query) = query.filter(|_| wanted) else {
        return true;
    };
    let Ok(stream) = conn.open_stream(&query).await else {
        return false;
    };
    state.lock().unwrap().search.stream = Some((stream, number));
    true
}
