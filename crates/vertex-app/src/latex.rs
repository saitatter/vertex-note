// SPDX-License-Identifier: AGPL-3.0-or-later
//! Formulas, which an installed LaTeX translates.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gpui::*;
use gpui_component::ActiveTheme;
use gpui_component::input::{Textarea, TextareaState};
use vertex_edit::PageId;
use vertex_xopp::{Color, Element, Rect, Tex};

use crate::language::{tr, tr_with};
use crate::shell::Shell;

/// Shared with the C++ application.
const TEMPLATE: &str = include_str!("../../../resources/default_template.tex");
const PATIENCE: Duration = Duration::from_secs(60);
const DEFAULT: &str = "x^2";

/// Splits a command into the program and its arguments. Quotes keep spaces together.
fn split(command: &str) -> Vec<String> {
    let mut words = vec![];
    let mut word = None;
    let mut quote = None;
    for letter in command.chars() {
        match (letter, quote) {
            (letter, Some(end)) if letter == end => quote = None,
            ('"' | '\'', None) => {
                quote = Some(letter);
                word.get_or_insert_with(String::new);
            }
            (letter, None) if letter.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_with(String::new).push(letter),
        }
    }
    words.extend(word);
    words
}

/// Fills in the placeholders of a template. Lines like `%xpp:name=value` set further ones.
fn fill(template: &str, source: &str, color: Color) -> String {
    let mut values = vec![];
    let mut body = vec![];
    for line in source.lines() {
        match line.strip_prefix("%xpp:").and_then(|l| l.split_once('=')) {
            Some((name, value)) => {
                values.push((name.trim().to_uppercase(), value.trim().to_owned()));
            }
            None => body.push(line),
        }
    }
    let color = format!("{:02x}{:02x}{:02x}", color.r, color.g, color.b);
    // Found first, as they cannot be changed.
    values.insert(0, ("TOOL_INPUT".to_owned(), body.join("\n")));
    values.insert(1, ("TEXT_COLOR".to_owned(), color));
    let mut filled = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("%%XPP_") {
        let after = &rest[start + 6..];
        let Some(length) = after.find("%%") else {
            break;
        };
        filled.push_str(&rest[..start]);
        let value = values.iter().find(|(name, _)| *name == after[..length]);
        filled.push_str(value.map_or("", |(_, value)| value));
        rest = &after[length + 2..];
    }
    filled + rest
}

/// What LaTeX complained about, without everything else that it writes.
fn complaints(log: &str) -> String {
    let lines: Vec<_> = log.lines().collect();
    if log.contains("vertexnote:blankformula") {
        return tr("The formula is empty").to_string();
    }
    let first = lines.iter().position(|line| line.starts_with('!'));
    let shown = match first {
        Some(first) => &lines[first..(first + 8).min(lines.len())],
        None => &lines[lines.len().saturating_sub(8)..],
    };
    shown.join("\n")
}

/// Removed together with everything in it.
struct Workspace(PathBuf);

impl Workspace {
    fn new() -> std::io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("vertexnote-latex-{}-{count}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        fs::create_dir(&directory)?;
        Ok(Self(directory))
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(command: &str, directory: &Path) -> Result<(), String> {
    let words = split(command);
    let (program, arguments) = words.split_first().ok_or(tr("There is no LaTeX command"))?;
    let log = directory.join("output.txt");
    let output = File::create(&log).map_err(|error| error.to_string())?;
    let errors = output.try_clone().map_err(|error| error.to_string())?;
    let mut command = Command::new(program);
    command
        .args(arguments.iter().map(|word| word.replace("{}", "tex.tex")))
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(errors);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Otherwise, a console appears for a moment.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut process = command.spawn().map_err(|error| {
        let message = tr_with("{} cannot be started. Is LaTeX installed?", program);
        format!("{message}\n{error}")
    })?;
    let start = Instant::now();
    loop {
        match process.try_wait().map_err(|error| error.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(_) => {
                let log = fs::read(&log).unwrap_or_default();
                return Err(complaints(&String::from_utf8_lossy(&log)));
            }
            None if start.elapsed() > PATIENCE => {
                let _ = process.kill();
                let _ = process.wait();
                return Err(tr("LaTeX did not finish").to_string());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Returns a PDF with nothing but the formula, and its size.
fn translate(
    command: &str,
    template: Option<&Path>,
    source: &str,
    color: Color,
) -> Result<(Vec<u8>, [f64; 2]), String> {
    let template = match template {
        Some(path) => {
            fs::read_to_string(path).map_err(|error| format!("{}\n{error}", path.display()))?
        }
        None => TEMPLATE.to_owned(),
    };
    let workspace = Workspace::new().map_err(|error| error.to_string())?;
    let file = workspace.0.join("tex.tex");
    fs::write(file, fill(&template, source, color)).map_err(|error| error.to_string())?;
    run(command, &workspace.0)?;
    let pdf = fs::read(workspace.0.join("tex.pdf")).map_err(|error| error.to_string())?;
    let pdf = Arc::new(pdf);
    let sizes = vertex_render::pdf_pages(&pdf).unwrap_or_default();
    let size = sizes.first().ok_or(tr("This is not a usable PDF"))?;
    Ok((Arc::unwrap_or_clone(pdf), *size))
}

/// The page and the formula that is edited.
type Original = (PageId, Arc<Element>);

impl Shell {
    fn chosen_formula(&self) -> Option<Original> {
        let selection = &self.session.chosen()?.selection;
        match &selection.elements[..] {
            [element] if matches!(**element, Element::Tex(_)) => {
                Some((selection.page, element.clone()))
            }
            _ => None,
        }
    }

    pub fn has_formula(&self) -> bool {
        self.chosen_formula().is_some()
    }

    pub fn insert_formula(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_for_formula(DEFAULT.into(), None, None, window, cx);
    }

    pub fn edit_formula(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(original) = self.chosen_formula() else {
            return;
        };
        if let Element::Tex(tex) = &*original.1 {
            let source = tex.source.clone();
            self.ask_for_formula(source, Some(original), None, window, cx);
        }
    }

    fn ask_for_formula(
        &mut self,
        source: String,
        original: Option<Original>,
        problem: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .default_value(source)
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let field = input.clone();
        self.ask(
            tr("Formula"),
            move |cx| {
                let mut rows = vec![Textarea::new(&field).into_any_element()];
                if let Some(problem) = &problem {
                    let problem = div()
                        .text_xs()
                        .font_family("monospace")
                        .text_color(cx.theme().danger)
                        .child(problem.clone());
                    rows.push(problem.into_any_element());
                }
                rows
            },
            move |shell, window, cx| {
                let source = input.read(cx).value().to_string();
                if source.trim().is_empty() {
                    return false;
                }
                shell.translate_formula(source, original.clone(), window, cx);
                true
            },
            window,
            cx,
        );
    }

    fn translate_formula(
        &mut self,
        source: String,
        original: Option<Original>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = self.settings.latex.clone();
        let template = self.settings.latex_template.clone();
        let color = self.session.options.style(vertex_edit::Tool::Text).color;
        let (page, center) = self.center();
        let page = self.session.editor.ids()[page];
        self.status = tr("Translating the formula");
        let formula = source.clone();
        let result = cx
            .background_executor()
            .spawn(async move { translate(&command, template.as_deref(), &formula, color) });
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = result.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.status = "".into();
                match result {
                    Ok((data, size)) => {
                        let tex = Tex {
                            rect: Rect::default(),
                            source,
                            data,
                        };
                        shell.place_formula(tex, size, original, page, center);
                    }
                    Err(problem) => {
                        shell.ask_for_formula(source, original, Some(problem.into()), window, cx);
                    }
                }
                cx.notify();
            });
        });
        self.translating = Some(task);
        cx.notify();
    }

    fn place_formula(
        &mut self,
        mut tex: Tex,
        [width, height]: [f64; 2],
        original: Option<Original>,
        page: PageId,
        center: [f64; 2],
    ) {
        if let Some((page, element)) = original
            && let Element::Tex(old) = &*element
            && let Some(page) = self.session.editor.index_of(page)
        {
            let own = |other: &Element| std::ptr::eq(other, &*element);
            if let Some(at) = self.session.editor.find(page, own) {
                // Keeps formulas as large as they were made.
                let data = Arc::new(old.data.clone());
                let natural = vertex_render::pdf_pages(&data);
                let natural = natural.and_then(|sizes| Some(sizes.first()?[1]));
                let scale =
                    natural.map_or(1.0, |natural| (old.rect.bottom - old.rect.top) / natural);
                let scale = if scale.is_finite() && scale > 0.0 {
                    scale
                } else {
                    1.0
                };
                tex.rect = Rect {
                    left: old.rect.left,
                    top: old.rect.top,
                    right: old.rect.left + width * scale,
                    bottom: old.rect.top + height * scale,
                };
                self.session.escape();
                let tex = Arc::new(Element::Tex(tex));
                return self.session.editor.replace("Edit formula", at, vec![tex]);
            }
        }
        if let Some(page) = self.session.editor.index_of(page) {
            (tex.rect.right, tex.rect.bottom) = (width, height);
            self.session
                .paste(page, Some(center), vec![Element::Tex(tex)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TEMPLATE, complaints, fill, split, translate};
    use vertex_xopp::Color;

    #[test]
    fn commands_are_split() {
        let words = split(r#"  "C:\Program Files\tex" -a  '' {}"#);
        assert_eq!(words, [r"C:\Program Files\tex", "-a", "", "{}"]);
        assert!(split(" ").is_empty());
    }

    #[test]
    fn templates_are_filled() {
        let template =
            "a %%XPP_TOOL_INPUT%% %%XPP_TEXT_COLOR%% %%XPP_SIZE%%%%XPP_NONE%% 100%% %%XPP_";
        let source = "%xpp:size= 12 \n%xpp:tool_input=no\nx %%XPP_SIZE%%\n+ 1";
        let filled = fill(template, source, Color::hex(0x00ff0a));
        assert_eq!(filled, "a x %%XPP_SIZE%%\n+ 1 00ff0a 12 100%% %%XPP_");
        assert!(!fill(TEMPLATE, "x", Color::BLACK).contains("%%XPP_"));
    }

    #[test]
    fn problems_are_reported() {
        let log = "This is pdfTeX\n(tex.tex\n! Undefined control sequence.\nl.31 \\foo";
        assert_eq!(complaints(log), "! Undefined control sequence.\nl.31 \\foo");
        let failed = translate("vertexnote-no-such-program {}", None, "x", Color::BLACK);
        assert!(failed.unwrap_err().contains("vertexnote-no-such-program"));
    }

    /// Only where LaTeX is installed.
    #[test]
    #[ignore = "needs LaTeX"]
    fn formulas_are_translated() {
        let command = crate::settings::Settings::default().latex;
        let (pdf, [width, height]) =
            translate(&command, None, r"\frac{a}{b}", Color::BLACK).unwrap();
        assert!(pdf.starts_with(b"%PDF") && width > 5.0 && height > 10.0);
        let wrong = translate(&command, None, r"\nonsense", Color::BLACK).unwrap_err();
        assert!(wrong.contains("Undefined control sequence"), "{wrong}");
    }
}
