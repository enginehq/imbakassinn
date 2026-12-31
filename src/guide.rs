//! RÚV's public endpoints: which stream to play, and the day's schedule.

use std::time::Duration;

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    Ruv,
    Ruv2,
}

impl Channel {
    pub const ALL: [Self; 2] = [Self::Ruv, Self::Ruv2];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Ruv => "ruv",
            Self::Ruv2 => "ruv2",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ruv => "RÚV",
            Self::Ruv2 => "RÚV 2",
        }
    }
}

/// What `geo.spilari.ruv.is` answers for the viewer's own country.
#[derive(Clone, Debug, Deserialize)]
pub struct Stream {
    pub url: String,
    /// True when programmes marked `domestic` aren't meant for this country.
    #[serde(default)]
    pub geoblock: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Programme {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub title: String,
    pub description: String,
    pub domestic_only: bool,
}

#[derive(Deserialize)]
struct Response {
    schedule: Schedule,
}

#[derive(Deserialize)]
struct Schedule {
    services: Vec<Service>,
}

#[derive(Deserialize)]
struct Service {
    events: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    start_time: String,
    duration: String,
    title: Option<String>,
    description: Option<String>,
    #[serde(rename = "web_scope")]
    web_scope: Option<String>,
}

fn get(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    agent
        .get(url)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| e.to_string())
}

pub fn fetch_stream(channel: Channel) -> Result<Stream, String> {
    let body = get(&format!("https://geo.spilari.ruv.is/channel/{}", channel.slug()))?;
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

pub fn fetch_schedule(channel: Channel) -> Result<Vec<Programme>, String> {
    parse_schedule(&get(&format!("https://muninn.ruv.is/files/json/{}/", channel.slug()))?)
}

/// Schedule times are Icelandic, which is UTC all year round.
fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    Some(NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok()?.and_utc())
}

fn parse_duration(s: &str) -> Option<chrono::Duration> {
    let mut parts = s.split(':').map(|p| p.parse::<i64>().ok());
    let (h, m, s) = (parts.next()??, parts.next()??, parts.next()??);
    Some(chrono::Duration::seconds(h * 3600 + m * 60 + s))
}

/// Keeps whole programmes: `subevent`s are the parts of a block such as KrakkaRÚV.
pub fn parse_schedule(json: &str) -> Result<Vec<Programme>, String> {
    let response: Response = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut programmes: Vec<_> = response
        .schedule
        .services
        .into_iter()
        .flat_map(|s| s.events)
        .filter(|e| e.kind == "event")
        .filter_map(|e| {
            let start = parse_time(&e.start_time)?;
            Some(Programme {
                start,
                end: start + parse_duration(&e.duration)?,
                title: e.title.filter(|t| !t.trim().is_empty())?,
                description: e.description.unwrap_or_default(),
                domestic_only: e.web_scope.as_deref() == Some("domestic"),
            })
        })
        .collect();
    programmes.sort_by_key(|p| p.start);
    Ok(programmes)
}

pub fn current(programmes: &[Programme], now: DateTime<Utc>) -> Option<usize> {
    programmes.iter().rposition(|p| p.start <= now && now < p.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{"schedule":{"services":[{"events":[
        {"type":"event","start-time":"2026-12-31 22:30:00","duration":"00:50:55","title":"Áramótaskaup","description":"Grín","web_scope":"global"},
        {"type":"event","start-time":"2026-12-31 17:25:00","duration":"01:14:01","title":"Pétur Pan","description":null,"web_scope":"domestic"},
        {"type":"subevent","start-time":"2026-12-31 17:30:00","duration":"00:05:00","title":"Hluti","web_scope":"domestic"},
        {"type":"event","start-time":"2027-01-01 00:00:00","duration":"00:10:00","title":"","web_scope":"domestic"}
    ]}]}}"#;

    #[test]
    fn keeps_titled_programmes_in_order() {
        let p = parse_schedule(JSON).unwrap();
        let titles: Vec<_> = p.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["Pétur Pan", "Áramótaskaup"]);
        assert!(p[0].domestic_only && !p[1].domestic_only);
    }

    #[test]
    fn finds_what_is_on_and_leaves_gaps_empty() {
        let p = parse_schedule(JSON).unwrap();
        let at = |s| current(&p, parse_time(s).unwrap());
        assert_eq!(at("2026-12-31 17:25:00"), Some(0));
        assert_eq!(at("2026-12-31 20:00:00"), None);
        assert_eq!(at("2026-12-31 23:00:00"), Some(1));
        assert_eq!(at("2026-12-31 23:20:55"), None);
    }

    #[test]
    #[ignore = "uses the network"]
    fn live_endpoints_answer() {
        for c in Channel::ALL {
            assert!(fetch_stream(c).unwrap().url.contains(".m3u8"));
            fetch_schedule(c).unwrap();
        }
    }
}
