use crate::backend::settings::{self, Change, Settings, COLOR_KEYS, CUSTOM_THEME};
use crate::backend::theme_presets::{ThemePreset, THEME_PRESETS};
use crate::{AgentRow, MainWindow, SettingField, Theme, ThemeOption};
use serde_json::Value;
use slint::{ComponentHandle, Model, SharedString, VecModel};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::rc::Rc;
use std::sync::OnceLock;
use std::thread;

use super::{Ctx, web_search};

// search_dirs / semantic / ocr / docs (and its limits) / exclude_dirs / video (and its limits) as the watcher and indexers got
// them at startup; they can't be reconfigured live, so a difference asks for a restart.
type StartValues = (Vec<String>, bool, bool, bool, Vec<String>, (u64, usize, u32), (bool, u32, u32, bool, u32));
static STARTED_WITH: OnceLock<StartValues> = OnceLock::new();

fn restart_values(st: &Settings) -> StartValues {
    (st.search_dirs.clone(), st.semantic, st.ocr, st.docs, st.exclude_dirs.clone(), (st.docs_max_file_mb, st.docs_max_text_kb, st.docs_max_pdf_pages), (st.video, st.video_frame_every_sec, st.video_max_frames, st.video_speech, st.video_speech_max_min))
}

pub fn remember_startup(st: &Settings) {
    let _ = STARTED_WITH.set(restart_values(st));
}

fn custom_colors(st: &Settings) -> [&str; 8] {
    [&st.bg, &st.surface, &st.hover, &st.selected, &st.border, &st.accent, &st.text, &st.text_dim]
}

fn preset_colors(preset: &ThemePreset) -> [&str; 8] {
    [preset.bg, preset.surface, preset.hover, preset.selected, preset.border, preset.accent, preset.text, preset.text_dim]
}

fn active_theme(st: &Settings) -> usize {
    THEME_PRESETS.iter().position(|preset| match st.theme_preset.as_deref() {
        Some(id) => id == preset.id,
        // An older settings file has a named theme only if its colors are the original defaults.
        None => preset.id == "luma" && preset_colors(preset).map(settings::parse_color) == custom_colors(st).map(settings::parse_color),
    }).unwrap_or(THEME_PRESETS.len())
}

fn theme_option(id: &str, name: &str, colors: [&str; 8]) -> ThemeOption {
    let [bg, surface, hover, selected, border, accent, text, text_dim] = colors.map(settings::parse_color);
    ThemeOption { id: id.into(), name: name.into(), bg, surface, hover, selected, border, accent, text, text_dim }
}

fn apply_colors(window: &MainWindow, colors: [&str; 8]) {
    let [bg, surface, hover, selected, border, accent, text, text_dim] = colors.map(settings::parse_color);
    let theme = window.global::<Theme>();
    theme.set_bg(bg);
    theme.set_surface(surface);
    theme.set_hover(hover);
    theme.set_selected(selected);
    theme.set_border(border);
    theme.set_accent(accent);
    theme.set_text(text);
    theme.set_text_dim(text_dim);
}

/// Everything that can change without a restart.
pub(super) fn apply_settings(window: &MainWindow, st: &Settings, ctx: &Ctx) {
    apply_colors(window, THEME_PRESETS.get(active_theme(st)).map(preset_colors).unwrap_or_else(|| custom_colors(st)));
    ctx.currency.set(st.currency);
    *ctx.currency_fallback_url.borrow_mut() = st.currency_fallback_url.trim().to_string();
    *ctx.hide_patterns.borrow_mut() = st.hide_patterns.clone();
    web_search::apply(window, &st.web_search_sites);
}

// Menu sections in display order; keys not listed here (new Settings fields,
// keys added by hand) land in "Other" in file order.
const CATEGORIES: &[(&str, &[&str])] = &[
    ("Files", &["search_dirs", "hide_patterns", "exclude_dirs"]),
    ("Photos", &["semantic", "ocr"]),
    ("Documents", &["docs", "docs_max_file_mb", "docs_max_text_kb", "docs_max_pdf_pages"]),
    ("Videos", &["video", "video_frame_every_sec", "video_max_frames", "video_speech", "video_speech_max_min"]),
    ("Calculator", &["currency", "currency_fallback_url"]),
];

// Set by the Agents buttons, not by hand: no row of its own, not even in "Other".
const HIDDEN: &str = "agent_api";

fn field(key: &str, value: &Value) -> Option<SettingField> {
    let label = match key {
        "semantic" => "Search by description",
        "ocr" => "Search for text in images",
        _ => key.strip_prefix("docs_").or_else(|| key.strip_prefix("video_")).unwrap_or(key),
    };
    let mut field = SettingField {
        key: key.into(),
        label: label.into(),
        ..Default::default()
    };
    match value {
        Value::Bool(on) => field.on = *on,
        Value::String(s) => {
            field.kind = if settings::is_color(s) { 1 } else { 2 };
            field.text = s.into();
            field.color = settings::parse_color(s);
        }
        Value::Array(items) if items.iter().all(Value::is_string) => {
            field.kind = 3;
            let items: Vec<SharedString> =
                items.iter().filter_map(Value::as_str).map(Into::into).collect();
            field.items = Rc::new(VecModel::from(items)).into();
        }
        // numbers are edited as text (kind 2)
        Value::Number(n) => {
            field.kind = 2;
            field.text = n.to_string().into();
        }
        // shortcut: objects and mixed lists are not shown; add a kind when Settings gets one
        _ => return None,
    }
    Some(field)
}

// Rows straight from the file, grouped by CATEGORIES; the first row of each
// section carries its heading.
fn fields(obj: &serde_json::Map<String, Value>) -> Vec<SettingField> {
    let listed: Vec<&str> = CATEGORIES.iter().flat_map(|(_, keys)| keys.iter().copied()).collect();
    let other: Vec<&str> = obj.keys().map(String::as_str).filter(|k|
        !listed.contains(k) && !COLOR_KEYS.contains(k) && ![HIDDEN, "theme_preset", "web_search_sites"].contains(k)
    ).collect();
    let mut sections: Vec<(&str, &[&str])> = CATEGORIES.to_vec();
    sections.push(("Other", &other));

    let mut rows = Vec::new();
    for (name, keys) in sections {
        let start = rows.len();
        rows.extend(keys.iter().filter_map(|key| field(key, obj.get(*key)?)));
        if let Some(first) = rows.get_mut(start) {
            first.heading = name.into();
        }
    }
    rows
}

// Re-reads the file into the menu; a file that doesn't parse shows the
// error and no rows, so nothing can be written over it.
fn show(window: &MainWindow) {
    match settings::read_object() {
        Ok(obj) => {
            let st = serde_json::from_value::<Settings>(Value::Object(obj.clone())).ok();
            let started = STARTED_WITH.get();
            window.set_needs_restart(matches!((&st, started), (Some(st), Some(s)) if restart_values(st) != *s));
            window.set_settings(Rc::new(VecModel::from(fields(&obj))).into());
            window.set_settings_error("".into());
            if let Some(st) = st {
                show_themes(window, &st);
            } else {
                window.set_themes(Default::default());
            }
        }
        Err(err) => {
            window.set_settings(Rc::new(VecModel::<SettingField>::default()).into());
            window.set_themes(Default::default());
            window.set_settings_error(format!("settings.json: {err}").into());
        }
    }
}

fn show_themes(window: &MainWindow, st: &Settings) {
    let colors = custom_colors(st);
    let mut options: Vec<_> = THEME_PRESETS.iter()
        .map(|preset| theme_option(preset.id, preset.name, preset_colors(preset)))
        .collect();
    options.push(theme_option(CUSTOM_THEME, "Custom", colors));
    window.set_themes(Rc::new(VecModel::from(options)).into());
    window.set_active_theme(active_theme(st) as i32);

    let model = window.get_custom_colors();
    let rows = COLOR_KEYS.into_iter().zip(colors).map(|(key, value)| SettingField {
        key: key.into(),
        label: key.into(),
        kind: 1,
        text: value.into(),
        color: settings::parse_color(value),
        ..Default::default()
    });
    // Keep the editor inputs alive when a color commits on focus loss.
    if model.row_count() == COLOR_KEYS.len() {
        for (index, row) in rows.enumerate() {
            if model.row_data(index).is_some_and(|old| old.text != row.text) {
                model.set_row_data(index, row);
            }
        }
    } else {
        window.set_custom_colors(Rc::new(VecModel::from(rows.collect::<Vec<_>>())).into());
    }
}

// How Luma gets into an agent: through the agent's own CLI where it has one that
// can add and remove servers, so their config files stay theirs.
enum Backend {
    // flags for `mcp add` / `mcp remove`: Claude Code would register per project by default
    Cli(&'static [&'static str]),
    // opencode's `mcp add` is interactive and it has no `mcp remove`: only our
    // `mcp.luma` key of its opencode.json is edited
    OpencodeJson,
}

struct Agent {
    name: &'static str,
    bin: &'static str,
    backend: Backend,
}

const AGENTS: &[Agent] = &[
    Agent { name: "Claude Code", bin: "claude", backend: Backend::Cli(&["--scope", "user"]) },
    Agent { name: "Codex", bin: "codex", backend: Backend::Cli(&[]) },
    Agent { name: "opencode", bin: "opencode", backend: Backend::OpencodeJson },
];

// The GUI may not have the shell's PATH, so the usual install dirs are tried too.
fn cli(agent: &Agent, args: &[&str]) -> std::io::Result<Output> {
    let home = std::env::var("HOME").unwrap_or_default();
    let bin = agent.bin;
    let dirs = [".local/bin", ".claude/local", ".opencode/bin"];
    let mut result = Err(std::io::ErrorKind::NotFound.into());
    for path in std::iter::once(bin.to_string()).chain(dirs.map(|dir| format!("{home}/{dir}/{bin}"))) {
        result = Command::new(path).args(args).output();
        if !matches!(&result, Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            break;
        }
    }
    result
}

fn opencode_config() -> PathBuf {
    let dir = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"),
    };
    dir.join("opencode/opencode.json")
}

/// opencode.json with `mcp.luma` set to run `exe mcp` (Some) or removed (None);
/// everything else in the file is kept. Err when the text isn't plain JSON
/// (opencode accepts comments, serde_json doesn't).
fn with_luma_server(text: &str, exe: Option<&str>) -> anyhow::Result<String> {
    use serde_json::{Map, Value, json};
    let mut obj: Map<String, Value> =
        if text.trim().is_empty() { Map::new() } else { serde_json::from_str(text)? };
    match exe {
        Some(exe) => {
            let mcp = obj.entry("mcp").or_insert_with(|| json!({}));
            let mcp = mcp.as_object_mut().ok_or_else(|| anyhow::anyhow!("\"mcp\" is not an object"))?;
            mcp.insert("luma".into(), json!({"type": "local", "command": [exe, "mcp"], "enabled": true}));
        }
        None => {
            if let Some(mcp) = obj.get_mut("mcp").and_then(Value::as_object_mut) {
                mcp.remove("luma");
            }
        }
    }
    Ok(serde_json::to_string_pretty(&obj)?)
}

fn read_opencode_config() -> anyhow::Result<String> {
    match std::fs::read_to_string(opencode_config()) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(err.into()),
    }
}

fn edit_opencode(exe: Option<&str>) -> anyhow::Result<()> {
    let path = opencode_config();
    let json = with_luma_server(&read_opencode_config()?, exe)
        .map_err(|err| anyhow::anyhow!("{}: {err} (comments in it? edit it by hand)", path.display()))?;
    // canonical path: the rename below must replace a symlink's target, not the link
    let path = std::fs::canonicalize(&path).unwrap_or(path);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // tmp + rename: a crash mid-write never leaves a truncated config
    let tmp = path.with_extension("json.tmp");
    // tmp is born with the original's mode: opencode.json may hold API keys (0600)
    let mode = std::fs::metadata(&path).map(|m| m.permissions().mode()).unwrap_or(0o666);
    let _ = std::fs::remove_file(&tmp);
    std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?.write_all(json.as_bytes())?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Err: opencode.json can't be read as plain JSON.
fn opencode_registered() -> anyhow::Result<bool> {
    let text = read_opencode_config()?;
    if text.trim().is_empty() {
        return Ok(false);
    }
    Ok(serde_json::from_str::<Value>(&text)?.pointer("/mcp/luma").is_some())
}

fn connected(agent: &Agent) -> bool {
    match agent.backend {
        Backend::Cli(_) => cli(agent, &["mcp", "get", "luma"]).is_ok_and(|out| out.status.success()),
        Backend::OpencodeJson => opencode_registered().unwrap_or(false),
    }
}

/// (status line, button label); no label = nothing to click.
fn agent_state(agent: &Agent, search_on: bool) -> (&'static str, &'static str) {
    let registered = match agent.backend {
        Backend::Cli(_) => match cli(agent, &["mcp", "get", "luma"]) {
            Err(_) => return ("not installed", ""),
            Ok(out) => out.status.success(),
        },
        Backend::OpencodeJson => {
            if cli(agent, &["--version"]).is_err() {
                return ("not installed", "");
            }
            match opencode_registered() {
                Ok(registered) => registered,
                Err(_) => return ("opencode.json has comments, edit it by hand", ""),
            }
        }
    };
    match (registered, search_on) {
        (true, _) => ("connected", "Disconnect"),
        // the agent could connect, but every search would answer "not available"
        (false, false) => ("Enable a photo search option and restart", ""),
        (false, true) => ("not connected", "Connect"),
    }
}

fn run(agent: &Agent, args: &[&str]) -> anyhow::Result<()> {
    let out = cli(agent, args)?;
    if !out.status.success() {
        anyhow::bail!("{} mcp: {}", agent.bin, String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn remove(agent: &Agent) -> anyhow::Result<()> {
    match agent.backend {
        Backend::Cli(scope) => {
            let mut args = vec!["mcp", "remove"];
            args.extend(scope);
            args.push("luma");
            run(agent, &args)
        }
        Backend::OpencodeJson => edit_opencode(None),
    }
}

fn connect_agent(agent: &Agent) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy();
    // Binary replaced by an update while running: the path itself holds the new one.
    let exe = exe.strip_suffix(" (deleted)").unwrap_or(&exe);
    match agent.backend {
        Backend::Cli(scope) => {
            // add fails when luma is already registered (e.g. pointing at an old binary)
            let _ = remove(agent);
            let mut args = vec!["mcp", "add"];
            args.extend(scope);
            args.extend(["luma", "--", exe.as_ref(), "mcp"]);
            run(agent, &args)?;
        }
        Backend::OpencodeJson => edit_opencode(Some(&exe))?,
    }
    settings::update("agent_api", Change::Set(true))?;
    Ok(())
}

fn disconnect_agent(agent: &Agent) -> anyhow::Result<()> {
    remove(agent)?;
    // the flag stays on while another agent still uses it
    let in_use = AGENTS.iter().any(|other| other.bin != agent.bin && connected(other));
    settings::update("agent_api", Change::Set(in_use))?;
    Ok(())
}

// What the running indexers got at startup, not the file: toggles apply after a restart.
fn search_on() -> bool {
    STARTED_WITH.get().is_some_and(|started| started.1 || started.2)
}

fn set_agent(window: &MainWindow, i: usize, status: &str, action: &str) {
    let agents = window.get_agents();
    if let Some(mut row) = agents.row_data(i) {
        row.status = status.into();
        row.action = action.into();
        agents.set_row_data(i, row);
    }
}

// The CLIs take a second or more (node): never on the UI thread. No action
// while one runs, so the button can't be pressed twice.
fn refresh_agent(window: &MainWindow, i: usize) {
    let search_on = search_on();
    set_agent(window, i, "checking...", "");
    let weak = window.as_weak();
    thread::spawn(move || {
        let (status, action) = agent_state(&AGENTS[i], search_on);
        let _ = weak.upgrade_in_event_loop(move |window| set_agent(&window, i, status, action));
    });
}

pub(super) fn wire(main_window: &MainWindow, ctx: &Ctx) {
    let rows: Vec<AgentRow> =
        AGENTS.iter().map(|a| AgentRow { name: a.name.into(), ..Default::default() }).collect();
    main_window.set_agents(Rc::new(VecModel::from(rows)).into());

    let edit = {
        let weak = main_window.as_weak();
        let ctx = ctx.clone();
        move |key: SharedString, change: Change| {
            let Some(window) = weak.upgrade() else { return false };
            let result = settings::update(&key, change);
            // on -> off: the contents of the user's files must not stay in the db
            if key == "docs" && matches!(&result, Ok(st) if !st.docs) {
                if let Err(err) = crate::backend::apps::db_init::open_conn().and_then(|c| crate::backend::files::docs::clear(&c)) {
                    eprintln!("failed to clear document index: {err}");
                }
            }
            if key == "video" && matches!(&result, Ok(st) if !st.video) {
                if let Err(err) = crate::backend::apps::db_init::open_conn().and_then(|c| crate::backend::files::video::clear(&c)) {
                    eprintln!("failed to clear video index: {err}");
                }
            }
            if key == "video_speech" && matches!(&result, Ok(st) if !st.video_speech) {
                if let Err(err) = crate::backend::apps::db_init::open_conn().and_then(|c| crate::backend::files::video::clear_speech(&c)) {
                    eprintln!("failed to clear speech index: {err}");
                }
            }
            if let Ok(st) = &result {
                apply_settings(&window, st, &ctx);
                window.invoke_refresh_view();
            }
            show(&window);
            // rejected edit: the row re-renders the file's value, the reason stays visible
            if let Err(err) = result {
                eprintln!("settings change rejected: {err}");
                window.set_settings_error(err.to_string().into());
                return false;
            }
            true
        }
    };
    let edit = Rc::new(edit);

    let weak = main_window.as_weak();
    main_window.on_show_settings(move || {
        if let Some(window) = weak.upgrade() {
            show(&window);
            window.set_agents_idle(!search_on());
            (0..AGENTS.len()).for_each(|i| refresh_agent(&window, i));
        }
    });
    main_window.on_agent_toggle({
        let weak = main_window.as_weak();
        move |i| {
            let i = i as usize;
            let Some(window) = weak.upgrade() else { return };
            let connect = window.get_agents().row_data(i).is_some_and(|row| row.action == "Connect");
            set_agent(&window, i, "working...", "");
            let weak = weak.clone();
            thread::spawn(move || {
                let agent = &AGENTS[i];
                let result = if connect { connect_agent(agent) } else { disconnect_agent(agent) };
                let _ = weak.upgrade_in_event_loop(move |window| {
                    show(&window);
                    if let Err(err) = result {
                        window.set_settings_error(err.to_string().into());
                    }
                    refresh_agent(&window, i);
                });
            });
        }
    });
    main_window.on_setting_toggle({
        let edit = edit.clone();
        move |key| { edit(key, Change::Toggle); }
    });
    main_window.on_toggle_web_site({
        let edit = edit.clone();
        let weak = main_window.as_weak();
        move |id| {
            if weak.upgrade().is_some_and(|window| window.get_web_sites().iter().any(|site| site.key == id)) {
                edit("web_search_sites".into(), Change::ToggleWebSite(id.to_string()));
            }
        }
    });
    main_window.on_setting_text({
        let edit = edit.clone();
        move |key, text| { edit(key, Change::Text(text.into())); }
    });
    main_window.on_setting_list_set({
        let edit = edit.clone();
        move |key, i, text| { edit(key, Change::ListSet(i as usize, text.into())); }
    });
    main_window.on_setting_list_add({
        let edit = edit.clone();
        move |key, text| { edit(key, Change::ListAdd(text.into())); }
    });
    main_window.on_setting_list_remove({
        let edit = edit.clone();
        move |key, i| { edit(key, Change::ListRemove(i as usize)); }
    });
    main_window.on_select_theme(move |id| edit("theme_preset".into(), Change::Text(id.into())));

    main_window.on_restart(|| {
        // Without --toggle the new process opens its window right away; the
        // toggle socket fd is CLOEXEC and bind_socket clears the stale file.
        let args = std::env::args().skip(1).filter(|arg| arg != "--toggle");
        let err = match std::env::current_exe() {
            Ok(exe) => Command::new(exe).args(args).exec(),
            Err(err) => err,
        };
        eprintln!("restart failed: {err}");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_show_as_text_rows() {
        let obj = serde_json::json!({"docs_max_pdf_pages": 30});
        let rows = fields(obj.as_object().unwrap());
        assert_eq!((rows[0].kind, rows[0].text.as_str(), rows[0].heading.as_str()), (2, "30", "Documents"));
    }

    #[test]
    fn video_rows_have_short_labels() {
        let obj = serde_json::json!({"video": false, "video_max_frames": 32});
        let rows = fields(obj.as_object().unwrap());
        let labels: Vec<_> = rows.iter().map(|r| (r.label.to_string(), r.heading.to_string())).collect();
        assert_eq!(labels, [("video".into(), "Videos".into()), ("max_frames".into(), String::new())]);
    }

    #[test]
    fn fields_grouped_by_category_with_unknown_keys_last() {
        let obj = serde_json::json!({"custom": "x", "currency": true, "accent": "#A9B665", "bg": "#000000", "theme_preset": "luma"});
        let rows = fields(obj.as_object().unwrap());
        let keys: Vec<_> = rows.iter().map(|r| (r.key.to_string(), r.heading.to_string())).collect();
        assert_eq!(keys, [
            ("currency".into(), "Calculator".into()),
            ("custom".into(), "Other".into()),
        ]);
    }

    #[test]
    fn older_custom_colors_stay_custom() {
        let default = Settings::default();
        assert_eq!(THEME_PRESETS[active_theme(&default)].id, "luma");
        let mut changed = Settings { accent: "#345678".into(), ..default };
        assert_eq!(active_theme(&changed), THEME_PRESETS.len());
        changed.theme_preset = Some("luma".into());
        assert_eq!(THEME_PRESETS[active_theme(&changed)].id, "luma");
        assert_eq!(changed.accent, "#345678");
    }

    #[test]
    fn opencode_luma_is_added_and_removed_without_touching_the_rest() {
        let text = r#"{"$schema": "x", "plugin": ["p"], "mcp": {"other": {"type": "remote"}}}"#;
        let added: Value = serde_json::from_str(&with_luma_server(text, Some("/bin/luma")).unwrap()).unwrap();
        assert_eq!(added["mcp"]["luma"]["command"], serde_json::json!(["/bin/luma", "mcp"]));
        assert_eq!(added["mcp"]["luma"]["type"], "local");
        assert_eq!(added["mcp"]["other"]["type"], "remote");
        assert_eq!(added["plugin"], serde_json::json!(["p"]));

        let removed: Value =
            serde_json::from_str(&with_luma_server(&added.to_string(), None).unwrap()).unwrap();
        assert!(removed["mcp"].get("luma").is_none());
        assert_eq!(removed["mcp"]["other"]["type"], "remote");
    }

    #[test]
    fn opencode_config_edge_cases() {
        // no file yet: created with just our key
        let added: Value = serde_json::from_str(&with_luma_server("", Some("/bin/luma")).unwrap()).unwrap();
        assert_eq!(added["mcp"]["luma"]["enabled"], true);
        // removing from a file without "mcp" must not invent one
        let same: Value = serde_json::from_str(&with_luma_server("{\"a\": 1}", None).unwrap()).unwrap();
        assert!(same.get("mcp").is_none());
        // comments or a non-object "mcp": refuse, so the file is never overwritten
        assert!(with_luma_server("{\n// comment\n}", Some("/bin/luma")).is_err());
        assert!(with_luma_server("{\"mcp\": 5}", Some("/bin/luma")).is_err());
    }

    #[test]
    fn agent_api_has_no_row() {
        let obj = serde_json::json!({"agent_api": true, "semantic": false});
        let keys: Vec<_> = fields(obj.as_object().unwrap()).iter().map(|r| r.key.to_string()).collect();
        assert_eq!(keys, ["semantic"]);
    }
}
