//! Songs, their figures and the best plays of the player.

use crate::app::Pending;
use crate::net::api::{Board, Record, Records, Track, TrackInfo};
use crate::net::client::Client;
use crate::platform::storage::Storage;
use std::cmp::Ordering;
use std::collections::HashMap;

const RECORDS_FILE: &str = "records.json";

#[derive(Default)]
pub struct Library {
    pub tracks: Vec<Track>,
    loading: Option<Pending<Vec<Track>>>,
    has_failed: bool,
    pub records: Records,
    incoming: Option<Pending<Records>>,
    infos: HashMap<String, Pending<TrackInfo>>,
    board: Option<(String, usize, Pending<Board>)>,
}

fn compare(sort: usize, difficulty: usize, a: &Track, b: &Track) -> Ordering {
    match sort {
        1 => a.producer.to_lowercase().cmp(&b.producer.to_lowercase()),
        2 => a.difficulty[difficulty].cmp(&b.difficulty[difficulty]),
        3 => a.bpm.total_cmp(&b.bpm),
        _ => Ordering::Equal,
    }
    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
}

impl Library {
    pub fn load(&mut self, client: &Client) {
        self.has_failed = false;
        self.loading = Some(client.run(|link| link.tracks()));
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    pub fn has_failed(&self) -> bool {
        self.has_failed
    }

    /// Returns whether the songs have just arrived.
    pub fn update(&mut self) -> bool {
        if let Some(records) = self.incoming.as_mut().and_then(Pending::take) {
            self.incoming = None;
            if let Ok(records) = records {
                self.records = records;
            }
        }
        for info in self.infos.values_mut() {
            info.poll();
        }
        if let Some((_, _, board)) = &mut self.board {
            board.poll();
        }
        let Some(loaded) = self.loading.as_mut().and_then(Pending::take) else { return false };
        self.loading = None;
        match loaded {
            Ok(tracks) => {
                self.tracks = tracks;
                true
            }
            Err(_) => {
                self.has_failed = true;
                false
            }
        }
    }

    /// Sort by 0: name, 1: producer, 2: difficulty, 3: BPM.
    pub fn sort(&mut self, sort: usize, difficulty: usize) {
        self.tracks.sort_by(|a, b| compare(sort, difficulty, a, b));
    }

    pub fn index_of(&self, file_name: &str) -> Option<usize> {
        self.tracks.iter().position(|track| track.file_name == file_name)
    }

    pub fn find(&self, file_name: &str) -> Option<&Track> {
        self.tracks.iter().find(|track| track.file_name == file_name)
    }

    pub fn info(&mut self, client: &Client, file_name: &str) -> Option<&TrackInfo> {
        let info = self.infos.entry(file_name.to_owned()).or_insert_with(|| {
            let file_name = file_name.to_owned();
            client.run(move |link| link.track_info(&file_name))
        });
        info.get()?.as_ref().ok()
    }

    /* ---- Records ----------------------------------------------------------------- */

    pub fn record(&self, file_name: &str, difficulty: usize) -> Option<&Record> {
        self.records.get(file_name)?.get(difficulty)?.as_ref()
    }

    /// Fetch the records of an account.
    pub fn fetch_records(&mut self, client: &Client, nickname: &str) {
        let nickname = nickname.to_owned();
        self.incoming = Some(client.run(move |link| link.records_of(&nickname)));
    }

    /// Use the records kept on this computer.
    pub fn open_local_records(&mut self, storage: &Storage) {
        self.incoming = None;
        self.records = storage.load(RECORDS_FILE).unwrap_or_default();
    }

    /// Keep a finished play when it is the best one so far.
    pub fn add_record(&mut self, file_name: &str, difficulty: usize, play: &Record) {
        let Some(slot) = self.records.entry(file_name.to_owned()).or_default().get_mut(difficulty) else { return };
        let best = slot.get_or_insert_with(Record::default);
        if play.record >= best.record {
            best.rank.clone_from(&play.rank);
            best.record = play.record;
            best.maxcombo = play.maxcombo;
        }
        best.medal = f64::from(best.medal as u32 | play.medal as u32);
    }

    pub fn save_local_records(&self, storage: &Storage) {
        storage.save(RECORDS_FILE, &self.records);
    }

    /* ---- Scores of everyone ------------------------------------------------------- */

    pub fn board(
        &mut self,
        client: &Client,
        file_name: &str,
        difficulty: usize,
        nickname: Option<&str>,
    ) -> &Pending<Board> {
        let is_same = self.board.as_ref().is_some_and(|(file, i, _)| file == file_name && *i == difficulty);
        if !is_same {
            self.board = None;
        }
        let (_, _, board) = self.board.get_or_insert_with(|| {
            let (file, nickname) = (file_name.to_owned(), nickname.map(str::to_owned));
            let task = client.run(move |link| link.board(&file, difficulty, nickname.as_deref()));
            (file_name.to_owned(), difficulty, task)
        });
        board
    }

    /// Ask again when the scores are next needed.
    pub fn forget_board(&mut self) {
        self.board = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(name: &str, producer: &str, difficulty: [u32; 3], bpm: f64) -> Track {
        Track { name: name.into(), producer: producer.into(), difficulty, bpm, ..Default::default() }
    }

    #[test]
    fn sorts_by_name_within_equal_keys() {
        let mut library = Library {
            tracks: vec![
                track("b", "Z", [1, 0, 0], 100.0),
                track("A", "y", [2, 0, 0], 100.0),
                track("c", "x", [1, 0, 5], 90.0),
            ],
            ..Default::default()
        };
        let mut names = |sort, difficulty| {
            library.sort(sort, difficulty);
            library.tracks.iter().map(|t| t.name.clone()).collect::<String>()
        };
        assert_eq!(names(0, 0), "Abc");
        assert_eq!(names(1, 0), "cAb");
        assert_eq!(names(2, 0), "bcA");
        assert_eq!(names(3, 0), "cAb");
    }

    #[test]
    fn keeps_the_best_play_and_every_medal() {
        let mut library = Library::default();
        let play = |record, medal| Record { rank: "A".into(), record, medal, maxcombo: 1.0 };
        library.add_record("a", 1, &play(100.0, 1.0));
        library.add_record("a", 1, &play(50.0, 3.0));
        let best = library.record("a", 1).unwrap();
        assert_eq!((best.record, best.medal), (100.0, 3.0));
        assert!(library.record("a", 0).is_none());
    }
}
