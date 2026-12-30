use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;

use tsumugi_model::skills::SkillUpdate;

use super::*;

fn local_files(root: &Path) -> io::Result<Vec<File>> {
    let mut pending = vec![root.to_owned()];
    let mut files = Vec::new();
    let mut remaining = MAX_TOTAL + 16384;
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        if !fs::symlink_metadata(&dir)?.is_dir() {
            return Err(io::Error::other(
                "The installed skill must be a plain folder",
            ));
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            count += 1;
            if count > MAX_FILES * 10 {
                return Err(io::Error::other("Too many local entries"));
            }
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            if !kind.is_file() {
                return Err(io::Error::other("Cannot replace links or special files"));
            }
            let relative = path
                .strip_prefix(root)
                .map_err(io::Error::other)?
                .to_str()
                .ok_or_else(|| io::Error::other("Invalid local file name"))?;
            #[cfg(windows)]
            let normalized = relative.replace('\\', "/");
            #[cfg(windows)]
            let relative = normalized.as_str();
            if !safe_relative(relative) {
                return Err(io::Error::other("Unsafe local file name"));
            }
            let mut bytes = Vec::new();
            fs::File::open(&path)?
                .take(remaining + 1)
                .read_to_end(&mut bytes)?;
            remaining = remaining
                .checked_sub(bytes.len() as u64)
                .ok_or_else(|| io::Error::other("Local skill too large"))?;
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::PermissionsExt;
                entry.metadata()?.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let executable = false;
            files.push(File {
                path: relative.to_string(),
                bytes,
                executable,
            });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn changes(old: &[File], new: &[File]) -> Vec<String> {
    let mut lines = Vec::new();
    for file in new {
        match old.iter().find(|f| f.path == file.path) {
            None => lines.push(format!("Added {}", file.path)),
            Some(f) if f.bytes != file.bytes || f.executable != file.executable => {
                lines.push(format!("Changed {}", file.path))
            }
            _ => {}
        }
    }
    for file in old {
        if !new.iter().any(|f| f.path == file.path) {
            lines.push(format!("Removed {}", file.path));
        }
    }
    lines
}

fn inspect(
    fetch: &dyn Fetch,
    place: &SkillPlace,
    name: &str,
) -> Result<(ProposalToken, Fetched), String> {
    install_name(name)?;
    let mut files = local_files(&place.folder.join(name)).map_err(|e| e.to_string())?;
    let invalid = "Cannot read the installation record";
    let index = files
        .iter()
        .position(|f| f.path == PROVENANCE)
        .ok_or(invalid)?;
    let local_digest = digest_of("", "", "", name, &files);
    let record: serde_json::Value =
        serde_json::from_slice(&files.remove(index).bytes).map_err(|_| invalid)?;
    let slug = record["source"]
        .as_str()
        .filter(|s| is_slug(s))
        .ok_or(invalid)?;
    let previous = record["commit"]
        .as_str()
        .filter(|s| is_commit(s))
        .ok_or(invalid)?;
    let path = record["path"].as_str().ok_or(invalid)?;
    if clean_path(path)? != path {
        return Err(invalid.into());
    }
    let source = parse_source(slug)?;
    if source.slug() != slug {
        return Err(invalid.into());
    }
    let edited =
        record["digest"].as_str() != Some(digest_of(slug, previous, path, name, &files).as_str());
    let commit = commit_of(fetch, &source, None)?;
    let entries = tree(fetch, &source, &commit)?;
    if !skill_folders(&entries).iter().any(|f| f == path) {
        return Err("The repository has no skill there any more".into());
    }
    let fetched = fetch_skill(fetch, &source, &commit, &entries, path)?;
    let token = ProposalToken {
        source: slug.into(),
        target: place.id.clone(),
        name: name.into(),
        path: path.into(),
        digest: digest_of(slug, &commit, path, name, &fetched.files),
        commit,
        update: Some(Box::new(SkillUpdate {
            previous: previous.into(),
            local_digest,
            edited,
            changes: changes(&files, &fetched.files),
        })),
    };
    Ok((token, fetched))
}

pub fn check_update(
    fetch: &dyn Fetch,
    places: &[SkillPlace],
    target: &str,
    name: &str,
) -> Result<ExternalSkill, String> {
    let place = place_of(places, target)?;
    let (token, fetched) = inspect(fetch, place, name)?;
    proposed(place, token, None, &fetched)
}

pub fn update(
    fetch: &dyn Fetch,
    places: &[SkillPlace],
    token: &ProposalToken,
    confirmed: bool,
    backups: &Path,
) -> Result<SkillInstalled, String> {
    if !confirmed {
        return Err("Confirm the update first".into());
    }
    let place = place_of(places, &token.target)?;
    let (fresh, fetched) = inspect(fetch, place, &token.name)?;
    if fresh != *token
        || token
            .update
            .as_ref()
            .is_none_or(|u| u.previous == token.commit)
    {
        return Err("The skill changed. Check for updates again.".into());
    }
    write(
        place,
        &token.name,
        &fetched.files,
        provenance_text(token).as_bytes(),
        Some((token, backups)),
    )
}

pub(super) fn replace(
    staging: &Path,
    target: &Path,
    token: &ProposalToken,
    backups: &Path,
) -> io::Result<PathBuf> {
    let verify = |path: &Path| -> io::Result<()> {
        let digest = digest_of("", "", "", &token.name, &local_files(path)?);
        if token
            .update
            .as_ref()
            .is_some_and(|u| u.local_digest == digest)
        {
            Ok(())
        } else {
            Err(io::Error::other(
                "The local skill changed. Check for updates again.",
            ))
        }
    };
    verify(target)?;
    fs::create_dir_all(backups)?;
    let backup = backups.join(format!(
        "{}-{}-{}",
        token.name,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::create_dir(&backup)?;
    crate::skills::copy_tree(target, &backup)?;
    verify(&backup)?;
    let old = staging.with_extension("old");
    if old.try_exists()? {
        return Err(io::Error::other("A previous replacement is unfinished"));
    }
    fs::rename(target, &old)?;
    if let Err(e) = verify(&old).and_then(|()| fs::rename(staging, target)) {
        fs::rename(&old, target).map_err(|err| {
            io::Error::other(format!("{e}. Could not restore {}: {err}", old.display()))
        })?;
        return Err(e);
    }
    let _ = fs::remove_dir_all(old);
    Ok(backup)
}
