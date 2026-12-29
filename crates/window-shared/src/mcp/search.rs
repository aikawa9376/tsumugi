//! The registry search: what was typed, what came back, and which answers are
//! still wanted.

use tsumugi_protocol::{Answer, Ask, MCP_SEARCH_MIN, McpCandidate};

use super::ops::registry_error_text;

/// How many servers a page asks for.
const PAGE: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// The first page of the query is asked for.
    Loading,
    /// A later page is asked for.
    LoadingMore,
}

/// A search, whose answers are told apart by the generation of the query they
/// were asked for: typing again makes the earlier ones stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    pub query: String,
    generation: u64,
    /// The query of this generation has been asked.
    started: bool,
    pub phase: Phase,
    pub results: Vec<McpCandidate>,
    pub next: Option<String>,
    pub error: Option<String>,
}

impl Default for Search {
    fn default() -> Self {
        Self::new()
    }
}

impl Search {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            generation: 0,
            started: false,
            phase: Phase::Idle,
            results: Vec::new(),
            next: None,
            error: None,
        }
    }

    /// The query without the spaces around it.
    fn text(&self) -> &str {
        self.query.trim()
    }

    /// Whether the query is long enough to ask the registry.
    pub fn long_enough(&self) -> bool {
        self.text().chars().count() >= MCP_SEARCH_MIN as usize
    }

    /// Whether to tell the user how much to type: not once something is
    /// shown for the query.
    pub fn hint(&self) -> Option<String> {
        (!self.long_enough()).then(|| {
            format!("Type at least {MCP_SEARCH_MIN} characters to search the official registry")
        })
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The query is now `text`: what was shown for the one before goes, and
    /// the answers it is still waiting for will be dropped. Whether it can be
    /// asked is up to [`Self::start`].
    pub fn typed(&mut self, text: String) -> u64 {
        self.query = text;
        self.generation += 1;
        self.started = false;
        self.phase = Phase::Idle;
        self.results.clear();
        self.next = None;
        self.error = None;
        self.generation
    }

    /// The ask for the first page of the query of `generation`, if it is
    /// still the query, long enough and not asked yet.
    pub fn start(&mut self, generation: u64) -> Option<Ask> {
        if generation != self.generation || self.started || !self.long_enough() {
            return None;
        }
        self.started = true;
        self.phase = Phase::Loading;
        Some(Ask::SearchMcpRegistry {
            query: self.text().to_owned(),
            cursor: None,
            limit: Some(PAGE),
        })
    }

    /// The ask for the page after the last, with the generation to answer it
    /// by.
    pub fn more(&mut self) -> Option<(u64, Ask)> {
        let cursor = self.next.clone()?;
        if self.phase != Phase::Idle {
            return None;
        }
        self.phase = Phase::LoadingMore;
        Some((
            self.generation,
            Ask::SearchMcpRegistry {
                query: self.text().to_owned(),
                cursor: Some(cursor),
                limit: Some(PAGE),
            },
        ))
    }

    /// Take the answer to an ask of `generation`; one to a query that was
    /// typed over is dropped. Whether it was taken.
    pub fn arrived(&mut self, generation: u64, answer: Answer) -> bool {
        if generation != self.generation {
            return false;
        }
        let more = self.phase == Phase::LoadingMore;
        self.phase = Phase::Idle;
        match answer {
            Answer::McpRegistry(page) => {
                let page = *page;
                if !more {
                    self.results.clear();
                }
                for candidate in page.candidates {
                    let seen = self
                        .results
                        .iter()
                        .any(|c| c.name == candidate.name && c.version == candidate.version);
                    if !seen {
                        self.results.push(candidate);
                    }
                }
                self.next = page.next_cursor;
                self.error = None;
            }
            Answer::McpRegistryFailed { error } => {
                self.error = Some(registry_error_text(&error));
                if !more {
                    self.results.clear();
                    self.next = None;
                }
            }
            other => {
                self.error = Some(crate::link::refusal(other));
                if !more {
                    self.results.clear();
                    self.next = None;
                }
            }
        }
        true
    }

    /// Whether anything was asked and nothing came of it, for the page to
    /// say so.
    pub fn found_nothing(&self) -> bool {
        self.started && self.phase == Phase::Idle && self.error.is_none() && self.results.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsumugi_protocol::{McpRegistryError, McpRegistryPage};

    fn candidate(name: &str) -> McpCandidate {
        McpCandidate {
            name: name.into(),
            title: None,
            description: String::new(),
            version: "1".into(),
            repository: None,
            website: None,
            options: vec![],
        }
    }

    fn page(names: &[&str], next: Option<&str>) -> Answer {
        Answer::McpRegistry(Box::new(McpRegistryPage {
            candidates: names.iter().map(|n| candidate(n)).collect(),
            next_cursor: next.map(str::to_owned),
        }))
    }

    fn asked(ask: Option<Ask>) -> (String, Option<String>) {
        match ask {
            Some(Ask::SearchMcpRegistry { query, cursor, .. }) => (query, cursor),
            other => panic!("a search, not {other:?}"),
        }
    }

    #[test]
    fn fewer_than_three_characters_ask_nothing_and_say_how_much_to_type() {
        let mut search = Search::new();
        assert!(search.hint().is_some());
        for text in ["", "a", "ab", "  ab  ", "日本"] {
            let generation = search.typed(text.into());
            assert!(search.start(generation).is_none(), "{text:?}");
            assert!(search.hint().is_some(), "{text:?}");
            assert_eq!(search.phase, Phase::Idle);
        }
        let generation = search.typed("日本語".into());
        assert!(search.hint().is_none());
        assert_eq!(asked(search.start(generation)).0, "日本語");
    }

    #[test]
    fn the_query_is_asked_once_trimmed() {
        let mut search = Search::new();
        let generation = search.typed("  github ".into());
        assert_eq!(asked(search.start(generation)), ("github".into(), None));
        assert_eq!(search.phase, Phase::Loading);
        assert!(search.start(generation).is_none(), "once");
    }

    #[test]
    fn an_answer_to_a_query_typed_over_is_dropped() {
        let mut search = Search::new();
        let first = search.typed("git".into());
        assert!(search.start(first).is_some());
        let second = search.typed("gith".into());
        assert!(!search.arrived(first, page(&["old"], None)));
        assert!(search.results.is_empty());
        assert!(search.start(first).is_none(), "the old debounce is dropped");
        assert!(search.start(second).is_some());
        assert!(search.arrived(second, page(&["new"], Some("c1"))));
        assert_eq!(search.results[0].name, "new");
        assert_eq!(search.next.as_deref(), Some("c1"));
    }

    #[test]
    fn typing_again_clears_what_was_shown() {
        let mut search = Search::new();
        let generation = search.typed("git".into());
        search.start(generation);
        search.arrived(generation, page(&["a"], Some("c")));
        search.typed("gitx".into());
        assert!(search.results.is_empty() && search.next.is_none());
        assert!(search.more().is_none());
    }

    #[test]
    fn more_asks_with_the_cursor_and_appends_without_repeating() {
        let mut search = Search::new();
        let generation = search.typed("git".into());
        search.start(generation);
        search.arrived(generation, page(&["a", "b"], Some("c1")));
        let (at, ask) = search.more().unwrap();
        assert_eq!(at, generation);
        assert_eq!(asked(Some(ask)), ("git".into(), Some("c1".into())));
        assert_eq!(search.phase, Phase::LoadingMore);
        assert!(search.more().is_none(), "not while loading");
        search.arrived(at, page(&["b", "c"], None));
        let names: Vec<_> = search.results.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert!(search.next.is_none() && search.more().is_none());
    }

    #[test]
    fn a_failure_is_shown_as_its_kind_and_a_failed_page_keeps_what_was_found() {
        let mut search = Search::new();
        let generation = search.typed("git".into());
        search.start(generation);
        search.arrived(generation, page(&["a"], Some("c1")));
        let (at, _) = search.more().unwrap();
        search.arrived(
            at,
            Answer::McpRegistryFailed {
                error: McpRegistryError::Timeout,
            },
        );
        assert!(search.error.as_deref().unwrap().contains("in time"));
        assert_eq!(search.results.len(), 1);
        assert_eq!(search.next.as_deref(), Some("c1"), "it can be tried again");
        let again = search.typed("gitl".into());
        search.start(again);
        search.arrived(
            again,
            Answer::McpRegistryFailed {
                error: McpRegistryError::Status { code: 502 },
            },
        );
        assert!(search.error.as_deref().unwrap().contains("502"));
        assert!(search.results.is_empty());
        assert!(!search.found_nothing());
        search.arrived(again, page(&[], None));
        assert!(search.found_nothing());
    }

    #[test]
    fn an_answer_that_is_not_a_page_says_what_the_host_said() {
        let mut search = Search::new();
        let generation = search.typed("git".into());
        search.start(generation);
        search.arrived(generation, Answer::Failed { text: "no".into() });
        assert_eq!(search.error.as_deref(), Some("no"));
    }
}
