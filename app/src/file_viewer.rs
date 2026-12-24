use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use client::Api;
use documents::Picture;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ListAlignment,
    ListHorizontalSizingBehavior, ListState, ObjectFit, ParentElement, Render, RenderImage,
    ScrollStrategy, SharedString, Styled, StyledImage, UniformListScrollHandle, Window, div, img,
    list, px, uniform_list,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::dialog::DialogId;
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::scroll::{ScrollableElement, ScrollbarAxis};
use gpui_component::tab::{Tab, TabBar};
use gpui_component::{ActiveTheme, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName;

use crate::components::{FileKind, rich_text, toast, toast_error, toast_warning};
use crate::file_form::{Done, FileForm, Purpose};
use crate::i18n::tr;
use crate::state::{
    FileError, Preview, PreviewError, Sheet, download, is_editable, preview, read_text,
};
use crate::theme::scaled;
use crate::{labels, theme as colors};

/// Width of the pages of a PDF, in pixels: enough for a precise screen.
const PAGE_PIXELS: u32 = 1_800;
/// The pages kept in memory. Fewer are visible at once.
const MAX_PICTURES: usize = 16;
/// Columns shown in a table.
const MAX_COLUMNS: usize = 100;
/// The rows whose content decides how wide the columns are.
const MEASURED_ROWS: usize = 300;
const ROW_HEIGHT: f32 = 28.0;

/// A dialog that shows a file of the workspace.
pub struct FileViewer {
    api: Arc<dyn Api>,
    path: String,
    /// `None` until it is known.
    shown: Option<Result<Shown, PreviewError>>,
    dialog: Option<DialogId>,
}

/// A preview, with what its display needs.
enum Shown {
    Text(Entity<TextareaState>),
    Markdown(String),
    Tables {
        sheets: Vec<Sheet>,
        /// The one that is shown.
        current: usize,
        scroll: UniformListScrollHandle,
    },
    Pages(Entity<PageList>),
    Image(Arc<gpui::Image>),
}

impl FileViewer {
    pub fn open(api: Arc<dyn Api>, path: &str, window: &mut Window, cx: &mut App) {
        let viewer = cx.new(|cx| Self::new(api, path, window, cx));
        let content = viewer.clone();
        let title = SharedString::from(chart::file_name(path).to_owned());
        let dialog = window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(div().pr_6().truncate().child(title.clone()))
                .w(px(1_000.0))
                .centered()
                .child(content.clone())
        });
        viewer.update(cx, |viewer, _| viewer.dialog = Some(dialog));
    }

    fn new(api: Arc<dyn Api>, path: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let read = preview(&api, path, cx);
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            // Fails if the dialog was closed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.shown = Some(read.map(|preview| Shown::new(preview, window, cx)));
                cx.notify();
            });
        })
        .detach();
        cx.on_release(|this, cx| {
            if let Some(Ok(Shown::Image(image))) = this.shown.take() {
                image.remove_asset(cx);
            }
        })
        .detach();
        Self {
            api,
            path: path.to_owned(),
            shown: None,
            dialog: None,
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.dialog.take() {
            window.close_dialog_by_id(dialog, cx);
        }
    }

    /// Changes the text in another dialog, then shows it again.
    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (api, path) = (Arc::clone(&self.api), self.path.clone());
        let text = read_text(&api, &path, cx);
        cx.spawn_in(window, async move |this, cx| {
            let text = text.await;
            // Fails if the dialog was closed.
            let _ = this.update_in(cx, |this, window, cx| match text {
                Ok(text) => {
                    this.close(window, cx);
                    let purpose = Purpose::EditText {
                        path: path.clone(),
                        text,
                    };
                    let form = FileForm::open(Arc::clone(&api), purpose, window, cx);
                    let show = move |_, _: &Done, window: &mut Window, cx: &mut App| {
                        Self::open(Arc::clone(&api), &path, window, cx);
                    };
                    window.subscribe(&form, cx, show).detach();
                }
                Err(error) => toast_error(&error, window, cx),
            });
        })
        .detach();
    }

    fn choose_sheet(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(Ok(Shown::Tables {
            current, scroll, ..
        })) = &mut self.shown
        {
            *current = index;
            scroll.scroll_to_item(0, ScrollStrategy::Top);
            cx.notify();
        }
    }

    fn content(&self, cx: &Context<Self>) -> AnyElement {
        let muted = |text: String| {
            h_flex()
                .size_full()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element()
        };
        match &self.shown {
            None => muted(tr!("loading")),
            Some(Err(PreviewError::Api(error))) => muted(labels::error(error)),
            Some(Err(PreviewError::Unreadable)) => muted(tr!("preview-failed")),
            Some(Ok(Shown::Text(text))) => div()
                .debug_selector(|| "preview-text".into())
                .size_full()
                .child(Textarea::new(text).readonly(true).h_full())
                .into_any_element(),
            Some(Ok(Shown::Markdown(text))) => div()
                .debug_selector(|| "preview-markdown".into())
                .size_full()
                .child(
                    div()
                        .size_full()
                        .pr_4()
                        .child(rich_text("preview".into(), text, false, cx))
                        .overflow_y_scrollbar(),
                )
                .into_any_element(),
            Some(Ok(Shown::Tables {
                sheets,
                current,
                scroll,
            })) => {
                let tabs = (sheets.len() > 1).then(|| {
                    let tabs = sheets.iter().enumerate().map(|(index, sheet)| {
                        Tab::new()
                            .debug_selector(move || format!("sheet-{index}"))
                            .label(sheet.name.clone())
                    });
                    TabBar::new("sheets")
                        .underline()
                        .flex_none()
                        .children(tabs)
                        .selected_index(*current)
                        .on_click(cx.listener(|this, index: &usize, _, cx| {
                            this.choose_sheet(*index, cx);
                        }))
                });
                let sheet = sheets.get(*current).filter(|sheet| !sheet.rows.is_empty());
                v_flex()
                    .debug_selector(|| "preview-table".into())
                    .size_full()
                    .gap_2()
                    .children(tabs)
                    .child(div().flex_1().min_h_0().child(match sheet {
                        Some(sheet) => table(sheet, scroll, cx),
                        None => muted(tr!("preview-empty")),
                    }))
                    .into_any_element()
            }
            Some(Ok(Shown::Pages(pages))) => pages.clone().into_any_element(),
            // The image alone would take its own height once loaded.
            Some(Ok(Shown::Image(image))) => div()
                .debug_selector(|| "preview-image".into())
                .relative()
                .size_full()
                .child(
                    img(Arc::clone(image))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::ScaleDown)
                        .with_fallback(|| div().child(tr!("preview-failed")).into_any_element()),
                )
                .into_any_element(),
        }
    }
}

impl Render for FileViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_text = FileKind::of(chart::file_name(&self.path)).is_text();
        let edit = (is_text && is_editable(&self.path)).then(|| {
            Button::new("edit-shown")
                .debug_selector(|| "edit-shown".into())
                .icon(IconName::SquarePen)
                .label(tr!("edit-text"))
                .on_click(cx.listener(|this, _, window, cx| this.edit(window, cx)))
        });
        let save = Button::new("save-shown")
            .debug_selector(|| "save-shown".into())
            .primary()
            .icon(IconName::Download)
            .label(tr!("download"))
            .on_click(cx.listener(|this, _, window, cx| {
                save_and_open(&this.api, &this.path, window, cx);
            }));
        v_flex()
            .gap_4()
            .pt_2()
            .child(
                div()
                    // The dialog adds a title and margins.
                    .h((window.viewport_size().height - px(200.0)).max(px(200.0)))
                    .child(self.content(cx)),
            )
            .child(h_flex().gap_2().justify_end().children(edit).child(save))
    }
}

impl Shown {
    fn new(preview: Preview, window: &mut Window, cx: &mut Context<FileViewer>) -> Self {
        let mut text = |text: String| {
            Self::Text(cx.new(|cx| {
                let mut state = TextareaState::new(window, cx);
                state.set_value(text, window, cx);
                state
            }))
        };
        match preview {
            Preview::Text(content) => text(content),
            Preview::Slides(slides) => {
                let slides = slides.into_iter().enumerate().map(|(index, slide)| {
                    let number = index + 1;
                    let title = tr!("preview-slide", number = number);
                    format!("{title}\n{slide}")
                });
                text(slides.collect::<Vec<_>>().join("\n\n"))
            }
            Preview::Markdown(text) => Self::Markdown(text),
            Preview::Tables(sheets) => Self::Tables {
                sheets,
                current: 0,
                scroll: UniformListScrollHandle::new(),
            },
            Preview::Pages(pages) => Self::Pages(cx.new(|cx| PageList::new(pages, cx))),
            Preview::Image(image) => Self::Image(image),
        }
    }
}

/// The rows of a sheet, drawn only where they are visible.
fn table(sheet: &Sheet, scroll: &UniformListScrollHandle, cx: &App) -> AnyElement {
    let rows = Arc::clone(&sheet.rows);
    let widths = widths(&rows);
    let theme = cx.theme();
    let (border, muted) = (theme.border, theme.muted_foreground);
    let cell = move |width: f32| {
        div()
            .flex_none()
            .w(scaled(width))
            .h_full()
            .px_2()
            .py_1()
            .border_r_1()
            .border_color(border)
            .truncate()
    };
    let list = uniform_list("rows", rows.len(), move |range, _, _| {
        let rows = range.map(|index| {
            let row = &rows[index];
            let cells = widths.iter().enumerate().map(|(column, width)| {
                let text = row.get(column).cloned().unwrap_or_default();
                let is_number = text.parse::<f64>().is_ok();
                cell(*width)
                    .when(is_number, |cell| cell.text_right())
                    .child(text)
            });
            h_flex()
                .h(scaled(ROW_HEIGHT))
                .items_stretch()
                .border_b_1()
                .border_color(border)
                .child(
                    cell(56.0)
                        .text_color(muted)
                        .text_right()
                        .child((index + 1).to_string()),
                )
                .children(cells)
        });
        rows.collect()
    })
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .track_scroll(scroll)
    .size_full();
    div()
        .relative()
        .size_full()
        .text_sm()
        .border_1()
        .border_color(border)
        .rounded_md()
        .overflow_hidden()
        .child(list)
        .scrollbar(scroll, ScrollbarAxis::Both)
        .into_any_element()
}

/// How wide each column is, for its content.
fn widths(rows: &[Vec<String>]) -> Vec<f32> {
    let count = rows.iter().map(Vec::len).max().unwrap_or_default();
    let width = |column: usize| {
        let cells = rows.iter().take(MEASURED_ROWS);
        let lengths = cells.filter_map(|row| Some(row.get(column)?.chars().count()));
        lengths.max().unwrap_or_default().clamp(6, 40) as f32 * 7.5 + 20.0
    };
    (0..count.min(MAX_COLUMNS)).map(width).collect()
}

/// The pages of a PDF, drawn when they are about to be seen.
struct PageList {
    pages: Arc<documents::Pages>,
    ratios: Vec<f32>,
    list: ListState,
    /// `None` for those that can't be drawn.
    pictures: HashMap<usize, Option<Arc<RenderImage>>>,
    /// To draw, the most urgent last.
    wanted: Vec<usize>,
    is_drawing: bool,
}

impl PageList {
    fn new(pages: Arc<documents::Pages>, cx: &mut Context<Self>) -> Self {
        let ratios = pages.ratios();
        cx.on_release(|this, cx| {
            for picture in this.pictures.drain().filter_map(|(_, picture)| picture) {
                cx.drop_image(picture, None);
            }
        })
        .detach();
        Self {
            pages,
            list: ListState::new(ratios.len(), ListAlignment::Top, px(300.0)),
            ratios,
            pictures: HashMap::new(),
            wanted: Vec::new(),
            is_drawing: false,
        }
    }

    /// Draws a page once those that are more urgent are.
    fn want(&mut self, index: usize, cx: &mut Context<Self>) {
        self.wanted.retain(|wanted| *wanted != index);
        self.wanted.push(index);
        // The human scrolled past the others.
        let extra = self.wanted.len().saturating_sub(MAX_PICTURES / 2);
        self.wanted.drain(..extra);
        self.draw_next(cx);
    }

    /// One at a time, not to slow the computer down.
    fn draw_next(&mut self, cx: &mut Context<Self>) {
        if self.is_drawing {
            return;
        }
        let Some(index) = self.wanted.pop() else {
            return;
        };
        self.is_drawing = true;
        let pages = Arc::clone(&self.pages);
        let drawn = cx.background_spawn(async move { pages.draw(index, PAGE_PIXELS).ok() });
        cx.spawn(async move |this, cx| {
            let drawn = drawn.await;
            // Fails if the dialog was closed.
            let _ = this.update(cx, |this, cx| {
                this.is_drawing = false;
                this.keep(index, drawn.and_then(image), cx);
                this.draw_next(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn keep(&mut self, index: usize, picture: Option<Arc<RenderImage>>, cx: &mut App) {
        self.pictures.insert(index, picture);
        if self.pictures.len() <= MAX_PICTURES {
            return;
        }
        let top = self.list.logical_scroll_top().item_ix;
        let farthest = self.pictures.keys().copied();
        if let Some(farthest) = farthest.max_by_key(|page| page.abs_diff(top))
            && let Some(Some(picture)) = self.pictures.remove(&farthest)
        {
            cx.drop_image(picture, None);
        }
    }
}

impl Render for PageList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let border = cx.theme().border;
        let pages = list(self.list.clone(), move |index, _, cx| {
            let page = this.update(cx, |this, cx| {
                let picture = this.pictures.get(&index).cloned();
                if picture.is_none() {
                    this.want(index, cx);
                }
                (this.ratios[index], picture)
            });
            // Fails if the dialog was closed.
            let Ok((ratio, picture)) = page else {
                return div().into_any_element();
            };
            let failed = matches!(picture, Some(None));
            let page = div()
                .debug_selector(move || format!("page-{index}"))
                .relative()
                .w_full()
                .max_w(px(900.0))
                .aspect_ratio(ratio)
                .border_1()
                .border_color(border)
                // As paper, whatever the theme.
                .bg(gpui::white())
                .when(failed, |page| {
                    let failed = h_flex()
                        .size_full()
                        .justify_center()
                        .text_color(gpui::black());
                    page.child(failed.child(tr!("preview-failed")))
                })
                .children(picture.flatten().map(|picture| {
                    img(picture)
                        .debug_selector(move || format!("picture-{index}"))
                        .absolute()
                        .inset_0()
                        .size_full()
                }));
            h_flex()
                .w_full()
                .justify_center()
                .px_4()
                .pb_4()
                .child(page)
                .into_any_element()
        });
        div()
            .debug_selector(|| "preview-pages".into())
            .relative()
            .size_full()
            .p_1()
            .rounded_md()
            .bg(colors::code(cx))
            .child(pages.size_full())
            .vertical_scrollbar(&self.list)
    }
}

/// What the window draws.
fn image(picture: Picture) -> Option<Arc<RenderImage>> {
    let pixels = image::RgbaImage::from_raw(picture.width, picture.height, picture.bgra)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

/// Saves a file among the downloads, then opens it.
pub fn save_and_open(api: &Arc<dyn Api>, path: &str, window: &mut Window, cx: &mut App) {
    let saving = download(api, path, cx);
    window
        .spawn(cx, async move |cx| {
            let saved = saving.await;
            cx.update(|window, cx| match saved {
                Ok(path) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    toast(tr!("file-saved", name = name.as_ref()), window, cx);
                    show_file(&path, cx);
                }
                Err(FileError::Api(error)) => toast_error(&error, window, cx),
                Err(FileError::Disk(error)) => {
                    let reason = error.to_string();
                    toast_warning(tr!("file-not-saved", reason = reason), window, cx);
                }
            })
        })
        .detach();
}

/// Only opens what can't run anything: a colleague may have been deceived.
fn show_file(path: &Path, cx: &App) {
    let extension = path.extension().unwrap_or_default().to_ascii_lowercase();
    match extension.to_str() {
        Some("pdf" | "png" | "jpg" | "jpeg" | "txt" | "md" | "typ") => {
            cx.open_with_system(path);
        }
        _ => cx.reveal_path(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_as_wide_as_their_content() {
        let row = |cells: &[&str]| cells.iter().map(|&cell| cell.to_owned()).collect();
        let long = "a".repeat(1_000);
        let rows: Vec<Vec<String>> = vec![row(&["a"]), row(&["", &long, "Chiffre d'affaires"])];
        let widths = widths(&rows);
        assert_eq!(widths.len(), 3);
        assert!(widths[0] < widths[2] && widths[2] < widths[1]);
        assert!(widths[1] < 400.0);
        assert_eq!(
            super::widths(&[vec![String::new(); 500]]).len(),
            MAX_COLUMNS
        );
    }
}
