//! `tsumugi project`: name projects and the repositories they are made of,
//! through the running work host that keeps them.

use std::path::{Path, PathBuf};

use serde_json::json;
use tsumugi_model::project::Project;

use crate::command::Output;
use crate::delegation::Error;
use crate::watch::Watched;

pub(crate) const USAGE: &str = "usage: tsumugi project <list | show <project> | create --name <name> [--description <text>] | edit <project> [--name <name>] [--description <text>] | add-repo <project> [--dir <path>] [--alias <alias>] | remove-repo <project> <alias> | archive <project> | unarchive <project>> [--json] [--instance <name>]";

#[derive(Debug, PartialEq, Eq)]
struct Asked {
    json: bool,
    what: What,
}

#[derive(Debug, PartialEq, Eq)]
enum What {
    List,
    Show(String),
    Create {
        name: String,
        description: Option<String>,
    },
    Edit {
        project: String,
        name: Option<String>,
        description: Option<String>,
    },
    AddRepo {
        project: String,
        dir: Option<PathBuf>,
        alias: Option<String>,
    },
    RemoveRepo {
        project: String,
        alias: String,
    },
    Archive(String, bool),
}

fn parse(args: &[String]) -> Option<Asked> {
    let (verb, mut rest) = args.split_first()?;
    let mut json = false;
    let (mut name, mut description, mut dir, mut alias) = (None, None, None, None);
    let mut words: Vec<String> = Vec::new();
    while let Some((word, after)) = rest.split_first() {
        rest = after;
        let mut value = || {
            let (value, after) = rest.split_first()?;
            rest = after;
            Some(value.clone())
        };
        match (verb.as_str(), word.as_str()) {
            (_, "--json") if !json => json = true,
            (_, "--instance") => {
                value().filter(|name| crate::paths::is_instance(name))?;
            }
            ("create" | "edit", "--name") if name.is_none() => name = Some(value()?),
            ("create" | "edit", "--description") if description.is_none() => {
                description = Some(value()?);
            }
            ("add-repo", "--dir") if dir.is_none() => dir = Some(PathBuf::from(value()?)),
            ("add-repo", "--alias") if alias.is_none() => alias = Some(value()?),
            (_, flag) if flag.starts_with("--") => return None,
            (_, word) => words.push(word.to_owned()),
        }
    }
    let what = match (verb.as_str(), words.as_slice()) {
        ("list", []) => What::List,
        ("show", [project]) => What::Show(project.clone()),
        ("create", []) => What::Create {
            name: name?,
            description,
        },
        ("edit", [project]) if name.is_some() || description.is_some() => What::Edit {
            project: project.clone(),
            name,
            description,
        },
        ("add-repo", [project]) => What::AddRepo {
            project: project.clone(),
            dir,
            alias,
        },
        ("remove-repo", [project, alias]) => What::RemoveRepo {
            project: project.clone(),
            alias: alias.clone(),
        },
        ("archive", [project]) => What::Archive(project.clone(), true),
        ("unarchive", [project]) => What::Archive(project.clone(), false),
        _ => return None,
    };
    Some(Asked { json, what })
}

/// `tsumugi project <args>`. Returns the process exit code.
pub fn cli(args: &[String]) -> i32 {
    if parse(args).is_none() {
        eprintln!("{USAGE}");
        return 2;
    }
    let mut ask = vec!["project".to_owned()];
    ask.extend(args.iter().cloned());
    crate::work_host::run_command(ask, None)
}

/// `tsumugi project <args>` as the work host runs it for a command run in
/// `cwd`.
pub(crate) async fn run(watched: &Watched, args: &[String], cwd: &Path) -> Output {
    let Some(asked) = parse(args) else {
        return Output {
            wrote: Err(USAGE.into()),
            code: 2,
            effects_possible: false,
        };
    };
    let effects_possible = !matches!(asked.what, What::List | What::Show(_));
    let json = asked.json;
    match carry_out(watched, asked.what, cwd).await {
        Ok(shown) => Output {
            wrote: Ok(render(&shown, json)),
            code: 0,
            effects_possible,
        },
        Err(error) if json => Output {
            wrote: Ok(
                json!({"ok": false, "error": {"code": error.code, "message": error.message}})
                    .to_string(),
            ),
            code: 1,
            effects_possible,
        },
        Err(error) => Output {
            wrote: Err(error.message),
            code: 1,
            effects_possible,
        },
    }
}

enum Shown {
    All(Vec<Project>),
    One(Project),
}

async fn carry_out(watched: &Watched, what: What, cwd: &Path) -> Result<Shown, Error> {
    use crate::delegation::app::{root, with_store};
    use crate::projects;
    Ok(match what {
        What::List => Shown::All(with_store(&root(), |store| store.projects()).await?),
        What::Show(selector) => {
            Shown::One(with_store(&root(), move |store| store.project_named(&selector)).await?)
        }
        What::Create { name, description } => Shown::One(
            projects::create(
                watched,
                tsumugi_model::SessionId::new().to_string(),
                name,
                description.unwrap_or_default(),
            )
            .await?,
        ),
        What::Edit {
            project,
            name,
            description,
        } => Shown::One(
            projects::change(watched, project, move |store, id| {
                store.describe_project(id, name.as_deref(), description.as_deref())
            })
            .await?,
        ),
        What::AddRepo {
            project,
            dir,
            alias,
        } => {
            let dir = cwd.join(dir.unwrap_or_default());
            Shown::One(projects::add_repository(watched, project, &dir, alias, None).await?)
        }
        What::RemoveRepo { project, alias } => Shown::One(
            projects::change(watched, project, move |store, id| {
                store.remove_project_repository(id, &alias)
            })
            .await?,
        ),
        What::Archive(project, archived) => Shown::One(
            projects::change(watched, project, move |store, id| {
                store.archive_project(id, archived)
            })
            .await?,
        ),
    })
}

fn render(shown: &Shown, json: bool) -> String {
    use crate::projects::view;
    if json {
        let result = match shown {
            Shown::All(all) => json!({"projects": all.iter().map(view).collect::<Vec<_>>()}),
            Shown::One(project) => json!({"project": view(project)}),
        };
        return json!({"ok": true, "result": result}).to_string();
    }
    match shown {
        Shown::All(all) if all.is_empty() => "No projects".into(),
        Shown::All(all) => all.iter().map(line).collect::<Vec<_>>().join("\n"),
        Shown::One(project) => detail(project),
    }
}

fn line(project: &Project) -> String {
    let aliases: Vec<&str> = project
        .repositories
        .iter()
        .map(|m| m.alias.as_str())
        .collect();
    format!(
        "{}  {}{}  [{}]",
        &project.id[..project.id.len().min(8)],
        project.name,
        if project.archived { " (archived)" } else { "" },
        aliases.join(", ")
    )
}

fn detail(project: &Project) -> String {
    let mut text = format!("{}\nid: {}", project.name, project.id);
    if project.archived {
        text.push_str("\narchived");
    }
    if !project.description.is_empty() {
        text.push_str(&format!("\n\n{}", project.description));
    }
    for member in &project.repositories {
        text.push_str(&format!("\n{}  {}", member.alias, member.path.display()));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(words: &[&str]) -> Option<What> {
        let args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        parse(&args).map(|asked| asked.what)
    }

    #[test]
    fn each_verb_takes_what_it_names_and_nothing_more() {
        assert_eq!(asked(&["list"]), Some(What::List));
        assert_eq!(asked(&["list", "x"]), None);
        assert_eq!(asked(&["show", "ec"]), Some(What::Show("ec".into())));
        assert_eq!(asked(&["show"]), None);
        assert_eq!(
            asked(&["create", "--name", "EC Platform"]),
            Some(What::Create {
                name: "EC Platform".into(),
                description: None
            })
        );
        assert_eq!(asked(&["create"]), None);
        assert_eq!(asked(&["edit", "ec"]), None);
        assert_eq!(
            asked(&["add-repo", "ec", "--dir", "../api", "--alias", "backend"]),
            Some(What::AddRepo {
                project: "ec".into(),
                dir: Some("../api".into()),
                alias: Some("backend".into())
            })
        );
        assert_eq!(
            asked(&["remove-repo", "ec", "api"]),
            Some(What::RemoveRepo {
                project: "ec".into(),
                alias: "api".into()
            })
        );
        assert_eq!(asked(&["remove-repo", "ec"]), None);
        assert_eq!(
            asked(&["archive", "ec"]),
            Some(What::Archive("ec".into(), true))
        );
        assert_eq!(
            asked(&["unarchive", "ec"]),
            Some(What::Archive("ec".into(), false))
        );
        assert_eq!(asked(&["create", "--name", "x", "--alias", "y"]), None);
        assert_eq!(asked(&["frobnicate"]), None);
    }

    #[test]
    fn a_project_is_shown_with_its_repositories() {
        let project = Project {
            triggers: Vec::new(),
            id: "0123456789abcdef".into(),
            name: "EC".into(),
            description: "Shop".into(),
            repositories: vec![tsumugi_model::project::Member {
                alias: "api".into(),
                path: "/src/api".into(),
                environment: None,
            }],
            archived: false,
            folder: Default::default(),
            bots: Vec::new(),
        };
        assert_eq!(line(&project), "01234567  EC  [api]");
        assert_eq!(
            detail(&project),
            "EC\nid: 0123456789abcdef\n\nShop\napi  /src/api"
        );
        let shown: serde_json::Value =
            serde_json::from_str(&render(&Shown::One(project), true)).unwrap();
        assert_eq!(
            shown["result"]["project"]["repositories"][0]["alias"],
            "api"
        );
    }
}
