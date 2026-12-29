//! The `+` of what is written, the attachments of a form drawn beside it,
//! and the field that takes a link: they only draw and pass on what is
//! done; the view state holds what is attached to a form, the prompt's own
//! Neovim what is attached to the prompt.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use dioxus::prelude::*;
use tsumugi_core::actions::Action;
use tsumugi_core::attach::{Chosen, Input, is_address, is_picture, typed_link};
use tsumugi_core::msg::Msg;
use tsumugi_core::overlay::context_menu::{Reach, Target};
use tsumugi_core::viewers::media_type;
use tsumugi_model::{EnvironmentId, Key};
use tsumugi_protocol::{Answer, Ask};

use crate::bridge::AppCtx;
use crate::components::{Button, Dialog, IconButton};
use crate::content::Tab;
use crate::icons::{Icon, IconView};

/// Open the `+` menu of `input` under its button, or where the window's
/// middle is when no button is drawn.
pub(crate) fn open_menu(app: AppCtx, input: Input) {
    spawn(async move {
        let mut query = document::eval(&format!(
            "const e=document.getElementById('{}');const r=e?.getBoundingClientRect();dioxus.send(r ? [r.x,r.y,r.width,r.height] : [innerWidth/2,innerHeight/2,0,0]);",
            input.button()
        ));
        let Ok([x, y, _, height]) = query.recv::<[f64; 4]>().await else {
            return;
        };
        app.dispatch(Msg::MenuOpen {
            x,
            y: y + height + 4.0,
            target: Target::Attach(input),
            reach: Reach::Here,
        });
    });
}

/// Whether `key`, typed in a form's field, opens its `+` menu.
pub(crate) fn opens_menu(app: AppCtx, key: &Key) -> bool {
    let keymap = &app.chrome.peek().keymap;
    tsumugi_core::overlay::action_over(keymap, tsumugi_core::overlay::Holder::NewTask, key)
        == Some(Action::AttachMenu)
}

/// The machine `input` is written for: a form's, else the prompt shown's.
fn environment_of(app: AppCtx, input: Input) -> EnvironmentId {
    let overlays = app.overlays.peek();
    match input {
        Input::NewTask => overlays.new_task.as_ref().map(|t| t.environment.clone()),
        Input::LocalIssue | Input::IssueEdit => overlays
            .local_issues
            .as_ref()
            .map(|l| l.place.environment.clone()),
        Input::Prompt => None,
    }
    .unwrap_or_else(|| app.active_environment())
}

/// Attach what the work host kept, as `answer` says, to `input`: for the
/// prompt, to what is written for `tab`, which was shown as it was asked.
fn attach_kept(app: AppCtx, input: Input, tab: &Option<Tab>, answer: Answer) {
    match answer {
        Answer::Kept { path } if input == Input::Prompt => app.dispatch(Msg::PromptAttach {
            tab: tab.clone(),
            paths: vec![path],
        }),
        Answer::Kept { path } => app.dispatch(Msg::Attach {
            into: input,
            paths: vec![path],
        }),
        Answer::Failed { text } | Answer::Unconfirmed { text } => app.notice(text),
        answer => app.notice(format!("the work host answered {answer:?}")),
    }
}

/// The ask that keeps the image of `mime`, its bytes in base64, for `input`.
pub(crate) fn keep_ask(input: Input, mime: String, data: String) -> Ask {
    match input {
        Input::Prompt => Ask::KeepImage { mime, data },
        Input::NewTask | Input::LocalIssue | Input::IssueEdit => Ask::KeepAttachment { mime, data },
    }
}

/// Keep the image of `mime`, its bytes in base64, for `input` on its
/// machine and attach the copy: for the prompt among its pasted images, for
/// a form where attachments stay.
pub(crate) fn keep(app: AppCtx, input: Input, mime: String, data: String) {
    let tab = app.active();
    let kept = app.ask_in(&environment_of(app, input), keep_ask(input, mime, data));
    spawn(async move { attach_kept(app, input, &tab, kept.await) });
}

/// Keep a copy of each of the image files at `paths` for the form `input`,
/// attached in this order.
pub(crate) fn keep_files(app: AppCtx, input: Input, paths: Vec<PathBuf>) {
    let (tab, environment) = (app.active(), environment_of(app, input));
    let asked: Vec<_> = paths
        .into_iter()
        .map(|path| app.ask_in(&environment, Ask::KeepAttachmentFile { path }))
        .collect();
    spawn(async move {
        for kept in asked {
            attach_kept(app, input, &tab, kept.await);
        }
    });
}

/// Open the operating system's file chooser for `input`, which takes several
/// files, and attach what is chosen as files dropped are. The chooser runs
/// apart from the window's thread, which goes on meanwhile.
pub(crate) fn browse(app: AppCtx, input: Input) {
    let tab = app.active();
    spawn(async move {
        let Some(chosen) = rfd::AsyncFileDialog::new()
            .set_title("Attach files")
            .pick_files()
            .await
        else {
            return;
        };
        let mut files = Vec::new();
        for handle in chosen {
            let path = handle.path().to_path_buf();
            match std::fs::metadata(&path) {
                Ok(meta) if meta.is_file() => files.push(Chosen::sized(path, meta.len())),
                Ok(_) => app.notice(format!("{} is not a file", path.display())),
                Err(error) => app.notice(format!("Cannot read {}: {error}", path.display())),
            }
        }
        if input == Input::Prompt && app.active() != tab {
            app.notice("Another prompt is shown since; choose the files again".into());
            return;
        }
        app.dispatch(Msg::FilesChosen { into: input, files });
    });
}

/// Upload each of the files at `paths`, chosen on this computer for `input`
/// whose work host is on another: an image is kept as one pasted is, any
/// other file as a file of any kind, and the copy each is kept as is
/// attached, in this order.
pub(crate) fn upload(app: AppCtx, input: Input, paths: Vec<PathBuf>) {
    let (tab, environment) = (app.active(), environment_of(app, input));
    spawn(async move {
        let mut asked = Vec::new();
        for path in paths {
            let name = chip_name(&path);
            let read = tokio::task::spawn_blocking({
                let path = path.clone();
                move || std::fs::read(path)
            })
            .await;
            let bytes = match read {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(error)) => {
                    app.notice(format!("Cannot read {name}: {error}"));
                    continue;
                }
                Err(error) => {
                    app.notice(format!("Cannot read {name}: {error}"));
                    continue;
                }
            };
            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
            let ask = match is_picture(&path) {
                true => keep_ask(input, media_type(&path).into(), data),
                false => Ask::KeepFile {
                    name,
                    data,
                    persist: input != Input::Prompt,
                },
            };
            asked.push(app.ask_in(&environment, ask));
        }
        for kept in asked {
            attach_kept(app, input, &tab, kept.await);
        }
    });
}

/// What an attachment that is no image is called on its chip: a file's
/// name, an address without its scheme.
pub(crate) fn chip_name(path: &Path) -> String {
    let whole = path.to_string_lossy();
    if is_address(path) {
        let bare = whole.split_once("://").map_or(&*whole, |(_, rest)| rest);
        return bare.trim_end_matches('/').to_string();
    }
    path.file_name()
        .map_or_else(|| whole.to_string(), |n| n.to_string_lossy().into_owned())
}

/// The icon of an attachment that is no image.
pub(crate) fn chip_icon(path: &Path) -> Icon {
    match is_address(path) {
        true => Icon::Link,
        false => Icon::FileText,
    }
}

/// The `+` of `input`, which opens its menu.
#[component]
pub(crate) fn AttachButton(input: Input, #[props(default)] disabled: bool) -> Element {
    let app = use_context::<AppCtx>();
    let keys = app.chrome.read().keymap.keys_in(
        &[
            tsumugi_core::keymap::Context::Prompt,
            tsumugi_core::keymap::Context::Overlay,
        ],
        &Action::AttachMenu,
    );
    let title = match keys {
        Some(keys) => format!("Attach a screenshot, a file or a link ({keys})"),
        None => "Attach a screenshot, a file or a link".to_string(),
    };
    rsx! {
        button {
            r#type: "button",
            id: input.button(),
            class: "icon-button attach-button",
            disabled,
            title: "{title}",
            aria_label: "Attach",
            aria_haspopup: "menu",
            onmousedown: move |e: MouseEvent| {
                e.prevent_default();
                e.stop_propagation();
            },
            onclick: move |e: MouseEvent| {
                e.stop_propagation();
                open_menu(app, input);
            },
            IconView { icon: Icon::Plus, size: 14 }
        }
    }
}

fn request_thumb(
    wanted: &mut HashMap<PathBuf, Option<u64>>,
    path: &Path,
    stamp: Option<u64>,
) -> bool {
    wanted.insert(path.to_owned(), stamp) != Some(stamp)
}

pub(crate) fn use_thumbs(
    environment: EnvironmentId,
    paths: Vec<PathBuf>,
) -> Signal<HashMap<PathBuf, Option<Arc<str>>>> {
    use_picture_thumbs(
        environment,
        paths.into_iter().map(|path| (path, None)).collect(),
    )
}

/// Keep the last displayed URL separate from the requested version so a
/// replacement never blanks the thumbnail while the host is drawing it.
pub(crate) fn use_picture_thumbs(
    environment: EnvironmentId,
    paths: Vec<(PathBuf, Option<u64>)>,
) -> Signal<HashMap<PathBuf, Option<Arc<str>>>> {
    let app = use_context::<AppCtx>();
    let mut thumbs = use_signal(HashMap::<PathBuf, Option<Arc<str>>>::new);
    let mut wanted = use_signal(|| (environment.clone(), HashMap::new()));
    use_effect(use_reactive(
        (&paths, &environment),
        move |(paths, environment)| {
            let moved = wanted.peek().0 != environment;
            let paths: HashMap<_, _> = paths.into_iter().collect();
            let old = |path: &PathBuf| moved || !paths.contains_key(path);
            if thumbs.peek().keys().any(old) {
                thumbs.write().retain(|path, _| !old(path));
            }
            wanted.write().0 = environment.clone();
            wanted.write().1.retain(|path, _| !old(path));
            for (path, stamp) in paths {
                if !request_thumb(&mut wanted.write().1, &path, stamp) {
                    continue;
                }
                let asked = app.ask_in(
                    &environment,
                    Ask::Picture {
                        path: path.clone(),
                        whole: false,
                    },
                );
                let environment = environment.clone();
                spawn(async move {
                    let url = match asked.await {
                        Answer::Picture { url } => url.map(Arc::from),
                        _ => None,
                    };
                    let shown = {
                        let now = wanted.peek();
                        now.0 == environment && now.1.get(&path) == Some(&stamp)
                    };
                    if shown {
                        thumbs.write().insert(path, url);
                    }
                });
            }
        },
    ));
    thumbs
}

/// What is attached to a form, each removable, with the `+` that adds more.
#[component]
pub(crate) fn FormAttachments(
    input: Input,
    environment: EnvironmentId,
    paths: Vec<PathBuf>,
    disabled: bool,
) -> Element {
    let app = use_context::<AppCtx>();
    let images = paths.iter().filter(|p| is_picture(p)).cloned().collect();
    let thumbs = use_thumbs(environment, images);
    let ui = use_context::<crate::shell::Ui>();
    rsx! {
        div { class: "form-attachments", role: "group", aria_label: "Attachments",
            AttachButton { input, disabled }
            if paths.is_empty() {
                span { class: "form-attachments-hint", "Screenshots, files and links are named in the text when saved" }
            }
            for (index, path) in paths.into_iter().enumerate() {
                Attachment {
                    key: "{index}:{path.display()}",
                    path: path.clone(),
                    onedit: {
                        let ui = ui.clone();
                        move |path| crate::annotation::open(&ui, input, tsumugi_core::annotation::Slot { path, index })
                    },
                    thumb: thumbs.read().get(&path).cloned(),
                    selected: false,
                    disabled,
                    onremove: move |path| app.dispatch(Msg::Detach { from: input, path }),
                }
            }
        }
    }
}

/// One attachment: an image's thumbnail, or the chip of a file or a link.
#[component]
pub(crate) fn Attachment(
    path: PathBuf,
    /// The image's small copy; `Some(None)` when it could not be drawn.
    thumb: Option<Option<Arc<str>>>,
    selected: bool,
    #[props(default)] disabled: bool,
    #[props(default)] onselect: Option<EventHandler<PathBuf>>,
    onedit: EventHandler<PathBuf>,
    onremove: EventHandler<PathBuf>,
) -> Element {
    let picture = is_picture(&path);
    let name = match picture {
        true => path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        false => chip_name(&path),
    };
    let whole = path.to_string_lossy().into_owned();
    let kind = match picture {
        true => "prompt-attachment",
        false => "prompt-attachment attachment-chip",
    };
    let class = match selected {
        true => format!("{kind} selected"),
        false => kind.to_string(),
    };
    rsx! {
        div {
            class: "{class}",
            title: "{whole}",
            onmousedown: { let path = path.clone(); move |e: Event<MouseData>| {
                e.stop_propagation();
                if let Some(onselect) = onselect {
                    e.prevent_default();
                    onselect.call(path.clone());
                }
            } },
            if picture {
                button { class: "attachment-preview", r#type: "button", disabled,
                    aria_label: "Annotate {name}", title: "Annotate {name}",
                    onclick: { let path = path.clone(); move |e: Event<MouseData>| {
                        e.stop_propagation();
                        onedit.call(path.clone());
                    } },
                    match thumb {
                        Some(Some(preview)) => rsx! { img { src: "{preview}", alt: "" } },
                        Some(None) => rsx! { span { class: "attachment-missing", "Image unavailable" } },
                        None => rsx! {},
                    }
                }
            } else {
                IconView { icon: chip_icon(&path), size: 14 }
                span { class: "attachment-chip-name", "{name}" }
            }
            IconButton {
                icon: Icon::X,
                place: "attachment-remove",
                size: 12,
                aria_label: "Remove attachment {name}",
                title: "Remove",
                onmousedown: move |e: Event<MouseData>| e.stop_propagation(),
                onclick: { let path = path.clone(); move |e: Event<MouseData>| {
                    e.stop_propagation();
                    if !disabled { onremove.call(path.clone()); }
                } },
            }
        }
    }
}

/// The field that takes a link or a path to attach, while one is asked.
#[component]
pub(crate) fn LinkField() -> Element {
    let app = use_context::<AppCtx>();
    let Some(input) = app.overlays.read().linking else {
        return rsx! {};
    };
    rsx! { LinkSheet { key: "{input:?}", input } }
}

#[component]
fn LinkSheet(input: Input) -> Element {
    let app = use_context::<AppCtx>();
    let mut typed = use_signal(String::new);
    let close = move || app.dispatch(Msg::LinkClose);
    let attach = move || {
        if let Some(path) = typed_link(&typed()) {
            app.dispatch(Msg::Attach {
                into: input,
                paths: vec![path],
            });
        }
    };
    rsx! {
        Dialog { kind: "attach-link-dialog", icon: Icon::Link, title: "Attach a link or a path", escapes: true, onclose: move |_| close(),
            div { class: "filter-field attach-link-field",
                input {
                    class: "filter-field-input",
                    placeholder: "https://… or /path/to/notes.md",
                    value: "{typed}",
                    onmounted: move |e| async move { let _ = e.data().set_focus(true).await; },
                    oninput: move |e| typed.set(e.value()),
                    onkeydown: move |event: Event<KeyboardData>| {
                        event.stop_propagation();
                        match crate::keys::of_field(&event).map(|k| k.key) {
                            Some(k) if k == "Escape" => close(),
                            Some(k) if k == "Enter" => {
                                event.prevent_default();
                                attach();
                            }
                            _ => {}
                        }
                    },
                }
            }
            p { class: "adding-note", "Named in the text when it is sent or saved, for the agent to read itself." }
            div { class: "form-actions",
                Button { onclick: move |_| close(), "Cancel" }
                Button { kind: "primary", disabled: typed_link(&typed()).is_none(), onclick: move |_| attach(), "Attach" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_names_a_file_by_its_name_and_a_link_without_its_scheme() {
        assert_eq!(chip_name(Path::new("/docs/plan.md")), "plan.md");
        assert_eq!(
            chip_name(Path::new("https://example.com/issues/1/")),
            "example.com/issues/1"
        );
        assert_eq!(chip_icon(Path::new("https://example.com")), Icon::Link);
        assert_eq!(chip_icon(Path::new("/docs/plan.md")), Icon::FileText);
    }
}

#[test]
fn a_thumbnail_is_requested_once_per_picture_stamp() {
    let mut wanted = HashMap::new();
    let path = PathBuf::from("s.png");
    assert!(request_thumb(&mut wanted, &path, Some(1)));
    assert!(!request_thumb(&mut wanted, &path, Some(1)));
    assert!(request_thumb(&mut wanted, &path, Some(2)));
    assert!(!request_thumb(&mut wanted, &path, Some(2)));
    assert!(request_thumb(&mut wanted, &path, None));
    assert!(!request_thumb(&mut wanted, &path, None));
}
