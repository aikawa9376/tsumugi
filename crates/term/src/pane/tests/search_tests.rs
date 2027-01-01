use super::*;
use crate::pane::search::MOST;
use crate::{Found, HitSpan, SearchQuery};
use felis_protocol::messages::{ByteSpan, ColSpan, ScrollDirection, StreamId};

const AT: ViewportAnchor = ViewportAnchor {
    pushed: 100,
    generation: 1,
};

fn query(text: &str) -> SearchQuery {
    SearchQuery {
        text: text.into(),
        ..SearchQuery::default()
    }
}

/// Opens the stream of the search asked last, as its writer would.
fn stream(pane: &Pane, id: u64) -> StreamId {
    let id = StreamId::new(id).unwrap();
    let search = &mut pane.state.lock().unwrap().search;
    search.stream = Some((id, search.number));
    id
}

fn line_of(anchor: ViewportAnchor, count: usize, spans: &[(i64, u16, u16)]) -> SearchToClientMsg {
    SearchToClientMsg::Match {
        line_index: spans[0].0,
        text: String::new(),
        byte_spans: vec![ByteSpan { start: 0, end: 1 }; count],
        col_spans: spans
            .iter()
            .map(|&(line_index, col_start, col_end)| ColSpan {
                line_index,
                col_start,
                col_end,
            })
            .collect(),
        anchor: Some(anchor),
    }
}

fn found(pane: &Pane, stream: StreamId, lines: &[i64]) {
    let mut s = pane.state.lock().unwrap();
    for line in lines {
        s.search_match(stream, line_of(AT, 1, &[(*line, 2, 5)]));
    }
}

fn view(pane: &Pane, lines_from_bottom: u32, anchor: ViewportAnchor) {
    assert!(pane.state.lock().unwrap().grid(&GridMsg::ViewportState {
        lines_from_bottom,
        max: 107,
        anchor: (lines_from_bottom > 0).then_some(anchor),
    }));
}

fn rows(pane: &Pane) -> Vec<(u16, bool)> {
    pane.search_hits()
        .iter()
        .map(|hit| (hit.row, hit.current))
        .collect()
}

fn at(pane: &Pane) -> (Option<usize>, usize) {
    let found = pane.search_found();
    (found.at, found.count)
}

fn drain(queue: &mut mpsc::UnboundedReceiver<QueuedWrite>) -> usize {
    std::iter::from_fn(|| queue.try_recv().ok()).count()
}

#[tokio::test]
async fn matches_are_counted_from_the_newest_and_gone_through_in_a_circle() {
    let (pane, mut queue) = queued_pane();
    view(&pane, 0, AT);
    pane.search(&query("x"));
    assert!(matches!(
        queue.try_recv().unwrap().request,
        WriteRequest::Search(_, Some(_))
    ));
    let id = stream(&pane, 1);
    found(&pane, id, &[3, -2]);
    assert_eq!(at(&pane), (Some(1), 2));
    assert_eq!(rows(&pane), [(3, true)]);
    pane.search_step(true);
    pane.search_step(true);
    assert_eq!(at(&pane).0, Some(2), "older ones may still come");
    found(&pane, id, &[-50]);
    pane.state.lock().unwrap().search_ended(id, None);
    for (older, next) in [(true, 3), (true, 1), (false, 3), (false, 2)] {
        pane.search_step(older);
        assert_eq!(at(&pane), (Some(next), 3));
    }
}

#[tokio::test]
async fn a_match_out_of_view_is_scrolled_to_and_one_in_view_is_not() {
    let (pane, mut queue) = queued_pane();
    view(&pane, 0, AT);
    pane.search(&query("x"));
    let id = stream(&pane, 1);
    found(&pane, id, &[3, -50]);
    pane.state.lock().unwrap().search_ended(id, None);
    drain(&mut queue);
    pane.follow_search(0);
    assert_eq!(drain(&mut queue), 0);
    pane.search_step(true);
    pane.follow_search(0);
    pane.follow_search(0);
    assert_eq!(drain(&mut queue), 1);
    view(&pane, 53, AT);
    assert_eq!(rows(&pane), [(3, true)]);
    // Output meanwhile moves the end of the history, and not the match.
    let later = ViewportAnchor { pushed: 110, ..AT };
    view(&pane, 63, later);
    assert_eq!(rows(&pane), [(3, true)]);
    assert!(pane.search_stale());
    // Under the bar it is out of view.
    pane.search_step(true);
    pane.search_step(true);
    pane.follow_search(4);
    assert_eq!(drain(&mut queue), 1);
}

#[tokio::test]
async fn a_search_goes_up_from_the_view_it_began_in() {
    let (pane, _queue) = queued_pane();
    view(&pane, 40, AT);
    pane.search(&query("x"));
    found(&pane, stream(&pane, 1), &[-10, -35, -60]);
    assert_eq!(at(&pane).0, Some(2));
    // Another text looks from there again, not from where the first led.
    view(&pane, 90, AT);
    pane.search(&query("xy"));
    found(&pane, stream(&pane, 2), &[-10, -35, -60]);
    assert_eq!(at(&pane).0, Some(2));
}

#[tokio::test]
async fn a_match_across_rows_is_one_with_a_part_on_each() {
    let (pane, _queue) = queued_pane();
    view(&pane, 0, AT);
    pane.search(&query("x"));
    let id = stream(&pane, 1);
    let line = line_of(AT, 3, &[(0, 1, 2), (0, 40, 43), (1, 0, 4), (1, 9, 10)]);
    pane.state.lock().unwrap().search_match(id, line);
    assert_eq!(at(&pane), (Some(1), 3));
    pane.search_step(true);
    let current: Vec<_> = pane
        .search_hits()
        .into_iter()
        .filter(|hit| hit.current)
        .collect();
    let part = |row, start, end| HitSpan {
        row,
        start,
        end,
        current: true,
    };
    assert_eq!(current, [part(0, 40, 43), part(1, 0, 4)]);
}

#[tokio::test]
async fn what_an_earlier_search_finds_late_is_dropped() {
    let (pane, _queue) = queued_pane();
    view(&pane, 0, AT);
    pane.search(&query("x"));
    let old = stream(&pane, 1);
    found(&pane, old, &[1]);
    pane.search(&query("xy"));
    found(&pane, old, &[2]);
    assert_eq!(at(&pane), (None, 0));
    let new = stream(&pane, 2);
    found(&pane, old, &[2]);
    pane.state
        .lock()
        .unwrap()
        .search_ended(old, Some("gone wrong"));
    found(&pane, new, &[3]);
    assert_eq!(rows(&pane), [(3, true)]);
    pane.end_search();
    found(&pane, new, &[4]);
    assert_eq!(pane.search_found(), Found::default());
}

#[tokio::test]
async fn a_search_keeps_so_many_and_stops_the_daemon_there() {
    let (pane, _queue) = queued_pane();
    view(&pane, 0, AT);
    pane.search(&query("x"));
    let id = stream(&pane, 1);
    let lines: Vec<i64> = (0..MOST as i64).map(|n| -n).collect();
    found(&pane, id, &lines);
    assert!(!pane.search_found().more);
    assert_eq!(pane.state.lock().unwrap().search.surplus(), None);
    found(&pane, id, &[-20_000]);
    let now = pane.search_found();
    assert!(now.more && now.done);
    assert_eq!(now.count, MOST);
    assert_eq!(pane.state.lock().unwrap().search.surplus(), Some(id));
}

#[tokio::test]
async fn output_is_searched_again_while_the_same_match_stays_chosen() {
    let (pane, mut queue) = queued_pane();
    view(&pane, 0, AT);
    pane.search(&query("x"));
    let id = stream(&pane, 1);
    found(&pane, id, &[4, 2]);
    pane.state.lock().unwrap().search_ended(id, None);
    pane.search_step(true);
    assert!(!pane.search_stale());
    assert!(pane.state.lock().unwrap().grid(&GridMsg::Scrolled {
        region_top: 0,
        region_bottom: 6,
        n_rows: 1,
        direction: ScrollDirection::Up,
    }));
    assert_eq!(rows(&pane), [(3, false), (1, true)]);
    assert!(pane.search_stale());
    drain(&mut queue);
    pane.search_again();
    assert_eq!(drain(&mut queue), 1);
    let id = stream(&pane, 2);
    let later = ViewportAnchor { pushed: 101, ..AT };
    for line in [5, 3, 1] {
        pane.state
            .lock()
            .unwrap()
            .search_match(id, line_of(later, 1, &[(line, 2, 5)]));
        assert_eq!(at(&pane), (Some(2), 2), "the old ones are shown meanwhile");
    }
    pane.state.lock().unwrap().search_ended(id, None);
    assert_eq!(at(&pane), (Some(3), 3));
    assert_eq!(rows(&pane), [(5, false), (3, false), (1, true)]);
}

#[tokio::test]
async fn a_text_too_long_to_send_is_refused_before_it_takes_a_stream() {
    let (pane, mut queue) = queued_pane();
    pane.search(&query(&"x".repeat(5000)));
    assert!(pane.search_found().error.is_some());
    assert!(matches!(
        queue.try_recv().unwrap().request,
        WriteRequest::Search(_, None)
    ));
}

#[cfg(unix)]
async fn until(pane: &Pane, ok: impl Fn(&Pane) -> bool) {
    for _ in 0..200 {
        if ok(pane) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("{:?} {:?}", pane.search_found(), pane.screen().text());
}

#[cfg(unix)]
#[tokio::test]
async fn a_pattern_that_cannot_be_read_ends_its_search_and_not_the_pane() {
    let dir = tempfile::Builder::new()
        .prefix("tsumugi-")
        .tempdir_in(tsumugi_sys::local::temp_dir())
        .unwrap();
    let d = daemon(dir.path()).await;
    let script = "i=0; while [ $i -lt 200 ]; do echo line-$i; i=$((i+1)); done; cat";
    let id = d
        .spawn(Spawn {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            cols: 40,
            rows: 6,
            ..Spawn::default()
        })
        .await
        .unwrap();
    let pane = Pane::attach(&d, id, Size::new(40, 6), &Palette::default(), || {})
        .await
        .unwrap();
    until(&pane, |pane| {
        pane.screen().text().iter().any(|l| l == "line-199")
    })
    .await;
    let regex = |text: &str| SearchQuery {
        regex: true,
        ..query(text)
    };
    pane.search(&regex("line-("));
    until(&pane, |pane| pane.search_found().done).await;
    assert_eq!(pane.search_found().error.as_deref(), Some("Unclosed group"));
    assert!(!pane.exited());
    pane.search(&query("line"));
    pane.search(&regex("line-1.$"));
    until(&pane, |pane| pane.search_found().done).await;
    assert_eq!(at(&pane), (Some(1), 10));
    pane.follow_search(0);
    until(&pane, |pane| !pane.search_hits().is_empty()).await;
    until(&pane, |pane| {
        pane.screen().text().iter().any(|l| l == "line-19")
    })
    .await;
    assert!(pane.scrolled() > 0);
    pane.end_search();
    pane.type_text("still here\n");
    until(&pane, |pane| {
        pane.screen().text().iter().any(|l| l == "still here")
    })
    .await;
    d.end(id).await.unwrap();
}
