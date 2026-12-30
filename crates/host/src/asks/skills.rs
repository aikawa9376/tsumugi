//! The asks that manage skills: what the work machine has, what a skill says,
//! the shipped ones put in or brought up to date, skills other people
//! published searched for and installed after the user confirmed what was
//! shown, and skills deleted. The files and the network are the agents
//! crate's to read; this only says where the places are.

use std::path::PathBuf;

use tsumugi_agents::skills::external::{self, Fetch, Resolve};
use tsumugi_agents::skills::inventory::{self, Change, Labeled, ProfileFolder, Sources};
use tsumugi_protocol::{Answer, Ask};

/// Where the places are and where a skill removed is kept.
pub(super) struct Context {
    pub sources: Sources,
    pub backups: PathBuf,
}

/// The profiles' skills folders, those that share one together.
pub(super) fn profile_folders(
    profiles: &[tsumugi_model::profile::AgentProfile],
    home: &std::path::Path,
) -> Vec<ProfileFolder> {
    let mut grouped: Vec<ProfileFolder> = Vec::new();
    for profile in profiles {
        let context = tsumugi_agents::AgentContext::new(profile, "");
        let Some(folder) = tsumugi_agents::skills::skills_folder(&context, home) else {
            continue;
        };
        let id = profile.id.to_string();
        match grouped.iter_mut().find(|g| g.folder == folder) {
            Some(group) => {
                if !group.profiles.contains(&id) {
                    group.profiles.push(id);
                }
            }
            None => grouped.push(ProfileFolder {
                profiles: vec![id],
                folder,
            }),
        }
    }
    grouped
}

/// The repositories and bots of the projects not archived, as places.
pub(super) fn project_sources(
    projects: &[tsumugi_model::project::Project],
    root: &std::path::Path,
) -> (Vec<Labeled>, Vec<Labeled>) {
    let (mut repositories, mut bots) = (Vec::new(), Vec::new());
    for project in projects.iter().filter(|p| !p.archived) {
        for member in project
            .repositories
            .iter()
            .filter(|m| m.environment.is_none())
        {
            repositories.push(Labeled {
                label: format!("{} ({})", member.alias, project.name),
                path: member.path.clone(),
            });
        }
        for bot in &project.bots {
            bots.push(Labeled {
                label: format!("{} ({})", bot.name, project.name),
                path: tsumugi_model::bot::home(root, &project.id, &bot.id),
            });
        }
    }
    (repositories, bots)
}

async fn context() -> Result<Context, String> {
    let home = tsumugi_model::paths::home();
    let projects = crate::delegation::app::with_store(&crate::delegation::app::root(), |store| {
        store.projects()
    })
    .await
    .map_err(|e| e.to_string())?;
    let (repositories, bots) = project_sources(&projects, &crate::projects::projects_root());
    Ok(Context {
        sources: Sources {
            profiles: profile_folders(&crate::settings::current().profiles, &home),
            home,
            repositories,
            bots,
        },
        backups: tsumugi_model::paths::state_dir().join("skill-backups"),
    })
}

/// Answer one of the skills asks; the files and the network are read on a
/// blocking thread.
pub(super) async fn answer(ask: Ask) -> Result<Answer, String> {
    let context = context().await?;
    super::blocking(move || handle(ask, &context, &crate::skills::curl::Curl)).await
}

/// Answer `ask` with the network `fetch` reads.
pub(super) fn handle(ask: Ask, context: &Context, fetch: &dyn Fetch) -> Result<Answer, String> {
    let shipped = tsumugi_agents::skills::shipped();
    let places = inventory::places(&context.sources);
    match ask {
        Ask::ListSkills => Ok(Answer::Skills(inventory::inventory(
            &context.sources,
            &shipped,
        ))),
        Ask::PreviewSkill { place, name } => {
            inventory::preview(&places, &place, &name).map(Answer::SkillPreview)
        }
        Ask::ChangeShippedSkills {
            skills,
            places: named,
            update,
            force,
        } => inventory::change_shipped(
            &places,
            &shipped,
            &Change {
                skills,
                places: named,
                update,
                force,
            },
            &context.backups,
        )
        .map(|outcomes| Answer::ShippedSkills { outcomes }),
        Ask::SearchSkills { query } => {
            external::search(fetch, &query).map(|results| Answer::SkillSearch { results })
        }
        Ask::CheckSkillUpdate { place, name } => {
            external::check_update(fetch, &places, &place, &name).map(|skill| {
                Answer::ExternalSkill {
                    skill: Box::new(skill),
                }
            })
        }
        Ask::ResolveExternalSkill {
            source,
            skill,
            reference,
            name,
            target,
        } => external::resolve(
            fetch,
            &places,
            &Resolve {
                source: &source,
                skill: skill.as_deref(),
                reference: reference.as_deref(),
                name: name.as_deref(),
                target: &target,
            },
        )
        .map(|skill| Answer::ExternalSkill {
            skill: Box::new(skill),
        }),
        Ask::InstallExternalSkill { token, confirmed } if token.update.is_some() => {
            external::update(fetch, &places, &token, confirmed, &context.backups)
                .map(Answer::SkillInstalled)
        }
        Ask::InstallExternalSkill { token, confirmed } => {
            external::install(fetch, &places, &token, confirmed).map(Answer::SkillInstalled)
        }
        Ask::DeleteSkill { place, name } => {
            inventory::delete(&places, &place, &name, &shipped, &context.backups)
                .map(Answer::SkillDeleted)
        }
        _ => Err("not a skills ask".into()),
    }
}

#[cfg(test)]
mod tests;
