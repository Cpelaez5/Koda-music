#![cfg_attr(not(feature = "voice"), allow(dead_code))]
//! What a spoken request means: "súbele un poco", "cambia de canción", "pon Easier de 5 Seconds
//! of Summer"… Plain Spanish rules over a normalised transcript (lower case, no accents, no
//! punctuation); the recogniser's spelling slips ("bajale", "subele", "pauza") are covered by
//! matching word stems.

#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    /// Louder / quieter by this many points (of 100).
    VolumeUp(f32),
    VolumeDown(f32),
    VolumeSet(f32),
    Mute,
    Unmute,
    Next,
    Previous,
    Pause,
    Resume,
    /// Start the song over.
    Restart,
    Like,
    Unlike,
    Shuffle,
    Repeat,
    Lyrics,
    FullScreen,
    ExitFullScreen,
    WhatsPlaying,
    /// Play this (a song, an artist, "X de Y").
    Play(String),
    /// A mix (radio) from this song or artist; empty = from what is playing.
    Mix(String),
    /// The user's own music (the library), shuffled.
    PlayLibrary,
    /// "Mis favoritos".
    PlayFavorites,
    /// Heard, but not a request Koda knows.
    Unknown(String),
}

/// How a name sounds, roughly, to a Spanish speaker: "skrillex" and "escrimic" come closer.
pub fn phonetic(text: &str) -> String {
    let mut out = String::new();
    for word in text.split(' ') {
        // A Spanish "e" before "s" + consonant ("escrillex" for "skrillex").
        let word = match word.strip_prefix("es") {
            Some(rest) if rest.chars().next().is_some_and(|c| !"aeiou".contains(c)) => format!("s{rest}"),
            _ => word.to_string(),
        };
        let word = word.replace("ph", "f").replace("ll", "l").replace("sh", "s").replace("ch", "c").replace("x", "ks").replace("th", "t");
        for c in word.chars() {
            let c = match c {
                'c' | 'q' | 'k' | 'g' => 'k',
                'v' | 'b' | 'w' => 'b',
                'z' | 's' => 's',
                'y' | 'i' | 'e' => 'i',
                'o' | 'u' => 'u',
                'h' => continue,
                c => c,
            };
            if !out.ends_with(c) {
                out.push(c);
            }
        }
    }
    out
}

/// 0..1: 1 minus the edit distance over the longer length.
pub fn sound_alike(a: &str, b: &str) -> f32 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut previous = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let current = row[j];
            row[j] = (row[j] + 1).min(row[j - 1] + 1).min(previous + usize::from(a[i - 1] != b[j - 1]));
            previous = current;
        }
    }
    1.0 - row[b.len()] as f32 / a.len().max(b.len()) as f32
}

/// Lower case, accents and punctuation out, spaces collapsed.
pub fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c if c.is_alphanumeric() || c == '%' => c,
            '$' | '&' => c,
            '\'' | '’' => continue,
            _ => ' ',
        };
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether the transcript starts by calling Koda ("Oye Koda", "Koyakoda", "Foie Koda"): a
/// wake phrase heard in conversation is followed by anything but that.
pub fn calls_koda(transcript: &str) -> bool {
    let text = normalise(transcript);
    text.split(' ').take(4).any(|w| {
        w.ends_with("coda") || w.ends_with("koda") || w.ends_with("oda") && w.len() <= 6 || matches!(w, "cota" | "kota" | "joga" | "goda" | "coda" | "toda")
    })
}

/// Drops the wake phrase (and fillers) from the front: "oye koda, súbele" → "subele".
fn strip_wake(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').collect();
    let mut i = 0;
    while i < words.len() && i < 4 {
        let w = words[i];
        let wake = matches!(w, "oye" | "hola" | "hey" | "ey" | "ok" | "okey" | "okay" | "oiga" | "eh" | "a" | "o" | "k" | "por" | "favor")
            // Only close likenesses ("koda", "coda", "goda"): "quita" must stay.
            || sound_alike(&phonetic(w), "kuda") >= 0.75
            || w.starts_with("cod")
            || w.starts_with("kod")
            || w == "coda"
            || w == "koda"
            || w == "toda"
            || w == "cora";
        if !wake {
            break;
        }
        i += 1;
    }
    let rest = words[i..].join(" ");
    rest.trim_end_matches(" por favor").to_string()
}

fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.split(' ').any(|t| t == *w))
}

fn has_stem(text: &str, stems: &[&str]) -> bool {
    text.split(' ').any(|t| stems.iter().any(|s| t.starts_with(s)))
}

fn has_phrase(text: &str, phrases: &[&str]) -> bool {
    let padded = format!(" {text} ");
    phrases.iter().any(|p| padded.contains(&format!(" {p} ")))
}

/// A number said with digits or words ("50", "cincuenta", "setenta y cinco", "100%").
fn number(text: &str) -> Option<f32> {
    let words: Vec<&str> = text.split(' ').collect();
    for (i, w) in words.iter().enumerate() {
        if let Ok(n) = w.trim_end_matches('%').parse::<f32>() {
            return Some(n);
        }
        let tens = match *w {
            "diez" => Some(10.0),
            "veinte" => Some(20.0),
            "treinta" => Some(30.0),
            "cuarenta" => Some(40.0),
            "cincuenta" => Some(50.0),
            "sesenta" => Some(60.0),
            "setenta" => Some(70.0),
            "ochenta" => Some(80.0),
            "noventa" => Some(90.0),
            "cien" | "ciento" => Some(100.0),
            "cero" => Some(0.0),
            "quince" => Some(15.0),
            "veinticinco" => Some(25.0),
            _ => None,
        };
        if let Some(t) = tens {
            let unit = match (words.get(i + 1), words.get(i + 2)) {
                (Some(&"y"), Some(u)) => match *u {
                    "uno" | "un" => 1.0,
                    "dos" => 2.0,
                    "tres" => 3.0,
                    "cuatro" => 4.0,
                    "cinco" => 5.0,
                    "seis" => 6.0,
                    "siete" => 7.0,
                    "ocho" => 8.0,
                    "nueve" => 9.0,
                    _ => 0.0,
                },
                _ => 0.0,
            };
            return Some(t + unit);
        }
    }
    None
}

/// How big a step "un poco" / "mucho" asks for.
fn step(text: &str) -> f32 {
    if has_phrase(text, &["un poquito", "poquito", "un pelin", "un toque"]) {
        5.0
    } else if has_phrase(text, &["un poco", "poco"]) {
        10.0
    } else if has(text, &["mucho", "bastante", "harto", "full", "todo", "maximo"]) {
        30.0
    } else {
        15.0
    }
}

/// What to play after "pon", "reproduce"…: the words after the verb, without "la canción", "algo de"…
fn query_after(text: &str, verbs: &[&str]) -> Option<String> {
    let words: Vec<&str> = text.split(' ').collect();
    let at = words.iter().position(|w| verbs.iter().any(|v| w == v))?;
    let mut rest: Vec<&str> = words[at + 1..].to_vec();
    // "quiero escuchar la canción…", "ponme algo de…": verbs, pronouns, articles and "canción",
    // in any order, come before the name.
    while rest.first().is_some_and(|w| {
        verbs.contains(w)
            || matches!(*w, "me" | "nos" | "la" | "el" | "los" | "las" | "una" | "un" | "unas" | "unos" | "cancion" | "canciones" | "tema" | "temas" | "musica" | "algo" | "de" | "del")
    }) {
        rest.remove(0);
    }
    let query = rest.join(" ");
    (!query.is_empty()).then_some(query)
}

pub fn parse(transcript: &str) -> Intent {
    let text = strip_wake(&normalise(transcript));
    let t = text.as_str();
    if t.is_empty() {
        return Intent::Unknown(String::new());
    }

    // Volume.
    let volume_word = has_stem(t, &["volum", "sonido", "audio"]);
    if (has_stem(t, &["silenci", "mute", "mutea", "calla"]) || has_phrase(t, &["sin sonido"])) && !has_stem(t, &["quita", "desactiva"]) {
        return Intent::Mute;
    }
    if has_phrase(t, &["quita el silencio", "quitale el silencio", "activa el sonido", "con sonido", "desmutea"]) {
        return Intent::Unmute;
    }
    if let Some(n) = number(t).filter(|_| volume_word || has_stem(t, &["pon", "deja", "sub", "baj"])) {
        if volume_word || has(t, &["al", "en", "a"]) {
            return Intent::VolumeSet(n.clamp(0.0, 100.0));
        }
    }
    let up = has_stem(t, &["sub", "sube", "suba", "aument", "alza", "levant"]) || has_phrase(t, &["mas alto", "mas fuerte", "mas volumen", "mas duro", "dale volumen"]);
    let down = has_stem(t, &["baj", "disminu", "reduc", "bajal", "bahal", "vajal"]) || has_phrase(t, &["mas bajo", "mas despacio", "mas suave", "menos volumen", "mas quedito"]);
    if up && !down {
        return Intent::VolumeUp(step(t));
    }
    if down && !up {
        return Intent::VolumeDown(step(t));
    }

    // Moving through the queue.
    if has_phrase(t, &["la anterior", "cancion anterior", "la de antes", "regresa", "devuelvete", "atras", "vuelve a la anterior", "la pasada"])
        || has(t, &["anterior", "previous", "back"])
    {
        return Intent::Previous;
    }
    if has_phrase(t, &["desde el principio", "otra vez", "de nuevo", "desde el inicio", "repite esta", "reinicia"]) {
        return Intent::Restart;
    }
    if has(t, &["next", "skip"]) || has_stem(t, &["siguient", "seguient", "sigient", "segient", "siguent", "proxim", "salta", "saltal", "skip", "adelant"])
        || has_phrase(t, &["cambia de cancion", "cambiala", "cambia la cancion", "otra cancion", "pasa la", "pasala", "la que sigue", "cambia esta", "cambia de tema", "cambiar de cancion"])
        || (has_stem(t, &["cambi"]) && !has_stem(t, &["volum"]))
    {
        return Intent::Next;
    }

    // Play / pause.
    if has_stem(t, &["paus", "pauz", "deten", "detien", "para la", "stop"]) || has(t, &["para", "alto"]) && t.split(' ').count() <= 3 {
        return Intent::Pause;
    }
    if has_stem(t, &["reanud", "continu", "resum"]) || has_phrase(t, &["dale play", "dale al play", "sigue sonando", "quita la pausa", "play"]) {
        return Intent::Resume;
    }

    // Favourites: "mi música favorita", "mis favoritos" (Whisper may glue "mi música").
    let glued = t.replace("mimusica", "mi musica");
    // (Whisper may spell it in English: "favourite", "favourita".)
    let favorites = has_stem(&glued, &["favorit", "favort", "favourit", "favorite"]) || glued.contains("for rita") || glued.contains("fav rita");
    let list_named = has_phrase(&glued, &["mi musica", "mis canciones", "mis favoritos", "mis favoritas", "mi lista", "musica favorita", "canciones favoritas", "musica favourita", "musica favourite"])
        || (has_stem(&glued, &["music", "cancion"]) && favorites);
    let play_verb = has_stem(&glued, &["pon", "coloc", "colot", "kolot", "reproduc", "toca", "escuch", "skuch", "skul"]);
    // "Agrega esta canción a mis favoritos": saving the song playing, not playing the list.
    let saving = has_stem(&glued, &["agreg", "añad", "anad", "guard", "marc", "mete", "met"])
        || has_phrase(&glued, &["a mis favoritos", "a favoritos", "en favoritos", "en mis favoritos", "a mis favoritas", "esta cancion"]);
    if favorites && saving && !has_stem(&glued, &["pon", "coloc", "reproduc", "toca", "escuch"]) {
        return Intent::Like;
    }
    if favorites && (list_named || play_verb) {
        return Intent::PlayFavorites;
    }
    // The song.
    if has_phrase(t, &["no me gusta", "quita de favoritos", "quitala de favoritos", "ya no me gusta"]) {
        return Intent::Unlike;
    }
    if has_phrase(t, &["me gusta", "me encanta", "a favoritos", "en favoritos", "guardala", "guarda esta", "dale like", "like"]) || has_stem(t, &["favorit"]) {
        return Intent::Like;
    }
    if has_stem(t, &["aleatori", "mezcl", "shuffle", "revuelv"]) {
        return Intent::Shuffle;
    }
    if has_stem(t, &["repet", "repit", "bucle", "bucl", "bugl", "loop"]) {
        return Intent::Repeat;
    }
    if has_stem(t, &["letra", "lyric", "karaoke", "karaok", "caraok", "karao", "carao"]) {
        return Intent::Lyrics;
    }
    let off_word = has_stem(t, &["desactiv", "dezactiv", "desaktiv", "dezaktiv", "quit", "sal", "apag", "cierr"]) || has_phrase(t, &["de sactiva", "de activa"]);
    if has_phrase(t, &["pantalla normal", "vista normal", "modo normal"]) || (off_word && (has(t, &["completa"]) || has_phrase(t, &["full screen", "big picture"]))) {
        return Intent::ExitFullScreen;
    }
    // ("la pandemia completa", "pandaya completa": "pantalla" misheard.)
    if has_phrase(t, &["pantalla completa", "big picture", "modo cine", "en grande", "full screen", "fullscreen"]) || (has_stem(t, &["complet", "complic", "compleat"]) && has_stem(t, &["pan", "pant", "fan"])) {
        return Intent::FullScreen;
    }
    if has_phrase(t, &["que suena", "que esta sonando", "que cancion es", "como se llama", "quien canta", "que es esto"]) {
        return Intent::WhatsPlaying;
    }

    // The user's own music: "música local", "mi música", "mis canciones".
    let glued = t.replace("mimusica", "mi musica");
    if (has_stem(&glued, &["music"]) && has_stem(&glued, &["local", "locad", "locat"])) || has_phrase(&glued, &["musica local", "mi musica", "mis canciones", "mi biblioteca", "musica descargada", "mis descargas", "canciones descargadas", "musica guardada"]) {
        return Intent::PlayLibrary;
    }

    // Mixes: "pon un mix de X", "radio de X", "algo parecido".
    if has_stem(t, &["mix", "radio"]) || has_phrase(t, &["algo parecido", "algo similar", "parecidas a esta", "como esta"]) {
        let words: Vec<&str> = t.split(' ').collect();
        let from = words.iter().position(|w| w.starts_with("mix") || w.starts_with("radio")).map(|i| i + 1).unwrap_or(words.len());
        let mut rest: Vec<&str> = words[from..].to_vec();
        while rest.first().is_some_and(|w| matches!(*w, "de" | "del" | "con" | "la" | "el" | "esta" | "este")) {
            rest.remove(0);
        }
        let rest = rest.join(" ");
        let rest = if matches!(rest.as_str(), "cancion" | "tema" | "") { String::new() } else { rest };
        return Intent::Mix(rest);
    }

    // Playing something by name.
    // "on": a "pon" whose "p" the microphone missed.
    let verbs = ["pon", "on", "ponme", "poner", "coloca", "colocame", "reproduce", "reproduceme", "reproducir", "toca", "tocame", "quiero", "escuchar", "busca", "buscame", "play", "suena", "abre"];
    if let Some(query) = query_after(t, &verbs) {
        if !query.is_empty() && !matches!(query.as_str(), "musica" | "algo" | "play") {
            return Intent::Play(query);
        }
        return Intent::Resume;
    }
    // "Reproduce música", "pon algo": just music (what was playing, or the library).
    if t.split(' ').any(|w| verbs.contains(&w)) {
        return Intent::Resume;
    }

    // One or two words Whisper misspelled ("fausa", "balsa", "fahosa la música" for "pausa"):
    // the short command they sound like.
    let words: Vec<&str> = t
        .split(' ')
        .filter(|w| w.len() > 1 && !matches!(*w, "la" | "el" | "musica" | "cancion" | "esta" | "por" | "favor" | "ya" | "ok" | "okay"))
        .filter(|w| sound_alike(&phonetic(w), "kuda") < 0.6)
        .collect();
    if !words.is_empty() && words.len() <= 2 {
        let commands = [
            ("pausa", Intent::Pause),
            ("pausar", Intent::Pause),
            ("siguiente", Intent::Next),
            ("anterior", Intent::Previous),
            ("silencio", Intent::Mute),
            ("continua", Intent::Resume),
            ("play", Intent::Resume),
            ("letra", Intent::Lyrics),
            ("aleatorio", Intent::Shuffle),
            ("repetir", Intent::Repeat),
        ];
        let mut best: Option<(f32, Intent)> = None;
        for word in &words {
            let heard = phonetic(word);
            for (name, intent) in &commands {
                let score = sound_alike(&heard, &phonetic(name));
                if score >= 0.55 && best.as_ref().is_none_or(|(b, _)| score > *b) {
                    best = Some((score, intent.clone()));
                }
            }
        }
        if let Some((_, intent)) = best {
            return intent;
        }
    }
    Intent::Unknown(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_requests() {
        assert_eq!(parse("Oye Koda, súbele un poco"), Intent::VolumeUp(10.0));
        assert_eq!(parse("Súbele un poco al volumen."), Intent::VolumeUp(10.0));
        assert_eq!(parse("súbele"), Intent::VolumeUp(15.0));
        assert_eq!(parse("Báhale."), Intent::VolumeDown(15.0));
        assert_eq!(parse("bájale mucho"), Intent::VolumeDown(30.0));
        assert_eq!(parse("pon el volumen al 50"), Intent::VolumeSet(50.0));
        assert_eq!(parse("volumen en setenta y cinco"), Intent::VolumeSet(75.0));
        assert_eq!(parse("más alto"), Intent::VolumeUp(15.0));
        assert_eq!(parse("silencio"), Intent::Mute);
    }

    #[test]
    fn queue_requests() {
        assert_eq!(parse("Cambia de canción."), Intent::Next);
        assert_eq!(parse("Cambier de canción."), Intent::Next);
        assert_eq!(parse("Coloca la siguiente canción."), Intent::Next);
        assert_eq!(parse("pasa la"), Intent::Next);
        assert_eq!(parse("Ok, Go on, Seguiente, Conzo"), Intent::Next);
        assert_eq!(parse("Ok, Koda, Next Next"), Intent::Next);
        assert_eq!(parse("previous"), Intent::Previous);
        assert_eq!(parse("la anterior"), Intent::Previous);
        assert_eq!(parse("Pauza."), Intent::Pause);
        assert_eq!(parse("pausa"), Intent::Pause);
        assert_eq!(parse("dale play"), Intent::Resume);
        assert_eq!(parse("ponla otra vez"), Intent::Restart);
    }

    #[test]
    fn playing_by_name() {
        assert_eq!(parse("Pon Easier de 5 Seconds of Summer."), Intent::Play("easier de 5 seconds of summer".into()));
        assert_eq!(parse("Oye coda, reproduce algo de Coldplay"), Intent::Play("coldplay".into()));
        assert_eq!(parse("quiero escuchar la canción Hot Soup"), Intent::Play("hot soup".into()));
        assert_eq!(parse("pon un mix de Amaarae"), Intent::Mix("amaarae".into()));
        assert_eq!(parse("pon algo parecido"), Intent::Mix(String::new()));
        assert_eq!(parse("Oye Koda, Coloca Meme Música Local"), Intent::PlayLibrary);
        assert_eq!(parse("pon mi música"), Intent::PlayLibrary);
        assert_eq!(parse("Okey, Koda, Coloca Mín, Musica, Locada"), Intent::PlayLibrary);
        assert_eq!(parse("reproduce música"), Intent::Resume);
        assert_eq!(parse("Ok, Koda, Coloca, Mi Musical Local"), Intent::PlayLibrary);
        assert_eq!(parse("Oye, Quarro, Coloca, Mimusica, For Rita"), Intent::PlayFavorites);
        assert_eq!(parse("pon mis favoritos"), Intent::PlayFavorites);
        assert_eq!(parse("Ok, Koda, Agrega esta canción a mi favoritos"), Intent::Like);
        assert_eq!(parse("guarda esta en favoritos"), Intent::Like);
        assert_eq!(parse("Oliver, Kolotami, Musica, Favourita, Kolota"), Intent::PlayFavorites);
        assert_eq!(parse("Boy, Koda, Skullochame, Música favorita"), Intent::PlayFavorites);
        assert_eq!(parse("esto me gusta, a favoritos"), Intent::Like);
    }

    #[test]
    fn the_song_itself() {
        assert_eq!(parse("me gusta esta"), Intent::Like);
        assert_eq!(parse("muestra la letra"), Intent::Lyrics);
        assert_eq!(parse("pantalla completa"), Intent::FullScreen);
        assert_eq!(parse("qué canción es esta"), Intent::WhatsPlaying);
        assert!(matches!(parse("el perro ladra en la noche"), Intent::Unknown(_)));
        assert_eq!(parse("O, K, Koran, Fausa"), Intent::Pause);
        assert_eq!(parse("Ok, Koda, Balsa"), Intent::Pause);
        assert_eq!(parse("Ok, Koda, Fahosa la música"), Intent::Pause);
        assert!(matches!(parse("hola"), Intent::Unknown(_)));
        assert_eq!(parse("Ok, toda, Activa el bugle"), Intent::Repeat);
        assert_eq!(parse("O, K, Koda, Coloca la pandemia completa"), Intent::FullScreen);
        assert_eq!(parse("David, Activara Panthe Hay Complica"), Intent::FullScreen);
        assert_eq!(parse("Quita, La pantalla completa"), Intent::ExitFullScreen);
        assert_eq!(parse("Activa, El Modo, Caráo, Oki"), Intent::Lyrics);
        assert_eq!(parse("Dezaktiva, La pantalla completa"), Intent::ExitFullScreen);
        assert_eq!(parse("De Sactiva, El modo pantalla completa"), Intent::ExitFullScreen);
        assert_eq!(parse("Kim Conor, Desactiva la pantalla completa"), Intent::ExitFullScreen);
    }
}
