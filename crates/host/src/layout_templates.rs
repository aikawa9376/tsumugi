use crate::delegation::app::{root, with_store};
use crate::watch::Watched;
use std::path::{Component, Path, PathBuf};
use tsumugi_model::{LayoutTemplate, TemplatePane};
use tsumugi_protocol::{Answer, TreeChange};
use tsumugi_sys::fs::canonicalize;

pub(crate) async fn publish(watched: &Watched) -> Result<(), String> {
    let templates = with_store(&root(), |store| store.layout_templates())
        .await
        .map_err(|e| e.to_string())?;
    watched.record([TreeChange::LayoutTemplates { templates }]);
    Ok(())
}

fn resolve(root: &Path, relative: &Path, directory: bool) -> Result<PathBuf, String> {
    let mut path = root.to_owned();
    for part in relative.components() {
        match part {
            Component::Normal(name) => path.push(name),
            Component::CurDir => continue,
            _ => return Err("Layout paths must stay inside the worktree".into()),
        }
        match path.symlink_metadata() {
            Ok(_) => {
                path = canonicalize(&path).map_err(|e| e.to_string())?;
                if !path.starts_with(root) {
                    return Err("Layout link leaves the worktree".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.to_string()),
        }
    }
    if directory && !path.is_dir() {
        return Ok(root.to_owned());
    }
    Ok(path)
}

pub(crate) fn paths(dir: &Path, pane: &TemplatePane) -> Result<(PathBuf, Option<PathBuf>), String> {
    pane.validate()?;
    let root = canonicalize(dir).map_err(|e| e.to_string())?;
    if !root.is_dir() {
        return Err("Choose an existing worktree".into());
    }
    Ok((
        resolve(&root, &pane.cwd, true)?,
        pane.file
            .as_ref()
            .map(|f| resolve(&root, f, false))
            .transpose()?,
    ))
}

pub(crate) async fn save(
    watched: &Watched,
    dir: PathBuf,
    mut layout: LayoutTemplate,
) -> Result<Answer, String> {
    layout.validate()?;
    let dir = canonicalize(dir).map_err(|e| e.to_string())?;
    for pane in layout.body.tabs[0].root.panes() {
        paths(&dir, pane)?;
    }
    layout.project = crate::workspaces::root_of(&dir).await;
    with_store(&root(), move |store| store.save_layout(&layout))
        .await
        .map_err(|e| e.to_string())?;
    publish(watched).await?;
    Ok(Answer::Done)
}

pub(crate) async fn delete(watched: &Watched, id: String) -> Result<Answer, String> {
    with_store(&root(), move |store| store.delete_layout(&id))
        .await
        .map_err(|e| e.to_string())?;
    publish(watched).await?;
    Ok(Answer::Done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_folders_fall_back_only_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let root = tsumugi_sys::fs::canonicalize(dir.path()).unwrap();
        assert_eq!(resolve(&root, Path::new("gone/sub"), true).unwrap(), root);
        assert!(resolve(&root, Path::new("../outside"), true).is_err());
        assert!(resolve(&root, &root, false).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.parent().unwrap(), root.join("escape")).unwrap();
            assert!(resolve(&root, Path::new("escape/missing"), true).is_err());
            assert!(resolve(&root, Path::new("escape/file"), false).is_err());
        }
    }
}
