//! Commands launched by this process, sampled on demand.

use std::sync::{LazyLock, Mutex};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Git,
    Claude,
    Codex,
    Agy,
    Pi,
    OpenCode,
    Cursor,
    Other,
}

const KINDS: [(Kind, &str); 8] = [
    (Kind::Git, "git"),
    (Kind::Claude, "claude"),
    (Kind::Codex, "codex"),
    (Kind::Agy, "agy"),
    (Kind::Pi, "pi"),
    (Kind::OpenCode, "opencode"),
    (Kind::Cursor, "cursor"),
    (Kind::Other, "other"),
];
const N: usize = KINDS.len();

impl Kind {
    pub fn program(path: &str) -> Self {
        let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
        let name = name
            .strip_suffix(".exe")
            .or_else(|| name.strip_suffix(".cmd"))
            .unwrap_or(name);
        match name {
            "cursor-agent" => Self::Cursor,
            "antigravity" => Self::Agy,
            _ => KINDS
                .iter()
                .find(|(_, key)| *key == name)
                .map_or(Self::Other, |&(kind, _)| kind),
        }
    }

    pub fn name(self) -> &'static str {
        KINDS[self as usize].1
    }
}

#[derive(Default)]
struct Bucket {
    second: u64,
    counts: [u64; N],
}

struct Counts {
    buckets: [Bucket; 60],
    total: [u64; N],
}

impl Default for Counts {
    fn default() -> Self {
        Self {
            buckets: std::array::from_fn(|_| Bucket::default()),
            total: [0; N],
        }
    }
}

impl Counts {
    fn add(&mut self, second: u64, kind: Kind) {
        let bucket = &mut self.buckets[(second % 60) as usize];
        if bucket.second != second {
            *bucket = Bucket {
                second,
                ..Default::default()
            };
        }
        bucket.counts[kind as usize] += 1;
        self.total[kind as usize] += 1;
    }

    fn recent(&self, now: u64) -> [u64; N] {
        let mut recent = [0; N];
        for bucket in &self.buckets {
            if now - bucket.second < 60 {
                for (sum, value) in recent.iter_mut().zip(bucket.counts) {
                    *sum += value;
                }
            }
        }
        recent
    }
}

static COUNTS: LazyLock<Mutex<Counts>> = LazyLock::new(Default::default);
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

pub fn count(kind: Kind) {
    let mut counts = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    counts.add(START.elapsed().as_secs(), kind);
}

pub fn reading() -> [(Kind, u64, u64); N] {
    let counts = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let recent = counts.recent(START.elapsed().as_secs());
    KINDS.map(|(kind, _)| (kind, recent[kind as usize], counts.total[kind as usize]))
}

#[cfg(unix)]
pub fn child_cpu_us() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::uninit();
    // SAFETY: getrusage initializes the supplied rusage on success.
    let usage = unsafe {
        if libc::getrusage(libc::RUSAGE_CHILDREN, usage.as_mut_ptr()) != 0 {
            return None;
        }
        usage.assume_init()
    };
    let micros = |t: libc::timeval| t.tv_sec as u64 * 1_000_000 + t.tv_usec as u64;
    Some(micros(usage.ru_utime) + micros(usage.ru_stime))
}

#[cfg(windows)]
pub fn child_cpu_us() -> Option<u64> {
    None
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_launches_expire_after_sixty_seconds_but_totals_remain() {
        let mut counts = Counts::default();
        counts.add(0, Kind::Git);
        counts.add(59, Kind::Git);
        assert_eq!(counts.recent(59)[Kind::Git as usize], 2);
        counts.add(60, Kind::Other);
        assert_eq!(counts.recent(60)[Kind::Git as usize], 1);
        assert_eq!(counts.recent(120), [0; N]);
        assert_eq!(counts.total[Kind::Git as usize], 2);
    }

    #[test]
    fn agent_paths_are_grouped_by_executable() {
        assert_eq!(Kind::program("/bin/cursor-agent"), Kind::Cursor);
        assert_eq!(Kind::program("codex.exe"), Kind::Codex);
        assert_eq!(Kind::program("gh"), Kind::Other);
    }
}
