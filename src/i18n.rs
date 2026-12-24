//! Texts of the user interface. Anything that a language doesn't translate is shown in English.

use std::sync::{LazyLock, RwLock};

use include_dir::{Dir, include_dir};
use serde_json::Value;

pub const DEFAULT: &str = "English";

static FILES: Dir = include_dir!("$CARGO_MANIFEST_DIR/lang");
static ENGLISH: LazyLock<Value> = LazyLock::new(|| load(DEFAULT).expect("built-in language file"));
static CURRENT: RwLock<Value> = RwLock::new(Value::Null);

fn load(language: &str) -> Option<Value> {
    let file = FILES.get_file(format!("{language}.json"))?;
    serde_json::from_slice(file.contents()).ok()
}

/// Names of all languages, starting with English.
pub fn languages() -> Vec<String> {
    let mut names: Vec<String> = FILES
        .files()
        .filter_map(|file| file.path().file_stem()?.to_str().map(str::to_owned))
        .collect();
    names.sort_by_key(|name| (name != DEFAULT, name.clone()));
    names
}

pub fn set_language(language: &str) {
    *CURRENT.write().unwrap() = load(language).unwrap_or_default();
}

fn lookup(texts: &Value, key: &str) -> Option<String> {
    key.split('/').try_fold(texts, |texts, part| texts.get(part))?.as_str().map(str::to_owned)
}

/// Returns the text for a key like "gui/status/idle".
pub fn t(key: &str) -> String {
    lookup(&CURRENT.read().unwrap(), key)
        .or_else(|| lookup(&ENGLISH, key))
        .unwrap_or_else(|| key.to_owned())
}

/// Same as `t`, but also fills in placeholders like "{channel}".
pub fn tf(key: &str, values: &[(&str, &str)]) -> String {
    values.iter().fold(t(key), |text, (name, value)| text.replace(&format!("{{{name}}}"), value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_language_files_are_valid() {
        let names = languages();
        assert_eq!(names[0], DEFAULT);
        assert!(names.len() > 20);
        for name in names {
            assert!(load(&name).is_some(), "{name} is not valid JSON");
        }
    }

    #[test]
    fn missing_texts_fall_back_to_english() {
        assert_eq!(lookup(&load("Deutsch").unwrap(), "gui/tabs/help").unwrap(), "Hilfe");
        assert_eq!(t("does/not/exist"), "does/not/exist");
        assert_eq!(tf("status/watching", &[("channel", "Noa")]), "Watching: Noa");
    }
}
