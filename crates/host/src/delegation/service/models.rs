//! The models each configured profile's agent offers, asked again as the
//! profiles change and while they go unanswered.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use tsumugi_protocol::Change;

use super::Context;

use crate::settings::Settings;

#[derive(PartialEq, Eq)]
struct FileStamp {
    modified: SystemTime,
    len: u64,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(not(unix))]
    created: SystemTime,
}

fn stamp(path: &Path) -> std::io::Result<Option<FileStamp>> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let meta = match path.metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok(Some(FileStamp {
        modified: meta.modified()?,
        len: meta.len(),
        #[cfg(unix)]
        identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        #[cfg(not(unix))]
        created: meta.created()?,
    }))
}

#[derive(Default)]
struct ModelSettings(Option<(PathBuf, Option<FileStamp>, std::sync::Arc<Settings>)>);

impl ModelSettings {
    fn get<E>(
        &mut self,
        path: &Path,
        load: impl FnOnce() -> Result<Settings, E>,
    ) -> Result<std::sync::Arc<Settings>, E> {
        let before = stamp(path);
        if let (Ok(current), Some((source, previous, settings))) = (&before, &self.0)
            && source == path
            && current == previous
        {
            return Ok(settings.clone());
        }
        self.0 = None;
        let settings = std::sync::Arc::new(load()?);
        if let Ok(before) = before
            && stamp(path).is_ok_and(|after| after == before)
        {
            self.0 = Some((path.into(), before, settings.clone()));
        }
        Ok(settings)
    }
}

pub(super) async fn watch_models(context: Context) {
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // By the generation each profile is asked as, so a profile configured
    // anew is asked at once and an answer is learned for the one asked.
    let mut next: HashMap<u64, tokio::time::Instant> = HashMap::new();
    let mut cache = ModelSettings::default();
    let mut asking = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            _ = interval.tick() => {}
            Some(Ok((generation, got))) = asking.join_next(), if !asking.is_empty() => {
                let got: Option<Vec<tsumugi_model::ProviderModel>> = got;
                let wait = if got.is_some() { 600 } else { 60 };
                next.insert(generation, tokio::time::Instant::now() + Duration::from_secs(wait));
                if let Some(models) = got {
                    let profiles = {
                        let mut catalog = context.models.lock().expect("the models' lock");
                        catalog.learn(generation, models);
                        catalog.view()
                    };
                    context.watched.record([Change::ProfileModels(profiles)]);
                }
                continue;
            }
        }
        let Ok(settings) = cache.get(&crate::settings::path(), || context.settings()) else {
            continue;
        };
        let profiles = crate::programs::profiles(&settings);
        let (to_ask, profiles_now) = {
            let mut models = context.models.lock().expect("the models' lock");
            let changed = models.configure(
                profiles.iter().map(asked_of).collect(),
                settings.profile_of(settings.default_agent()).id.clone(),
            );
            (models.to_ask(), changed.then(|| models.view()))
        };
        if let Some(profiles) = profiles_now {
            context.watched.record([Change::ProfileModels(profiles)]);
        }
        let now = tokio::time::Instant::now();
        next.retain(|generation, _| to_ask.iter().any(|(_, g)| g == generation));
        for (asked, generation) in to_ask {
            let Some(started) = profiles.iter().find(|p| p.profile == asked.profile) else {
                continue;
            };
            if next.get(&generation).is_none_or(|at| now >= *at) {
                // Far ahead while asking, so a slow answer is not asked twice.
                next.insert(generation, now + Duration::from_secs(600));
                let answer = tsumugi_agents::adapter(started.agent())
                    .models(started.clone(), crate::paths::home());
                asking.spawn(async move { (generation, answer.await) });
            }
        }
    }
}

/// What `started`'s models are asked through, as the catalog keeps it.
fn asked_of(started: &tsumugi_agents::AgentContext) -> tsumugi_model::Asked {
    tsumugi_model::Asked {
        profile: started.profile.clone(),
        agent: started.agent(),
        home: started.home.clone(),
        through: format!("{:?}", (&started.home, &started.launch, &started.shell)),
    }
}

#[test]
fn model_settings_follow_creation_replacement_errors_and_removal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let mut cache = ModelSettings::default();
    let load = || crate::settings::read(&crate::config::file(&path));
    assert_eq!(
        *cache.get(&path, load).unwrap(),
        crate::settings::Settings::default()
    );
    std::fs::write(&path, "zoom = 1.2").unwrap();
    assert_eq!(cache.get(&path, load).unwrap().zoom, 1.2);
    #[cfg(unix)]
    assert_eq!(
        cache
            .get::<String>(&path, || panic!("unchanged"))
            .unwrap()
            .zoom,
        1.2
    );
    let replacement = dir.path().join("replacement");
    std::fs::write(&replacement, "zoom = ???").unwrap();
    std::fs::rename(replacement, &path).unwrap();
    assert!(cache.get(&path, load).is_err());
    assert!(cache.get(&path, load).is_err());
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        *cache.get(&path, load).unwrap(),
        crate::settings::Settings::default()
    );
}
