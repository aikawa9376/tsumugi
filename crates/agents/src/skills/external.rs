//! Skills other people publish: searched on skills.sh, read from a GitHub
//! repository over HTTPS, shown as a proposal that writes nothing, and
//! installed only for a proposal the user confirmed. What the network says
//! comes through a [`Fetch`] the caller gives, so nothing here needs one.

use std::io::Write as _;
use std::path::Path;

use sha2::{Digest, Sha256};
use tsumugi_model::skills::{
    Conflict, ConflictKind, ExternalSkill, PlaceKind, ProposalToken, ProposedFile, SkillCandidate,
    SkillInstalled, SkillPlace, SkillProposal, SkillSearchResult,
};

use super::FILE;
use super::inventory::{PROVENANCE, describe, folder_name};

/// The most files a skill may have, the most a file, a skill and its
/// `SKILL.md` may weigh, and the most of a repository's listing.
pub const MAX_FILES: usize = 200;
pub const MAX_FILE: u64 = 1024 * 1024;
pub const MAX_TOTAL: u64 = 5 * 1024 * 1024;
pub const MAX_SKILL_MD: u64 = 256 * 1024;
const MAX_LISTING: usize = 8 * 1024 * 1024;
/// The most skills a repository is listed to choose from.
const MAX_CANDIDATES: usize = 100;

/// One request for a page of the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Get {
    /// Always `https`, to a host this module names.
    pub url: String,
    /// What the `Accept` header says.
    pub accept: &'static str,
    /// The most bytes of the body; a longer one fails.
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    #[error("not found")]
    NotFound,
    #[error("the answer is larger than allowed")]
    TooLarge,
    #[error("{0}")]
    Failed(String),
}

/// How the network is read. Blocking.
pub trait Fetch {
    fn get(&self, request: &Get) -> Result<Vec<u8>, FetchError>;
}

fn explain(error: FetchError, what: &str) -> String {
    match error {
        FetchError::NotFound => format!("{what} was not found"),
        FetchError::TooLarge => format!("{what} is larger than tsumugi reads"),
        FetchError::Failed(text) => format!("Cannot read {what}: {text}"),
    }
}

const JSON: &str = "application/json";

fn encode(text: &str, keep_slash: bool) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char);
            }
            b'/' if keep_slash => out.push('/'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// --- search ---

/// Whether `text` is `owner/repo`.
fn is_slug(text: &str) -> bool {
    matches!(text.split_once('/'), Some((owner, repo))
        if valid_part(owner) && valid_part(repo) && !repo.contains('/'))
}

fn valid_part(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 100
        && !text.starts_with('.')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The skills skills.sh finds for `query`.
pub fn search(fetch: &dyn Fetch, query: &str) -> Result<Vec<SkillSearchResult>, String> {
    let query = query.trim();
    if query.is_empty() || query.len() > 100 || query.chars().any(char::is_control) {
        return Err("Search for 1 to 100 characters on one line".into());
    }
    let body = fetch
        .get(&Get {
            url: format!(
                "https://skills.sh/api/search?q={}&limit=20",
                encode(query, false)
            ),
            accept: JSON,
            limit: 1 << 20,
        })
        .map_err(|e| explain(e, "the skills.sh search"))?;
    let value: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| "skills.sh answered something that is not a list of skills".to_string())?;
    let list = value["skills"]
        .as_array()
        .ok_or("skills.sh answered something that is not a list of skills")?;
    Ok(list
        .iter()
        .filter_map(|item| {
            let name = item["name"].as_str().filter(|n| !n.is_empty())?;
            let source = item["source"].as_str().unwrap_or_default();
            Some(SkillSearchResult {
                name: name.to_string(),
                source: source.to_string(),
                installs: item["installs"].as_u64(),
                fetchable: is_slug(source),
            })
        })
        .collect())
}

// --- naming a skill ---

/// What a typed source names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub owner: String,
    pub repo: String,
    /// A branch or a tag, when the text had one.
    pub reference: Option<String>,
    /// A folder, or a skill's name, in the repository; empty for none.
    pub path: String,
}

impl Source {
    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }
}

fn clean_path(text: &str) -> Result<String, String> {
    let mut parts = Vec::new();
    for part in text.split('/').filter(|p| !p.is_empty()) {
        if matches!(part, "." | "..") || part.contains('\\') || part.chars().any(char::is_control) {
            return Err(format!("`{text}` is not a path in a repository"));
        }
        parts.push(part);
    }
    Ok(parts.join("/"))
}

fn valid_reference(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 200
        && !text.starts_with(['/', '-'])
        && !text.ends_with('/')
        && !text.contains("..")
        && !text.contains("//")
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

/// The repository, branch and folder `text` names: `owner/repo`,
/// `owner/repo/folder`, `owner/repo@skill`, an address of github.com or of
/// a skill's page on skills.sh.
pub fn parse_source(text: &str) -> Result<Source, String> {
    let wrong = || {
        format!(
            "`{}` is not a GitHub repository: write owner/repo, owner/repo/folder, or its address",
            text.trim()
        )
    };
    let mut rest = text.trim();
    rest = rest.split(['?', '#']).next().unwrap_or_default();
    rest = rest.strip_prefix("github:").unwrap_or(rest);
    let mut web = false;
    for prefix in [
        "https://github.com/",
        "https://www.github.com/",
        "https://skills.sh/",
        "github.com/",
        "skills.sh/",
    ] {
        if let Some(after) = rest.strip_prefix(prefix) {
            rest = after;
            web = true;
            break;
        }
    }
    if rest.contains("://") || rest.starts_with('/') {
        return Err("Only GitHub repositories can be fetched".into());
    }
    let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
    let [owner, repo, more @ ..] = parts.as_slice() else {
        return Err(wrong());
    };
    let (repo, at) = match repo.split_once('@') {
        Some((repo, skill)) => (repo, Some(skill)),
        None => (*repo, None),
    };
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    if !valid_part(owner) || !valid_part(repo) {
        return Err(wrong());
    }
    let (reference, mut path) = match more {
        [kind @ ("tree" | "blob"), branch, folder @ ..] if web => {
            let mut folder: Vec<&str> = folder.to_vec();
            if *kind == "blob" && folder.last() == Some(&FILE) {
                folder.pop();
            }
            (Some((*branch).to_string()), clean_path(&folder.join("/"))?)
        }
        _ => (None, clean_path(&more.join("/"))?),
    };
    if let Some(skill) = at {
        path = clean_path(skill)?;
    }
    if let Some(reference) = &reference
        && !valid_reference(reference)
    {
        return Err(wrong());
    }
    Ok(Source {
        owner: (*owner).to_string(),
        repo: repo.to_string(),
        reference,
        path,
    })
}

/// The name a skill folder of the repository is called.
fn label<'a>(folder: &'a str, repo: &'a str) -> &'a str {
    if folder.is_empty() {
        repo
    } else {
        folder.rsplit('/').next().unwrap_or(folder)
    }
}

enum Selection {
    One(String),
    Many(Vec<String>),
    /// No folder is called that; a skill's name may still be.
    Unnamed(String),
}

/// Which of `folders`, those with a `SKILL.md`, a typed folder and skill name
/// choose.
fn select(
    folders: &[String],
    repo: &str,
    scope: &str,
    skill: Option<&str>,
) -> Result<Selection, String> {
    let by_name = |name: &str, within: &[&String]| -> Result<Selection, String> {
        if let Some(exact) = within.iter().find(|f| f.as_str() == name) {
            return Ok(Selection::One((*exact).clone()));
        }
        let named: Vec<String> = within
            .iter()
            .filter(|f| label(f, repo) == name)
            .map(|f| (*f).clone())
            .collect();
        match named.len() {
            0 => Ok(Selection::Unnamed(name.to_string())),
            1 => Ok(Selection::One(named.into_iter().next().unwrap_or_default())),
            _ => Ok(Selection::Many(named)),
        }
    };
    let all: Vec<&String> = folders.iter().collect();
    let below = |scope: &str| -> Vec<&String> {
        folders
            .iter()
            .filter(|f| {
                scope.is_empty()
                    || f.as_str() == scope
                    || f.strip_prefix(scope).is_some_and(|r| r.starts_with('/'))
            })
            .collect()
    };
    let scoped = below(scope);
    if let Some(skill) = skill {
        return by_name(skill, &scoped);
    }
    if scope.is_empty() {
        return Ok(match all.as_slice() {
            [one] => Selection::One((*one).clone()),
            _ => Selection::Many(folders.to_vec()),
        });
    }
    if let Some(exact) = scoped.iter().find(|f| f.as_str() == scope) {
        return Ok(Selection::One((*exact).clone()));
    }
    match scoped.as_slice() {
        [] => by_name(scope.rsplit('/').next().unwrap_or(scope), &all),
        [one] => Ok(Selection::One((*one).clone())),
        many => Ok(Selection::Many(many.iter().map(|f| (*f).clone()).collect())),
    }
}

// --- reading a repository ---

struct Entry {
    path: String,
    mode: String,
    kind: String,
    size: u64,
}

fn commit_of(
    fetch: &dyn Fetch,
    source: &Source,
    reference: Option<&str>,
) -> Result<String, String> {
    let body = fetch
        .get(&Get {
            url: format!(
                "https://api.github.com/repos/{}/{}/commits/{}",
                source.owner,
                source.repo,
                encode(reference.unwrap_or("HEAD"), true)
            ),
            accept: "application/vnd.github.sha",
            limit: 1024,
        })
        .map_err(|e| explain(e, &format!("{} on GitHub", source.slug())))?;
    let text = String::from_utf8_lossy(&body).trim().to_string();
    if is_commit(&text) {
        Ok(text)
    } else {
        Err("GitHub did not name a commit".into())
    }
}

fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn tree(fetch: &dyn Fetch, source: &Source, commit: &str) -> Result<Vec<Entry>, String> {
    let body = fetch
        .get(&Get {
            url: format!(
                "https://api.github.com/repos/{}/{}/git/trees/{commit}?recursive=1",
                source.owner, source.repo
            ),
            accept: JSON,
            limit: MAX_LISTING,
        })
        .map_err(|e| explain(e, "the repository's files"))?;
    let value: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| "GitHub answered something that is not a list of files".to_string())?;
    if value["truncated"].as_bool() == Some(true) {
        return Err("The repository has too many files to list".into());
    }
    let list = value["tree"]
        .as_array()
        .ok_or("GitHub answered something that is not a list of files")?;
    Ok(list
        .iter()
        .filter_map(|item| {
            Some(Entry {
                path: item["path"].as_str()?.to_string(),
                mode: item["mode"].as_str()?.to_string(),
                kind: item["type"].as_str()?.to_string(),
                size: item["size"].as_u64().unwrap_or(0),
            })
        })
        .collect())
}

/// The folders of `entries` that hold a `SKILL.md`, in order.
fn skill_folders(entries: &[Entry]) -> Vec<String> {
    let mut folders: Vec<String> = entries
        .iter()
        .filter(|e| e.kind == "blob" && matches!(e.mode.as_str(), "100644" | "100755"))
        .filter_map(|e| {
            if e.path == FILE {
                Some(String::new())
            } else {
                e.path.strip_suffix(&format!("/{FILE}")).map(str::to_string)
            }
        })
        .collect();
    folders.sort();
    folders.dedup();
    folders
}

struct File {
    path: String,
    bytes: Vec<u8>,
    executable: bool,
}

struct Fetched {
    files: Vec<File>,
    left_out: Vec<String>,
}

fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|part| {
            !part.is_empty()
                && !matches!(part, "." | "..")
                && !part.eq_ignore_ascii_case(".git")
                && !part.contains('\\')
                && !part.contains(':')
                && !part.chars().any(char::is_control)
        })
}

fn fetch_skill(
    fetch: &dyn Fetch,
    source: &Source,
    commit: &str,
    entries: &[Entry],
    folder: &str,
) -> Result<Fetched, String> {
    let prefix = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };
    let (mut chosen, mut left_out) = (Vec::new(), Vec::new());
    for entry in entries {
        let Some(relative) = entry.path.strip_prefix(&prefix) else {
            continue;
        };
        match (entry.kind.as_str(), entry.mode.as_str()) {
            ("tree", _) => continue,
            ("blob", "100644" | "100755") => {}
            _ => {
                left_out.push(relative.to_string());
                continue;
            }
        }
        if !safe_relative(relative) {
            return Err(format!("`{relative}` would leave the skill's folder"));
        }
        if relative == PROVENANCE {
            return Err(format!("`{PROVENANCE}` is reserved for tsumugi"));
        }
        if entry.size > MAX_FILE {
            return Err(format!(
                "`{relative}` is larger than a file of a skill may be"
            ));
        }
        chosen.push((relative.to_string(), entry));
    }
    if chosen.len() > MAX_FILES {
        return Err(format!("The skill has more than {MAX_FILES} files"));
    }
    if chosen.iter().map(|(_, e)| e.size).sum::<u64>() > MAX_TOTAL {
        return Err("The skill is larger than a skill may be".into());
    }
    let skill_md = chosen
        .iter()
        .find(|(p, _)| p == FILE)
        .ok_or("The folder has no SKILL.md")?;
    if skill_md.1.size > MAX_SKILL_MD {
        return Err("SKILL.md is larger than tsumugi shows".into());
    }
    chosen.sort_by(|a, b| a.0.cmp(&b.0));
    let mut files = Vec::new();
    for (relative, entry) in chosen {
        let bytes = fetch
            .get(&Get {
                url: format!(
                    "https://raw.githubusercontent.com/{}/{}/{commit}/{}",
                    source.owner,
                    source.repo,
                    encode(&entry.path, true)
                ),
                accept: "*/*",
                limit: MAX_FILE as usize,
            })
            .map_err(|e| explain(e, &format!("`{relative}`")))?;
        if bytes.len() as u64 != entry.size {
            return Err(format!("`{relative}` is not what the repository lists"));
        }
        files.push(File {
            path: relative,
            executable: entry.mode == "100755",
            bytes,
        });
    }
    Ok(Fetched { files, left_out })
}

fn digest_of(source: &str, commit: &str, path: &str, name: &str, files: &[File]) -> String {
    let mut text = format!("tsumugi-skill-v1\n{source}\n{commit}\n{path}\n{name}\n");
    for file in files {
        text.push_str(&format!(
            "{}\t{}\t{}\n",
            if file.executable { "755" } else { "644" },
            sha256_hex(&file.bytes),
            file.path
        ));
    }
    sha256_hex(text.as_bytes())
}

/// The file a skill keeps of where it came from.
fn provenance_text(token: &ProposalToken) -> String {
    let mut text = serde_json::to_string_pretty(&serde_json::json!({
        "source": token.source,
        "commit": token.commit,
        "path": token.path,
        "digest": token.digest,
    }))
    .unwrap_or_default();
    text.push('\n');
    text
}

/// A name fit to be the folder of a skill tsumugi makes.
fn install_name(name: &str) -> Result<&str, String> {
    folder_name(name)?;
    let ok = name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(name)
    } else {
        Err(format!(
            "`{name}` is not fit to name a skill folder: use letters, digits, `.`, `_` and `-`"
        ))
    }
}

fn recorded_by_another(place: &SkillPlace, name: &str) -> bool {
    place.kind == PlaceKind::Common
        && place.folder.parent().is_some_and(|dir| {
            super::inventory::lock(&dir.join(".skill-lock.json"))
                .iter()
                .any(|(n, _)| n == name)
        })
}

/// What stands in the way of a skill named `name` going into `place`.
fn conflicts(place: &SkillPlace, name: &str, skill_md: Option<&[u8]>) -> Vec<Conflict> {
    let mut found = Vec::new();
    let mut add = |kind, blocking, message: String| {
        found.push(Conflict {
            kind,
            blocking,
            message,
        });
    };
    if std::fs::symlink_metadata(&place.folder).is_ok_and(|m| m.file_type().is_symlink()) {
        add(
            ConflictKind::PlaceIsLink,
            false,
            "The skills folder is a link; the skill is written where it points".into(),
        );
    }
    match std::fs::symlink_metadata(place.folder.join(name)) {
        Ok(meta) if meta.file_type().is_symlink() => add(
            ConflictKind::SymlinkAtTarget,
            true,
            format!("`{name}` is a link there; a link is never written through"),
        ),
        Ok(_) => {
            let same = skill_md.is_some_and(|new| {
                std::fs::read(place.folder.join(name).join(FILE)).is_ok_and(|old| old == new)
            });
            add(
                ConflictKind::TargetExists,
                true,
                if same {
                    format!("`{name}` is already installed with this SKILL.md")
                } else {
                    format!("`{name}` is already there; install under another name")
                },
            );
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => add(
            ConflictKind::TargetExists,
            true,
            format!("Cannot look at `{name}`: {e}"),
        ),
    }
    if recorded_by_another(place, name) {
        add(
            ConflictKind::ManagedElsewhere,
            false,
            format!("The skills CLI's record names `{name}`"),
        );
    }
    found
}

fn place_of<'a>(places: &'a [SkillPlace], id: &str) -> Result<&'a SkillPlace, String> {
    places
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("`{id}` is not a place skills are kept in"))
}

/// The most skills whose `SKILL.md` is read to find one by the name it gives
/// itself, which skills.sh lists and a folder may not carry.
const MAX_NAMED: usize = 40;

fn named_in_front_matter(
    fetch: &dyn Fetch,
    source: &Source,
    commit: &str,
    entries: &[Entry],
    folders: &[String],
    name: &str,
) -> Result<Selection, String> {
    if folders.len() > MAX_NAMED {
        return Ok(Selection::Unnamed(name.to_string()));
    }
    let mut found = Vec::new();
    for folder in folders {
        let path = if folder.is_empty() {
            FILE.to_string()
        } else {
            format!("{folder}/{FILE}")
        };
        if entries
            .iter()
            .find(|e| e.path == path)
            .is_none_or(|e| e.size > MAX_SKILL_MD)
        {
            continue;
        }
        let Ok(bytes) = fetch.get(&Get {
            url: format!(
                "https://raw.githubusercontent.com/{}/{}/{commit}/{}",
                source.owner,
                source.repo,
                encode(&path, true)
            ),
            accept: "*/*",
            limit: MAX_SKILL_MD as usize,
        }) else {
            continue;
        };
        if super::front_matter(&String::from_utf8_lossy(&bytes), "name") == Some(name) {
            found.push(folder.clone());
        }
    }
    Ok(match found.len() {
        0 => Selection::Unnamed(name.to_string()),
        1 => Selection::One(found.remove(0)),
        _ => Selection::Many(found),
    })
}

/// What is asked of the repository.
#[derive(Debug, Clone, Copy)]
pub struct Resolve<'a> {
    pub source: &'a str,
    /// A skill's name or folder, among several.
    pub skill: Option<&'a str>,
    /// A branch or a tag, over one in the address.
    pub reference: Option<&'a str>,
    /// The folder name at the target, in place of the skill's own.
    pub name: Option<&'a str>,
    /// [`SkillPlace::id`] the skill would go to.
    pub target: &'a str,
}

/// Read the repository `ask` names and say what installing the skill it
/// names would do, or which skills to choose from. Writes nothing.
pub fn resolve(
    fetch: &dyn Fetch,
    places: &[SkillPlace],
    ask: &Resolve<'_>,
) -> Result<ExternalSkill, String> {
    let source = parse_source(ask.source)?;
    let place = place_of(places, ask.target)?;
    let reference = ask
        .reference
        .map(str::to_string)
        .or(source.reference.clone());
    if let Some(reference) = &reference
        && !valid_reference(reference)
    {
        return Err(format!("`{reference}` is not a branch or a tag"));
    }
    let skill = ask.skill.map(str::trim).filter(|s| !s.is_empty());
    if let Some(skill) = skill {
        clean_path(skill)?;
    }
    let commit = commit_of(fetch, &source, reference.as_deref())?;
    let entries = tree(fetch, &source, &commit)?;
    let folders = skill_folders(&entries);
    if folders.is_empty() {
        return Err(format!("{} has no skill: no SKILL.md", source.slug()));
    }
    let mut selection = select(&folders, &source.repo, &source.path, skill)?;
    if let Selection::Unnamed(name) = &selection {
        selection = named_in_front_matter(fetch, &source, &commit, &entries, &folders, name)?;
    }
    let folder = match selection {
        Selection::One(folder) => folder,
        Selection::Unnamed(name) => return Err(format!("No skill `{name}` in the repository")),
        Selection::Many(many) => {
            return Ok(ExternalSkill::Choose {
                source: source.slug(),
                commit,
                candidates: many
                    .iter()
                    .take(MAX_CANDIDATES)
                    .map(|path| SkillCandidate {
                        path: path.clone(),
                        name: label(path, &source.repo).to_string(),
                    })
                    .collect(),
            });
        }
    };
    let name = match ask.name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => install_name(name)?.to_string(),
        None => install_name(label(&folder, &source.repo))
            .map_err(|_| {
                "Give the skill a folder name of letters, digits, `.`, `_` and `-`".to_string()
            })?
            .to_string(),
    };
    let fetched = fetch_skill(fetch, &source, &commit, &entries, &folder)?;
    let token = ProposalToken {
        update: None,
        source: source.slug(),
        digest: digest_of(&source.slug(), &commit, &folder, &name, &fetched.files),
        commit,
        path: folder,
        name,
        target: place.id.clone(),
    };
    proposed(place, token, reference, &fetched)
}

fn proposed(
    place: &SkillPlace,
    token: ProposalToken,
    reference: Option<String>,
    fetched: &Fetched,
) -> Result<ExternalSkill, String> {
    let skill_md = fetched
        .files
        .iter()
        .find(|f| f.path == FILE)
        .ok_or("The folder has no SKILL.md")?;
    let text = String::from_utf8(skill_md.bytes.clone())
        .map_err(|_| "SKILL.md is not text".to_string())?;
    let mut found = conflicts(place, &token.name, Some(&skill_md.bytes));
    let current = token
        .update
        .as_ref()
        .is_some_and(|u| u.previous == token.commit);
    if token.update.is_some() {
        found.retain(|c| c.kind != ConflictKind::TargetExists);
    }
    for path in &fetched.left_out {
        found.push(Conflict {
            kind: ConflictKind::LeftOut,
            blocking: false,
            message: format!("`{path}` is a link or a submodule and is not installed"),
        });
    }
    let mut files: Vec<ProposedFile> = fetched
        .files
        .iter()
        .map(|f| ProposedFile {
            path: f.path.clone(),
            bytes: f.bytes.len() as u64,
            executable: f.executable,
            generated: false,
        })
        .collect();
    let note = provenance_text(&token);
    files.push(ProposedFile {
        path: PROVENANCE.to_string(),
        bytes: note.len() as u64,
        executable: false,
        generated: true,
    });
    Ok(ExternalSkill::Proposal {
        proposal: Box::new(SkillProposal {
            description: describe(&text),
            folder: place.folder.join(&token.name),
            skill_md: text,
            total_bytes: files.iter().map(|f| f.bytes).sum(),
            installable: !current && !found.iter().any(|c| c.blocking),
            conflicts: found,
            files,
            reference,
            token,
        }),
    })
}

/// Install the skill `token` names, after the user confirmed what the
/// proposal showed: the commit is read again, and nothing is written unless
/// it gives what was shown and the target is as it was seen. Nothing is
/// replaced.
pub fn install(
    fetch: &dyn Fetch,
    places: &[SkillPlace],
    token: &ProposalToken,
    confirmed: bool,
) -> Result<SkillInstalled, String> {
    if !confirmed {
        return Err("Nothing is installed until you confirm what was shown".into());
    }
    let source = parse_source(&token.source)?;
    if source.slug() != token.source
        || source.reference.is_some()
        || !source.path.is_empty()
        || !is_commit(&token.commit)
        || clean_path(&token.path)? != token.path
        || token.digest.len() != 64
    {
        return Err("The proposal is not one tsumugi made".into());
    }
    let name = install_name(&token.name)?;
    let place = place_of(places, &token.target)?;
    let entries = tree(fetch, &source, &token.commit)?;
    if !skill_folders(&entries).contains(&token.path) {
        return Err("The repository has no skill there any more".into());
    }
    let fetched = fetch_skill(fetch, &source, &token.commit, &entries, &token.path)?;
    if digest_of(
        &token.source,
        &token.commit,
        &token.path,
        name,
        &fetched.files,
    ) != token.digest
    {
        return Err("The repository does not give what was shown; ask for the skill again".into());
    }
    let skill_md = fetched.files.iter().find(|f| f.path == FILE);
    if let Some(blocking) = conflicts(place, name, skill_md.map(|f| f.bytes.as_slice()))
        .into_iter()
        .find(|c| c.blocking)
    {
        return Err(blocking.message);
    }
    write(
        place,
        name,
        &fetched.files,
        provenance_text(token).as_bytes(),
        None,
    )
}

static STAGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn write(
    place: &SkillPlace,
    name: &str,
    files: &[File],
    note: &[u8],
    replacement: Option<(&ProposalToken, &Path)>,
) -> Result<SkillInstalled, String> {
    let failed = |e: std::io::Error| format!("Cannot write the skill: {e}");
    std::fs::create_dir_all(&place.folder).map_err(failed)?;
    let staging = place.folder.join(format!(
        ".tsumugi-installing-{}-{}",
        std::process::id(),
        STAGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir(&staging).map_err(failed)?;
    let target = place.folder.join(name);
    let mut backup = None;
    let done = (|| {
        for file in files {
            put(&staging, &file.path, &file.bytes, file.executable)?;
        }
        put(&staging, PROVENANCE, note, false)?;
        if let Some((token, backups)) = replacement {
            backup = Some(updates::replace(&staging, &target, token, backups)?);
            return Ok(());
        }
        // The target was free when it was looked at; it must still be.
        match std::fs::symlink_metadata(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => {
                return Err(std::io::Error::other(format!(
                    "`{name}` appeared meanwhile"
                )));
            }
        }
        std::fs::rename(&staging, &target)
    })();
    if let Err(error) = done {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(failed(error));
    }
    Ok(SkillInstalled {
        backup,
        folder: target,
        files: files.len() as u32 + 1,
        bytes: files.iter().map(|f| f.bytes.len() as u64).sum::<u64>() + note.len() as u64,
    })
}

/// Make the file `relative` in `root`, which is ours alone, and fail rather
/// than write through anything that is there.
fn put(root: &Path, relative: &str, bytes: &[u8], executable: bool) -> std::io::Result<()> {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if executable { 0o755 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = executable;
    options.open(path)?.write_all(bytes)
}

mod updates;
pub use updates::{check_update, update};

#[cfg(test)]
mod tests;
