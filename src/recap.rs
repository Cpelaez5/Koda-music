//! «Tu año en Koda»: the story of a month or a year of listening, told in scenes.
//!
//! Everything comes from the listening history on this computer (`stats.rs`), in one pass, when
//! the user opens it. Each scene says whether there is enough to tell it: a scene without data is
//! left out, never padded. See docs/ANALISIS-REPOS.md, part 4.

use std::collections::{HashMap, HashSet};

use crate::playlists::Item;
use crate::stats::Listen;

/// Plays a period needs before it is worth telling.
pub const MIN_PLAYS: u32 = 30;
/// Different artists it needs.
pub const MIN_ARTISTS: usize = 5;

const MONTHS: [&str; 12] =
    ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
const WEEKDAYS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];

/// A stretch of local days, `from..to`.
#[derive(Clone, Debug, PartialEq)]
pub struct Period {
    pub label: String,
    pub from: i64,
    pub to: i64,
}

impl Period {
    pub fn year(year: i64) -> Self {
        Self { label: year.to_string(), from: days_from_civil(year, 1, 1), to: days_from_civil(year + 1, 1, 1) }
    }

    pub fn month(year: i64, month: u32) -> Self {
        let (next_year, next) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
        Self {
            label: format!("{} de {year}", MONTHS[month as usize - 1]),
            from: days_from_civil(year, month, 1),
            to: days_from_civil(next_year, next, 1),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub item: Item,
    pub plays: u32,
}

/// One step of the artists' race: who had how many minutes by then.
#[derive(Clone, Debug)]
pub struct Lap {
    pub label: String,
    /// In the order of `Recap::artists`.
    pub minutes: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct Fact {
    pub text: String,
    pub truth: bool,
    /// What really happened, shown after answering.
    pub answer: String,
}

/// Four measures from 0 to 1, shown to the user next to the character they add up to.
#[derive(Clone, Copy, Debug, Default)]
pub struct Traits {
    /// 0: always the same songs. 1: always new ones.
    pub explorer: f32,
    /// 0: one artist fills it all. 1: spread over many.
    pub variety: f32,
    /// Share of listening between 21:00 and 5:00.
    pub night: f32,
    /// Share of the days with music.
    pub steady: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Persona {
    pub name: &'static str,
    pub line: &'static str,
}

#[derive(Clone, Debug)]
pub struct Recap {
    pub label: String,
    /// "desde el 22 de noviembre", when the history starts well inside the period.
    pub since: Option<String>,
    pub secs: f64,
    pub plays: u32,
    pub songs: usize,
    pub active_days: usize,
    pub opening: Option<(Song, String)>,
    pub top: Vec<Song>,
    /// Three songs to tell the first one apart by ear, and which of them it is.
    pub quiz: Option<(Vec<Song>, usize)>,
    pub artists: Vec<(String, f64)>,
    pub race: Vec<Lap>,
    /// Seconds heard in each hour of the day.
    pub clock: [f64; 24],
    /// The song of the dawn, morning, afternoon and night (0-6, 6-12, 12-18, 18-24).
    pub dayparts: [Option<Song>; 4],
    pub facts: Vec<Fact>,
    pub traits: Traits,
    pub persona: Persona,
    /// Heard a lot for a while, then forgotten.
    pub gem: Option<(Song, i64)>,
}

/// Days since 1970-01-01 of a date (Howard Hinnant's algorithm).
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The (year, month, day) of a day number.
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// "22 de noviembre".
pub fn date(day: i64) -> String {
    let (_, month, d) = civil(day);
    format!("{d} de {}", MONTHS[month as usize - 1])
}

fn weekday(day: i64) -> &'static str {
    // 1970-01-01 was a Thursday.
    WEEKDAYS[(day + 3).rem_euclid(7) as usize]
}

/// The periods the history can tell: the current year and month, then the earlier ones.
pub fn periods(listens: &[Listen], now: u64, offset: i64) -> Vec<Period> {
    let today = local_day(now, offset);
    let (year, month, _) = civil(today);
    let Some(first) = listens.iter().map(|l| local_day(l.t, offset)).min() else { return Vec::new() };
    let (first_year, ..) = civil(first);
    let mut found: Vec<Period> = (first_year..=year).rev().map(Period::year).collect();
    let (mut y, mut m) = (year, month);
    for _ in 0..12 {
        let period = Period::month(y, m);
        if period.to <= first {
            break;
        }
        found.push(period);
        (y, m) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    }
    found.retain(|p| {
        let heard = listens.iter().filter(|l| l.counted && (p.from..p.to).contains(&local_day(l.t, offset)));
        heard.take(MIN_PLAYS as usize).count() as u32 == MIN_PLAYS
    });
    found
}

fn local_day(t: u64, offset: i64) -> i64 {
    (t as i64 + offset).div_euclid(86_400)
}

fn local_hour(t: u64, offset: i64) -> usize {
    ((t as i64 + offset).rem_euclid(86_400) / 3600) as usize
}

#[derive(Default)]
struct Tally<'a> {
    last: Option<&'a Listen>,
    plays: u32,
    secs: f64,
    days: HashMap<i64, u32>,
    parts: [f64; 4],
}

/// `None` when the period has too little to tell.
pub fn tell(listens: &[Listen], period: &Period, now: u64, offset: i64, split: impl Fn(&str) -> Vec<String>) -> Option<Recap> {
    let today = local_day(now, offset);
    let mut songs: HashMap<&str, Tally> = HashMap::new();
    let mut artist_secs: HashMap<String, f64> = HashMap::new();
    let mut by_day: HashMap<i64, f64> = HashMap::new();
    let mut clock = [0f64; 24];
    let mut inside: Vec<&Listen> = Vec::new();

    for listen in listens {
        let day = local_day(listen.t, offset);
        if !(period.from..period.to).contains(&day) {
            continue;
        }
        inside.push(listen);
        let secs = listen.secs as f64;
        let hour = local_hour(listen.t, offset);
        let tally = songs.entry(&listen.k).or_default();
        tally.last = Some(listen);
        tally.secs += secs;
        tally.parts[hour / 6] += secs;
        if listen.counted {
            tally.plays += 1;
            *tally.days.entry(day).or_default() += 1;
        }
        clock[hour] += secs;
        *by_day.entry(day).or_default() += secs;
        for artist in split(&listen.artist).into_iter().filter(|a| !a.trim().is_empty() && a != "Artista desconocido") {
            *artist_secs.entry(artist).or_default() += secs;
        }
    }
    inside.sort_by_key(|l| l.t);
    let plays: u32 = songs.values().map(|s| s.plays).sum();
    if plays < MIN_PLAYS || artist_secs.len() < MIN_ARTISTS {
        return None;
    }
    let secs: f64 = by_day.values().sum();

    let song = |tally: &Tally| {
        let last = tally.last.expect("a tally has a listen");
        Song {
            title: last.title.clone(),
            artist: last.artist.clone(),
            item: last.item.clone(),
            plays: tally.plays,
        }
    };
    // Plays decide; time, then name, break the ties so the order never changes between visits.
    let mut ranked: Vec<(&str, &Tally)> = songs.iter().map(|(k, t)| (*k, t)).collect();
    ranked.sort_by(|a, b| b.1.plays.cmp(&a.1.plays).then(b.1.secs.total_cmp(&a.1.secs)).then(a.0.cmp(b.0)));
    let top: Vec<Song> = ranked.iter().take(5).map(|(_, t)| song(t)).collect();

    let mut artists: Vec<(String, f64)> = artist_secs.iter().map(|(a, s)| (a.clone(), *s)).collect();
    artists.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let best = artists.first().map_or(0.0, |a| a.1);
    artists.truncate(5);

    let start = by_day.keys().min().copied().unwrap_or(period.from);
    let end = period.to.min(today + 1);
    let span = (end - start).max(1);

    let traits = Traits {
        explorer: (songs.len() as f32 / plays.max(1) as f32).min(1.0),
        variety: (1.0 - best / secs.max(1.0)) as f32,
        night: ((clock[21..].iter().sum::<f64>() + clock[..5].iter().sum::<f64>()) / secs.max(1.0)) as f32,
        steady: (by_day.len() as f32 / span as f32).min(1.0),
    };

    let mut dayparts: [Option<Song>; 4] = [None, None, None, None];
    for (part, slot) in dayparts.iter_mut().enumerate() {
        *slot = ranked
            .iter()
            .filter(|(_, t)| t.parts[part] > 0.0)
            .max_by(|a, b| a.1.parts[part].total_cmp(&b.1.parts[part]).then(b.0.cmp(a.0)))
            .map(|(_, t)| song(t));
    }

    Some(Recap {
        label: period.label.clone(),
        since: (start - period.from > 7).then(|| format!("desde el {}", date(start))),
        secs,
        plays,
        songs: songs.len(),
        active_days: by_day.len(),
        opening: inside.iter().find(|l| l.counted).map(|l| (song(&songs[l.k.as_str()]), date(local_day(l.t, offset)))),
        quiz: quiz(&ranked, &song),
        race: race(&inside, &artists, start, end, offset, &split),
        facts: facts(&ranked, &by_day, &traits, plays),
        gem: gem(&ranked, today).map(|(_, t, day)| (song(t), day)),
        persona: persona(&traits),
        top,
        artists,
        clock,
        dayparts,
        traits,
    })
}

/// The most played song among two others the user also knows, but clearly less.
fn quiz(ranked: &[(&str, &Tally)], song: &impl Fn(&Tally) -> Song) -> Option<(Vec<Song>, usize)> {
    let winner = ranked.first()?;
    let others: Vec<_> = ranked[1..].iter().filter(|(_, t)| t.plays >= 2 && t.plays < winner.1.plays).take(8).collect();
    if others.len() < 2 {
        return None;
    }
    // Not always the same place, but the same one every time this recap is opened.
    let seed = winner.0.bytes().fold(winner.1.plays as usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize));
    let place = seed % 3;
    let mut options = vec![song(others[0].1), song(others[others.len() - 1].1)];
    options.insert(place, song(winner.1));
    Some((options, place))
}

/// Minutes of the top artists adding up, by month (or by week within a single month).
fn race(inside: &[&Listen], artists: &[(String, f64)], start: i64, end: i64, offset: i64, split: &impl Fn(&str) -> Vec<String>) -> Vec<Lap> {
    let mut stops: Vec<(i64, String)> = Vec::new();
    let mut day = start;
    if end - start > 62 {
        while day < end {
            let (y, m, _) = civil(day);
            let month = Period::month(y, m);
            stops.push((month.to, MONTHS[m as usize - 1].to_string()));
            day = month.to;
        }
    } else {
        while day < end {
            day = (day + 7).min(end);
            stops.push((day, format!("hasta el {}", date(day - 1))));
        }
    }
    if stops.len() < 2 || artists.len() < 2 {
        return Vec::new();
    }
    let mut totals = vec![0f32; artists.len()];
    let mut rest = inside.iter().peekable();
    stops
        .into_iter()
        .map(|(until, label)| {
            while let Some(listen) = rest.next_if(|l| local_day(l.t, offset) < until) {
                let names = split(&listen.artist);
                for (total, (artist, _)) in totals.iter_mut().zip(artists) {
                    if names.contains(artist) {
                        *total += listen.secs / 60.0;
                    }
                }
            }
            Lap { label, minutes: totals.clone() }
        })
        .collect()
}

/// Heard at least 5 times, nearly all within ten days, and not at all in the last three weeks.
fn gem<'a, 'b>(ranked: &'b [(&'a str, &'b Tally<'a>)], today: i64) -> Option<(&'a str, &'b Tally<'a>, i64)> {
    ranked.iter().find_map(|(key, tally)| {
        let (first, last) = (tally.days.keys().min()?, tally.days.keys().max()?);
        (tally.plays >= 5 && last - first <= 10 && today - last >= 21).then_some((*key, *tally, *last))
    })
}

/// Up to three true-or-false statements. False ones change the figure enough to be fair.
fn facts(ranked: &[(&str, &Tally)], by_day: &HashMap<i64, f64>, traits: &Traits, plays: u32) -> Vec<Fact> {
    let mut found = Vec::new();
    let title = |t: &Tally| t.last.map(|l| l.title.clone()).unwrap_or_default();

    let binge = ranked.iter().flat_map(|(_, t)| t.days.iter().map(move |(day, n)| (*n, *day, *t)));
    if let Some((times, day, tally)) = binge.max_by_key(|(n, day, _)| (*n, *day)).filter(|(n, ..)| *n >= 4) {
        found.push(Fact {
            text: format!("Un {} escuchaste «{}» {times} veces", weekday(day), title(tally)),
            truth: true,
            answer: format!("Fue el {}", date(day)),
        });
    }
    if let Some((&day, &secs)) = by_day.iter().max_by(|a, b| a.1.total_cmp(b.1).then(a.0.cmp(b.0))).filter(|(_, s)| **s >= 3600.0) {
        let real = crate::stats::duration(secs);
        found.push(Fact {
            text: format!("Tu día con más música sumó {}", crate::stats::duration(secs * 2.0)),
            truth: false,
            answer: format!("Fueron {real}, el {}", date(day)),
        });
    }
    let once = ranked.iter().filter(|(_, t)| t.plays == 1).count();
    if once >= 10 {
        found.push(Fact {
            text: format!("{once} canciones sonaron una sola vez"),
            truth: true,
            answer: format!("De {plays} reproducciones en total"),
        });
    } else if traits.night > 0.0 {
        let share = (traits.night * 100.0).round() as u32;
        found.push(Fact {
            text: "Más de la mitad de tu música suena de noche".into(),
            truth: share > 50,
            answer: format!("Entre las 9 de la noche y las 5 suena el {share} %"),
        });
    }
    found
}

/// The character comes from the measure that stands out most from an ordinary listener's.
fn persona(t: &Traits) -> Persona {
    let ordinary = Traits { explorer: 0.45, variety: 0.85, night: 0.25, steady: 0.55 };
    let pulls = [
        (t.explorer - ordinary.explorer) / 0.45,
        (t.variety - ordinary.variety) / 0.4,
        (t.night - ordinary.night) / 0.4,
        (t.steady - ordinary.steady) / 0.45,
    ];
    let (which, pull) = pulls.iter().copied().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap_or((0, 0.0));
    let (name, line) = match (which, pull >= 0.0) {
        (0, true) => ("Cazador de canciones", "Casi nunca repites: siempre hay algo nuevo por oír."),
        (0, false) => ("Fiel a lo tuyo", "Cuando una canción te gusta, no la sueltas."),
        (1, true) => ("Mente abierta", "Ningún artista manda: te cabe de todo."),
        (1, false) => ("Fan número uno", "Un solo artista se llevó buena parte de tu tiempo."),
        (2, true) => ("Ave nocturna", "Tu música empieza cuando los demás se acuestan."),
        (2, false) => ("Luz de día", "Lo tuyo es escuchar mientras hay sol."),
        (3, true) => ("Banda sonora", "Apenas hubo días sin música."),
        _ => ("De momentos", "No escuchas todos los días, pero cuando lo haces, te quedas."),
    };
    Persona { name, line }
}

/// The songs of «Lo mejor de tu 2026»: the most played, each once.
pub fn best(listens: &[Listen], period: &Period, offset: i64, count: usize) -> Vec<Item> {
    let mut songs: HashMap<&str, (u32, f32, &Item)> = HashMap::new();
    for listen in listens.iter().filter(|l| l.counted && (period.from..period.to).contains(&local_day(l.t, offset))) {
        let entry = songs.entry(&listen.k).or_insert((0, 0.0, &listen.item));
        entry.0 += 1;
        entry.1 += listen.secs;
        entry.2 = &listen.item;
    }
    let mut ranked: Vec<_> = songs.into_iter().collect();
    ranked.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(b.1 .1.total_cmp(&a.1 .1)).then(a.0.cmp(b.0)));
    let mut seen = HashSet::new();
    ranked.into_iter().filter(|(k, _)| seen.insert(*k)).take(count).map(|(_, (.., item))| item.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;

    fn listen(day: i64, hour: u64, song: &str, artist: &str) -> Listen {
        Listen {
            t: day as u64 * DAY + hour * 3600,
            k: song.into(),
            title: song.into(),
            artist: artist.into(),
            genre: String::new(),
            secs: 180.0,
            counted: true,
            item: serde_json::from_str(&format!(r#"{{"kind":"youtube","id":"{song}","title":"{song}","artist":"{artist}","album":"","duration":180.0,"thumbnail":null}}"#)).unwrap(),
        }
    }

    fn one(name: &str) -> Vec<String> {
        vec![name.to_string()]
    }

    #[test]
    fn dates_go_both_ways() {
        for (y, m, d) in [(1970, 1, 1), (2024, 2, 29), (2026, 12, 31), (2027, 1, 1)] {
            assert_eq!(civil(days_from_civil(y, m, d)), (y, m, d));
        }
        assert_eq!(weekday(days_from_civil(2026, 12, 23)), "miércoles");
        assert_eq!(date(days_from_civil(2026, 11, 22)), "22 de noviembre");
    }

    #[test]
    fn a_short_history_says_when_it_starts() {
        let start = days_from_civil(2026, 11, 22);
        let mut history = Vec::new();
        for i in 0..40i64 {
            let artist = format!("artista {}", i % 6);
            history.push(listen(start + i % 30, 10 + (i as u64 % 12), &format!("canción {}", i % 15), &artist));
        }
        for hour in 0..6 {
            history.push(listen(start + 2, hour + 8, "repetida", "artista 0"));
        }
        let now = (start + 31) as u64 * DAY;
        let recap = tell(&history, &Period::year(2026), now, 0, one).expect("enough to tell");
        assert_eq!(recap.since.as_deref(), Some("desde el 22 de noviembre"));
        assert_eq!(recap.top[0].title, "repetida");
        assert_eq!(recap.plays, 46);
        assert!((recap.clock.iter().sum::<f64>() - recap.secs).abs() < 1.0);
        let (options, right) = recap.quiz.expect("a quiz");
        assert_eq!((options.len(), options[right].title.as_str()), (3, "repetida"));
        // The race ends with what each artist really has.
        let last = recap.race.last().expect("a race");
        for (minutes, (_, secs)) in last.minutes.iter().zip(&recap.artists) {
            assert!((*minutes as f64 - secs / 60.0).abs() < 0.1);
        }
        assert_eq!(recap.gem.expect("a gem").0.title, "repetida");
        assert!(recap.facts.iter().any(|f| f.truth && f.text.contains("«repetida» 6 veces")));
    }

    #[test]
    fn too_little_is_not_told() {
        let start = days_from_civil(2026, 5, 1);
        let history: Vec<_> = (0..10).map(|i| listen(start + i, 9, &format!("c{i}"), &format!("a{i}"))).collect();
        assert!(tell(&history, &Period::year(2026), (start + 20) as u64 * DAY, 0, one).is_none());
        assert!(periods(&history, (start + 20) as u64 * DAY, 0).is_empty());
    }

    /// `KODA_HISTORY=<copy of history.jsonl> cargo test --lib recap_of_a_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn recap_of_a_real_history() {
        let text = std::fs::read_to_string(std::env::var("KODA_HISTORY").unwrap()).unwrap();
        let history: Vec<Listen> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        let now = history.iter().map(|l| l.t).max().unwrap();
        for period in periods(&history, now, -4 * 3600) {
            println!("{:#?}", tell(&history, &period, now, -4 * 3600, one));
        }
    }
}
