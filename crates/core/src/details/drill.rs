use super::*;

/// What was read for a spot, and which worktree it was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub spot: Spot,
    pub worktree: PathBuf,
    pub listing: Listing,
    pub revision: Option<tsumugi_model::repository::Revision>,
}

impl View {
    /// What the host's `read` of the repository at `worktree` shows.
    pub fn of(worktree: PathBuf, read: RepositoryRead) -> View {
        View {
            spot: read.spot,
            worktree,
            listing: match read.listing {
                Ok(tsumugi_model::repository::Listing::Files(files)) => Listing::Files(files),
                Ok(tsumugi_model::repository::Listing::Log(commits)) => Listing::Log(commits),
                Ok(tsumugi_model::repository::Listing::Diff(lines)) => Listing::Diff(lines),
                Ok(tsumugi_model::repository::Listing::Branch(branch)) => Listing::Branch(branch),
                Err(e) => Listing::Error(e),
            },
            revision: read.revision,
        }
    }
}

/// The change the overview says the worktree is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeLine {
    pub short: String,
    /// Its description's first line.
    pub subject: String,
    /// How many files it changes, in words.
    pub files: String,
}

/// What the overview says of the change `view` lists the files of; none
/// until its revision is known.
pub fn change_line(view: &View) -> Option<ChangeLine> {
    let Listing::Files(files) = &view.listing else {
        return None;
    };
    let revision = view.revision.as_ref()?;
    let subject = revision
        .description
        .lines()
        .next()
        .unwrap_or_default()
        .trim();
    Some(ChangeLine {
        short: revision.short.clone(),
        subject: if subject.is_empty() {
            "(no description)".into()
        } else {
            subject.to_string()
        },
        files: match files.len() {
            0 => "no changes".into(),
            n => plural(n as u64, "file", "files"),
        },
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Opened {
    Commit(Commit),
    File(Change),
    /// A file the branch committed, as its row.
    Compared(Compared),
    /// A subagent, by its call, and its description.
    Agent(String, String),
    /// A message of Agents, by its id, and its first line.
    Message(String, String),
    Process(String, String),
    /// A task of the timeline, by its id, and its title.
    Task(String, String),
    /// A prompt, by its row's key, and its first line.
    Prompt(String, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Cursor {
    key: String,
    at: usize,
}

/// How far into a tab the panel has gone: the rows opened, and the row
/// selected in what is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Drill {
    pub(super) tab: usize,
    opened: Vec<Opened>,
    cursor: Option<Cursor>,
}

impl Drill {
    pub fn new(tab: usize) -> Self {
        Drill {
            tab,
            opened: Vec::new(),
            cursor: None,
        }
    }

    /// The tab shown, by its place.
    pub fn tab(&self) -> usize {
        self.tab
    }

    /// The commit of the log opened, whose files are shown.
    pub fn commit(&self) -> Option<&Commit> {
        match self.opened.first() {
            Some(Opened::Commit(commit)) => Some(commit),
            _ => None,
        }
    }

    /// The subagent opened, by its call.
    pub fn agent(&self) -> Option<&str> {
        match self.opened.last() {
            Some(Opened::Agent(call, _)) => Some(call),
            _ => None,
        }
    }

    pub fn message(&self) -> Option<&str> {
        match self.opened.last() {
            Some(Opened::Message(id, _)) => Some(id),
            _ => None,
        }
    }

    pub fn process(&self) -> Option<&str> {
        match self.opened.last() {
            Some(Opened::Process(key, _)) => Some(key),
            _ => None,
        }
    }

    /// The prompt opened, by its turn.
    pub fn prompt(&self) -> Option<u64> {
        match self.opened.last() {
            Some(Opened::Prompt(key, _)) => PromptRow::turn_of(key),
            _ => None,
        }
    }

    /// The task opened, by its id.
    pub fn task(&self) -> Option<&str> {
        match self.opened.last() {
            Some(Opened::Task(id, _)) => Some(id),
            _ => None,
        }
    }

    /// Whether a row opened from the entries is shown, in place of a list.
    pub fn shows_row(&self) -> bool {
        matches!(
            self.opened.last(),
            Some(
                Opened::Agent(..)
                    | Opened::Message(..)
                    | Opened::Process(..)
                    | Opened::Task(..)
                    | Opened::Prompt(..)
            )
        )
    }

    /// What of the repository the row opened shows; none while the tab
    /// shows its components.
    pub fn spot(&self) -> Option<Spot> {
        let rev = |c: &Commit| Rev::Commit(c.id.clone());
        Some(match self.opened.as_slice() {
            [Opened::File(f), ..] => Spot::Diff(Rev::WorkingCopy, f.clone()),
            [Opened::Compared(c), ..] => Spot::Diff(Rev::Branch(c.since.clone()), c.change.clone()),
            [Opened::Commit(c)] => Spot::Files(rev(c)),
            [Opened::Commit(c), Opened::File(f), ..] => Spot::Diff(rev(c), f.clone()),
            _ => return None,
        })
    }

    /// What each opened row is called, outermost first.
    pub fn crumbs(&self) -> Vec<String> {
        self.opened
            .iter()
            .map(|o| match o {
                Opened::Commit(c) if c.subject.is_empty() => {
                    format!("{} (no description)", c.short)
                }
                Opened::Commit(c) => format!("{} {}", c.short, c.subject),
                Opened::File(f) => f.shown(),
                Opened::Compared(c) => c.change.shown(),
                Opened::Agent(_, description) => description.clone(),
                Opened::Message(_, summary) => summary.clone(),
                Opened::Process(_, name) => name.clone(),
                Opened::Task(_, title) => title.clone(),
                Opened::Prompt(_, summary) => summary.clone(),
            })
            .collect()
    }

    /// The row of `listing` selected.
    pub fn selected(&self, listing: &Listing) -> Option<usize> {
        let keys = listing.keys();
        if keys.is_empty() {
            return None;
        }
        Some(match &self.cursor {
            None => 0,
            Some(c) => keys
                .iter()
                .position(|k| *k == c.key)
                .unwrap_or(c.at.min(keys.len() - 1)),
        })
    }

    /// Select row `at` of `listing`.
    pub fn select(&mut self, listing: &Listing, at: usize) {
        self.cursor = listing.keys().get(at).map(|k| Cursor {
            key: k.to_string(),
            at,
        });
    }

    /// Select the row `key` tells apart, wherever it is listed; the first
    /// row stands in while none is.
    pub fn aim(&mut self, key: &str) {
        self.cursor = Some(Cursor {
            key: key.to_owned(),
            at: 0,
        });
    }

    /// Move the selection `delta` rows, stopping at either end.
    pub fn step(&mut self, listing: &Listing, delta: isize) {
        let Some(at) = self.selected(listing) else {
            return;
        };
        let last = listing.keys().len() - 1;
        let to = at.saturating_add_signed(delta).min(last);
        self.select(listing, to);
    }

    pub fn first(&mut self, listing: &Listing) {
        self.select(listing, 0);
    }

    pub fn last(&mut self, listing: &Listing) {
        self.select(listing, listing.keys().len().saturating_sub(1));
    }

    /// Open the selected row; whether there was one to open.
    pub fn open(&mut self, listing: &Listing) -> bool {
        let Some(at) = self.selected(listing) else {
            return false;
        };
        let opened = match listing {
            Listing::Files(files) => Opened::File(files[at].clone()),
            Listing::Log(commits) => Opened::Commit(commits[at].clone()),
            Listing::Entries(entries) => match &entries[at] {
                Entry::Agent(a) => Opened::Agent(a.call.clone(), shown_agent(a, 0).0),
                Entry::Message(n) => Opened::Message(n.id.clone(), n.summary().to_owned()),
                Entry::Process(p) => Opened::Process(p.key.clone(), p.name.clone()),
                Entry::Below(Below::Step(step)) => {
                    Opened::Task(step.key.clone(), step.line.title.clone())
                }
                Entry::Task(t) => Opened::Task(t.id.clone(), t.title.clone()),
                Entry::Changed(c) => Opened::File(c.clone()),
                Entry::Compared(c) => Opened::Compared(c.clone()),
                Entry::Commit(c) => Opened::Commit(c.clone()),
                Entry::Prompt(p) => Opened::Prompt(p.key.clone(), p.summary().to_owned()),
                _ => return false,
            },
            Listing::Diff(_) | Listing::Error(_) | Listing::Branch(_) => return false,
        };
        self.opened.push(opened);
        self.cursor = None;
        true
    }

    /// Open row `at`; whether there was one.
    pub fn open_at(&mut self, listing: &Listing, at: usize) -> bool {
        if at >= listing.keys().len() {
            return false;
        }
        self.select(listing, at);
        self.open(listing)
    }

    /// Go back out to the list the shown row was opened from, with it
    /// selected; whether there was one.
    pub fn back(&mut self) -> bool {
        let Some(opened) = self.opened.pop() else {
            return false;
        };
        let key = match opened {
            Opened::Commit(c) => c.id,
            Opened::File(f) => f.path,
            Opened::Compared(c) => c.key,
            Opened::Agent(call, _) => call,
            Opened::Message(id, _) => id,
            Opened::Process(key, _) => key,
            Opened::Task(id, _) => id,
            Opened::Prompt(key, _) => key,
        };
        // Where it was is not kept; should it be gone meanwhile, the list's
        // first row stands in.
        self.cursor = Some(Cursor { key, at: 0 });
        true
    }

    /// Take in what was read again for the spot shown: the selection follows
    /// its row, or stays where it was when the row is gone. A row opened that
    /// is gone, its revision unknown now or its file changed no more, is
    /// stepped back from; whether it was.
    pub fn refreshed(&mut self, listing: &Listing) -> bool {
        let gone = match listing {
            Listing::Error(_) => true,
            Listing::Diff(lines) => lines.is_empty(),
            Listing::Files(_) | Listing::Log(_) | Listing::Entries(_) | Listing::Branch(_) => false,
        };
        if gone && !self.opened.is_empty() {
            return self.back();
        }
        if self.cursor.is_some()
            && let Some(at) = self.selected(listing)
        {
            self.select(listing, at);
        }
        false
    }
}
