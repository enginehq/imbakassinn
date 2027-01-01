//! RÚV's public endpoints: which stream to play, and the day's schedule.

use std::time::Duration;

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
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
    /// Where to find it on demand, when RÚV keeps it.
    pub episode: Option<EpisodeId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeId {
    pub serie: i64,
    pub id: String,
}

/// An episode's video, as RÚV's own site looks it up.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Episode {
    pub id: String,
    #[serde(default)]
    scope: String,
    /// Missing until some time after the broadcast.
    pub file: Option<String>,
}

impl Episode {
    pub fn domestic_only(&self) -> bool {
        self.scope.eq_ignore_ascii_case("domestic")
    }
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
    #[serde(rename = "vod_accessible", default)]
    vod: Option<bool>,
    serie_id: Option<i64>,
    identifier: Option<String>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into()
}

fn get(url: &str) -> Result<String, String> {
    agent()
        .get(url)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| e.to_string())
}

pub fn get_bytes(url: &str, most: usize) -> Result<Vec<u8>, String> {
    agent()
        .get(url)
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(most as u64).read_to_vec())
        .map_err(|e| e.to_string())
}

/// Asks the service behind RÚV's own site.
pub fn ask(operation: &str, query: &str, variables: Value) -> Result<Value, String> {
    let body = serde_json::json!({ "operationName": operation, "variables": variables, "query": query });
    let answer = agent()
        .post("https://www.ruv.is/gql/")
        .header("content-type", "application/json")
        .send(body.to_string())
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&answer).map_err(|e| e.to_string())
}

pub fn fetch_stream(channel: Channel) -> Result<Stream, String> {
    let body = get(&format!("https://geo.spilari.ruv.is/channel/{}", channel.slug()))?;
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

pub fn fetch_episode(of: EpisodeId) -> Result<Episode, String> {
    const QUERY: &str = "query getSerie($serie: Int!, $id: [String!]) { Program(id: $serie) { \
                         episodes(limit: 1, id: { value: $id }) { id scope file } } }";
    let variables = serde_json::json!({ "serie": of.serie, "id": [of.id] });
    parse_episode(&ask("getSerie", QUERY, variables)?, &of.id)
}

fn parse_episode(answer: &Value, id: &str) -> Result<Episode, String> {
    let episodes = answer["data"]["Program"]["episodes"].clone();
    let episodes: Vec<Episode> = serde_json::from_value(episodes).unwrap_or_default();
    episodes.into_iter().find(|e| e.id == id).ok_or_else(|| "no such episode".into())
}

pub fn fetch_schedule((channel, day): (Channel, NaiveDate)) -> Result<Vec<Programme>, String> {
    parse_schedule(&get(&format!("https://muninn.ruv.is/files/json/{}/{day}/", channel.slug()))?)
}

/// The schedule's day: RÚV lists what airs after midnight under the evening before.
pub fn tv_day(now: DateTime<Utc>) -> NaiveDate {
    (now - chrono::Duration::hours(5)).date_naive()
}

pub fn month_name(month: NaiveDate) -> String {
    const NAMES: [&str; 12] = [
        "Janúar", "Febrúar", "Mars", "Apríl", "Maí", "Júní", "Júlí", "Ágúst", "September",
        "Október", "Nóvember", "Desember",
    ];
    format!("{} {}", NAMES[month.month0() as usize], month.year())
}

pub fn day_name(day: NaiveDate, today: NaiveDate) -> String {
    const WEEKDAYS: [&str; 7] = ["Mán", "Þri", "Mið", "Fim", "Fös", "Lau", "Sun"];
    const MONTHS: [&str; 12] =
        ["jan", "feb", "mar", "apr", "maí", "jún", "júl", "ágú", "sep", "okt", "nóv", "des"];
    match (day - today).num_days() {
        -1 => "Í gær".into(),
        0 => "Í dag".into(),
        1 => "Á morgun".into(),
        _ => format!(
            "{} {}. {}",
            WEEKDAYS[day.weekday().num_days_from_monday() as usize],
            day.day(),
            MONTHS[day.month0() as usize],
        ),
    }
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

/// Has both blocks such as KrakkaRÚV and the programmes in them (`subevent`s), as RÚV's page does.
pub fn parse_schedule(json: &str) -> Result<Vec<Programme>, String> {
    let response: Response = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut programmes: Vec<_> = response
        .schedule
        .services
        .into_iter()
        .flat_map(|s| s.events)
        .filter(|e| e.kind == "event" || e.kind == "subevent")
        .filter_map(|e| {
            let start = parse_time(&e.start_time)?;
            Some(Programme {
                start,
                end: start + parse_duration(&e.duration)?,
                title: e.title.filter(|t| !t.trim().is_empty())?,
                description: e.description.unwrap_or_default(),
                domestic_only: e.web_scope.as_deref() == Some("domestic"),
                episode: match (e.vod, e.serie_id, e.identifier) {
                    (Some(true), Some(serie), Some(id)) => Some(EpisodeId { serie, id }),
                    _ => None,
                },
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
        {"type":"event","start-time":"2026-12-31 22:30:00","duration":"00:50:55","title":"Áramótaskaup","description":"Grín","web_scope":"global","vod_accessible":true,"serie-id":38543,"identifier":"bficfh"},
        {"type":"event","start-time":"2026-12-31 17:25:00","duration":"01:14:01","title":"Pétur Pan","description":null,"web_scope":"domestic"},
        {"type":"subevent","start-time":"2026-12-31 17:30:00","duration":"00:05:00","title":"Hluti","web_scope":"domestic"},
        {"type":"event","start-time":"2027-01-01 00:00:00","duration":"00:10:00","title":"","web_scope":"domestic"}
    ]}]}}"#;

    #[test]
    fn keeps_titled_programmes_in_order() {
        let p = parse_schedule(JSON).unwrap();
        let titles: Vec<_> = p.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["Pétur Pan", "Hluti", "Áramótaskaup"]);
        assert!(p[0].domestic_only && !p[2].domestic_only);
        assert_eq!(p[2].episode, Some(EpisodeId { serie: 38543, id: "bficfh".into() }));
        assert_eq!(p[0].episode, None);
    }

    #[test]
    fn finds_what_is_on_and_leaves_gaps_empty() {
        let p = parse_schedule(JSON).unwrap();
        let at = |s| current(&p, parse_time(s).unwrap());
        assert_eq!(at("2026-12-31 17:25:00"), Some(0));
        assert_eq!(at("2026-12-31 20:00:00"), None);
        assert_eq!(at("2026-12-31 23:00:00"), Some(2));
        assert_eq!(at("2026-12-31 23:20:55"), None);
    }

    #[test]
    fn reads_an_episode_with_and_without_a_video() {
        let json = |file: Option<&str>| {
            serde_json::json!({ "data": { "Program": { "episodes": [{ "id": "a1", "scope": "Domestic", "file": file }] } } })
        };
        let ready = parse_episode(&json(Some("https://x/a.m3u8")), "a1").unwrap();
        assert!(ready.domestic_only() && ready.file.is_some());
        assert_eq!(parse_episode(&json(None), "a1").unwrap().file, None);
        assert!(parse_episode(&json(None), "b2").is_err());
        assert!(parse_episode(&serde_json::json!({ "data": { "Program": null } }), "a1").is_err());
    }

    #[test]
    #[ignore = "uses the network"]
    fn a_broadcast_programme_has_a_video() {
        let yesterday = tv_day(Utc::now()) - chrono::Duration::days(1);
        let programmes = fetch_schedule((Channel::Ruv, yesterday)).unwrap();
        let news = programmes.into_iter().find(|p| p.title == "Fréttir" && p.episode.is_some());
        let episode = fetch_episode(news.unwrap().episode.unwrap()).unwrap();
        assert!(episode.file.unwrap().contains(".m3u8"));
    }

    #[test]
    fn the_tv_day_lasts_past_midnight() {
        let day = |s| tv_day(parse_time(s).unwrap()).to_string();
        assert_eq!(day("2027-01-01 01:30:00"), "2026-12-31");
        assert_eq!(day("2027-01-01 07:00:00"), "2027-01-01");
    }

    #[test]
    fn names_days_near_today_and_dates_the_rest() {
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        let today = day("2026-12-31");
        assert_eq!(day_name(today, today), "Í dag");
        assert_eq!(day_name(day("2027-01-01"), today), "Á morgun");
        assert_eq!(day_name(day("2027-01-02"), today), "Lau 2. jan");
    }

    #[test]
    #[ignore = "uses the network"]
    fn live_endpoints_answer() {
        for c in Channel::ALL {
            assert!(fetch_stream(c).unwrap().url.contains(".m3u8"));
            assert!(!fetch_schedule((c, tv_day(Utc::now()))).unwrap().is_empty());
        }
    }
}
