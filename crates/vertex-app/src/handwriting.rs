// SPDX-License-Identifier: AGPL-3.0-or-later
//! Turns handwriting into text. Windows does the reading, with the languages that are installed there. The other
//! systems have nothing comparable.

use std::sync::LazyLock;
use std::time::Duration;

use gpui::*;
use gpui_component::notification::Notification;
use vertex_edit::{Recognize, Selection, Tool, Word};
use vertex_xopp::Element;

use crate::language::tr;
use crate::shell::Shell;

/// How long the pen has to rest before what it wrote is read.
const PAUSE: Duration = Duration::from_millis(900);

/// Whether there is anything that can read.
pub fn is_available() -> bool {
    static AVAILABLE: LazyLock<bool> = LazyLock::new(ink::is_available);
    *AVAILABLE
}

/// The name of the current language in English.
fn language() -> Option<&'static str> {
    match crate::language::current() {
        "ro" => Some("Romanian"),
        _ => None,
    }
}

impl Shell {
    /// Reads what was written with the recognizer once the pen rests.
    pub fn await_handwriting(&mut self, cx: &mut Context<Self>) {
        let wanted = self.session.options.recognize != Recognize::Shapes;
        if self.session.tool() != Tool::Recognizer || !wanted || !is_available() {
            return;
        }
        // Replacing the task starts the pause again.
        self.reading_ink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PAUSE).await;
                let written = this.update(cx, |shell, _| {
                    (!shell.session.is_busy()).then(|| shell.session.take_written())
                });
                match written {
                    Ok(None) => continue,
                    Ok(Some(Some(written))) => {
                        let _ = this.update(cx, |shell, cx| shell.read_ink(written, false, cx));
                    }
                    _ => {}
                }
                break;
            }
        }));
    }

    /// The selected strokes, unless something else is selected too.
    fn chosen_ink(&self) -> Option<Selection> {
        let selection = &self.session.chosen()?.selection;
        let ink = |element: &std::sync::Arc<Element>| matches!(**element, Element::Stroke(_));
        selection
            .elements
            .iter()
            .all(ink)
            .then(|| selection.clone())
    }

    pub fn can_read_ink(&self) -> bool {
        self.chosen_ink().is_some() && is_available()
    }

    pub fn convert_to_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.chosen_ink() {
            _ if !is_available() => {
                let message = tr("No handwriting recognition is installed on this system");
                self.notify_user(Notification::info(message), window, cx);
            }
            Some(ink) => self.read_ink(ink, true, cx),
            None => {
                let message = tr("Select handwriting first");
                self.notify_user(Notification::info(message), window, cx);
            }
        }
    }

    fn read_ink(&mut self, ink: Selection, choose: bool, cx: &mut Context<Self>) {
        let points = ink.elements.iter().map(|element| match &**element {
            Element::Stroke(stroke) => stroke.points.clone(),
            _ => vec![],
        });
        let points: Vec<_> = points.collect();
        let language = language();
        let words = cx.background_spawn(async move { ink::read(&points, language) });
        cx.spawn(async move |this, cx| {
            let words = words.await;
            let _ = this.update(cx, |shell, cx| {
                let texts = match &words {
                    Ok(words) => shell.session.replace_written(&ink, words),
                    Err(error) => {
                        shell.status = error.clone().into();
                        None
                    }
                };
                match texts {
                    Some(texts) if choose => shell.session.choose(Some(texts)),
                    None if words.is_ok() => shell.status = tr("No text was recognized"),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(not(windows))]
mod ink {
    use super::Word;

    pub fn is_available() -> bool {
        false
    }

    pub fn read(_: &[Vec<[f64; 2]>], _: Option<&str>) -> Result<Vec<Word>, String> {
        Ok(vec![])
    }
}

#[cfg(windows)]
mod ink {
    use windows::Foundation::Point;
    use windows::UI::Input::Inking::{InkManager, InkRecognitionTarget, InkStrokeBuilder};
    use windows::core::Result;
    use windows_collections::IIterable;

    use super::Word;

    /// Windows expects 96 units per inch.
    const SCALE: f64 = 96.0 / 72.0;

    pub fn is_available() -> bool {
        let count = || InkManager::new()?.GetRecognizers()?.Size();
        count().unwrap_or(0) > 0
    }

    /// The names contain the language in English, which is all there is to tell them apart.
    fn choose(manager: &InkManager, language: Option<&str>) -> Result<()> {
        let Some(language) = language else {
            return Ok(());
        };
        for recognizer in manager.GetRecognizers()? {
            if recognizer.Name()?.to_string().contains(language) {
                return manager.SetDefaultRecognizer(&recognizer);
            }
        }
        Ok(())
    }

    fn words(strokes: &[Vec<[f64; 2]>], language: Option<&str>) -> Result<Vec<Word>> {
        let manager = InkManager::new()?;
        choose(&manager, language)?;
        let builder = InkStrokeBuilder::new()?;
        let mut ids = vec![];
        for (index, points) in strokes.iter().enumerate() {
            let points = points.iter().map(|[x, y]| Point {
                X: (x * SCALE) as f32,
                Y: (y * SCALE) as f32,
            });
            let points: Vec<_> = points.collect();
            if points.is_empty() {
                continue;
            }
            let stroke = builder.CreateStroke(&IIterable::from(points))?;
            manager.AddStroke(&stroke)?;
            ids.push((stroke.Id()?, index));
        }
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let mut words = vec![];
        for result in manager.RecognizeAsync(InkRecognitionTarget::All)?.join()? {
            let Ok(text) = result.GetTextCandidates()?.GetAt(0) else {
                continue;
            };
            let mut own = vec![];
            for stroke in result.GetStrokes()? {
                let id = stroke.Id()?;
                let found = ids.iter().find(|(other, _)| *other == id);
                own.extend(found.map(|(_, index)| *index));
            }
            words.push(Word {
                text: text.to_string(),
                strokes: own,
            });
        }
        Ok(words)
    }

    /// Reads strokes in page units. Takes a moment, so not on the thread of the window.
    pub fn read(
        strokes: &[Vec<[f64; 2]>],
        language: Option<&str>,
    ) -> std::result::Result<Vec<Word>, String> {
        words(strokes, language).map_err(|error| error.message())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{ink, is_available};
    use std::f64::consts::TAU;

    /// Servers may come without recognizers.
    #[test]
    fn digits_are_read() {
        if !is_available() {
            return;
        }
        let circle = (0..=30).map(|i| f64::from(i) * TAU / 30.0);
        let strokes = [
            vec![[10.0, 10.0], [10.0, 25.0], [10.0, 40.0]],
            circle
                .map(|a| [30.0 + 8.0 * a.sin(), 25.0 - 15.0 * a.cos()])
                .collect(),
            vec![[50.0, 12.0], [62.0, 12.0], [54.0, 40.0]],
        ];
        let words = ink::read(&strokes, None).unwrap();
        assert_eq!(words.len(), 1);
        assert_eq!(words[0].text, "107");
        assert_eq!(words[0].strokes, [0, 1, 2]);
        // Languages that are not installed do not matter.
        assert_eq!(ink::read(&strokes, Some("Klingon")).unwrap(), words);
        assert_eq!(ink::read(&[], None), Ok(vec![]));
    }
}
