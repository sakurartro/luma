use serde::Deserialize;
use slint::Color;
use std::path::PathBuf;

use crate::backend::apps::db_init::config_dir;

pub const COLOR_KEYS: [&str; 8] = ["bg", "surface", "hover", "selected", "border", "accent", "text", "text_dim"];
pub const CUSTOM_THEME: &str = "custom";

#[derive(serde::Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub bg: String,
    pub surface: String,
    pub hover: String,
    pub selected: String,
    pub border: String,
    pub accent: String,
    pub text: String,
    pub text_dim: String,
    // The eight colors above are the saved Custom palette.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_preset: Option<String>,
    #[serde(default = "default_search_dirs")]
    pub search_dirs: Vec<String>,
    // Prefix match on file/folder name; "." hides all dotfiles. Display only:
    // hidden files are still indexed, exclude_dirs keeps them out of the index.
    #[serde(default = "default_hide_patterns")]
    pub hide_patterns: Vec<String>,
    // Folders (paths, "~/" allowed) under search_dirs that are never walked,
    // watched into the db, or fed to CLIP/OCR. Applies after a restart.
    #[serde(default)]
    pub exclude_dirs: Vec<String>,
    // Semantic (CLIP) photo search; off by default. When enabled, the models
    // are downloaded from HuggingFace on the next start (~154 MB).
    #[serde(default)]
    pub semantic: bool,
    // OCR text search in images; off by default. When enabled, the models
    // are downloaded from HuggingFace on the next start (~12 MB).
    #[serde(default)]
    pub ocr: bool,
    // Full-text search inside documents (txt, md, pdf, docx...); off by default.
    // File contents go into the local db, so the user opts in.
    #[serde(default)]
    pub docs: bool,
    // Document indexing limits (settings.json only): a file bigger than
    // docs_max_file_mb is skipped; docs_max_text_kb of text and docs_max_pdf_pages
    // pages are indexed per file. Apply after a restart.
    #[serde(default = "default_max_file_mb")]
    pub docs_max_file_mb: u64,
    #[serde(default = "default_max_text_kb")]
    pub docs_max_text_kb: usize,
    #[serde(default = "default_max_pdf_pages")]
    pub docs_max_pdf_pages: u32,
    // Search inside videos by their frames (CLIP when `semantic`, later OCR);
    // off by default, needs ffmpeg in PATH.
    #[serde(default)]
    pub video: bool,
    // One frame every video_frame_every_sec seconds, at most video_max_frames
    // per video. Apply after a restart.
    #[serde(default = "default_video_frame_every_sec")]
    pub video_frame_every_sec: u32,
    #[serde(default = "default_video_max_frames")]
    pub video_max_frames: u32,
    // Speech recognition in video audio (needs `video`); off by default, the
    // most expensive part. Videos longer than video_speech_max_min minutes are
    // skipped (their frames are still indexed). Apply after a restart.
    #[serde(default)]
    pub video_speech: bool,
    #[serde(default = "default_video_speech_max_min")]
    pub video_speech_max_min: u32,
    // Local API for AI agents (`luma query`, MCP); off by default.
    #[serde(default)]
    pub agent_api: bool,
    // Currency conversion ("100 usd to eur") via open.er-api.com; with false
    // no network request is made, the calculator keeps working.
    #[serde(default = "default_currency")]
    pub currency: bool,
    // Second rates URL, asked only when open.er-api.com fails; "{base}" becomes
    // the source currency. Empty = no second host is contacted.
    #[serde(default)]
    pub currency_fallback_url: String,
    pub web_search_sites: Vec<String>,
}

fn default_max_file_mb() -> u64 {
    10
}

fn default_max_text_kb() -> usize {
    256
}

fn default_max_pdf_pages() -> u32 {
    30
}

fn default_video_frame_every_sec() -> u32 {
    10
}

fn default_video_max_frames() -> u32 {
    32
}

fn default_video_speech_max_min() -> u32 {
    60
}

fn default_currency() -> bool {
    true
}

fn default_hide_patterns() -> Vec<String> {
    vec![".".into()]
}

fn default_search_dirs() -> Vec<String> {
    vec![
        "~/Documents".into(),
        "~/Pictures".into(),
        "~/Desktop".into(),
    ]
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bg: "#0E120B".into(),
            surface: "#151B10".into(),
            hover: "#1E2716".into(),
            selected: "#28331C".into(),
            border: "#2C3620".into(),
            accent: "#A9B665".into(),
            text: "#E4E7D0".into(),
            text_dim: "#7E8A6C".into(),
            theme_preset: None,
            search_dirs: default_search_dirs(),
            hide_patterns: default_hide_patterns(),
            exclude_dirs: Vec::new(),
            semantic: false,
            ocr: false,
            docs: false,
            docs_max_file_mb: default_max_file_mb(),
            docs_max_text_kb: default_max_text_kb(),
            docs_max_pdf_pages: default_max_pdf_pages(),
            video: false,
            video_frame_every_sec: default_video_frame_every_sec(),
            video_max_frames: default_video_max_frames(),
            video_speech: false,
            video_speech_max_min: default_video_speech_max_min(),
            agent_api: false,
            currency: default_currency(),
            currency_fallback_url: String::new(),
            web_search_sites: Vec::new(),
        }
    }
}

fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// Missing file → defaults + write a template to edit; broken file → defaults, file kept;
/// fields added since the file was written → appended with their defaults.
pub fn load() -> Settings {
    let path = settings_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        let s = Settings::default();
        if let Ok(json) = serde_json::to_string_pretty(&s) {
            let _ = std::fs::write(&path, json);
        }
        return s;
    };
    match serde_json::from_str::<Settings>(&text) {
        Ok(s) => {
            if let Some(json) = with_missing_fields(&text, &s) {
                let _ = std::fs::write(&path, json);
            }
            s
        }
        Err(err) => {
            eprintln!("settings.json parse error, using defaults: {err}");
            Settings::default()
        }
    }
}

// New options (like `ocr`) must show up in an existing file to be found:
// the user's JSON plus the fields it lacks; None when nothing is missing.
// User values and unknown keys are kept.
fn with_missing_fields(text: &str, s: &Settings) -> Option<String> {
    let serde_json::Value::Object(mut user) = serde_json::from_str(text).ok()? else { return None };
    let serde_json::Value::Object(full) = serde_json::to_value(s).ok()? else { return None };
    let before = user.len();
    for (key, value) in full {
        user.entry(key).or_insert(value);
    }
    (user.len() != before).then(|| serde_json::to_string_pretty(&user).ok()).flatten()
}

/// The file as a JSON object, keys in file order (settings menu).
pub fn read_object() -> anyhow::Result<serde_json::Map<String, serde_json::Value>> {
    let text = std::fs::read_to_string(settings_path())?;
    Ok(serde_json::from_str(&text)?)
}

/// One edit from the settings menu.
pub enum Change {
    Toggle,
    Set(bool),
    Text(String),
    ListSet(usize, String),
    ListAdd(String),
    ListRemove(usize),
    ToggleWebSite(String),
}

/// Applies the edit to the file and returns the new settings; the file is
/// left untouched when it doesn't parse or the result isn't valid Settings.
pub fn update(key: &str, change: Change) -> anyhow::Result<Settings> {
    // canonical path: the rename below must replace a symlink's target, not the link
    let path = std::fs::canonicalize(settings_path())?;
    let (json, s) = with_change(&std::fs::read_to_string(&path)?, key, change)?;
    // tmp + rename: a crash mid-write never leaves a truncated settings.json
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, &path)?;
    Ok(s)
}

// Edits one key of the user's JSON; unknown keys and key order are kept.
fn with_change(text: &str, key: &str, change: Change) -> anyhow::Result<(String, Settings)> {
    use serde_json::Value;
    let mut obj: serde_json::Map<String, Value> = serde_json::from_str(text)?;
    let value = if key == "theme_preset" || COLOR_KEYS.contains(&key) {
        obj.entry(key).or_insert(Value::Null)
    } else if key == "web_search_sites" && matches!(&change, Change::ToggleWebSite(_)) {
        obj.entry(key).or_insert_with(|| Value::Array(Vec::new()))
    } else {
        obj.get_mut(key).ok_or_else(|| anyhow::anyhow!("{key}: no such setting"))?
    };
    // "" never enters a list: a "" hide pattern would hide every file (starts_with)
    match (value, change) {
        (value, Change::Text(id)) if key == "theme_preset" => {
            if id != CUSTOM_THEME && !super::theme_presets::THEME_PRESETS.iter().any(|preset| preset.id == id) {
                anyhow::bail!("unknown theme: {id}");
            }
            *value = Value::String(id);
        }
        (value, Change::Text(new)) if COLOR_KEYS.contains(&key) => {
            if !is_color(&new) {
                anyhow::bail!("{key}: expected #RRGGBB, got {new:?}");
            }
            *value = Value::String(new);
        }
        (Value::Bool(b), Change::Toggle) => *b = !*b,
        (Value::Bool(b), Change::Set(on)) => *b = on,
        (Value::String(s), Change::Text(new)) => {
            if is_color(s) && !is_color(&new) {
                anyhow::bail!("{key}: expected #RRGGBB, got {new:?}");
            }
            *s = new;
        }
        // the menu edits numbers as text; Settings validates the range below
        (Value::Number(n), Change::Text(new)) => {
            let parsed = new.trim().parse::<u64>().map_err(|_| anyhow::anyhow!("{key}: expected a whole number, got {new:?}"))?;
            *n = parsed.into();
        }
        (Value::Array(items), Change::ListSet(i, new)) if i < items.len() => {
            if new.is_empty() {
                items.remove(i);
            } else {
                items[i] = Value::String(new);
            }
        }
        (Value::Array(items), Change::ListAdd(new)) => {
            if !new.is_empty() {
                items.push(Value::String(new));
            }
        }
        (Value::Array(items), Change::ListRemove(i)) if i < items.len() => {
            items.remove(i);
        }
        (Value::Array(items), Change::ToggleWebSite(id)) if key == "web_search_sites" => {
            let before = items.len();
            items.retain(|item| item.as_str() != Some(id.as_str()));
            if items.len() == before {
                items.push(Value::String(id));
            }
        }
        _ => anyhow::bail!("{key}: unsupported change"),
    }
    let obj = Value::Object(obj);
    let s = serde_json::from_value::<Settings>(obj.clone())?;
    Ok((serde_json::to_string_pretty(&obj)?, s))
}

/// Exactly "#RRGGBB"; the menu shows a color swatch for these.
pub fn is_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// "#RRGGBB" (leading '#' optional); anything else → black.
pub fn parse_color(s: &str) -> Color {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() == 6 {
        if let Ok(v) = u32::from_str_radix(hex, 16) {
            return Color::from_argb_encoded(0xFF00_0000 | v);
        }
    }
    Color::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_includes_semantic() {
        let json = serde_json::to_string(&Settings::default()).unwrap();
        assert!(json.contains(r#""semantic":false"#));
    }

    #[test]
    fn partial_file_falls_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"video": true}"#).unwrap();
        assert!(s.video);
        assert_eq!(s.bg, Settings::default().bg);
        assert_eq!(s.search_dirs, default_search_dirs());
    }

    #[test]
    fn missing_fields_are_added_and_user_values_kept() {
        let text = r##"{"bg": "#111111", "surface": "#000000", "hover": "#000000", "selected": "#000000",
            "border": "#000000", "accent": "#000000", "text": "#000000", "text_dim": "#000000",
            "semantic": true, "custom": 1}"##;
        let s: Settings = serde_json::from_str(text).unwrap();
        let json: serde_json::Value = serde_json::from_str(&with_missing_fields(text, &s).unwrap()).unwrap();
        assert_eq!(json["ocr"], false);
        assert_eq!(json["currency"], true);
        assert_eq!(json["semantic"], true);
        assert_eq!(json["bg"], "#111111");
        assert_eq!(json["custom"], 1);
        // complete file -> no rewrite
        let full = serde_json::to_string(&s).unwrap();
        assert!(with_missing_fields(&full, &s).is_none());
    }

    fn template() -> String {
        serde_json::to_string_pretty(&Settings::default()).unwrap()
    }

    fn change(text: &str, key: &str, c: Change) -> serde_json::Value {
        serde_json::from_str(&with_change(text, key, c).unwrap().0).unwrap()
    }

    #[test]
    fn change_toggles_bool() {
        let json = change(&template(), "semantic", Change::Toggle);
        assert_eq!(json["semantic"], true);
    }

    #[test]
    fn web_sites_default_to_off_and_toggle_by_id() {
        let original = r#"{"custom": 1}"#;
        let defaults: Settings = serde_json::from_str(original).unwrap();
        assert!(defaults.web_search_sites.is_empty());

        let on = change(original, "web_search_sites", Change::ToggleWebSite("google".into()));
        assert_eq!(on["web_search_sites"], serde_json::json!(["google"]));
        let off = change(&on.to_string(), "web_search_sites", Change::ToggleWebSite("google".into()));
        assert_eq!(off["web_search_sites"], serde_json::json!([]));
        assert_eq!(off["custom"], 1);
    }

    #[test]
    fn change_set_is_idempotent() {
        let on = change(&template(), "agent_api", Change::Set(true));
        assert_eq!(on["agent_api"], true);
        let twice = change(&serde_json::to_string(&on).unwrap(), "agent_api", Change::Set(true));
        assert_eq!(twice["agent_api"], true);
    }

    #[test]
    fn change_with_wrong_type_is_rejected() {
        assert!(with_change(&template(), "semantic", Change::Text("yes".into())).is_err());
        assert!(with_change(&template(), "missing", Change::Toggle).is_err());
        // a field that fails Settings validation blocks the write
        let broken = template().replace(r#""currency": true"#, r#""currency": "yes""#);
        assert!(with_change(&broken, "ocr", Change::Toggle).is_err());
    }

    #[test]
    fn change_keeps_unknown_keys_and_order() {
        let text = template().replacen('{', r#"{"zz_custom": [1, 2],"#, 1);
        let out = with_change(&text, "accent", Change::Text("#123456".into())).unwrap().0;
        let json: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(json["zz_custom"], serde_json::json!([1, 2]));
        assert_eq!(json["accent"], "#123456");
        let keys: Vec<&String> = json.as_object().unwrap().keys().collect();
        assert_eq!(keys[0], "zz_custom");
        assert_eq!(keys[1], "bg");
    }

    #[test]
    fn change_edits_lists() {
        let t = template();
        let json = change(&t, "hide_patterns", Change::ListAdd("node_modules".into()));
        assert_eq!(json["hide_patterns"], serde_json::json!([".", "node_modules"]));
        let json = change(&t, "hide_patterns", Change::ListSet(0, "_".into()));
        assert_eq!(json["hide_patterns"], serde_json::json!(["_"]));
        let json = change(&t, "search_dirs", Change::ListRemove(1));
        assert_eq!(json["search_dirs"], serde_json::json!(["~/Documents", "~/Desktop"]));
        assert!(with_change(&t, "search_dirs", Change::ListRemove(9)).is_err());
    }

    #[test]
    fn empty_list_item_is_removed_not_stored() {
        let t = template();
        let json = change(&t, "hide_patterns", Change::ListSet(0, "".into()));
        assert_eq!(json["hide_patterns"], serde_json::json!([]));
        let json = change(&t, "hide_patterns", Change::ListAdd("".into()));
        assert_eq!(json["hide_patterns"], serde_json::json!(["."]));
    }

    #[test]
    fn bad_color_is_rejected() {
        let t = template();
        for bad in ["#zzz", "#12345", "123456", "#1234567", ""] {
            assert!(with_change(&t, "accent", Change::Text(bad.into())).is_err(), "{bad}");
        }
        assert_eq!(change(&t, "accent", Change::Text("#a1B2c3".into()))["accent"], "#a1B2c3");
    }

    #[test]
    fn switching_themes_keeps_saved_custom_colors() {
        let original = r##"{"accent":"#123456","unknown":42}"##;
        let (preset_json, preset) = with_change(original, "theme_preset", Change::Text("luma".into())).unwrap();
        assert_eq!(preset.theme_preset.as_deref(), Some("luma"));
        assert_eq!(preset.accent, "#123456");
        let (custom_json, custom) = with_change(&preset_json, "theme_preset", Change::Text(CUSTOM_THEME.into())).unwrap();
        assert_eq!(custom.accent, "#123456");
        assert_eq!(custom.theme_preset.as_deref(), Some(CUSTOM_THEME));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&custom_json).unwrap()["unknown"], 42);
        assert!(with_change(original, "theme_preset", Change::Text("missing".into())).is_err());
        assert_eq!(change(&custom_json, "bg", Change::Text("#654321".into()))["bg"], "#654321");
    }

    #[test]
    fn template_includes_docs_off_and_limits() {
        let json = serde_json::to_string(&Settings::default()).unwrap();
        assert!(json.contains(r#""docs":false"#));
        assert!(json.contains(r#""docs_max_file_mb":10"#));
        assert!(json.contains(r#""docs_max_text_kb":256"#));
        assert!(json.contains(r#""docs_max_pdf_pages":30"#));
    }

    #[test]
    fn template_includes_video_off_and_limits() {
        let json = serde_json::to_string(&Settings::default()).unwrap();
        assert!(json.contains(r#""video":false"#));
        assert!(json.contains(r#""video_frame_every_sec":10"#));
        assert!(json.contains(r#""video_max_frames":32"#));
        assert!(json.contains(r#""video_speech":false"#));
        assert!(json.contains(r#""video_speech_max_min":60"#));
    }

    #[test]
    fn numbers_are_edited_as_text() {
        let json = change(&template(), "docs_max_pdf_pages", Change::Text(" 50 ".into()));
        assert_eq!(json["docs_max_pdf_pages"], 50);
        for bad in ["", "abc", "-1", "1.5"] {
            assert!(with_change(&template(), "docs_max_pdf_pages", Change::Text(bad.into())).is_err(), "{bad}");
        }
        // fits u64 but not the u32 field: Settings validation rejects it
        assert!(with_change(&template(), "docs_max_pdf_pages", Change::Text("99999999999".into())).is_err());
    }

    #[test]
    fn template_includes_ocr() {
        let json = serde_json::to_string(&Settings::default()).unwrap();
        assert!(json.contains(r#""ocr":false"#));
    }
}
