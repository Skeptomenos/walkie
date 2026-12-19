use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn root() -> &'static str {
    static ROOT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        std::env::home_dir()
            .and_then(|home| {
                home.join("workspace/personal")
                    .into_os_string()
                    .into_string()
                    .ok()
            })
            .unwrap_or_default()
    });
    &ROOT
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub title: String,
    id: String,
    project: String,
    directory: String,
}

impl Target {
    pub fn project_label(&self) -> String {
        match self.directory.strip_prefix(root()) {
            Some("") => "personal".into(),
            Some(path) => path.trim_start_matches('/').into(),
            None => "Lokal".into(),
        }
    }

    pub fn same_session(&self, other: &Self) -> bool {
        self.id == other.id && self.project == other.project && self.directory == other.directory
    }

    pub fn preview() -> Self {
        Self {
            title: "Lokale Vorschau".into(),
            id: String::new(),
            directory: String::new(),
            project: String::new(),
        }
    }
}

fn api(path: &str, body: Option<Value>) -> Result<Value, String> {
    let cli = std::env::home_dir()
        .ok_or("Home directory unavailable")?
        .join(".local/bin/opencode");
    let mut command = Command::new(cli);
    command.current_dir(root()).arg("api");
    if let Some(body) = body {
        // OpenCode v2 passes --data verbatim; it has no stdin marker.
        command.args(["post", path, "--data"]).arg(body.to_string());
    } else {
        command.args(["get", path]);
    }
    let output = crate::process::run(&mut command, 15).map_err(|_| "OpenCode antwortet nicht")?;
    if !output.status.success() {
        return Err("OpenCode request failed".into());
    }
    serde_json::from_slice(&output.stdout).map_err(|_| "Invalid OpenCode response".into())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn local(directory: &str) -> bool {
    let path = Path::new(directory);
    path.is_absolute()
        && !root().is_empty()
        && path.starts_with(root())
        && path
            .canonicalize()
            .is_ok_and(|p| p.as_os_str() == path.as_os_str())
        && path.is_dir()
}

fn query_path(directory: &str) -> String {
    directory.bytes().map(|b| format!("%{b:02X}")).collect()
}

fn project(directory: &str) -> Result<(String, String), String> {
    let error = "Cannot verify personal project";
    if !local(directory) {
        return Err(error.into());
    }
    let location = api(
        &format!(
            "/api/location?location%5Bdirectory%5D={}",
            query_path(directory)
        ),
        None,
    )?;
    let project = &location["project"];
    let base = project["directory"].as_str().ok_or(error)?;
    let canonical = project["canonical"].as_str().ok_or(error)?;
    if location["directory"] != directory
        || !Path::new(directory).starts_with(base)
        || !local(base)
        || !local(canonical)
    {
        return Err(error.into());
    }
    let relative = Path::new(directory).strip_prefix(base).map_err(|_| error)?;
    project["id"]
        .as_str()
        .filter(|id| valid_id(id) && *id != "global")
        .map(|id| (id.to_owned(), relative.to_string_lossy().into_owned()))
        .ok_or_else(|| error.into())
}

fn parse(row: &Value, project: &str, directory: &str, relative: &str) -> Option<Target> {
    if row["location"]["directory"] != directory
        || row["projectID"] != project
        || !row["parentID"].is_null()
        || !row["time"]["created"].is_number()
        || !row["time"]["updated"].is_number()
        || !row["time"]["archived"].is_null()
    {
        return None;
    }
    if !row["subpath"].is_null() && row["subpath"] != relative {
        return None;
    }
    let id = row["id"].as_str()?;
    if !valid_id(id.strip_prefix("ses_")?) {
        return None;
    }
    Some(Target {
        id: id.into(),
        project: project.into(),
        directory: directory.into(),
        title: row["title"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(id)
            .into(),
    })
}

pub fn list() -> Result<Vec<Target>, String> {
    if !local(root()) {
        return Ok(Vec::new());
    }
    let mut directories = vec![root().to_owned()];
    discover(Path::new(root()), &mut directories)?;
    directories.sort();
    std::thread::scope(|scope| {
        let workers: Vec<_> = directories
            .chunks(directories.len().div_ceil(4))
            .map(|chunk| {
                scope.spawn(move || {
                    let mut targets = Vec::new();
                    for directory in chunk {
                        targets.extend(sessions(directory)?);
                    }
                    Ok::<_, String>(targets)
                })
            })
            .collect();
        let mut targets = Vec::new();
        for worker in workers {
            targets.extend(worker.join().map_err(|_| "Session discovery failed")??);
        }
        Ok(targets)
    })
}

// Inspect marker names only. Linked Git worktrees have a .git file.
fn discover(path: &Path, directories: &mut Vec<String>) -> Result<(), String> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(_) if path != Path::new(root()) => return Ok(()),
        Err(_) => return Err("Cannot read personal workspace".into()),
    };
    let mut marked = false;
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        match name.as_str() {
            ".git" => marked |= kind.is_file() || kind.is_dir(),
            "AGENTS.md" => marked |= kind.is_file(),
            "node_modules" | "target" | "dist" | "build" | "vendor" | "uv-cache" | "archive"
            | "_archive" => continue,
            ".claude" | ".worktrees" | ".opencode" => (),
            _ if name.starts_with('.') => continue,
            _ => (),
        }
        if kind.is_dir() && name != ".git" {
            discover(&entry.path(), directories)?;
        }
    }
    if marked
        && path != Path::new(root())
        && let Some(directory) = path.to_str()
    {
        directories.push(directory.to_owned());
    }
    Ok(())
}

fn sessions(directory: &str) -> Result<Vec<Target>, String> {
    if !local(directory) {
        return Ok(Vec::new());
    }
    let encoded = query_path(directory);
    let mut page = api(
        &format!("/api/session?directory={encoded}&parentID=null&archived=false&limit=100"),
        None,
    )?;
    if page["data"]
        .as_array()
        .ok_or("Invalid OpenCode session list")?
        .is_empty()
    {
        return Ok(Vec::new());
    }
    let (project, relative) = project(directory)?;
    let mut targets = Vec::new();
    let mut seen = std::collections::HashSet::new();
    loop {
        let rows = page["data"]
            .as_array()
            .ok_or("Invalid OpenCode session list")?;
        targets.extend(
            rows.iter()
                .filter_map(|row| parse(row, &project, directory, &relative)),
        );
        if rows.len() < 100 {
            break;
        }
        let Some(next) = page["cursor"]["next"].as_str() else {
            break;
        };
        if !seen.insert(next.to_owned()) || seen.len() > 100 {
            return Err("OpenCode session pagination failed".into());
        }
        // The server cursor carries the original exact directory and archive filters.
        let following = api(&format!("/api/session?cursor={}", query_path(next)), None)?;
        page = following;
    }
    Ok(targets)
}

pub fn send(target: &Target, text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("Empty message".into());
    }
    deliver(target, json!({"text":text}))
}

fn wave_payload(file: &Path) -> Result<Value, String> {
    let path = file.to_str().ok_or("Invalid WAV path")?;
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid WAV name")?;
    let uri: String = path
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    Ok(
        json!({"text":format!("Walkie RAW · WAV\n{path}"),"files":[{"uri":format!("file://{uri}"),"name":name}]}),
    )
}

pub fn send_wave(target: &Target, file: &Path) -> Result<(), String> {
    let root = std::env::home_dir()
        .ok_or("Home unavailable")?
        .join("Library/Application Support/Walkie/Raw");
    if file.parent() != Some(root.as_path())
        || file.extension().is_none_or(|e| e != "wav")
        || file.canonicalize().as_deref().ok() != Some(file)
        || !file.is_file()
    {
        return Err("RAW-Datei nicht verfügbar".into());
    }
    deliver(target, wave_payload(file)?)
}

fn deliver(target: &Target, payload: Value) -> Result<(), String> {
    if target.id.is_empty() {
        return Err("Local preview cannot be sent".into());
    }
    let (current, relative) = project(&target.directory)?;
    deliver_checked(target, payload, &current, &relative, api)
}

fn deliver_checked(
    target: &Target,
    payload: Value,
    current: &str,
    relative: &str,
    mut request: impl FnMut(&str, Option<Value>) -> Result<Value, String>,
) -> Result<(), String> {
    let path = format!("/api/session/{}", target.id);
    if current != target.project
        || parse(
            &request(&path, None)?["data"],
            &target.project,
            &target.directory,
            relative,
        )
        .as_ref()
            != Some(target)
    {
        return Err("Session changed. Refresh and select it again.".into());
    }
    let response = request(&format!("{path}/prompt"), Some(payload))
        .map_err(|_| "Versand unklar · OpenCode vor erneutem Senden prüfen")?;
    let item = &response["data"];
    if item["type"] != "user"
        || item["sessionID"] != target.id
        || !item["id"].as_str().is_some_and(|s| !s.trim().is_empty())
    {
        return Err("Delivery unconfirmed. Check OpenCode before retrying.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_file_is_a_local_attachment() {
        let body = wave_payload(Path::new("/test dir/voice.wav")).unwrap();
        assert_eq!(body["files"][0]["uri"], "file:///test%20dir/voice.wav");
        assert_eq!(body["files"][0]["name"], "voice.wav");
        assert_eq!(body["files"].as_array().unwrap().len(), 1);
    }
    const ROOT: &str = "/fixture/workspace/personal";

    fn parse(row: &Value, project: &str, directory: &str) -> Option<Target> {
        super::parse(row, project, directory, "")
    }

    #[test]
    fn finds_nested_worktrees_without_following_links() {
        let root = std::env::temp_dir().join(format!("walkie-targets-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let worktree = root.join("group/.worktrees/test");
        fs::create_dir_all(&worktree).unwrap();
        fs::write(worktree.join(".git"), "").unwrap();
        fs::create_dir_all(root.join("node_modules/pkg/.git")).unwrap();
        std::os::unix::fs::symlink(&worktree, root.join("alias")).unwrap();
        let mut found = Vec::new();
        discover(&root, &mut found).unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [worktree.to_str().unwrap()]);
    }

    #[test]
    fn nested_session_requires_matching_metadata() {
        let directory = format!("{}/apps/notes", root());
        let mut row = fixture();
        row["location"]["directory"] = json!(directory);
        row["subpath"] = json!("apps/notes");
        let selected = super::parse(&row, "personal", &directory, "apps/notes").unwrap();
        assert_eq!(selected.project_label(), "apps/notes");
        assert!(super::parse(&row, "personal", &directory, "notes").is_none());
        row["title"] = json!("Renamed");
        let renamed = super::parse(&row, "personal", &directory, "apps/notes").unwrap();
        assert!(selected.same_session(&renamed));
        assert_ne!(selected, renamed);
        row["time"]["archived"] = json!(42);
        assert!(super::parse(&row, "personal", &directory, "apps/notes").is_none());
    }

    fn fixture() -> Value {
        json!({"id":"ses_123","title":"Notes","projectID":"personal",
               "location":{"directory":ROOT},"time":{"created":1,"updated":2}})
    }

    #[test]
    fn delivery_rechecks_target_and_never_retries_uncertain_posts() {
        let target = parse(&fixture(), "personal", ROOT).unwrap();
        for case in ["ok", "timeout", "wrong", "empty", "archived"] {
            let mut posts = 0;
            let result = deliver_checked(
                &target,
                json!({"text":"test"}),
                "personal",
                "",
                |path, body| {
                    if body.is_none() {
                        assert_eq!(path, "/api/session/ses_123");
                        let mut row = fixture();
                        if case == "archived" {
                            row["time"]["archived"] = json!(3);
                        }
                        return Ok(json!({"data":row}));
                    }
                    posts += 1;
                    assert_eq!(path, "/api/session/ses_123/prompt");
                    assert_eq!(body, Some(json!({"text":"test"})));
                    if case == "timeout" {
                        return Err("timeout".into());
                    }
                    let session = if case == "wrong" {
                        "ses_other"
                    } else {
                        "ses_123"
                    };
                    let id = if case == "empty" { "" } else { "msg_1" };
                    Ok(json!({"data":{"type":"user","id":id,"sessionID":session}}))
                },
            );
            assert_eq!(result.is_ok(), case == "ok");
            assert_eq!(posts, usize::from(case != "archived"));
        }
    }

    #[test]
    fn only_exact_project_sessions() {
        assert_eq!(parse(&fixture(), "personal", ROOT).unwrap().title, "Notes");
        for (key, value) in [
            ("projectID", json!("other")),
            ("location", json!({"directory":format!("{ROOT}/project")})),
            ("location", json!({"directory":format!("{ROOT}-copy")})),
            ("subpath", json!("project")),
            ("parentID", json!("ses_parent")),
            ("time", json!({"created":1,"updated":2,"archived":0})),
            ("time", Value::Null),
            ("id", json!("ses_123/other")),
        ] {
            let mut row = fixture();
            row[key] = value;
            assert!(parse(&row, "personal", ROOT).is_none(), "{key}");
        }
    }

    #[test]
    fn same_title_cannot_substitute_another_session() {
        let mut row = fixture();
        let selected = parse(&row, "personal", ROOT).unwrap();
        row["id"] = json!("ses_456");
        assert_ne!(parse(&row, "personal", ROOT).as_ref(), Some(&selected));
    }

    #[test]
    fn walkie_is_separate_from_root() {
        let walkie = format!("{ROOT}/walkie");
        let mut row = fixture();
        row["location"]["directory"] = json!(walkie);
        row["projectID"] = json!("walkie");
        assert!(parse(&row, "walkie", &walkie).is_some());
        assert!(parse(&row, "personal", &walkie).is_none());
        assert!(parse(&row, "walkie", ROOT).is_none());
        assert!(!local(&format!("{ROOT}-copy")));
        assert!(!local(&format!("{ROOT}/walkie/..")));
    }
}
