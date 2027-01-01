//! Everything RÚV has on demand: its front page, search, and whole series.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use rune::{Image, ImageCache, ImageError, Waker};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::guide::{EpisodeId, ask, get_bytes};

/// A programme as it shows on the front page or in the search.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub serie: i64,
    pub title: String,
    pub description: String,
    pub picture: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub title: String,
    pub cards: Vec<Card>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Serie {
    pub id: i64,
    pub title: String,
    pub description: String,
    pub picture: Option<String>,
    /// In the order they are meant to be seen.
    pub parts: Vec<Part>,
    /// News and the like, where the latest matters most.
    pub newest_first: bool,
}

/// One episode of a series, or the whole of a film.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Part {
    pub id: String,
    #[serde(default, deserialize_with = "or_empty")]
    pub title: String,
    #[serde(default, deserialize_with = "or_empty")]
    pub description: String,
    /// In seconds.
    #[serde(default, deserialize_with = "or_empty")]
    pub duration: f64,
    #[serde(default, deserialize_with = "or_empty")]
    pub scope: String,
    pub image: Option<String>,
}

fn or_empty<'de, D: serde::Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

impl Serie {
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.id == id)
    }

    pub fn after(&self, id: &str) -> Option<&Part> {
        let at = self.parts.iter().position(|p| p.id == id)?;
        self.parts.get(at + 1)
    }

    pub fn episode(&self, part: &Part) -> EpisodeId {
        EpisodeId { serie: self.id, id: part.id.clone() }
    }
}

fn words(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_owned()
}

fn picture(v: &Value) -> Option<String> {
    v.as_str().filter(|p| p.starts_with("https://")).map(str::to_owned)
}

pub fn fetch_front(_: ()) -> Result<Vec<Panel>, String> {
    const QUERY: &str = "query getFrontpage($type: Station!) { Featured(station: $type) { \
                         top: panels(slug: { value: \"hladbord\" }) { title programs { programID title description image } } \
                         panels(slug: { value: \"hladbord\", arg: NotEqual }) { title programs { programID title short_description image } } } }";
    parse_front(&ask("getFrontpage", QUERY, json!({ "type": "tv" }))?)
}

fn parse_front(answer: &Value) -> Result<Vec<Panel>, String> {
    let featured = &answer["data"]["Featured"];
    let panels: Vec<_> = ["top", "panels"]
        .iter()
        .flat_map(|k| featured[k].as_array().into_iter().flatten())
        .map(|p| Panel {
            title: words(&p["title"]),
            cards: unique(p["programs"].as_array().into_iter().flatten().filter_map(|c| {
                let long = words(&c["description"]);
                Some(Card {
                    serie: c["programID"].as_i64()?,
                    title: words(&c["title"]),
                    description: if long.is_empty() { words(&c["short_description"]) } else { long },
                    picture: picture(&c["image"]),
                })
            })),
        })
        .filter(|p| !p.cards.is_empty())
        .collect();
    if panels.is_empty() { Err("RÚV svarar ekki".into()) } else { Ok(panels) }
}

fn unique(cards: impl Iterator<Item = Card>) -> Vec<Card> {
    let mut seen = Vec::new();
    cards.filter(|c| !seen.contains(&c.serie) && { seen.push(c.serie); true }).collect()
}

pub fn search(words: String) -> Result<Vec<Card>, String> {
    const QUERY: &str = "query getSearch($type: SearchQueryType!, $text: String!) { \
                         Search(type: $type, text: $text) { id title image description } }";
    Ok(parse_search(&ask("getSearch", QUERY, json!({ "type": "tv", "text": words }))?))
}

/// The search finds episodes, titled "series: episode". They are gathered by series here.
fn parse_search(answer: &Value) -> Vec<Card> {
    unique(answer["data"]["Search"].as_array().into_iter().flatten().filter_map(|c| {
        let title = words(&c["title"]);
        Some(Card {
            serie: c["id"].as_str()?.parse().ok()?,
            title: title.split_once(": ").map_or(title.as_str(), |(serie, _)| serie).to_owned(),
            description: words(&c["description"]),
            picture: picture(&c["image"]),
        })
    }))
}

pub fn fetch_serie(id: i64) -> Result<Serie, String> {
    const QUERY: &str = "query getSerie($id: Int!) { Program(id: $id) { title description image reverse_episode_order \
                         episodes(order: PROGRAM, limit: 300) { id title description duration scope image } } }";
    parse_serie(id, &ask("getSerie", QUERY, json!({ "id": id }))?)
}

fn parse_serie(id: i64, answer: &Value) -> Result<Serie, String> {
    let p = &answer["data"]["Program"];
    let mut parts: Vec<Part> = serde_json::from_value(p["episodes"].clone()).map_err(|_| "Þátturinn er ekki lengur á vefnum")?;
    // RÚV lists most programmes with the newest first. The ones it turns around are already in order.
    let newest_first = p["reverse_episode_order"] != true;
    if newest_first {
        parts.reverse();
    }
    Ok(Serie {
        id,
        title: words(&p["title"]),
        description: words(&p["description"]),
        picture: picture(&p["image"]),
        parts,
        newest_first,
    })
}

/// RÚV's picture addresses say in base64 how big the picture should be, so a smaller one can be
/// asked for. Any other address is used as it is.
fn sized(address: &str, width: u32, height: u32) -> String {
    let smaller = || {
        let (server, order) = address.rsplit_once('/')?;
        let mut order: Value = serde_json::from_slice(&BASE64_STANDARD.decode(order).ok()?).ok()?;
        let size = order.get_mut("edits")?.get_mut("resize")?;
        *size = json!({ "width": width, "height": height });
        Some(format!("{server}/{}", BASE64_STANDARD.encode(order.to_string())))
    };
    smaller().unwrap_or_else(|| address.to_owned())
}

/// Keeps pictures that were scrolled past, as the cache itself drops what isn't on screen.
pub struct Pictures {
    cache: ImageCache,
    kept: RefCell<HashMap<(String, u32), Image>>,
}

const KEPT: usize = 240;

impl Pictures {
    pub fn new(waker: Waker) -> Self {
        Self { cache: ImageCache::new(waker), kept: RefCell::default() }
    }

    /// `width` in pixels, always 16:9.
    pub fn get(&self, address: &str, width: u32) -> Image {
        let mut kept = self.kept.borrow_mut();
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.entry((address.to_owned(), width))
            .or_insert_with_key(|key| {
                let address = sized(address, width, width * 9 / 16);
                self.cache.fetch_keyed(digest(key), move |most| {
                    get_bytes(&address, most).map(Arc::from).map_err(ImageError)
                })
            })
            .clone()
    }
}

fn digest(key: &impl Hash) -> [u8; 32] {
    let mut out = [0; 32];
    for (salt, part) in out.chunks_exact_mut(8).enumerate() {
        let mut hasher = DefaultHasher::new();
        (salt, key).hash(&mut hasher);
        part.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serie(reversed: bool) -> Serie {
        let answer = json!({ "data": { "Program": { "title": "Elixír", "description": null, "image": null,
            "reverse_episode_order": reversed, "episodes": [
                { "id": "a", "title": "Þáttur 1 af 2", "duration": 2935, "scope": "Domestic", "image": null, "description": null },
                { "id": "b", "title": null, "duration": null }] } } });
        parse_serie(1, &answer).unwrap()
    }

    #[test]
    fn the_next_episode_is_the_later_one_whichever_way_ruv_lists_them() {
        let drama = serie(true);
        assert_eq!(drama.after("a").map(|p| &*p.id), Some("b"));
        assert_eq!((drama.after("b"), drama.after("x")), (None, None));
        let news = serie(false);
        assert_eq!(news.after("b").map(|p| &*p.id), Some("a"));
        assert_eq!(news.after("a"), None);
        assert!(parse_serie(1, &json!({ "data": { "Program": null } })).is_err());
    }

    #[test]
    fn the_front_page_keeps_its_rows_and_drops_empty_ones() {
        let answer = json!({ "data": { "Featured": {
            "top": [{ "title": "Hlaðborð", "programs": [{ "programID": 1, "title": "Skaup", "description": " Grín ", "image": "https://x/a" }] }],
            "panels": [
                { "title": "Tómt", "programs": [] },
                { "title": "Íþróttir", "programs": [{ "programID": 2, "title": "A" }, { "programID": 2, "title": "A" }] }] } } });
        let panels = parse_front(&answer).unwrap();
        assert_eq!(panels.iter().map(|p| (&*p.title, p.cards.len())).collect::<Vec<_>>(), [("Hlaðborð", 1), ("Íþróttir", 1)]);
        assert_eq!(panels[0].cards[0].description, "Grín");
        assert!(parse_front(&json!({ "errors": [] })).is_err());
    }

    #[test]
    fn a_series_shows_once_in_the_search() {
        let answer = json!({ "data": { "Search": [
            { "id": "7", "title": "Landinn: Jólalandinn" }, { "id": "7", "title": "Landinn: 24. maí" }, { "id": "8", "title": "Dýrið" }] } });
        let found = parse_search(&answer);
        assert_eq!(found.iter().map(|c| &*c.title).collect::<Vec<_>>(), ["Landinn", "Dýrið"]);
    }

    #[test]
    fn asks_for_smaller_pictures_and_leaves_other_addresses_alone() {
        let order = BASE64_STANDARD.encode(r#"{"key":"a.jpg","edits":{"resize":{"width":960,"height":540},"toFormat":"webp"}}"#);
        let small = sized(&format!("https://myndir.ruv.is/{order}"), 352, 198);
        let order = BASE64_STANDARD.decode(small.rsplit_once('/').unwrap().1).unwrap();
        let order: Value = serde_json::from_slice(&order).unwrap();
        assert_eq!(order["edits"], json!({ "resize": { "width": 352, "height": 198 }, "toFormat": "webp" }));
        assert_eq!(sized("https://x/a.jpg", 352, 198), "https://x/a.jpg");
    }

    #[test]
    #[ignore = "needs the network"]
    fn the_front_page_search_and_pictures_answer() {
        let panels = fetch_front(()).unwrap();
        assert!(panels.len() > 5);
        let card = &panels[0].cards[0];
        assert!(!fetch_serie(card.serie).unwrap().parts.is_empty());
        assert!(!search("fréttir".into()).unwrap().is_empty());
        let small = get_bytes(&sized(card.picture.as_ref().unwrap(), 352, 198), 1 << 20).unwrap();
        assert!((1000..100_000).contains(&small.len()), "{}", small.len());
    }
}
