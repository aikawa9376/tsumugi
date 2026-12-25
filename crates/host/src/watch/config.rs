//! The configuration, checked for changes on a beat and at once when the Settings
//! window saves it, whatever the window shows, with what the host makes of
//! the settings.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tsumugi_protocol::{ConfigChange, ConfigWork, ThemeKind};

use super::Watched;
use crate::settings;

/// How often the files are looked at for changes made by hand or by another
/// program.
const EVERY: Duration = Duration::from_secs(1);

#[derive(PartialEq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    identity: (u64, i64, i64),
    #[cfg(windows)]
    created: Option<SystemTime>,
}

fn file_stamp(path: &Path) -> Result<FileStamp, std::io::ErrorKind> {
    #[cfg(unix)]
    use tsumugi_sys::fs::MetadataExt;
    let metadata = std::fs::metadata(path).map_err(|e| e.kind())?;
    Ok(FileStamp {
        modified: metadata.modified().ok(),
        len: metadata.len(),
        #[cfg(unix)]
        identity: (metadata.ino(), metadata.ctime(), metadata.ctime_nsec()),
        #[cfg(windows)]
        created: metadata.created().ok(),
    })
}

#[derive(PartialEq)]
struct Stamp {
    files: BTreeMap<PathBuf, Result<FileStamp, std::io::ErrorKind>>,
    system: ThemeKind,
}

fn read_changed(previous: Option<&Stamp>, saved: bool) -> (Stamp, Option<ConfigWork>) {
    let themes = settings::themes_dir();
    let mut files = BTreeMap::new();
    for path in [settings::path(), crate::paths::keys_path(), themes.clone()] {
        files.insert(path.clone(), file_stamp(&path));
    }
    if let Ok(entries) = std::fs::read_dir(themes) {
        for entry in entries.flatten() {
            let path = entry.path();
            files.insert(path.clone(), file_stamp(&path));
        }
    }
    // Stamp first so an edit during the read is visible on the next beat.
    let stamp = Stamp {
        files,
        system: crate::appearance::system(),
    };
    let config = (saved || previous != Some(&stamp)).then(crate::config::files);
    (stamp, config)
}

pub(super) async fn watch(watched: Watched) {
    let mut saved = settings::CHANGED.subscribe();
    let config = watched.host().work().snapshot().config;
    let (mut last, mut configured) = (config.settings, config.configured);
    // Apart from `configured`: the work host starts with the theme already
    // in force there, which no file has been written for yet.
    let mut written = None;
    let mut previous = None;
    loop {
        let force = tokio::select! {
            _ = tokio::time::sleep(EVERY) => false,
            _ = saved.recv() => true,
        };
        let last_stamp = previous.take();
        let Ok((stamp, config)) =
            crate::environment::spawn_blocking(move || read_changed(last_stamp.as_ref(), force))
                .await
        else {
            continue;
        };
        let Some(config) = config else {
            previous = Some(stamp);
            continue;
        };
        // A notification can belong to another environment.
        if config.settings != last
            && let Some(file) = &config.settings
        {
            settings::take_in(file);
        }
        last = config.settings.clone();
        // The theme's file is read only for a theme newly named.
        let system = stamp.system;
        let made = configured.clone();
        let Ok(made) = crate::environment::spawn_blocking(move || {
            crate::config::configured(&settings::current(), system, made.as_ref())
        })
        .await
        else {
            continue;
        };
        let rethemed = configured
            .as_ref()
            .is_none_or(|last| last.theme != made.theme);
        if rethemed && let Ok(palette) = crate::themes::palette_of(&made.theme.colours) {
            crate::presences::retheme(&palette).await;
        }
        previous = Some(stamp);
        if written.as_ref() != Some(&made.theme)
            && let Ok(palette) = crate::themes::palette_of(&made.theme.colours)
        {
            // A Neovim that cannot be told the new theme keeps drawing the one
            // it has, as a console whose palette cannot be set does.
            let wrote = crate::environment::spawn_blocking(move || {
                crate::neovim::write_theme(&crate::neovim::theme_file(), &palette)
            })
            .await;
            if matches!(wrote, Ok(Ok(()))) {
                written = Some(made.theme.clone());
            } else {
                previous = None;
            }
        }
        configured = Some(made.clone());
        let files = config
            .settings
            .map(|file| ConfigChange::Settings { file })
            .into_iter()
            .chain(config.keys.map(|file| ConfigChange::Keys { file }))
            .chain([ConfigChange::Configured { configured: made }]);
        watched.record(files);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{Environment, run};
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn unchanged_beats_skip_configuration_unless_saved() {
        let root = tempfile::tempdir().unwrap();
        let work = Environment::at("work", root.path()).unwrap();
        run(Some(work), async {
            let dir = settings::themes_dir();
            std::fs::create_dir_all(&dir).unwrap();
            let theme = dir.join("custom");
            std::fs::write(&theme, "one").unwrap();
            let (stamp, config) = read_changed(None, false);
            assert!(config.is_some());
            assert!(read_changed(Some(&stamp), false).1.is_none());
            assert!(read_changed(Some(&stamp), true).1.is_some());
            std::fs::write(theme, "longer").unwrap();
            let (stamp, config) = read_changed(Some(&stamp), false);
            assert!(config.is_some());
            std::fs::write(crate::paths::keys_path(), "").unwrap();
            let (stamp, config) = read_changed(Some(&stamp), false);
            assert!(config.is_some());
            std::fs::write(settings::path(), "").unwrap();
            assert!(read_changed(Some(&stamp), false).1.is_some());
        })
        .await;
    }

    #[tokio::test]
    async fn a_failed_theme_write_retries_without_a_configuration_change() {
        let root = tempfile::tempdir().unwrap();
        let work = Environment::at("work", root.path()).unwrap();
        run(Some(work), async {
            let file = crate::neovim::theme_file();
            std::fs::create_dir_all(&file).unwrap();
            let watched = Watched::new(
                Arc::new(Mutex::new(crate::work::Host::default())),
                Arc::new(|_, _| {}),
            );
            let task = crate::environment::spawn(watch(watched.clone()));
            let result = tokio::time::timeout(Duration::from_secs(5), async {
                while watched.host().work().snapshot().config.configured.is_none() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                std::fs::remove_dir(&file).unwrap();
                while !file.is_file() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await;
            task.abort();
            result.unwrap();
        })
        .await;
    }

    #[tokio::test]
    async fn another_environments_save_does_not_hide_an_external_settings_edit() {
        let root = tempfile::tempdir().unwrap();
        let work = Environment::at("work", root.path()).unwrap();
        let personal = Environment::at("personal", root.path()).unwrap();
        let watched = Watched::new(
            Arc::new(Mutex::new(crate::work::Host::default())),
            Arc::new(|_, _| {}),
        );
        let task = crate::environment::spawn(run(Some(work.clone()), watch(watched)));
        tokio::task::yield_now().await;
        run(Some(work.clone()), async {
            std::fs::create_dir_all(crate::paths::config_dir()).unwrap();
            std::fs::write(settings::path(), "scratch_dir = '/external-work'\n").unwrap();
        })
        .await;
        run(Some(personal), async {
            settings::set(settings::current()).unwrap();
        })
        .await;
        let result = run(Some(work), async {
            tokio::time::timeout(Duration::from_millis(800), async {
                while settings::current().scratch_dir != "/external-work" {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
        })
        .await;
        task.abort();
        result.unwrap();
    }

    #[tokio::test]
    async fn the_theme_file_holds_the_theme_in_force_and_follows_a_new_one() {
        let root = tempfile::tempdir().unwrap();
        let work = Environment::at("work", root.path()).unwrap();
        let theme = |name: &str| {
            let dark = settings::Settings {
                appearance: settings::Appearance::Dark,
                dark_theme: name.into(),
                ..settings::Settings::default()
            };
            run(
                Some(work.clone()),
                async move { settings::set(dark).unwrap() },
            )
        };
        let written = |name: &str| {
            let palette = crate::themes::palette(name, Path::new("/none")).unwrap();
            let work = work.clone();
            async move {
                run(Some(work), async {
                    tokio::time::timeout(Duration::from_secs(3), async {
                        let file = crate::neovim::theme_file();
                        while std::fs::read_to_string(&file).ok() != Some(palette.to_ghostty()) {
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                    })
                    .await
                })
                .await
            }
        };
        theme("Nightfox").await;
        // Seeded as the work host seeds it, with the theme already in force.
        let host = run(Some(work.clone()), async {
            crate::work::Host::new(crate::work::Work::configured(crate::config::read()))
        })
        .await;
        let watched = Watched::new(Arc::new(Mutex::new(host)), Arc::new(|_, _| {}));
        let task = crate::environment::spawn(run(Some(work.clone()), watch(watched)));
        let first = written("Nightfox").await;
        theme("Nordfox").await;
        let next = written("Nordfox").await;
        task.abort();
        first.unwrap();
        next.unwrap();
    }
}
