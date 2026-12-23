//! Translations of the interface. The English text is the key; `languages/*.json` has the others.

use std::{
    collections::HashMap,
    fmt::Display,
    sync::{
        LazyLock,
        atomic::{AtomicU8, Ordering},
    },
};

use library::LanguageChoice;

use crate::platform;

type Table = HashMap<&'static str, &'static str>;

static CURRENT: AtomicU8 = AtomicU8::new(0);
/// Read only when they are used, which most people's English never does.
static TABLES: [LazyLock<Table>; 3] = [
    LazyLock::new(|| read(GERMAN)),
    LazyLock::new(|| read(SPANISH)),
    LazyLock::new(|| read(FRENCH)),
];
const GERMAN: &str = include_str!("../languages/de.json");
const SPANISH: &str = include_str!("../languages/es.json");
const FRENCH: &str = include_str!("../languages/fr.json");

fn read(json: &'static str) -> Table {
    // A test makes sure that the files are valid.
    serde_json::from_str::<HashMap<String, String>>(json)
        .unwrap_or_default()
        .into_iter()
        .map(|(english, translated)| (&*english.leak(), &*translated.leak()))
        .collect()
}

pub fn set(choice: LanguageChoice) {
    let choice = match choice {
        LanguageChoice::System => match platform::language().get(..2) {
            Some("de") => LanguageChoice::German,
            Some("es") => LanguageChoice::Spanish,
            Some("fr") => LanguageChoice::French,
            _ => LanguageChoice::English,
        },
        chosen => chosen,
    };
    let table = match choice {
        LanguageChoice::System | LanguageChoice::English => 0,
        LanguageChoice::German => 1,
        LanguageChoice::Spanish => 2,
        LanguageChoice::French => 3,
    };
    CURRENT.store(table, Ordering::Relaxed);
}

/// The text in the current language.
pub fn tr(english: &'static str) -> &'static str {
    usize::from(CURRENT.load(Ordering::Relaxed))
        .checked_sub(1)
        .and_then(|table| TABLES.get(table)?.get(english).copied())
        .unwrap_or(english)
}

/// Marks a constant that is translated where it is used.
pub const fn key(english: &'static str) -> &'static str {
    english
}

pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    values.iter().fold(text.to_owned(), |text, (name, value)| {
        text.replace(&format!("{{{name}}}"), &value.to_string())
    })
}

/// Like `format!` for translated text: `tf!("Exported {name}", name = path.display())`.
#[macro_export]
macro_rules! tf {
    ($text:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::language::fill(
            $crate::language::tr($text),
            &[$((stringify!($name), &$value as &dyn std::fmt::Display)),+],
        )
    };
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::Path};

    use super::*;

    /// Every text that the source code passes to `tr`, `tf` or `key`.
    fn used_texts(folder: &Path, texts: &mut BTreeSet<String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                used_texts(&path, texts);
            } else if !path.ends_with("language.rs") {
                let source = fs::read_to_string(&path).unwrap();
                for start in ["tr(", "tf!(", "key(", "losses.push("] {
                    for (index, _) in source.match_indices(start) {
                        let is_whole_word = !source[..index]
                            .ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.');
                        let rest = source[index + start.len()..].trim_start();
                        if let Some(text) = rest.strip_prefix('"').filter(|_| is_whole_word) {
                            texts.insert(text[..text.find('"').unwrap()].to_owned());
                        }
                    }
                }
            }
        }
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}').map(|(name, _)| name))
            .collect()
    }

    #[test]
    fn every_language_has_every_text_with_the_same_placeholders() {
        let mut used = BTreeSet::new();
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        used_texts(&crates.join("app/src"), &mut used);
        // Lists what saving a rotation would lose.
        used_texts(&crates.join("codec/src"), &mut used);
        used.extend(codec::MetadataEntry::labels().map(ToOwned::to_owned));
        assert!(used.len() > 150);
        for (name, json) in [("de", GERMAN), ("es", SPANISH), ("fr", FRENCH)] {
            let table: HashMap<String, String> = serde_json::from_str(json).unwrap();
            let known: BTreeSet<String> = table.keys().cloned().collect();
            let missing: Vec<_> = used.difference(&known).collect();
            let unused: Vec<_> = known.difference(&used).collect();
            assert!(missing.is_empty(), "{name} misses {missing:#?}");
            assert!(unused.is_empty(), "{name} has unused {unused:#?}");
            for (english, translated) in &table {
                assert_eq!(placeholders(english), placeholders(translated), "{name}");
            }
        }
    }
}
