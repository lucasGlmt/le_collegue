//! The files of colleagues, as in an online drive.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use client::Api;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, ExternalPaths, FontWeight,
    InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Pixels, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::scroll::ScrollableElement;
use gpui_component::tab::{Tab, TabBar};
use gpui_component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName;
use protocol::{Folder, FolderEntry, Project, RESOURCES};

use crate::components::{
    FileKind, FileOpener, confirm, error_alert, file_icon, timeline, toast, toast_error,
    toast_warning, top_bar,
};
use crate::file_form::{Done, FileForm, Purpose};
use crate::i18n::tr;
use crate::labels;
use crate::route::Navigate;
use crate::state::{
    Explorer, FileChange, FileError, Live, Missions, Sent, View, change, join, name_of, read_text,
    send,
};
use crate::theme::{self, Tint, scaled};

const KIND_WIDTH: f32 = 130.0;
const OWNER_WIDTH: f32 = 130.0;
const DATE_WIDTH: f32 = 90.0;
const SIZE_WIDTH: f32 = 80.0;
const ACTIONS_WIDTH: f32 = 84.0;

/// Two cards fit side by side in the narrowest window.
const CARD_WIDTH: f32 = 250.0;
const SMALL_CARD_WIDTH: f32 = 205.0;

/// The narrowest windows that show the size and the kind of files.
const MIN_FOR_SIZE: f32 = 800.0;
const MIN_FOR_KIND: f32 = 980.0;

/// The parts of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Files,
    History,
}

/// Who is in charge of a part of the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The human and the colleagues.
    Free,
    /// The server, which keeps there what colleagues read.
    Written,
    /// The folder of a project, or what the server says about it there.
    Root,
}

impl Part {
    /// Of a path in a folder, or of this folder itself.
    fn of(folder: &Folder, path: &str) -> Self {
        let root = folder.project.as_ref().and_then(|it| it.folder.as_deref());
        let Some(rest) = root.and_then(|root| path.strip_prefix(root)) else {
            return Self::Free;
        };
        match rest.split('/').nth(1) {
            None | Some("projet.md") => Self::Root,
            Some("sources") => Self::Written,
            _ => Self::Free,
        }
    }
}

/// Where new files go: in a project, colleagues are told about its resources.
fn target(folder: &Folder) -> String {
    match (Part::of(folder, &folder.path), &folder.project) {
        (Part::Root, Some(_)) => join(&folder.path, RESOURCES),
        _ => folder.path.clone(),
    }
}

pub struct WorkspaceScreen {
    api: Arc<dyn Api>,
    /// How many times files are being sent.
    sending: usize,
    explorer: Entity<Explorer>,
    /// To name colleagues.
    missions: Entity<Missions>,
    section: Section,
}

impl EventEmitter<Navigate> for WorkspaceScreen {}

impl WorkspaceScreen {
    pub fn new(
        api: Arc<dyn Api>,
        live: &Entity<Live>,
        missions: Entity<Missions>,
        cx: &mut Context<Self>,
    ) -> Self {
        let explorer = cx.new(|cx| Explorer::new(Arc::clone(&api), live, cx));
        cx.observe(&explorer, |_, _, cx| cx.notify()).detach();
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();
        Self {
            api,
            sending: 0,
            explorer,
            missions,
            section: Section::Files,
        }
    }

    fn open(&mut self, path: String, cx: &mut Context<Self>) {
        self.section = Section::Files;
        self.explorer.update(cx, |explorer, _| explorer.open(path));
    }

    /// Asks for a name or a text, then shows the result.
    fn ask(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        let form = FileForm::open(Arc::clone(&self.api), purpose, window, cx);
        cx.subscribe(&form, |this, _, done: &Done, cx| {
            let shown = this.explorer.read(cx).path().to_owned();
            let folder = done.folder.clone().or_else(|| match &done.change {
                // Its parts are followed too.
                FileChange::Move { from, to } => {
                    let rest = shown.strip_prefix(from.as_str())?;
                    (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
                }
                _ => None,
            });
            this.explorer
                .update(cx, |explorer, _| explorer.open(folder.unwrap_or(shown)));
        })
        .detach();
    }

    fn edit(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let text = read_text(&self.api, &path, cx);
        cx.spawn_in(window, async move |this, cx| {
            let text = text.await;
            // Fails if the screen was closed.
            let _ = this.update_in(cx, |this, window, cx| match text {
                Ok(text) => this.ask(Purpose::EditText { path, text }, window, cx),
                Err(error) => toast_error(&error, window, cx),
            });
        })
        .detach();
    }

    /// Asks before deleting. `help` says what goes away.
    fn delete(
        &mut self,
        name: String,
        help: String,
        deletion: FileChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let question = tr!("delete-question", name = name.as_str());
        let on_confirm = move |window: &mut Window, cx: &mut App| {
            let (name, deletion) = (name.clone(), deletion.clone());
            // Fails if the screen was closed.
            let _ = this.update(cx, |this, cx| {
                this.delete_now(name, deletion, window, cx);
            });
        };
        confirm(question, help, tr!("delete"), on_confirm, window, cx);
    }

    fn delete_now(
        &mut self,
        name: String,
        deletion: FileChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let deleted = change(&self.api, deletion.clone(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let deleted = deleted.await;
            let _ = this.update_in(cx, |this, window, cx| match deleted {
                Ok(_) => {
                    toast(tr!("file-deleted", name = name.as_str()), window, cx);
                    let shown = this.explorer.read(cx).path().to_owned();
                    let folder = match &deletion {
                        FileChange::DeleteProject { .. } => String::new(),
                        FileChange::Delete { path } if *path == shown => {
                            let parent = shown.rsplit_once('/');
                            parent.map_or_else(String::new, |(parent, _)| parent.to_owned())
                        }
                        _ => shown,
                    };
                    this.explorer
                        .update(cx, |explorer, _| explorer.open(folder));
                }
                Err(error) => toast_error(&error, window, cx),
            });
        })
        .detach();
    }

    fn choose_files(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            // Otherwise the human gave up.
            if let Ok(Ok(Some(files))) = chosen.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.send(files, folder, false, window, cx);
                });
            }
        })
        .detach();
    }

    fn send(
        &mut self,
        files: Vec<PathBuf>,
        folder: String,
        replace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sending += 1;
        cx.notify();
        let sent = send(&self.api, files, folder.clone(), replace, cx);
        cx.spawn_in(window, async move |this, cx| {
            let sent = sent.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending -= 1;
                this.sent(sent, folder, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn sent(&mut self, sent: Sent, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        if sent.saved > 0 {
            toast(tr!("files-added", count = sent.saved), window, cx);
            // Unless the human went elsewhere meanwhile.
            let shown = self.explorer.read(cx).path().to_owned();
            if folder.starts_with(&shown) {
                let folder = folder.clone();
                self.explorer
                    .update(cx, |explorer, _| explorer.open(folder));
            }
        }
        for (name, error) in &sent.failed {
            let reason = match error {
                FileError::Api(error) => labels::error(error),
                FileError::Disk(error) => error.to_string(),
            };
            let text = tr!("file-not-added", name = name.as_str(), reason = reason);
            toast_warning(text, window, cx);
        }
        if sent.taken.is_empty() {
            return;
        }
        let names: Vec<_> = sent.taken.iter().map(|path| name_of(path)).collect();
        let question = tr!(
            "files-replace-question",
            count = names.len(),
            name = names[0].as_str()
        );
        let help = tr!("files-replace-help", names = names.join(", "));
        let this = cx.weak_entity();
        let replace = move |window: &mut Window, cx: &mut App| {
            let (files, folder) = (sent.taken.clone(), folder.clone());
            let _ = this.update(cx, |this, cx| this.send(files, folder, true, window, cx));
        };
        confirm(question, help, tr!("files-replace"), replace, window, cx);
    }

    /// What can be done in the folder that is shown.
    fn actions(&self, folder: &Folder, cx: &Context<Self>) -> impl IntoElement + use<> {
        let button = |id: &'static str, icon: IconName, name: String| {
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .small()
                .icon(icon)
                .tooltip(name)
        };
        let part = Part::of(folder, &folder.path);
        let target = target(folder);
        let new_project = folder.path.is_empty().then(|| {
            button("new-project", IconName::FolderKanban, tr!("new-project")).on_click(
                cx.listener(|this, _, window, cx| this.ask(Purpose::NewProject, window, cx)),
            )
        });
        let changes = match (part, &folder.project) {
            (Part::Root, Some(project)) => {
                let (id, name) = (project.id, project.name.clone());
                let rename = Purpose::RenameProject {
                    id,
                    name: name.clone(),
                };
                let help = tr!("project-delete-help");
                Some((rename, name, help, FileChange::DeleteProject { id }))
            }
            (Part::Free, _) if !folder.path.is_empty() => {
                let path = folder.path.clone();
                let name = path.rsplit('/').next().unwrap_or_default().to_owned();
                let rename = Purpose::Rename { path: path.clone() };
                let help = tr!("folder-delete-help");
                Some((rename, name, help, FileChange::Delete { path }))
            }
            _ => None,
        };
        let changes = changes.map(|(purpose, name, help, deletion)| {
            h_flex()
                .gap_1()
                .child(
                    button("rename-folder", IconName::Pencil, tr!("rename")).on_click(cx.listener(
                        move |this, _, window, cx| this.ask(purpose.clone(), window, cx),
                    )),
                )
                .child(
                    button("delete-folder", IconName::Trash, tr!("delete")).on_click(cx.listener(
                        move |this, _, window, cx| {
                            let (name, help) = (name.clone(), help.clone());
                            this.delete(name, help, deletion.clone(), window, cx);
                        },
                    )),
                )
        });
        let additions = (part != Part::Written).then(|| {
            let parent = folder.path.clone();
            let texts = target.clone();
            h_flex()
                .gap_1()
                .child(
                    button("new-folder", IconName::FolderPlus, tr!("new-folder")).on_click(
                        cx.listener(move |this, _, window, cx| {
                            let parent = parent.clone();
                            this.ask(Purpose::NewFolder { parent }, window, cx);
                        }),
                    ),
                )
                .child(
                    button("new-text", IconName::FilePlus, tr!("new-text")).on_click(cx.listener(
                        move |this, _, window, cx| {
                            let folder = texts.clone();
                            this.ask(Purpose::NewText { folder }, window, cx);
                        },
                    )),
                )
                .child(
                    Button::new("add-files")
                        .debug_selector(|| "add-files".into())
                        .ml_2()
                        .small()
                        .primary()
                        .icon(IconName::Upload)
                        .label(match self.sending {
                            0 => tr!("add-files"),
                            _ => tr!("adding-files"),
                        })
                        .disabled(self.sending > 0)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_files(target.clone(), window, cx);
                        })),
                )
        });
        h_flex()
            .flex_none()
            .gap_1()
            .children(changes)
            .children(new_project)
            .children(additions)
    }

    /// What can be done with a file, on its line.
    fn file_actions(
        index: usize,
        entry: &FolderEntry,
        part: Part,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let button = |id: &'static str, icon: IconName, name: String| {
            Button::new((id, index))
                .debug_selector(move || format!("{id}-{index}"))
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(name)
        };
        let path = entry.path.clone();
        let edit = (part == Part::Free && FileKind::of(&entry.name).is_text()).then(|| {
            let path = path.clone();
            button("edit-file", IconName::SquarePen, tr!("edit-text")).on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.edit(path.clone(), window, cx);
                },
            ))
        });
        let rename = (part == Part::Free).then(|| {
            let path = path.clone();
            button("rename-file", IconName::Pencil, tr!("rename")).on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.ask(Purpose::Rename { path: path.clone() }, window, cx);
                },
            ))
        });
        let name = entry.name.clone();
        let delete = (part != Part::Root).then(|| {
            button("delete-file", IconName::Trash, tr!("delete")).on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    let deletion = FileChange::Delete { path: path.clone() };
                    let help = tr!("file-delete-help");
                    this.delete(name.clone(), help, deletion, window, cx);
                },
            ))
        });
        h_flex()
            .justify_end()
            .children(edit)
            .children(rename)
            .children(delete)
    }

    /// Where this folder is, to go back up.
    fn path(folder: Option<&Folder>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let mut steps = vec![(tr!("workspace"), String::new())];
        if let Some(folder) = folder {
            let mut path = String::new();
            let mut rest = folder.path.as_str();
            // The folder of a project is known by its name.
            if let Some(project) = &folder.project
                && let Some(root) = &project.folder
            {
                steps.push((project.name.clone(), root.clone()));
                path = format!("{root}/");
                rest = rest.strip_prefix(root.as_str()).unwrap_or_default();
            }
            for name in rest.split('/').filter(|name| !name.is_empty()) {
                path.push_str(name);
                steps.push((name.to_owned(), path.clone()));
                path.push('/');
            }
        }
        let theme = cx.theme();
        let (muted, strong) = (theme.muted_foreground, theme.foreground);
        let last = steps.len() - 1;
        let steps: Vec<_> = steps
            .into_iter()
            .enumerate()
            .flat_map(|(index, (name, path))| {
                let separator = (index > 0).then(|| {
                    Icon::new(IconName::ChevronRight)
                        .small()
                        .flex_none()
                        .text_color(muted)
                        .into_any_element()
                });
                let step = div()
                    .id(("path", index))
                    .debug_selector(move || format!("path-{index}"))
                    .min_w_0()
                    .truncate()
                    .map(|step| match index == last {
                        true => step.font_weight(FontWeight::SEMIBOLD),
                        false => step
                            .text_color(muted)
                            .cursor_pointer()
                            .hover(move |style| style.text_color(strong))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.open(path.clone(), cx)),
                            ),
                    })
                    .child(name)
                    .into_any_element();
                separator.into_iter().chain([step])
            })
            .collect();
        h_flex().min_w_0().gap_1().children(steps)
    }

    fn tabs(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let tab = |id: &'static str, icon: IconName, name: String| {
            Tab::new()
                .debug_selector(move || id.into())
                .prefix(div().pr_1().child(Icon::new(icon).small()))
                .label(name)
        };
        TabBar::new("project")
            .underline()
            .flex_none()
            .px_6()
            .child(tab("tab-files", IconName::Files, tr!("files")))
            .child(tab("tab-history", IconName::Clock, tr!("history")))
            .selected_index(usize::from(self.section == Section::History))
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                this.section = match index {
                    0 => Section::Files,
                    _ => Section::History,
                };
                cx.notify();
            }))
    }

    /// A folder or a project, to open it.
    fn card(
        id: String,
        icon: AnyElement,
        name: String,
        detail: String,
        path: Option<String>,
        width: Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let hover = theme.list_hover;
        let strong = theme.input;
        let selector = id.clone();
        h_flex()
            .id(SharedString::from(id))
            .debug_selector(move || selector)
            .w(width)
            .p_3()
            .gap_3()
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .when_some(path, |card, path| {
                card.cursor_pointer()
                    .hover(move |style| style.bg(hover).border_color(strong))
                    .on_click(cx.listener(move |this, _, _, cx| this.open(path.clone(), cx)))
            })
            .child(icon)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(detail),
                    ),
            )
    }

    fn project(
        index: usize,
        project: &Project,
        width: Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        Self::card(
            format!("project-{index}"),
            tile(IconName::FolderKanban, theme::tint(Tint::Blue, cx)),
            project.name.clone(),
            labels::changed_at(project.updated_at),
            project.folder.clone(),
            width,
            cx,
        )
    }

    fn folder(
        index: usize,
        entry: &FolderEntry,
        in_project: bool,
        width: Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        // Those that all projects have.
        let (icon, color) = match entry.name.as_str() {
            "sources" if in_project => (IconName::FolderInput, theme::tint(Tint::Orange, cx)),
            "travail" if in_project => (IconName::FolderPen, theme::tint(Tint::Teal, cx)),
            RESOURCES if in_project => (IconName::FolderHeart, theme::tint(Tint::Purple, cx)),
            "livrables" if in_project => (IconName::FolderCheck, theme::tint(Tint::Green, cx)),
            _ => (IconName::Folder, muted),
        };
        Self::card(
            format!("folder-{index}"),
            tile(icon, color),
            entry.name.clone(),
            labels::changed_at(entry.modified_at),
            Some(entry.path.clone()),
            width,
            cx,
        )
    }

    /// Who is responsible for a file.
    fn owner(&self, entry: &FolderEntry, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let id = entry.colleague_id?;
        let name = self.missions.read(cx).colleague_name(id);
        let name = name.map_or_else(|| tr!("unknown-colleague"), str::to_owned);
        let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
        Some(
            h_flex()
                .gap_2()
                .min_w_0()
                .child(
                    h_flex()
                        .size(scaled(22.0))
                        .flex_none()
                        .justify_center()
                        .rounded_full()
                        .bg(cx.theme().sidebar_accent)
                        .text_color(cx.theme().foreground)
                        .text_xs()
                        .child(initial),
                )
                .child(div().min_w_0().truncate().child(name)),
        )
    }

    fn file(
        &self,
        index: usize,
        entry: &FolderEntry,
        part: Part,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let hover = theme.list_hover;
        let path = entry.path.clone();
        columns(
            window,
            h_flex()
                .gap_3()
                .min_w_0()
                .child(file_icon(&entry.name, px(20.0), cx))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.foreground)
                        .child(entry.name.clone()),
                ),
            FileKind::of(&entry.name).name(),
            div().children(self.owner(entry, cx)),
            labels::when(entry.modified_at),
            entry.size.map(labels::size).unwrap_or_default(),
            div().child(Self::file_actions(index, entry, part, cx)),
        )
        .id(("file", index))
        .debug_selector(move || format!("file-{index}"))
        .h(scaled(46.0))
        .text_sm()
        .text_color(theme.muted_foreground)
        .border_b_1()
        .border_color(theme.border)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .on_click(move |_, window, cx| {
            if let Some(FileOpener(open)) = cx.try_global() {
                let open = Rc::clone(open);
                open(&path, window, cx);
            }
        })
        .into_any_element()
    }

    fn files(&self, folder: &Folder, window: &Window, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let in_project = folder.project.as_ref();
        let in_project = in_project.is_some_and(|it| it.folder.as_ref() == Some(&folder.path));
        let (folders, files): (Vec<_>, Vec<_>) = folder
            .entries
            .iter()
            .partition(|entry| entry.size.is_none());
        let is_empty = folder.projects.is_empty() && folder.entries.is_empty();

        let width = match window.viewport_size().width < in_window(MIN_FOR_SIZE, window) {
            true => px(SMALL_CARD_WIDTH),
            false => px(CARD_WIDTH),
        };
        let projects = folder.projects.iter().enumerate();
        let projects: Vec<_> = projects
            .map(|(index, project)| Self::project(index, project, width, cx).into_any_element())
            .collect();
        let folders = folders.into_iter().enumerate();
        let folders: Vec<_> = folders
            .map(|(index, entry)| {
                Self::folder(index, entry, in_project, width, cx).into_any_element()
            })
            .collect();
        let cards = |name: String, cards: Vec<AnyElement>| {
            (!cards.is_empty()).then(|| {
                v_flex()
                    .gap_3()
                    .child(title(name))
                    .child(h_flex().flex_wrap().gap_3().children(cards))
            })
        };
        let list = (!files.is_empty()).then(|| {
            let header = columns(
                window,
                div().child(tr!("file-name")),
                tr!("file-kind"),
                div().child(tr!("file-owner")),
                tr!("file-changed"),
                tr!("file-size"),
                div(),
            );
            let rows = files.into_iter().enumerate();
            let rows: Vec<_> = rows
                .map(|(index, entry)| {
                    self.file(index, entry, Part::of(folder, &entry.path), window, cx)
                })
                .collect();
            v_flex()
                .child(title(tr!("files")))
                .child(
                    header
                        .pt_3()
                        .pb_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .border_b_1()
                        .border_color(theme.border),
                )
                .children(rows)
        });
        v_flex()
            .gap_8()
            .children(cards(tr!("projects"), projects))
            .children(cards(tr!("folders"), folders))
            .children(list)
            .children((folder.omitted > 0).then(|| {
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(tr!("files-omitted", count = folder.omitted))
            }))
            .children(is_empty.then(|| {
                v_flex()
                    .py(px(96.0))
                    .gap_3()
                    .items_center()
                    .text_color(theme.muted_foreground)
                    .child(Icon::new(IconName::FolderOpen).size(px(36.0)))
                    .child(tr!("folder-empty"))
            }))
    }

    fn content(&self, view: &View, window: &Window, cx: &Context<Self>) -> Div {
        match (self.section, &view.history) {
            (Section::History, Some(history)) => v_flex()
                .w_full()
                .max_w(px(760.0))
                .child(timeline(history, &view.folder.path, cx)),
            _ => self
                .files(&view.folder, window, cx)
                .w_full()
                .max_w(px(1080.0)),
        }
    }
}

fn title(text: String) -> impl IntoElement {
    div().font_weight(FontWeight::SEMIBOLD).child(text)
}

/// Larger texts need a larger window to show as much.
fn in_window(width: f32, window: &Window) -> Pixels {
    scaled(width).to_pixels(window.rem_size())
}

/// A large icon on a background of its color.
fn tile(icon: IconName, color: gpui::Hsla) -> AnyElement {
    h_flex()
        .size(px(38.0))
        .flex_none()
        .justify_center()
        .rounded_md()
        .bg(color.opacity(0.14))
        .child(Icon::new(icon).size(px(20.0)).text_color(color))
        .into_any_element()
}

/// A line of the list of files. All have the same columns.
fn columns(
    window: &Window,
    name: Div,
    kind: String,
    owner: Div,
    changed: String,
    size: String,
    actions: Div,
) -> Div {
    let shown_from = |width: f32| window.viewport_size().width >= in_window(width, window);
    let column = |width: f32| div().flex_none().w(scaled(width)).truncate();
    h_flex()
        .px_2()
        .gap_4()
        .child(name.flex_1().min_w(px(120.0)))
        .children(shown_from(MIN_FOR_KIND).then(|| column(KIND_WIDTH).child(kind)))
        .child(owner.flex_none().w(scaled(OWNER_WIDTH)))
        .child(column(DATE_WIDTH).child(changed))
        .children(shown_from(MIN_FOR_SIZE).then(|| column(SIZE_WIDTH).text_right().child(size)))
        .child(actions.flex_none().w(scaled(ACTIONS_WIDTH)))
}

impl Render for WorkspaceScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let explorer = self.explorer.read(cx);
        let view = explorer.known();
        let is_loading = view.is_none() && explorer.error().is_none();
        let folder = view.map(|view| &view.folder);
        // Files can be dropped where they can be added.
        let dropped = folder.filter(|it| Part::of(it, &it.path) != Part::Written);
        let dropped = dropped.map(target);
        let over = cx.theme().drop_target;
        // Each folder and each part has its own scroll position.
        let place = folder.map_or("", |folder| &folder.path);
        let place = SharedString::from(format!("{:?}{}", self.section, place));
        v_flex()
            .size_full()
            .child(top_bar(
                h_flex()
                    .w_full()
                    .gap_4()
                    .child(div().flex_1().min_w_0().child(Self::path(folder, cx)))
                    .children(folder.map(|folder| self.actions(folder, cx)))
                    .into_any_element(),
                cx,
            ))
            .children(
                view.and_then(View::project)
                    .is_some()
                    .then(|| self.tabs(cx)),
            )
            .child(
                div()
                    .id(place)
                    .debug_selector(|| "files".into())
                    .flex_1()
                    .min_h_0()
                    .when_some(dropped, |area, target| {
                        area.drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(over))
                            .on_drop(cx.listener(move |this, files: &ExternalPaths, window, cx| {
                                let files = files.paths().to_vec();
                                this.send(files, target.clone(), false, window, cx);
                            }))
                    })
                    .child(
                        v_flex()
                            .size_full()
                            .p_6()
                            .gap_4()
                            .children(explorer.error().map(error_alert))
                            .children(is_loading.then(|| tr!("loading")))
                            .children(view.map(|view| self.content(view, window, cx)))
                            .overflow_y_scrollbar(),
                    ),
            )
    }
}
