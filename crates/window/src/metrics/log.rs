use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::{Kind, Sample, today};

#[cfg(test)]
mod tests;

const DAYS: u64 = 90;

fn directory() -> PathBuf {
    tsumugi_model::paths::state_dir().join("tsumugi/metrics")
}

pub(super) fn record(sample: Sample) {
    static WRITER: OnceLock<mpsc::SyncSender<Sample>> = OnceLock::new();
    let writer = WRITER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(256);
        let _ = std::thread::Builder::new()
            .name("metrics".into())
            .spawn(move || {
                let dir = directory();
                while let Ok(first) = rx.recv() {
                    let mut batch = vec![first];
                    let deadline = Instant::now() + Duration::from_secs(2);
                    while batch.len() < 64 {
                        let Ok(next) =
                            rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        else {
                            break;
                        };
                        batch.push(next);
                    }
                    let _ = append(&dir, today(), &batch);
                }
            });
        tx
    });
    let _ = writer.try_send(sample);
}

fn append(dir: &Path, now: u64, batch: &[Sample]) -> io::Result<()> {
    let mut folder = fs::DirBuilder::new();
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        folder.mode(0o700);
        options.mode(0o600);
    }
    folder.recursive(true).create(dir)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if let Some(day) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".jsonl"))
            .and_then(|n| n.parse::<u64>().ok())
            && now.saturating_sub(day) >= DAYS
            && entry.file_type()?.is_file()
        {
            fs::remove_file(path)?;
        }
    }
    let mut files = BTreeMap::new();
    for sample in batch {
        if now.saturating_sub(sample.day) >= DAYS {
            continue;
        }
        // Separate even the first record from a previous interrupted append.
        let bytes = files.entry(sample.day).or_insert_with(|| vec![b'\n']);
        serde_json::to_writer(&mut *bytes, sample)?;
        bytes.push(b'\n');
    }
    for (day, bytes) in files {
        options
            .create(true)
            .append(true)
            .open(dir.join(format!("{day}.jsonl")))?
            .write_all(&bytes)?;
    }
    Ok(())
}

#[derive(Serialize)]
struct Times {
    median: f64,
    p95: f64,
    max: f64,
}

fn times(mut values: Vec<u64>) -> Times {
    values.sort_unstable();
    let n = values.len();
    let ms = |i: usize| values[i] as f64 / 1000.;
    Times {
        median: (ms((n - 1) / 2) + ms(n / 2)) / 2.,
        p95: ms((95 * n).div_ceil(100) - 1),
        max: ms(n - 1),
    }
}

#[derive(Serialize)]
struct Row {
    action: Kind,
    build: String,
    count: usize,
    working: usize,
    paint_ms: Times,
    handling_ms: Times,
}

#[derive(Default)]
struct Group {
    working: usize,
    paint: Vec<u64>,
    handling: Vec<u64>,
}

fn report(dir: &Path, now: u64, days: u64) -> io::Result<Vec<Row>> {
    let mut groups = BTreeMap::<(Kind, String), Group>::new();
    for day in now.saturating_sub(days.min(DAYS) - 1)..=now {
        let file = match fs::File::open(dir.join(format!("{day}.jsonl"))) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            other => other?,
        };
        for line in BufReader::new(file).split(b'\n') {
            let line = line?;
            if line.is_empty() {
                continue;
            }
            let Ok(s) = serde_json::from_slice::<Sample>(&line) else {
                continue;
            };
            if s.day != day {
                continue;
            }
            let group = groups.entry((s.action, s.build)).or_default();
            group.working += usize::from(s.working);
            group.paint.push(s.paint_us);
            group.handling.push(s.handling_us);
        }
    }
    Ok(groups
        .into_iter()
        .map(|((action, build), group)| Row {
            action,
            build,
            count: group.paint.len(),
            working: group.working,
            paint_ms: times(group.paint),
            handling_ms: times(group.handling),
        })
        .collect())
}

fn options(args: &[String]) -> Option<(u64, bool)> {
    let mut days = None;
    let mut json = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--days" if days.is_none() => {
                days = Some(args.next()?.parse::<u64>().ok().filter(|n| *n > 0)?)
            }
            "--json" if !json => json = true,
            _ => return None,
        }
    }
    Some((days.unwrap_or(DAYS), json))
}

pub fn cli(args: &[String]) -> i32 {
    let Some((days, json)) = options(args) else {
        eprintln!("usage: tsumugi metrics [--days N] [--json]");
        return 2;
    };
    let rows = match report(&directory(), today(), days) {
        Ok(rows) => rows,
        Err(e) => {
            eprintln!("tsumugi metrics: {e}");
            return 1;
        }
    };
    if json {
        println!("{}", serde_json::to_string(&rows).unwrap());
    } else {
        println!(
            "{:<16} {:<30} {:>6} {:>7} {:>26} {:>26}",
            "Action",
            "Build",
            "Count",
            "Working",
            "Paint ms (median/p95/max)",
            "Handling ms (median/p95/max)"
        );
        for row in rows {
            let action = serde_json::to_string(&row.action).unwrap();
            let timings = |t: Times| format!("{:.2}/{:.2}/{:.2}", t.median, t.p95, t.max);
            println!(
                "{:<16} {:<30} {:>6} {:>7} {:>26} {:>26}",
                action.trim_matches('"'),
                row.build,
                row.count,
                row.working,
                timings(row.paint_ms),
                timings(row.handling_ms)
            );
        }
    }
    0
}
