// SPDX-License-Identifier: AGPL-3.0-or-later
//! Recordings, and the elements that were created while they ran.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::*;
use vertex_audio::{AudioError, Player, Recorder, Source};
use vertex_xopp::{Audio, Element, Recording};

use crate::language::{tr, tr_with};
use crate::settings;
use crate::shell::Shell;

const STEP: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Sound {
    recorder: Option<Recorder>,
    player: Option<Player>,
    /// The element that the player was started for.
    from: Option<Audio>,
    /// Played if nothing is selected.
    last: Option<PathBuf>,
    /// Keeps the time in the status bar up to date.
    clock: Option<Task<()>>,
}

fn audio_of(element: &Element) -> Option<&Audio> {
    match element {
        Element::Stroke(stroke) => stroke.audio.as_ref(),
        Element::Text(text) => text.audio.as_ref(),
        _ => None,
    }
}

/// Xournal++ only stores names, which refer to its own folder of recordings.
fn find(
    name: &str,
    recordings: &[Recording],
    document: Option<&Path>,
    folder: Option<&Path>,
) -> Option<Source> {
    if let Some(recording) = recordings.iter().find(|recording| recording.name == name) {
        return Some(Source::Memory(recording.data.clone()));
    }
    let path = Path::new(name);
    let places = [document.and_then(Path::parent), folder];
    let places = places.into_iter().flatten();
    // Recordings may have been moved together with the document.
    let moved = places
        .clone()
        .filter_map(|place| Some(place.join(path.file_name()?)));
    let paths = places.map(|place| place.join(path)).chain(moved);
    paths
        .into_iter()
        .find(|path| path.is_file())
        .map(Source::File)
}

fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{:02}", seconds % 60)
    } else {
        format!("{minutes}:{:02}", seconds % 60)
    }
}

impl Shell {
    fn recordings(&self) -> Option<PathBuf> {
        let folder = self.settings.recordings.clone();
        folder.or_else(settings::recordings_directory)
    }

    pub fn is_recording(&self) -> bool {
        self.sound.recorder.is_some()
    }

    pub fn is_playing(&self) -> bool {
        let player = self.sound.player.as_ref();
        player.is_some_and(|player| !player.is_paused())
    }

    pub fn has_player(&self) -> bool {
        self.sound.player.is_some()
    }

    fn chosen_audio(&self) -> Option<&Audio> {
        let elements = &self.session.chosen()?.selection.elements;
        elements.iter().find_map(|element| audio_of(element))
    }

    pub fn can_play(&self) -> bool {
        !self.is_recording()
            && (self.has_player() || self.sound.last.is_some() || self.chosen_audio().is_some())
    }

    pub fn toggle_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_recording() {
            self.stop_recording(window, cx);
            return;
        }
        self.stop_playing(cx);
        match self.start_recording() {
            Ok(()) => self.start_clock(cx),
            Err(error) => {
                let message = tr("Cannot record");
                self.show_error(format!("{message}\n{error}"), window, cx);
            }
        }
        cx.notify();
    }

    fn start_recording(&mut self) -> Result<(), AudioError> {
        let missing = std::io::ErrorKind::NotFound;
        let folder = self.recordings().ok_or(std::io::Error::from(missing))?;
        std::fs::create_dir_all(&folder)?;
        let name = jiff::ZonedDateTime::now().strftime("%Y-%m-%d_%H-%M-%S.ogg");
        let path = std::path::absolute(folder.join(name.to_string()))?;
        let recorder = Recorder::start(&path)?;
        let name = path.to_string_lossy().into_owned();
        self.session.recording = Some((name, recorder.started));
        self.sound.last = Some(path);
        self.sound.recorder = Some(recorder);
        Ok(())
    }

    fn stop_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session.recording = None;
        let Some(recorder) = self.sound.recorder.take() else {
            return;
        };
        match (recorder.finish(), &self.sound.last) {
            (Ok(()), Some(path)) => self.status = tr_with("Recorded {}", path.display()),
            (Ok(()), None) => {}
            (Err(error), _) => {
                let message = tr("The recording is incomplete");
                self.show_error(format!("{message}\n{error}"), window, cx);
            }
        }
        cx.notify();
    }

    /// Completes the recording before the document or the application is closed.
    pub fn silence(&mut self) {
        self.session.recording = None;
        self.sound = Sound::default();
    }

    /// Pauses, continues, or starts with what is selected.
    pub fn play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_recording() {
            return;
        }
        let chosen = self.chosen_audio().cloned();
        let changed = chosen.is_some() && chosen != self.sound.from;
        if let Some(player) = self.sound.player.as_ref().filter(|_| !changed) {
            player.pause(!player.is_paused());
            return cx.notify();
        }
        let (source, position) = match (&chosen, &self.sound.last) {
            (Some(audio), _) => {
                let editor = &self.session.editor;
                let recordings = &editor.document().recordings;
                let folder = self.recordings();
                let source = find(&audio.file, recordings, editor.path(), folder.as_deref());
                let Some(source) = source else {
                    let message = tr_with("The recording {} is missing", &audio.file);
                    return self.show_error(message, window, cx);
                };
                (source, Duration::from_millis(audio.timestamp_ms))
            }
            (None, Some(last)) => (Source::File(last.clone()), Duration::ZERO),
            (None, None) => return,
        };
        self.stop_playing(cx);
        match Player::start(&source, position) {
            Ok(player) => {
                self.sound.player = Some(player);
                self.sound.from = chosen;
                self.start_clock(cx);
            }
            Err(error) => {
                let message = tr("Cannot play the recording");
                self.show_error(format!("{message}\n{error}"), window, cx);
            }
        }
        cx.notify();
    }

    pub fn stop_playing(&mut self, cx: &mut Context<Self>) {
        (self.sound.player, self.sound.from) = (None, None);
        cx.notify();
    }

    pub fn skip(&mut self, forwards: bool, cx: &mut Context<Self>) {
        if let Some(player) = &self.sound.player {
            let position = player.position();
            player.seek(if forwards {
                position + STEP
            } else {
                position.saturating_sub(STEP)
            });
            cx.notify();
        }
    }

    fn start_clock(&mut self, cx: &mut Context<Self>) {
        let clock = cx.spawn(async move |this, cx| {
            loop {
                let pause = Duration::from_millis(250);
                cx.background_executor().timer(pause).await;
                let tick = this.update(cx, |shell, cx| {
                    let sound = &mut shell.sound;
                    if sound.player.as_ref().is_some_and(Player::is_finished) {
                        (sound.player, sound.from) = (None, None);
                    }
                    cx.notify();
                    sound.player.is_some() || sound.recorder.is_some()
                });
                if !matches!(tick, Ok(true)) {
                    break;
                }
            }
        });
        self.sound.clock = Some(clock);
    }

    /// For the status bar.
    pub fn sound_state(&self) -> Option<String> {
        if let Some(recorder) = &self.sound.recorder {
            let time = clock(recorder.started.elapsed());
            return Some(tr_with("Recording {}", time).to_string());
        }
        let player = self.sound.player.as_ref()?;
        let position = clock(player.position());
        let time = match player.length {
            Some(length) => format!("{position} / {}", clock(length)),
            None => position,
        };
        let state = if player.is_paused() {
            tr_with("Paused {}", time)
        } else {
            tr_with("Playing {}", time)
        };
        Some(state.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::{Source, clock, find};
    use std::sync::Arc;
    use std::time::Duration;
    use vertex_xopp::Recording;

    #[test]
    fn times_are_readable() {
        assert_eq!(clock(Duration::from_millis(65_900)), "1:05");
        assert_eq!(clock(Duration::from_secs(3_725)), "1:02:05");
    }

    #[test]
    fn recordings_are_found_where_they_may_be() {
        let folder = std::env::temp_dir().join(format!("vertex-sound-{}", std::process::id()));
        let notes = folder.join("notes");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(folder.join("a.ogg"), "").unwrap();
        std::fs::write(notes.join("b.ogg"), "").unwrap();
        let document = notes.join("note.xopp");
        let embedded = [Recording {
            name: "c.ogg".into(),
            data: Arc::new(vec![]),
        }];
        let find = |name: &str| find(name, &embedded, Some(&document), Some(&folder));
        let is_file = |name: &str, expected: &std::path::Path| match find(name) {
            Some(Source::File(path)) => path == expected,
            _ => false,
        };
        assert!(matches!(find("c.ogg"), Some(Source::Memory(_))));
        assert!(is_file("a.ogg", &folder.join("a.ogg")));
        assert!(is_file("b.ogg", &notes.join("b.ogg")));
        // The folder that it was recorded to is gone.
        assert!(is_file("/gone/a.ogg", &folder.join("a.ogg")));
        assert!(find("missing.ogg").is_none() && find("").is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
