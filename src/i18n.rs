//! The active catalog is shared by UI and worker error messages.
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Default, Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    System,
    English,
    Simplified,
    Traditional,
}

type Catalog = HashMap<String, String>;
static CATALOGS: LazyLock<[Catalog; 3]> = LazyLock::new(|| {
    [
        include_str!("../locales/en.json"),
        include_str!("../locales/zh-CN.json"),
        include_str!("../locales/zh-TW.json"),
    ]
    .map(|json| serde_json::from_str(json).expect("embedded translations"))
});
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

impl Language {
    pub fn detect(locale: &str) -> Self {
        let locale = locale.to_ascii_lowercase().replace('_', "-");
        let mut tags = locale.split('-');
        if tags.next() != Some("zh") {
            return Self::English;
        }
        for tag in tags {
            match tag {
                "hant" | "tw" | "hk" | "mo" => return Self::Traditional,
                "hans" => return Self::Simplified,
                _ => (),
            }
        }
        Self::Simplified
    }

    pub fn activate(self) {
        let language = if self == Self::System {
            Self::detect(&sys_locale::get_locale().unwrap_or_default())
        } else {
            self
        };
        let index = match language {
            Self::Simplified => 1,
            Self::Traditional => 2,
            _ => 0,
        };
        ACTIVE.store(index, Ordering::Relaxed);
        gpui_kit::component::set_locale(["en", "zh-CN", "zh-TW"][index]);
    }
}

pub fn t(key: &'static str) -> &'static str {
    CATALOGS[ACTIVE.load(Ordering::Relaxed)]
        .get(key)
        .or_else(|| CATALOGS[0].get(key))
        .map(String::as_str)
        .unwrap_or(key)
}

#[test]
fn catalogs_are_complete() {
    let english = &CATALOGS[0];
    for catalog in &*CATALOGS {
        assert_eq!(catalog.len(), english.len());
        for key in english.keys() {
            assert!(!catalog[key].trim().is_empty(), "{key}");
        }
    }
    assert_eq!(Language::detect("zh_Hant_HK"), Language::Traditional);
    assert_eq!(Language::detect("zh-CN"), Language::Simplified);
    assert_eq!(Language::detect("fr-CA"), Language::English);
}
