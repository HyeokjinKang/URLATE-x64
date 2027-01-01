use super::*;
use crate::autoplay::PreviewAutoPlay;
use crate::motion::bullet_pos;

fn document() -> Document {
    Document::new(
        Pattern::parse(
            r#"{"information":{"version":"1.0","track":"A","producer":"B","author":"C","comment":"","bpm":120,"speed":2,"offset":0,"made":1},
            "patterns":[{"beat":2,"x":10,"y":-20,"value":0,"direction":1,"duration":4},{"beat":4,"x":0,"y":0.5,"value":2,"direction":1,"duration":2}],
            "bullets":[{"beat":1,"direction":"L","location":5,"angle":0,"speed":2},{"beat":3,"direction":"R","location":-5,"angle":10,"speed":1}],
            "triggers":[{"beat":5,"value":0,"num":1,"bpm":120,"opacity":1,"speed":2,"align":"center","valign":"middle","weight":400,"size":"3vh","duration":4,"x":0,"y":0,"text":""}]}"#,
        )
        .unwrap(),
    )
}

fn spot(kind: Kind, index: usize) -> Spot {
    Spot { kind, index }
}

#[test]
fn writes_what_the_web_editor_writes() {
    let document = document();
    let json: serde_json::Value = serde_json::from_str(&document.pattern().to_json()).unwrap();
    assert_eq!(json["information"]["version"], "1.1");
    assert_eq!(json["information"]["made"], 1);
    assert_eq!(json["patterns"][0]["x"], serde_json::json!(10));
    assert_eq!(json["patterns"][1]["y"], serde_json::json!(0.5));
    assert_eq!(json["bullets"][1]["direction"], "R");
    assert_eq!(json["triggers"][0]["weight"], serde_json::json!(400));
    assert_eq!(Pattern::parse(&document.pattern().to_json()).unwrap(), *document.pattern());
}

#[test]
fn destroy_triggers_follow_their_bullet() {
    let mut document = document();
    document.add(new_bullet(0.0, true, 0.0));
    assert_eq!(document.primary(), Some(spot(Kind::Bullet, 0)));
    assert_eq!(document.pattern().triggers[0].num, 2.0);

    document.select(Some(spot(Kind::Bullet, 2)));
    assert_eq!(document.delete_selected(), vec![0]);
    assert!(document.pattern().triggers.is_empty());
    document.undo();
    assert_eq!(document.pattern().triggers[0].num, 2.0);
    document.undo();
    assert_eq!(document.pattern().bullets.len(), 2);
    assert!(!document.is_unsaved());
    document.redo();
    assert_eq!(document.pattern().bullets.len(), 3);
    assert!(document.is_unsaved());
}

#[test]
fn history_forgets_what_was_undone() {
    let mut document = document();
    document.add(new_note(1.0, 0, 0.0, 0.0));
    document.undo();
    document.add(new_note(1.0, 1, 0.0, 0.0));
    document.redo();
    assert_eq!(document.pattern().notes[0].kind, 1);
    for beat in 0..80 {
        document.add(new_note(f64::from(beat), 0, 0.0, 0.0));
    }
    for _ in 0..200 {
        document.undo();
    }
    assert_eq!(document.pattern().notes.len(), 83 - 49);
}

#[test]
fn selects_like_the_web_editor() {
    let mut document = document();
    let note = spot(Kind::Note, 0);
    document.select(Some(note));
    assert_eq!(document.selected(), vec![note]);
    document.toggle(spot(Kind::Bullet, 1));
    assert_eq!(document.selected_count(), 2);
    assert_eq!(document.primary(), Some(spot(Kind::Bullet, 1)));
    document.toggle(spot(Kind::Bullet, 1));
    assert_eq!(document.selected(), vec![note]);
    assert_eq!(document.primary(), Some(note));
    document.select(Some(note));
    document.select(Some(note));
    assert_eq!(document.selected_count(), 0);

    document.select(Some(note));
    document.select_range(spot(Kind::Note, 1));
    assert_eq!(document.selected_count(), 2);
    document.select_all(|kind| kind != Kind::Note);
    assert_eq!(document.selected_count(), 4);
    document.deselect_hidden(|kind| kind == Kind::Trigger);
    assert_eq!(document.selected(), vec![spot(Kind::Trigger, 0)]);
}

#[test]
fn copies_keep_their_links() {
    let mut document = document();
    document.select_all(|kind| kind != Kind::Note);
    assert_eq!(document.copy(), 3);
    assert_eq!(document.paste(11.0), Some(Pasted { count: 3, unlinked: 0 }));
    assert_eq!(document.pattern().triggers[1].beat, 15.0);
    assert_eq!(document.pattern().triggers[1].num, 3.0);
    assert_eq!(document.selected_count(), 3);

    document.select(Some(spot(Kind::Trigger, 0)));
    document.copy();
    document.paste(20.0);
    assert_eq!(document.pattern().triggers[2].num, 1.0);

    let clipboard = serde_json::to_string(document.clipboard().unwrap()).unwrap();
    let mut other = Document::new(Document::blank("Z", "", "", 100.0));
    other.set_clipboard(serde_json::from_str(&clipboard).ok());
    assert_eq!(other.paste(0.0), Some(Pasted { count: 1, unlinked: 1 }));

    document.select(Some(spot(Kind::Note, 0)));
    document.toggle(spot(Kind::Note, 1));
    assert_eq!(document.duplicate(2.0), 2);
    assert_eq!(document.pattern().notes.iter().map(|n| n.beat).collect::<Vec<_>>(), [2.0, 4.0, 4.5, 6.5]);
}

#[test]
fn moves_the_selection_together() {
    let mut document = document();
    document.select_all(|kind| kind == Kind::Note);
    document.nudge(true, 2.0);
    assert_eq!(document.pattern().notes[0].beat, 2.5);
    document.nudge(false, 1.0);
    assert_eq!(document.pattern().notes[0].beat, 2.0);
    document.set_timing(0.0);
    assert_eq!(document.pattern().notes[1].beat, 2.0);
    document.nudge(false, 1.0);
    assert_eq!(document.pattern().notes[0].beat, 0.0);
}

#[test]
fn drags_stay_on_the_field() {
    let mut document = document();
    document.select_all(|kind| kind != Kind::Trigger);
    document.start_drag(spot(Kind::Note, 0));
    document.drag_on_field(7.0, 7.0, |v| v - v % 5.0);
    assert_eq!((document.pattern().notes[0].x, document.pattern().notes[0].y), (15.0, -10.0));
    assert_eq!(document.pattern().notes[1].x, 5.0);
    assert_eq!(document.pattern().bullets[0].location, 15.0);
    document.drag_on_field(95.0, 0.0, |v| v);
    assert_eq!(document.pattern().notes[0].x, 15.0);
    document.end_drag();
    document.undo();
    assert_eq!(document.pattern().notes[0].x, 10.0);

    document.start_drag(spot(Kind::Note, 1));
    document.drag_in_time(0.5);
    assert_eq!(document.pattern().notes[0].beat, 0.5);
    assert!(document.pattern().notes[0].is_hold());
    document.drag_in_time(8.0);
    document.end_drag();
    assert_eq!(document.pattern().notes[1].beat, 8.0);
    document.undo();
    assert_eq!(document.pattern().notes[1].beat, 4.0);
    document.start_drag(spot(Kind::Note, 1));
    document.end_drag();
    document.redo();
    assert_eq!(document.pattern().notes[1].beat, 8.0);
}

#[test]
fn mirrors_flicks_and_bullets() {
    let mut document = document();
    assert_eq!(document.mirror(&[Axis::X]), Err(MirrorError::NothingSelected));
    document.select(Some(spot(Kind::Trigger, 0)));
    assert_eq!(document.mirror(&[Axis::X]), Err(MirrorError::OnlyTriggers));
    document.select(Some(spot(Kind::Note, 0)));
    document.cycle_note_type();
    assert_eq!(document.mirror(&[Axis::X, Axis::Y]), Ok(()));
    let note = &document.pattern().notes[0];
    assert_eq!((note.x, note.y, note.direction), (-10.0, 20.0, -1));
    document.select(Some(spot(Kind::Bullet, 1)));
    document.mirror(&[Axis::X]).unwrap();
    let bullet = &document.pattern().bullets[1];
    assert_eq!((bullet.from_left, bullet.location, bullet.angle), (true, -5.0, -10.0));
}

#[test]
fn edits_only_matching_elements() {
    let mut document = document();
    document.select(Some(spot(Kind::Note, 0)));
    document.toggle(spot(Kind::Note, 1));
    document.toggle(spot(Kind::Bullet, 0));
    document.edit_notes(false, |note| note.x = 1.0);
    assert_eq!(document.pattern().notes[0].x, 10.0);
    document.toggle(spot(Kind::Bullet, 0));
    document.edit_notes(true, |note| note.y = 9.0);
    assert_eq!(document.pattern().notes.iter().filter(|n| n.y == 9.0).count(), 1);

    document.add(new_trigger(6.0, &document.pattern().information.clone()));
    assert_eq!(document.pattern().triggers[1].kind, TRIGGER_NONE);
    document.set_trigger_type(TRIGGER_BPM);
    assert_eq!(document.pattern().triggers[1].duration, 0.0);
    document.edit_triggers(|trigger| trigger.bpm = 240.0);
    assert_eq!(document.timing().bpm_at(7.0), 240.0);
    document.set_trigger_type(TRIGGER_TEXT);
    assert_eq!(document.pattern().triggers[1].duration, 4.0);
}

#[test]
fn overlapping_elements_take_lanes() {
    let at = |beat: f64, duration: f64| Note { beat, x: 0.0, y: 0.0, kind: 2, direction: 1, duration };
    let notes = [at(0.0, 4.0), at(1.0, 1.0), at(3.0, 1.0), at(9.0, 1.0)];
    let lanes = assign_lanes(&notes, 0.0, 10.0, 0.5);
    assert_eq!((lanes.lanes, lanes.count), (vec![0, 1, 1, 0], 2));
    let lanes = assign_lanes(&notes, 3.0, 5.0, 0.5);
    assert_eq!((lanes.start, lanes.lanes), (0, vec![0, 1, 1]));
    assert_eq!(assign_lanes::<Note>(&[], 0.0, 10.0, 0.5).count, 1);
}

#[test]
fn edits_are_eased() {
    let mut document = document();
    document.tween.update(1000.0);
    assert!(document.shown().is_none());
    document.select(Some(spot(Kind::Bullet, 0)));
    document.edit_bullets(|bullet| bullet.from_left = false);
    document.tween.update(1100.0);
    let shown = document.shown().unwrap();
    assert_eq!(shown.sides, vec![Some(0.25), None]);
    let moving = ShownBullet::new(&shown.pattern.bullets[0], shown.sides[0], 1.5, &shown.timing);
    assert!(moving.from_left);
    document.tween.update(1400.0);
    assert!(document.shown().is_none());
    let bullet = &document.pattern().bullets[0];
    let still = ShownBullet::new(bullet, None, 1.5, document.timing());
    assert_eq!(still.at, bullet_pos(bullet, 1.5, document.timing()));

    document.select(Some(spot(Kind::Note, 0)));
    document.set_timing(6.0);
    document.tween.update(1410.0);
    let shown = document.shown().unwrap();
    assert_eq!(shown.indexes[0], vec![1, 0]);
}

#[test]
fn preview_hits_each_note_once() {
    let document = document();
    let mut preview = PreviewAutoPlay::default();
    let (mut hits, mut ticks, mut releases) = (Vec::new(), 0, Vec::new());
    for frame in 0..500 {
        let beats = document.timing().beat_at(f64::from(frame) * 8.0);
        let step = preview.step(document.pattern(), document.timing(), beats, 1.0, &|_| false);
        hits.extend(step.hits);
        ticks += step.ticks.len();
        releases.extend(step.releases);
        if hits == [0] && releases.is_empty() && (2.0..2.01).contains(&beats) {
            let cursor = preview.cursor().unwrap();
            assert!((cursor.x - 10.0).abs() < 5.0);
        }
    }
    assert_eq!(hits, [0, 1]);
    assert_eq!(releases, [1]);
    assert!(ticks > 0);
}

#[test]
fn typing_is_one_step_of_the_history() {
    let mut document = document();
    let x = |document: &Document| document.pattern().notes[0].x;
    document.select(Some(spot(Kind::Note, 0)));
    let before = x(&document);

    document.set_typing(Some(1));
    for value in [1.0, 12.0, 125.0] {
        document.edit_notes(false, |note| note.x = value);
        document.set_typing(Some(1));
    }
    document.set_typing(None);
    document.edit_notes(false, |note| note.x = 7.0);
    document.undo();
    assert_eq!(x(&document), 125.0);
    document.undo();
    assert_eq!(x(&document), before);
    document.redo();
    assert_eq!(x(&document), 125.0);

    document.select(Some(spot(Kind::Note, 0)));
    document.set_typing(Some(2));
    document.edit_notes(false, |note| note.x = 3.0);
    document.cancel_typing();
    assert_eq!(x(&document), 125.0);
    assert_eq!(document.primary(), Some(spot(Kind::Note, 0)));
    document.undo();
    assert_eq!(x(&document), before);
}
