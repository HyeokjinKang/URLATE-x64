//! What the shortcuts and the buttons of the editor do.

use super::{CLIPBOARD_FILE, Editor, Leave, Mode, TOAST_MS, ask_to_leave};
use crate::app::Game;
use crate::keys;
use crate::platform::storage::write_whole;
use crate::ui::toast::Kind as ToastKind;
use urlate_core::editor::{Axis, KINDS, Kind, MirrorError};

const SPLITS: [u32; 10] = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32];
/// The button only offers the first of them
const BUTTON_SPLITS: usize = 6;
const MODES: [(u16, Mode); 3] = [(keys::ONE, Mode::Move), (keys::TWO, Mode::Select), (keys::THREE, Mode::Add)];

fn elements(game: &Game, count: usize) -> String {
    let key = if count == 1 { "editor_toast_elements_one" } else { "editor_toast_elements_other" };
    game.lang.get(key).replace("{n}", &count.to_string())
}

/// A name that Windows allows for a file.
fn file_name(track: &str) -> String {
    let name: String =
        track.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    format!("{}.json", name.trim_end_matches(['.', ' ']))
}

impl Editor {
    /* ---- Keys ------------------------------------------------------------------- */

    pub(super) fn run_shortcuts(&mut self, game: &mut Game, layout: &super::Layout) -> Option<Leave> {
        let (is_ctrl, is_shift) = (game.ui.is_ctrl_down, game.ui.is_shift_down);
        let is_key = |game: &Game, vk: u16| game.ui.is_key(vk);
        let repeats = |game: &Game, vk: u16| game.ui.is_key_or_repeat(vk);

        if is_ctrl {
            if is_key(game, keys::S) {
                self.save(game, is_shift);
            }
            if repeats(game, keys::Z) {
                self.step_history(!is_shift);
            }
            if is_key(game, keys::P) {
                return Some(self.test(game, is_shift));
            }
            if is_key(game, keys::C) {
                self.copy(game);
            }
            if is_key(game, keys::X) {
                self.cut(game);
            }
            if repeats(game, keys::V) {
                self.paste(game);
            }
            if repeats(game, keys::D) {
                self.duplicate(game);
            }
            if is_key(game, keys::A) {
                let filter = self.filter;
                self.doc.select_all(|kind| filter.is_none_or(|shown| shown == kind));
                self.follow_selection();
            }
        } else {
            if is_key(game, keys::C) {
                self.has_circle = !self.has_circle;
            }
            if is_key(game, keys::V) {
                self.mirror(game, &[Axis::Y]);
            }
            if is_key(game, keys::H) {
                self.mirror(game, &[Axis::X]);
            }
            if is_key(game, keys::R) {
                self.mirror(game, &[Axis::X, Axis::Y]);
            }
            if is_key(game, keys::A) {
                self.toggle_auto();
            }
            if is_key(game, keys::G) {
                self.has_grid = !self.has_grid;
            }
            if is_key(game, keys::T) {
                self.has_magnet = !self.has_magnet;
            }
            if is_key(game, keys::B) {
                self.has_metronome = !self.has_metronome;
            }
        }

        if is_key(game, keys::SPACE) || is_key(game, keys::K) {
            self.play_or_pause(game);
        }
        for (vk, mode) in MODES {
            if is_key(game, vk) {
                self.mode = mode;
            }
        }
        if is_key(game, keys::TAB) {
            self.cycle_filter(!is_shift);
        }
        for (vk, is_forward) in [(keys::LEFT, false), (keys::RIGHT, true)] {
            if !repeats(game, vk) {
                continue;
            }
            if game.ui.is_alt_down {
                self.doc.nudge(is_forward, f64::from(self.split));
            } else {
                self.step_time(game, is_forward, self.split);
            }
        }
        for (vk, is_forward) in [(keys::J, false), (keys::L, true)] {
            if repeats(game, vk) {
                self.step_time(game, is_forward, 1);
            }
        }
        for (vk, is_down) in [(keys::UP, false), (keys::DOWN, true)] {
            if repeats(game, vk) {
                self.step_rows(layout, is_down);
            }
        }
        if is_key(game, keys::DELETE) || is_key(game, keys::BACKSPACE) {
            self.delete(game);
        }
        if is_key(game, keys::SLASH) {
            self.cycle_split(is_shift, SPLITS.len());
        }
        for (vk, is_in) in [(keys::MINUS, false), (keys::EQUALS, true)] {
            if repeats(game, vk) {
                self.step_zoom(is_in);
            }
        }
        for (vk, step) in [(keys::COMMA, -0.25), (keys::PERIOD, 0.25)] {
            if is_key(game, vk) {
                self.step_rate(game, step);
            }
        }
        if self.mode == Mode::Add && is_key(game, keys::ALT) {
            self.note_kind = (self.note_kind + 1) % 3;
        }
        if is_key(game, keys::ESCAPE) {
            self.escape(game);
        }
        None
    }

    fn escape(&mut self, game: &mut Game) {
        if self.doc.selected_count() > 0 || self.is_panel_open {
            self.doc.clear_selection();
            self.is_panel_open = false;
        } else if self.song.is_playing() {
            self.song.pause(game);
        } else {
            self.show_first_row();
            self.song.stop(game);
        }
    }

    /* ---- Playing ------------------------------------------------------------------ */

    pub(super) fn play_or_pause(&mut self, game: &mut Game) {
        if self.song.is_playing() {
            self.song.pause(game);
        } else {
            self.field.start_playing();
            self.song.play(game);
        }
    }

    pub(super) fn step_rate(&mut self, game: &Game, step: f64) {
        let rate = self.song.rate() + step;
        let rate = if rate > 2.0 {
            0.25
        } else if rate < 0.25 {
            2.0
        } else {
            rate
        };
        self.song.set_rate(game, rate);
    }

    pub(super) fn toggle_auto(&mut self) {
        self.is_auto = !self.is_auto;
        self.field.restart_preview();
    }

    /* ---- View ------------------------------------------------------------------------ */

    pub(super) fn click_split(&mut self, is_back: bool) {
        self.cycle_split(is_back, BUTTON_SPLITS);
    }

    fn cycle_split(&mut self, is_back: bool, count: usize) {
        let steps = &SPLITS[..count];
        self.split = if is_back {
            steps.iter().rev().find(|step| **step < self.split).copied().unwrap_or(steps[count - 1])
        } else {
            steps.iter().find(|step| **step > self.split).copied().unwrap_or(steps[0])
        };
    }

    pub(super) fn set_filter(&mut self, filter: Option<Kind>) {
        let had_primary = self.doc.primary().is_some();
        self.filter = filter;
        self.doc.deselect_hidden(|kind| filter.is_none_or(|shown| shown == kind));
        if had_primary {
            self.follow_selection();
        }
        self.show_first_row();
    }

    fn cycle_filter(&mut self, is_forward: bool) {
        let at = self.filter.map_or(0, |kind| kind as usize + 1);
        let next = (at + if is_forward { 1 } else { KINDS.len() }) % (KINDS.len() + 1);
        self.set_filter(next.checked_sub(1).map(|i| KINDS[i]));
    }

    /* ---- Editing ----------------------------------------------------------------------- */

    fn step_history(&mut self, is_undo: bool) {
        if is_undo {
            self.doc.undo();
        } else {
            self.doc.redo();
        }
        self.is_panel_open = false;
    }

    fn keep_clipboard(&self, game: &Game) {
        if let Some(clipboard) = self.doc.clipboard() {
            game.storage().save(CLIPBOARD_FILE, clipboard);
        }
    }

    fn tell_count(&self, game: &mut Game, title: &str, message: &str, count: usize) {
        let message = game.lang.get(message).replace("{count}", &elements(game, count));
        let title = game.lang.get(title);
        game.toasts.show(game.now, ToastKind::Success, title, &message, Some(TOAST_MS));
    }

    pub(super) fn copy(&mut self, game: &mut Game) {
        match self.doc.copy() {
            0 => self.toast(game, ToastKind::Warning, "editor_toast_copy_failed", "editor_toast_nothing_selected"),
            count => {
                self.keep_clipboard(game);
                self.tell_count(game, "editor_toast_copy", "editor_toast_copied", count);
            }
        }
    }

    fn cut(&mut self, game: &mut Game) {
        match self.doc.copy() {
            0 => self.toast(game, ToastKind::Warning, "editor_toast_cut_failed", "editor_toast_nothing_selected"),
            count => {
                self.keep_clipboard(game);
                self.delete(game);
                self.tell_count(game, "editor_toast_cut", "editor_toast_cut_done", count);
            }
        }
    }

    pub(super) fn paste(&mut self, game: &mut Game) {
        let Some(pasted) = self.doc.paste(self.beats()) else {
            self.toast(game, ToastKind::Warning, "editor_toast_paste_failed", "editor_toast_nothing_copied");
            return;
        };
        self.follow_selection();
        self.tell_count(game, "editor_toast_paste", "editor_toast_pasted", pasted.count);
        if pasted.unlinked > 0 {
            let key = if pasted.unlinked > 1 { "editor_toast_unlinked_other" } else { "editor_toast_unlinked_one" };
            let message = game.lang.get(key).replace("{n}", &pasted.unlinked.to_string());
            let title = game.lang.get("editor_toast_paste");
            game.toasts.show(game.now, ToastKind::Warning, title, &message, Some(TOAST_MS));
        }
    }

    fn duplicate(&mut self, game: &mut Game) {
        match self.doc.duplicate(f64::from(self.split)) {
            0 => self.toast(game, ToastKind::Warning, "editor_toast_duplicate_failed", "editor_toast_nothing_selected"),
            count => {
                self.follow_selection();
                self.tell_count(game, "editor_toast_duplicate", "editor_toast_duplicated", count);
            }
        }
    }

    pub(super) fn delete(&mut self, game: &mut Game) {
        if self.doc.selected_count() == 0 {
            return;
        }
        for index in self.doc.delete_selected() {
            let message = game.lang.get("editor_toast_trigger_deleted_message").replace("{i}", &index.to_string());
            let title = game.lang.get("editor_toast_trigger_deleted");
            game.toasts.show(game.now, ToastKind::Warning, title, &message, Some(TOAST_MS));
        }
        self.follow_selection();
    }

    fn mirror(&mut self, game: &mut Game, axes: &[Axis]) {
        let message = match self.doc.mirror(axes) {
            Ok(()) => return,
            Err(MirrorError::NothingSelected) => "editor_toast_reflection_none",
            Err(MirrorError::OnlyTriggers) => "editor_toast_reflection_triggers",
        };
        self.toast(game, ToastKind::Warning, "editor_toast_reflection_failed", message);
    }

    /* ---- File ---------------------------------------------------------------------------- */

    pub(super) fn save(&mut self, game: &mut Game, is_as: bool) {
        if self.picking.is_some() {
            return;
        }
        if is_as || self.path.is_none() {
            let name =
                self.path.as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned());
            self.picking = Some(game.pick_file(Some(name.unwrap_or_else(|| file_name(&self.track.name)))));
        } else {
            self.write(game);
        }
    }

    /// Write the chart to its file.
    pub(super) fn write(&mut self, game: &mut Game) {
        let Some(path) = &self.path else { return };
        let json = self.doc.pattern().to_json();
        match write_whole(path, json.as_bytes()) {
            Ok(()) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let message = game.lang.get("editor_toast_saved_to").replace("{name}", &name);
                let title = game.lang.get("editor_toast_save");
                game.toasts.show(game.now, ToastKind::Success, title, &message, Some(TOAST_MS));
                self.doc.mark_saved(json);
                self.seen = super::Seen { revision: self.doc.revision(), is_unsaved: false };
                self.forget_draft(game);
            }
            Err(error) => {
                let title = game.lang.get("editor_toast_save_failed");
                game.toasts.show(game.now, ToastKind::Error, title, &error.to_string(), Some(TOAST_MS));
            }
        }
    }

    pub(super) fn leave(&mut self, game: &mut Game) -> Option<Leave> {
        if self.is_unsaved() {
            ask_to_leave(game, "editor main");
            return None;
        }
        self.song.pause(game);
        Some(Leave::Main)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_gives_a_file_name_windows_takes() {
        assert_eq!(file_name("AC/DC: what?"), "AC_DC_ what_.json");
        assert_eq!(file_name("Wait..."), "Wait.json");
    }
}
