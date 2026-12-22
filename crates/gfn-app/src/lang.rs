//! The interface's language. Every text is written once in each language, where it is used:
//! `tr!("Cancel", "Cancelar")`, or `trf!` for one with values in it.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

/// The TV's own settings, which the app sandbox shows on webOS 4.
const TV_LOCALE: &str = "/var/luna/preferences/localeInfo";

static SPANISH: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Spanish,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Spanish];

    /// As stored, and as the core's `appLanguage`.
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Spanish => "es",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|language| language.code() == code)
    }

    /// In the language itself, so it can be found by someone who reads no other.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Spanish => "Español",
        }
    }

    /// Spanish on a TV set to it, English otherwise.
    pub fn of_tv() -> Self {
        let locale = if crate::TV { std::fs::read_to_string(TV_LOCALE).unwrap_or_default() } else { String::new() };
        if is_spanish(&locale) { Self::Spanish } else { Self::English }
    }
}

fn is_spanish(locale_info: &str) -> bool {
    let compact: String = locale_info.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains(r#""UI":"es"#)
}

pub fn set(language: Language) {
    SPANISH.store(language == Language::Spanish, Ordering::Relaxed);
}

pub fn current() -> Language {
    if SPANISH.load(Ordering::Relaxed) { Language::Spanish } else { Language::English }
}

/// The text in the interface's language: English first, then Spanish.
macro_rules! tr {
    ($english:expr, $spanish:expr $(,)?) => {
        match $crate::lang::current() {
            $crate::lang::Language::English => $english,
            $crate::lang::Language::Spanish => $spanish,
        }
    };
}

/// [`tr!`] with values, as in `format!`.
macro_rules! trf {
    ($english:literal, $spanish:literal $(, $($value:tt)*)?) => {
        match $crate::lang::current() {
            $crate::lang::Language::English => format!($english $(, $($value)*)?),
            $crate::lang::Language::Spanish => format!($spanish $(, $($value)*)?),
        }
    };
}

pub(crate) use {tr, trf};

/// What went wrong and what to do about it, in a sentence. The error itself goes to the log, and
/// [`problem_code`] to a corner of the window.
pub fn problem(message: &str) -> &'static str {
    const CAUSES: [(&[&str], &str, &str); 12] = [
        (&["sign-in was cancelled"], "The sign-in was cancelled.", "Se canceló el inicio de sesión."),
        (&["sign-in ended"], "The sign-in wasn't completed.", "El inicio de sesión no se completó."),
        (
            &["none was found"],
            "GeForce NOW says a session is open, but it can't be found. Wait a minute and try again.",
            "GeForce NOW dice que hay una sesión abierta, pero no aparece. Espera un minuto e inténtalo de nuevo.",
        ),
        (
            &["terminated_by_another_client"],
            "This account started playing on another device, so GeForce NOW closed the session here.",
            "Esta cuenta empezó a jugar en otro dispositivo, así que GeForce NOW cerró la sesión aquí.",
        ),
        (&["the session ended", "session_terminated", "410 gone"], "GeForce NOW closed the session.", "GeForce NOW cerró la sesión."),
        (&["timed out", "timeout"], "GeForce NOW took too long to answer.", "GeForce NOW tardó demasiado en responder."),
        (&["unauthorized", "expired"], "Your sign-in has expired or wasn't accepted.", "Tu inicio de sesión venció o no fue aceptado."),
        (&["nvst", "stream engine", "rtsp"], "The connection to the game was lost.", "Se perdió la conexión con el juego."),
        (
            &["showed no picture"],
            "The TV couldn't show this stream. In Settings, Picture, choose H.265 or a lower resolution.",
            "La TV no pudo mostrar esta transmisión. En Configuración, Imagen, elige H.265 o una resolución más baja.",
        ),
        (&["decoder", "keyframe", "video"], "The TV stopped showing the video.", "La TV dejó de mostrar el video."),
        (
            &["request failed", "network", "dns", "error sending", "discovery failed", "fetch failed"],
            "GeForce NOW can't be reached. Check the TV's internet.",
            "No hay conexión con GeForce NOW. Revisa el internet de la TV.",
        ),
        (
            &["core process", "protocol error", "io error"],
            "A part of the app stopped working. Close it and open it again.",
            "Un componente de la app dejó de funcionar. Ciérrala y ábrela otra vez.",
        ),
    ];
    let lower = message.to_lowercase();
    let known = CAUSES.iter().find(|(words, ..)| words.iter().any(|word| lower.contains(word)));
    match (known, current()) {
        (Some((_, english, _)), Language::English) => english,
        (Some((_, _, spanish)), Language::Spanish) => spanish,
        (None, _) => tr!("Something unexpected happened.", "Pasó algo inesperado."),
    }
}

/// The short code to quote when reporting `message` ("network_error"), or the message itself when it
/// has none.
pub fn problem_code(message: &str) -> &str {
    let is_code = |part: &&str| part.contains('_') && part.bytes().all(|c| c.is_ascii_lowercase() || c == b'_');
    message.split(": ").find(is_code).unwrap_or(message)
}

/// The language to ask for a game in. `offered` are the codes the service lists for it; none means
/// it did not say.
pub fn game_language(language: Language, offered: &[String]) -> String {
    // The service lists Latin American Spanish as es_MX today, never as es_419.
    const SPANISH: [&str; 3] = ["es_419", "es_MX", "es_ES"];
    if language == Language::English {
        return "en_US".to_owned();
    }
    if offered.is_empty() {
        // Nearly every game in Spanish has Spain's; a third have the Latin American one.
        return SPANISH[2].to_owned();
    }
    let same = |a: &str, b: &str| a.replace('-', "_").eq_ignore_ascii_case(b);
    let preferred = SPANISH.iter().find_map(|wanted| offered.iter().find(|code| same(code, wanted)));
    let any = || offered.iter().find(|code| code.to_lowercase().split(['_', '-']).next() == Some("es"));
    preferred.or_else(any).map_or_else(|| "en_US".to_owned(), Clone::clone)
}

/// The languages `catalog.game.get` lists for a store version of a game.
pub fn offered_languages(game: &Value, variant: &str) -> Vec<String> {
    game["variants"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["id"] == variant)
        .and_then(|v| v["supportedLanguages"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["language"].as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn spanish_tvs_are_recognised() {
        assert!(is_spanish(r#"{"localeInfo":{"locales":{"UI":"es-CO","TV":"es-CO"}}}"#));
        assert!(is_spanish(r#"{ "locales": { "UI": "es-ES" } }"#));
        assert!(!is_spanish(r#"{"locales":{"UI":"en-US","STT":"es-MX"}}"#));
        assert!(!is_spanish(""));
    }

    #[test]
    fn games_prefer_latin_american_spanish_then_spains_then_english() {
        let pick = |codes: &[&str]| game_language(Language::Spanish, &codes.iter().map(|c| (*c).to_owned()).collect::<Vec<_>>());
        assert_eq!(pick(&["en_US", "es_ES", "es_419"]), "es_419");
        assert_eq!(pick(&["es_ES", "es_MX"]), "es_MX");
        assert_eq!(pick(&["en_US", "es_ES"]), "es_ES");
        assert_eq!(pick(&["en_US", "es-AR"]), "es-AR");
        assert_eq!(pick(&["en_US", "fr_FR", "est_EE"]), "en_US");
        assert_eq!(pick(&[]), "es_ES");
        assert_eq!(game_language(Language::English, &["es_419".to_owned()]), "en_US");
    }

    #[test]
    fn offered_languages_are_those_of_the_chosen_store_version() {
        let game = json!({"variants": [
            {"id": "1", "supportedLanguages": [{"language": "en_US"}]},
            {"id": "2", "supportedLanguages": [{"language": "en_US"}, {"language": "es_ES"}]},
            {"id": "3", "supportedLanguages": null},
        ]});
        assert_eq!(offered_languages(&game, "2"), ["en_US", "es_ES"]);
        assert!(offered_languages(&game, "3").is_empty());
        assert!(offered_languages(&game, "4").is_empty());
    }

    #[test]
    fn problems_are_a_sentence_and_a_code() {
        assert_eq!(problem("catalog.library.list: request timed out"), tr!("GeForce NOW took too long to answer.", "GeForce NOW tardó demasiado en responder."));
        assert_eq!(
            problem("Session polling failed (410 Gone): SESSION_TERMINATED_BY_ANOTHER_CLIENT"),
            tr!(
                "This account started playing on another device, so GeForce NOW closed the session here.",
                "Esta cuenta empezó a jugar en otro dispositivo, así que GeForce NOW cerró la sesión aquí."
            )
        );
        assert_eq!(problem("Session polling failed (410 Gone): SESSION_TERMINATED"), tr!("GeForce NOW closed the session.", "GeForce NOW cerró la sesión."));
        assert_eq!(
            problem("video decoder error (H264): the TV showed no picture in 5 s; 3 decoders failed in a row"),
            tr!(
                "The TV couldn't show this stream. In Settings, Picture, choose H.265 or a lower resolution.",
                "La TV no pudo mostrar esta transmisión. En Configuración, Imagen, elige H.265 o una resolución más baja."
            )
        );
        assert_eq!(problem("???"), tr!("Something unexpected happened.", "Pasó algo inesperado."));
        assert_eq!(problem_code("catalog.library.list: network_error: Catalog query failed: error sending request"), "network_error");
        assert_eq!(problem_code("catalog.library.list: request timed out"), "catalog.library.list: request timed out");
    }
}
