//! Trending pictures from wallhaven.cc, through the public interface it offers to apps.
//!
//! The pictures belong to the people who made them, so every one keeps a link to its page.
use crate::web;
use lw_core::effects::{Effects, moods};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::PathBuf, time::Duration};

const API: &str = "https://wallhaven.cc/api/v1";
/// Where its pictures live. An answer that points anywhere else is not followed.
const PICTURES: &str = "https://w.wallhaven.cc/";
const THUMBS: &str = "https://th.wallhaven.cc/";
const PAGES: &str = "https://wallhaven.cc/w/";
const MAX_BYTES: u64 = 80 << 20;

#[derive(Deserialize)]
struct Answer<T> {
    data: T,
    meta: Option<Meta>,
}

#[derive(Deserialize)]
struct Meta {
    current_page: u32,
    last_page: u32,
}

#[derive(Deserialize)]
struct Item {
    id: String,
    favorites: u32,
    dimension_x: u32,
    dimension_y: u32,
    file_type: String,
    path: String,
    thumbs: Thumbs,
    #[serde(default)]
    tags: Vec<Tag>,
}

#[derive(Deserialize)]
struct Thumbs {
    large: String,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    category: String,
}

#[derive(Debug, Serialize)]
pub struct Found {
    id: String,
    page: String,
    thumb: String,
    width: u32,
    height: u32,
    saves: u32,
}

#[derive(Debug, Serialize)]
pub struct Page {
    found: Vec<Found>,
    more: bool,
}

/// A downloaded picture, deleted again when this goes away.
pub struct Picture {
    pub file: PathBuf,
    pub title: String,
    pub page: String,
    pub effects: Effects,
}

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
    }
}

fn valid(id: &str) -> bool {
    (1..=16).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn explain(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(429) => "Wallhaven is getting too many requests. Try again in a minute.",
        ureq::Error::StatusCode(401 | 403 | 404) => "This picture is no longer on Wallhaven.",
        ureq::Error::StatusCode(_) => "Wallhaven is having trouble right now. Try again later.",
        _ => "Wallhaven could not be reached. Check your connection and try again.",
    }
    .into()
}

fn ask<T: for<'a> Deserialize<'a>>(path: &str, query: &[(&str, &str)]) -> Result<Answer<T>, String> {
    let mut request = web::agent().get(format!("{API}/{path}"));
    for (key, value) in query {
        request = request.query(key, value);
    }
    let mut response = request.config().timeout_global(Some(Duration::from_secs(25))).build().call().map_err(explain)?;
    let bytes = response.body_mut().read_to_vec().map_err(explain)?;
    serde_json::from_slice(&bytes).map_err(|_| "Wallhaven sent something Wallwaker can't read.".into())
}

/// One page of pictures. `order` is a stretch of time to find the favourites of, `new`, or
/// anything else for the closest match to the words. Always family friendly and wide enough.
pub fn browse(words: &str, order: &str, anime: bool, page: u32) -> Result<Page, String> {
    let page = page.clamp(1, 500).to_string();
    let words: String = words.trim().chars().take(100).collect();
    let mut query = vec![
        ("purity", "100"),
        // General and anime. The third kind is photos of people.
        ("categories", if anime { "010" } else { "110" }),
        ("atleast", "1920x1080"),
        ("ratios", "landscape"),
        ("page", &page),
    ];
    if !words.is_empty() {
        query.push(("q", &words));
    }
    match order {
        "1d" | "1w" | "1M" | "3M" | "1y" => query.extend([("sorting", "toplist"), ("topRange", order)]),
        "new" => query.push(("sorting", "date_added")),
        _ => query.push(("sorting", "relevance")),
    }
    let answer: Answer<Vec<Item>> = ask("search", &query)?;
    let more = answer.meta.is_some_and(|m| m.current_page < m.last_page);
    let good = answer.data.into_iter().filter(|i| valid(&i.id) && i.thumbs.large.starts_with(THUMBS));
    let found = good.map(|i| Found {
        page: format!("{PAGES}{}", i.id), id: i.id, thumb: i.thumbs.large, width: i.dimension_x, height: i.dimension_y, saves: i.favorites,
    });
    Ok(Page { found: found.collect(), more })
}

/// Downloads one picture in full.
pub fn fetch(id: &str) -> Result<Picture, String> {
    if !valid(id) {
        return Err("That is not a picture on Wallhaven.".into());
    }
    let item = ask::<Item>(&format!("w/{id}"), &[])?.data;
    let kind = match item.file_type.as_str() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        _ => return Err("This picture is in a format Wallwaker can't open.".into()),
    };
    if !item.path.starts_with(PICTURES) {
        return Err("Wallhaven sent something Wallwaker can't read.".into());
    }
    let request = web::agent().get(&item.path).config().timeout_global(Some(Duration::from_secs(120))).build();
    let mut response = request.call().map_err(explain)?;
    let mut bytes = Vec::new();
    let read = response.body_mut().as_reader().take(MAX_BYTES + 1).read_to_end(&mut bytes);
    read.map_err(|_| "The download was cut off. Check your connection and try again.")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("This picture is too large.".into());
    }
    let file = std::env::temp_dir().join(format!("lw-{}-{id}.{kind}", std::process::id()));
    let picture = Picture { file, title: title(&item.tags, id), page: format!("{PAGES}{id}"), effects: weather(&item.tags) };
    fs::write(&picture.file, bytes).map_err(|e| format!("Could not save the picture: {e}"))?;
    Ok(picture)
}

pub fn is_page(url: &str) -> bool {
    url.strip_prefix(PAGES).is_some_and(valid)
}

/// Pictures there have tags instead of names. A name among them (a character, a game, a town)
/// makes the best title; failing that, the first two things in the picture.
fn title(tags: &[Tag], id: &str) -> String {
    let about = |t: &&Tag| {
        let aside = ["Artists", "Digital", "Countries", "Colors", "People", "Clothing", "Photography", "Art & Design", "Traditional"];
        !aside.contains(&t.category.as_str()) && !t.name.starts_with("anime")
    };
    let name = tags.iter().filter(about).find(|t| t.name.chars().any(char::is_uppercase)).map(|t| t.name.clone());
    let title = name.unwrap_or_else(|| {
        let things: Vec<_> = tags.iter().filter(about).take(2).map(|t| t.name.as_str()).collect();
        if things.is_empty() { format!("Wallhaven {id}") } else { things.join(" and ") }
    });
    let mut letters = title.trim().chars();
    letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).take(80).collect()
}

/// Brings a picture to life with the weather it already shows. People pick these for how they
/// look, so its colours are left alone and nothing hazy is laid over it.
fn weather(tags: &[Tag]) -> Effects {
    const SIGNS: &[(&str, &str)] = &[
        ("lightning", "storm"), ("rain", "rain"), ("snow", "snow"), ("winter", "snow"), ("cherry blossom", "blossom"), ("petals", "blossom"),
        ("fall", "autumn"), ("fallen leaves", "autumn"), ("fire", "embers"), ("lava", "embers"), ("fireflies", "fireflies"),
        ("cyberpunk", "neon"), ("neon", "neon"), ("city lights", "neon"),
    ];
    let shows = |sign: &str| tags.iter().any(|t| t.name.eq_ignore_ascii_case(sign));
    let mood = SIGNS.iter().find(|(sign, _)| shows(sign)).map_or("depth", |(_, mood)| mood);
    let mut effects = moods().into_iter().find(|m| m.id == mood).map(|m| m.effects).unwrap_or_default();
    let plain = Effects::default();
    (effects.brightness, effects.saturation, effects.warmth) = (plain.brightness, plain.saturation, plain.warmth);
    (effects.vignette, effects.fog, effects.rays) = (plain.vignette, plain.fog, plain.rays);
    if mood == "neon" {
        effects.rain = 0.0; // Lit streets glow, but it isn't raining in all of them.
    }
    effects
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titled(tags: &[(&str, &str)]) -> String {
        let tags: Vec<_> = tags.iter().map(|(name, category)| Tag { name: name.to_string(), category: category.to_string() }).collect();
        title(&tags, "abc123")
    }

    #[test]
    fn titles_come_from_the_most_telling_tag() {
        assert_eq!(titled(&[("someone", "Artists"), ("anime girls", "Characters"), ("Kasane Teto", "Characters")]), "Kasane Teto");
        assert_eq!(titled(&[("lake", "Landscapes"), ("Austria", "Countries"), ("Hallstatt", "Cities")]), "Hallstatt");
        assert_eq!(titled(&[("snow", "Nature"), ("winter", "Landscapes"), ("cold", "Landscapes")]), "Snow and winter");
        assert_eq!(titled(&[("artwork", "Art & Design"), ("shop", "Architecture"), ("stairs", "Architecture")]), "Shop and stairs");
        assert_eq!(titled(&[("digital art", "Digital")]), "Wallhaven abc123");
    }

    #[test]
    fn weather_comes_from_the_picture_and_leaves_its_colours_alone() {
        let of = |names: &[&str]| weather(&names.iter().map(|n| Tag { name: n.to_string(), category: String::new() }).collect::<Vec<_>>());
        assert!(of(&["castle", "Winter"]).snow > 0.0 && of(&["rain", "street"]).rain > 0.0);
        // Only whole tags count: a train is not rain.
        let plain = of(&["train", "snowboard"]);
        assert!(plain.rain == 0.0 && plain.snow == 0.0 && plain.parallax > 0.0);
        for fx in [plain, of(&["snow"]), of(&["fire"]), of(&["cyberpunk"])] {
            assert_eq!((fx.brightness, fx.saturation, fx.warmth, fx.fog, fx.rays, fx.vignette), (0.5, 0.5, 0.5, 0.0, 0.0, 0.0));
        }
    }

    #[test]
    fn answers_are_read_and_odd_ones_left_out() {
        let item = |id: &str, thumb: &str| {
            format!(r#"{{"id":"{id}","favorites":3,"dimension_x":1,"dimension_y":2,"file_type":"image/png","path":"p","thumbs":{{"large":"{thumb}"}},"more":0}}"#)
        };
        let text = format!(r#"{{"data":[{}],"meta":{{"current_page":1,"last_page":2,"query":null}}}}"#, item("a1", "https://th.wallhaven.cc/lg/a1/a1.jpg"));
        let answer: Answer<Vec<Item>> = serde_json::from_str(&text).unwrap();
        assert_eq!((answer.data[0].favorites, answer.meta.unwrap().last_page), (3, 2));
        assert!(["", "../x", "a/b", "a?b", "aaaaaaaaaaaaaaaaaaaa"].iter().all(|id| !valid(id)));
    }

    #[test]
    fn only_picture_pages_open_in_the_browser() {
        assert!(is_page("https://wallhaven.cc/w/9o76mx"));
        for bad in ["https://wallhaven.cc/w/", "https://wallhaven.cc/w/a/../b", "https://wallhaven.cc.example/w/a", "file:///C:/x.exe"] {
            assert!(!is_page(bad), "{bad}");
        }
    }
}
