use std::collections::{HashMap, HashSet};
use std::path::Path;

use duet_core::{db::DuetDb, paths::duet_db_path};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct TranslationResult {
    status: String,
    #[serde(default)]
    translations: HashMap<String, String>,
}

impl TranslationResult {
    fn empty(status: &str) -> Self {
        Self {
            status: status.into(),
            translations: HashMap::new(),
        }
    }
}

#[cfg(duet_translation)]
fn system_translate(texts: &[String]) -> TranslationResult {
    use std::ffi::{CStr, CString, c_char, c_void};
    unsafe extern "C" {
        fn duet_translate_skills(input: *const c_char) -> *mut c_char;
        fn free(ptr: *mut c_void);
    }
    let input = CString::new(serde_json::to_vec(texts).unwrap()).unwrap();
    // SAFETY: Swift synchronously copies the NUL-terminated JSON and returns an
    // owned strdup buffer (or null). Decode into owned Rust data before freeing.
    let output = unsafe { duet_translate_skills(input.as_ptr()) };
    if output.is_null() {
        return TranslationResult::empty("failed");
    }
    let result = unsafe { serde_json::from_slice(CStr::from_ptr(output).to_bytes()) };
    unsafe { free(output.cast()) };
    result.unwrap_or_else(|_| TranslationResult::empty("failed"))
}

#[cfg(not(duet_translation))]
fn system_translate(_: &[String]) -> TranslationResult {
    TranslationResult::empty("unsupported")
}

fn translate_cached(
    db_path: &Path,
    texts: Vec<String>,
    translate: impl FnOnce(&[String]) -> TranslationResult,
) -> TranslationResult {
    let mut result = TranslationResult::empty("ready");
    let mut missing = Vec::new();
    let mut seen = HashSet::new();
    // Do not hold a DB connection or the skill discovery lock during translation.
    let db = DuetDb::open(db_path).ok();
    for text in texts {
        if text.trim().is_empty() || !seen.insert(text.clone()) {
            continue;
        }
        if let Some(value) = db
            .as_ref()
            .and_then(|d| d.skill_translation(&text).ok().flatten())
        {
            result.translations.insert(text, value);
        } else {
            missing.push(text);
        }
    }
    drop(db);
    if missing.is_empty() {
        return result;
    }
    let mut fresh = translate(&missing);
    result.status = fresh.status;
    if !fresh.translations.is_empty() {
        let db = DuetDb::open(db_path).ok();
        for text in missing {
            if let Some(value) = fresh
                .translations
                .remove(&text)
                .filter(|v| !v.trim().is_empty())
            {
                if let Some(db) = &db
                    && let Err(err) = db.cache_skill_translation(&text, &value)
                {
                    tracing::warn!("无法保存技能翻译缓存 {err}");
                }
                result.translations.insert(text, value);
            }
        }
    }
    result
}

#[tauri::command]
pub async fn translate_skill_texts(texts: Vec<String>) -> Result<TranslationResult, String> {
    if texts.len() > 32 || texts.iter().any(|s| s.len() > 32768) {
        return Err("单次翻译内容过长".into());
    }
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = SERIAL.lock().await;
    tokio::task::spawn_blocking(move || translate_cached(&duet_db_path(), texts, system_translate))
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_only_successes_and_refreshes_changed_text() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("cache.db");
        let first = translate_cached(&path, vec!["A".into(), "A".into(), "B".into()], |missing| {
            assert_eq!(missing, &["A", "B"]);
            TranslationResult {
                status: "partial".into(),
                translations: HashMap::from([("A".into(), "甲".into())]),
            }
        });
        assert_eq!(first.translations.len(), 1);
        let next = translate_cached(
            &path,
            vec!["A".into(), "B".into(), "A updated".into()],
            |missing| {
                assert_eq!(missing, &["B", "A updated"]);
                TranslationResult::empty("missingLanguages")
            },
        );
        assert_eq!(next.translations["A"], "甲");
        assert_eq!(next.status, "missingLanguages");
        let cached = translate_cached(&path, vec!["A".into()], |_| {
            panic!("unexpected system call")
        });
        assert_eq!(cached.translations["A"], "甲");
    }
}
