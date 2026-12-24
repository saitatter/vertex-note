// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text, links, and the table of contents of PDFs, and searching.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui::*;
use gpui_component::button::ButtonVariants;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, Sizable};
use gpui_kit_assets::IconName;
use vertex_edit::{PageId, Tool};
use vertex_render::{Content, Entry, Target};
use vertex_xopp::{Background, Cap, Color, Element, Page, Rect, Stroke, Tool as Ink};

use crate::canvas::opaque;
use crate::language::tr;
use crate::look::new_button;
use crate::shell::Shell;

/// How far a click may move in pixels.
const CLICK: f32 = 4.0;
/// Space above what a search shows, in page units.
const MARGIN: f64 = 80.0;

/// A page of the PDF, and the size it has here.
type Key = (usize, u64, u64);

struct Selected {
    page: PageId,
    content: Arc<Content>,
    from: [f64; 2],
    range: Range<usize>,
}

struct Search {
    input: Entity<InputState>,
    query: String,
    /// The document that was searched.
    revision: u64,
    found: Vec<(PageId, Vec<Rect>)>,
    current: Option<usize>,
    _task: Task<()>,
    _changes: Subscription,
}

#[derive(Default)]
pub struct Reading {
    /// Empty while a page is being read.
    contents: HashMap<Key, Option<Arc<Content>>>,
    pub outline: Vec<Entry>,
    selected: Option<Selected>,
    selecting: bool,
    pressed: Option<Point<Pixels>>,
    search: Option<Search>,
}

/// How selected text is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Highlight,
    Underline,
    StrikeThrough,
}

fn key(page: &Page) -> Option<Key> {
    match page.background {
        Background::Pdf { page: index } => {
            Some((index, page.width.to_bits(), page.height.to_bits()))
        }
        _ => None,
    }
}

/// A line over, under, or through every area.
fn mark(areas: &[Rect], mark: Mark, color: Color) -> Vec<Stroke> {
    let strokes = areas.iter().map(|area| {
        let height = area.bottom - area.top;
        let (y, width) = match mark {
            Mark::Highlight => (f64::midpoint(area.top, area.bottom), height),
            Mark::Underline => (area.bottom - 0.1 * height, 0.06 * height),
            Mark::StrikeThrough => (area.top + 0.55 * height, 0.06 * height),
        };
        Stroke {
            tool: match mark {
                Mark::Highlight => Ink::Highlighter,
                _ => Ink::Pen,
            },
            color,
            width,
            points: vec![[area.left, y], [area.right, y]],
            cap: Cap::Butt,
            ..Stroke::default()
        }
    });
    strokes.collect()
}

/// Documents may come from anyone, so that links only lead to where links usually lead.
fn is_harmless(uri: &str) -> bool {
    let scheme = uri.split(':').next().unwrap_or_default();
    ["http", "https", "mailto"].contains(&scheme.to_ascii_lowercase().as_str())
}

impl Shell {
    /// Has to be called for every document.
    pub fn start_reading(&mut self, cx: &mut Context<Self>) {
        self.reading = Reading::default();
        let outline = self.artist.draw(|renderer| renderer.outline());
        cx.spawn(async move |this, cx| {
            if let Ok(outline) = outline.recv().await {
                let _ = this.update(cx, |shell, cx| {
                    shell.reading.outline = outline;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// The text of a page, if it is known already. Otherwise, it is read.
    pub fn content(&mut self, page: usize, cx: &mut Context<Self>) -> Option<Arc<Content>> {
        let page = self.session.editor.pages().get(page)?;
        let key = key(page)?;
        if let Some(content) = self.reading.contents.get(&key) {
            return content.clone();
        }
        self.reading.contents.insert(key, None);
        let size = [page.width, page.height];
        let content = self.artist.draw(move |renderer| renderer.read(key.0, size));
        cx.spawn(async move |this, cx| {
            let content = content.recv().await.ok().flatten().unwrap_or_default();
            let _ = this.update(cx, |shell, cx| {
                let contents = &mut shell.reading.contents;
                contents.insert(key, Some(Arc::new(content)));
                cx.notify();
            });
        })
        .detach();
        None
    }

    // Links

    fn link_at(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> Option<Target> {
        let (page, at) = self.locate(position)?;
        let content = self.content(page, cx)?;
        Some(content.link_at(at)?.target.clone())
    }

    pub fn is_link(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        self.link_at(position, cx).is_some()
    }

    pub fn go_to(&mut self, target: &Target, cx: &mut Context<Self>) {
        match target {
            Target::Uri(uri) if is_harmless(uri) => cx.open_url(uri),
            Target::Uri(uri) => self.status = uri.clone().into(),
            Target::Page(target, y) => {
                let shown = |page: &Page| match page.background {
                    Background::Pdf { page } => page == *target,
                    _ => false,
                };
                let pages = self.session.editor.pages();
                if let Some(index) = pages.iter().position(shown) {
                    let y = y * pages[index].height;
                    self.show_position(index, y, cx);
                }
            }
        }
        cx.notify();
    }

    // Selecting

    /// Remembers where a click starts, which may turn out to be one on a link.
    pub fn read_from(&mut self, position: Point<Pixels>, clicks: usize, cx: &mut Context<Self>) {
        self.reading.pressed = Some(position);
        self.reading.selected = None;
        cx.notify();
        if self.session.tool() != Tool::PdfText {
            return;
        }
        let Some((page, from)) = self.locate(position) else {
            return;
        };
        let Some(content) = self.content(page, cx) else {
            return;
        };
        let range = if clicks > 1 && content.is_text_at(from) {
            content.word_at(from)
        } else {
            0..0
        };
        self.reading.selecting = range.is_empty();
        self.reading.selected = Some(Selected {
            page: self.session.editor.ids()[page],
            content,
            from,
            range,
        });
    }

    /// Returns whether text is being selected.
    pub fn read_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if !self.reading.selecting {
            return false;
        }
        let page = self.reading.selected.as_ref().map(|selected| selected.page);
        let page = page.and_then(|page| self.session.editor.index_of(page));
        let to = page.and_then(|page| self.on_page(page, position));
        let moved = self.has_moved(position);
        if let (Some(selected), Some(to), true) = (&mut self.reading.selected, to, moved) {
            selected.range = selected.content.between(selected.from, to);
            cx.notify();
        }
        true
    }

    fn has_moved(&self, position: Point<Pixels>) -> bool {
        let pressed = self.reading.pressed.unwrap_or(position);
        (position - pressed).magnitude() > f64::from(CLICK)
    }

    /// Follows a link if the pointer was not moved.
    pub fn finish_reading(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        self.reading.selecting = false;
        let clicked = position.filter(|position| !self.has_moved(*position));
        if self.reading.pressed.take().is_none() || self.has_read_text() {
            return;
        }
        if let Some(target) = clicked.and_then(|position| self.link_at(position, cx)) {
            self.go_to(&target, cx);
        }
    }

    pub fn has_read_text(&self) -> bool {
        let selected = self.reading.selected.as_ref();
        selected.is_some_and(|selected| !selected.range.is_empty())
    }

    pub fn read_text(&self) -> Option<String> {
        let selected = self.reading.selected.as_ref()?;
        let text = selected.content.text(selected.range.clone());
        (!text.is_empty()).then_some(text)
    }

    pub fn read_whole_page(&mut self, cx: &mut Context<Self>) {
        let page = self.current_page();
        let id = self.session.editor.ids()[page];
        self.reading.selected = self.content(page, cx).map(|content| Selected {
            page: id,
            from: [0.0, 0.0],
            range: 0..content.characters.len(),
            content,
        });
        cx.notify();
    }

    /// Returns whether there was something to forget.
    pub fn forget_read_text(&mut self) -> bool {
        self.reading.selected.take().is_some()
    }

    pub fn mark_text(&mut self, kind: Mark, cx: &mut Context<Self>) {
        let Some(selected) = self.reading.selected.take() else {
            return;
        };
        let Some(page) = self.session.editor.index_of(selected.page) else {
            return;
        };
        let options = &self.session.options;
        let color = match kind {
            Mark::Highlight => options.style(Tool::Highlighter).color,
            _ => options.style(Tool::Pen).color,
        };
        let strokes = mark(&selected.content.areas(selected.range), kind, color);
        let strokes = strokes.into_iter().map(Element::Stroke).map(Arc::new);
        self.session
            .editor
            .add(page, "Mark text", strokes.collect());
        cx.notify();
    }

    /// Areas of a page to emphasize, and their colors.
    pub fn read_areas(&self, page: PageId) -> Vec<(Rect, Rgba)> {
        let tinted = |color: u32, alpha: f32| {
            let color = opaque(Color::hex(color));
            Rgba { a: alpha, ..color }
        };
        let mut areas = vec![];
        if let Some(selected) = &self.reading.selected
            && selected.page == page
        {
            let color = tinted(0x3b82f6, 0.35);
            let selected = selected.content.areas(selected.range.clone());
            areas.extend(selected.into_iter().map(|area| (area, color)));
        }
        if let Some(search) = &self.reading.search {
            for (index, (own, found)) in search.found.iter().enumerate() {
                let color = if search.current == Some(index) {
                    tinted(0xff7a00, 0.55)
                } else {
                    tinted(0xffd400, 0.45)
                };
                if *own == page {
                    areas.extend(found.iter().map(|area| (*area, color)));
                }
            }
        }
        areas
    }

    // Searching

    pub fn show_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_typing(cx);
        let selected = self.read_text().filter(|text| !text.contains('\n'));
        if let Some(search) = &self.reading.search {
            let input = search.input.clone();
            input.update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        let input = cx.new(|cx| {
            let input = InputState::new(window, cx).placeholder(tr("Search"));
            input.default_value(selected.unwrap_or_default())
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let changes = |shell: &mut Self, _, event: &InputEvent, cx: &mut Context<Self>| match event
        {
            InputEvent::Change => shell.search(cx),
            InputEvent::PressEnter { shift, .. } => {
                shell.show_found(if *shift { -1 } else { 1 }, cx);
            }
            _ => {}
        };
        self.reading.search = Some(Search {
            _changes: cx.subscribe(&input, changes),
            input,
            query: String::new(),
            revision: 0,
            found: vec![],
            current: None,
            _task: Task::ready(()),
        });
        self.search(cx);
    }

    /// Returns whether there was a search.
    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_open = self.reading.search.take().is_some();
        if was_open {
            window.focus(&self.focus, cx);
            cx.notify();
        }
        was_open
    }

    /// Searches all pages, one after the other, so that thumbnails and the like do not wait for all.
    fn search(&mut self, cx: &mut Context<Self>) {
        let start = self.current_page();
        let Some(search) = &mut self.reading.search else {
            return;
        };
        let query = search.input.read(cx).value().to_string();
        search.query.clone_from(&query);
        search.revision = self.session.editor.revision();
        search.found.clear();
        search.current = None;
        let pages = self.session.editor.ids().to_vec();
        let task = cx.spawn(async move |this, cx| {
            // Waits for more letters.
            let pause = std::time::Duration::from_millis(150);
            cx.background_executor().timer(pause).await;
            if query.trim().is_empty() {
                return;
            }
            for (index, id) in pages.into_iter().enumerate() {
                let start_page = this.update(cx, |shell, _| {
                    let editor = &shell.session.editor;
                    let page = editor.pages().get(editor.index_of(id)?)?.clone();
                    let query = query.clone();
                    let find =
                        move |renderer: &mut vertex_render::Renderer| renderer.find(&page, &query);
                    Some(shell.artist.draw(find))
                });
                let found = match start_page {
                    Ok(Some(found)) => found.recv().await.unwrap_or_default(),
                    Ok(None) => continue,
                    Err(_) => return,
                };
                let add = |shell: &mut Self, cx: &mut Context<Self>| {
                    let Some(search) = &mut shell.reading.search else {
                        return;
                    };
                    let first = search.found.len();
                    let any = !found.is_empty();
                    search
                        .found
                        .extend(found.into_iter().map(|areas| (id, areas)));
                    if any && index >= start && search.current.is_none() {
                        search.current = Some(first);
                        shell.reveal_found(cx);
                    }
                    cx.notify();
                };
                if this.update(cx, add).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |shell, cx| {
                if let Some(search) = &mut shell.reading.search
                    && search.current.is_none()
                    && !search.found.is_empty()
                {
                    search.current = Some(0);
                    shell.reveal_found(cx);
                }
            });
        });
        if let Some(search) = &mut self.reading.search {
            search._task = task;
        }
        cx.notify();
    }

    pub fn show_found(&mut self, by: isize, cx: &mut Context<Self>) {
        let revision = self.session.editor.revision();
        let Some(search) = &mut self.reading.search else {
            return;
        };
        if search.revision != revision {
            return self.search(cx);
        }
        let count = search.found.len() as isize;
        if count > 0 {
            let current = search.current.map_or(0, |current| current as isize + by);
            search.current = Some(current.rem_euclid(count) as usize);
            self.reveal_found(cx);
        }
    }

    fn reveal_found(&mut self, cx: &mut Context<Self>) {
        let found = self.reading.search.as_ref();
        let found = found.and_then(|search| search.found.get(search.current?));
        let Some((page, areas)) = found else {
            return;
        };
        let (page, area) = (self.session.editor.index_of(*page), areas[0]);
        let Some(page) = page else {
            return;
        };
        let size = self.view.canvas.size;
        let corners = [[area.left, area.top], [area.right, area.bottom]];
        let is_visible = corners.iter().all(|corner| {
            let at = self.in_canvas(page, *corner);
            at.is_some_and(|at| {
                at.x >= px(0.0) && at.y >= px(0.0) && at.x < size.width && at.y < size.height
            })
        });
        if !is_visible {
            self.show_position(page, area.top - MARGIN, cx);
        }
        cx.notify();
    }

    pub fn search_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let search = self.reading.search.as_ref()?;
        let state = match search.current {
            Some(current) => format!("{} / {}", current + 1, search.found.len()),
            None if search.query.trim().is_empty() => String::new(),
            None => "0".to_owned(),
        };
        let button = |id: &'static str, icon: IconName, hint: SharedString| {
            new_button(id).ghost().small().icon(icon).tooltip(hint)
        };
        let theme = cx.theme();
        let bar = div()
            .absolute()
            .top_2()
            .right_4()
            .flex()
            .items_center()
            .gap_1()
            .p_1()
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .shadow_md()
            // Clicks are not meant for the page below.
            .occlude()
            .on_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    shell.close_search(window, cx);
                    cx.stop_propagation();
                }
            }));
        let input = div().w(px(220.0)).child(Input::new(&search.input).small());
        let state = div().min_w(px(48.0)).text_xs().text_center().child(state);
        let previous = button("previous-found", IconName::ChevronUp, tr("Previous match"));
        let previous = previous.on_click(cx.listener(|shell, _, _, cx| shell.show_found(-1, cx)));
        let next = button("next-found", IconName::ChevronDown, tr("Next match"));
        let next = next.on_click(cx.listener(|shell, _, _, cx| shell.show_found(1, cx)));
        let close = button("close-search", IconName::Close, tr("Close"));
        let close = close.on_click(cx.listener(|shell, _, window, cx| {
            shell.close_search(window, cx);
        }));
        Some(
            bar.child(input)
                .child(state)
                .child(previous)
                .child(next)
                .child(close),
        )
    }

    // Table of contents

    pub fn outline_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shell = cx.entity();
        let count = self.reading.outline.len();
        uniform_list("outline", count, move |range, _, cx| {
            let state = shell.read(cx);
            let hovered = cx.theme().accent;
            let entries = range.filter_map(|index| {
                let entry = state.reading.outline.get(index)?;
                let (shell, target) = (shell.clone(), entry.target.clone());
                Some(
                    div()
                        .id(("entry", index))
                        .w_full()
                        .h(px(26.0))
                        .pl(px(8.0 + 12.0 * entry.depth.min(8) as f32))
                        .pr_2()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .hover(|style| style.bg(hovered))
                        .child(div().truncate().text_xs().child(entry.title.clone()))
                        .on_click(move |_, _, cx| {
                            if let Some(target) = &target {
                                shell.update(cx, |shell, cx| shell.go_to(target, cx));
                            }
                        }),
                )
            });
            entries.collect::<Vec<_>>()
        })
        .flex_1()
    }
}

#[cfg(test)]
mod tests {
    use super::{Mark, is_harmless, mark};
    use vertex_xopp::{Color, Rect, Tool};

    #[test]
    fn marks_cover_the_text() {
        let area = Rect {
            left: 10.0,
            top: 20.0,
            right: 50.0,
            bottom: 30.0,
        };
        let marks = mark(&[area, area], Mark::Highlight, Color::BLACK);
        assert_eq!(marks.len(), 2);
        assert_eq!((marks[0].tool, marks[0].width), (Tool::Highlighter, 10.0));
        assert_eq!(marks[0].points, [[10.0, 25.0], [50.0, 25.0]]);
        let line = &mark(&[area], Mark::Underline, Color::BLACK)[0];
        assert!(line.tool == Tool::Pen && line.points[0][1] > 28.0);
    }

    #[test]
    fn links_cannot_start_programs() {
        assert!(is_harmless("https://example.org/a:b") && is_harmless("MAILTO:a@example.org"));
        for uri in [
            "file:///c:/a.exe",
            "c:/a.exe",
            "javascript:x",
            "",
            "ms-msdt:/x",
        ] {
            assert!(!is_harmless(uri), "{uri}");
        }
    }
}
