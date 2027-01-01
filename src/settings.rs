//! What the app remembers between runs, kept in one file on this computer.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::guide::{Channel, EpisodeId};

const KEPT: usize = 40;
/// A programme stopped this close to either end counts as not started, or as seen.
const EDGE_S: f64 = 30.0;
const CREDITS_S: f64 = 90.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Start with the channel, sound and subtitles of last time.
    pub remember: bool,
    /// Continue programmes from where they were stopped.
    pub resume: bool,
    /// Play the next episode by itself when one ends.
    pub play_next: bool,
    /// Change to the channel by itself when a reminder is due.
    pub follow_reminders: bool,

    pub channel: Channel,
    pub volume: f32,
    pub muted: bool,
    pub subtitles: Option<bool>,
    /// RÚV said last time that the viewer wasn't signed in.
    pub signed_out: bool,
    /// The latest first.
    pub watched: Vec<Watched>,
    pub reminders: Vec<Reminder>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            remember: true,
            resume: true,
            play_next: true,
            follow_reminders: false,
            channel: Channel::Ruv,
            volume: 1.0,
            muted: false,
            subtitles: None,
            signed_out: false,
            watched: Vec::new(),
            reminders: Vec::new(),
        }
    }
}

/// How far into a programme the viewer got.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Watched {
    pub episode: EpisodeId,
    pub title: String,
    pub part: String,
    pub picture: Option<String>,
    pub at: f64,
    pub length: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reminder {
    pub channel: Channel,
    pub start: DateTime<Utc>,
    pub title: String,
}

impl Reminder {
    pub fn id(&self) -> String {
        format!("{}-{}", self.channel.slug(), self.start.timestamp())
    }
}

/// Where the app keeps what is its own.
pub fn folder() -> Option<PathBuf> {
    let (home, inside) =
        if cfg!(windows) { ("LOCALAPPDATA", "Imbakassinn") } else { ("HOME", "Library/Application Support/Imbakassinn") };
    Some(PathBuf::from(std::env::var_os(home)?).join(inside))
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        Some(folder()?.join("settings.json"))
    }

    pub fn read(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else { return Self::default() };
        let mut read: Self = serde_json::from_str(&text).unwrap_or_default();
        read.volume = read.volume.clamp(0.0, 1.0);
        read
    }

    /// Writes beside the old file first, so a crash can't leave half of one.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = path.with_extension("new");
        std::fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(new, path)
    }

    /// Keeps the place, or forgets the programme once it has been seen to its end.
    pub fn watch(&mut self, now: Watched) {
        self.watched.retain(|w| w.episode != now.episode);
        if self.resume && now.at > EDGE_S && now.at < now.length - CREDITS_S.min(now.length * 0.1) {
            self.watched.insert(0, now);
            self.watched.truncate(KEPT);
        }
    }

    pub fn place(&self, episode: &EpisodeId) -> Option<&Watched> {
        self.watched.iter().find(|w| self.resume && w.episode == *episode)
    }

    pub fn reminder(&self, channel: Channel, start: DateTime<Utc>) -> Option<&Reminder> {
        self.reminders.iter().find(|r| r.channel == channel && r.start == start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watched(id: &str, at: f64) -> Watched {
        Watched {
            episode: EpisodeId { serie: 1, id: id.into() },
            title: "Elixír".into(),
            part: String::new(),
            picture: None,
            at,
            length: 3000.0,
        }
    }

    #[test]
    fn keeps_the_place_until_the_programme_has_been_seen() {
        let mut s = Settings::default();
        s.watch(watched("a", 10.0));
        assert!(s.watched.is_empty(), "barely started");
        s.watch(watched("a", 600.0));
        s.watch(watched("b", 700.0));
        s.watch(watched("a", 900.0));
        assert_eq!(s.watched.iter().map(|w| w.at).collect::<Vec<_>>(), [900.0, 700.0]);
        s.watch(watched("a", 2950.0));
        assert_eq!(s.place(&watched("a", 0.0).episode), None);
        s.resume = false;
        assert_eq!(s.place(&watched("b", 0.0).episode), None);
    }

    #[test]
    fn survives_a_round_trip_and_a_broken_or_older_file() {
        let folder = std::env::temp_dir().join(format!("imbakassinn-settings-{}", std::process::id()));
        let path = folder.join("settings.json");
        assert_eq!(Settings::read(&path), Settings::default());
        let mut s = Settings { channel: Channel::Ruv2, volume: 0.4, ..Settings::default() };
        s.watch(watched("a", 600.0));
        s.reminders.push(Reminder { channel: Channel::Ruv, start: DateTime::UNIX_EPOCH, title: "Fréttir".into() });
        s.write(&path).unwrap();
        assert_eq!(Settings::read(&path), s);
        std::fs::write(&path, r#"{"volume":0.5}"#).unwrap();
        assert_eq!(Settings::read(&path), Settings { volume: 0.5, ..Settings::default() });
        std::fs::write(&path, "{").unwrap();
        assert_eq!(Settings::read(&path), Settings::default());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
