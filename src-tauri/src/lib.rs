use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use tauri::State;

// ── Types ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictHunk {
    pub index: usize,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
    pub resolution: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileLine {
    pub text: String,
    /// "common" | "conflict" | "conflict-pad"
    pub kind: String,
    pub hunk_index: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictFile {
    pub path: String,
    pub abs_path: String,
    pub hunks: Vec<ConflictHunk>,
    pub ours_lines: Vec<FileLine>,
    pub theirs_lines: Vec<FileLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeState {
    pub repo_path: String,
    pub files: Vec<ConflictFile>,
    pub operation: String,
    pub ours_name: String,
    pub theirs_name: String,
}

/// Describes how the app was launched
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppMode {
    /// "standalone" or "mergetool"
    pub mode: String,
    /// In mergetool mode, the paths passed by git
    pub base_path: Option<String>,
    pub local_path: Option<String>,
    pub remote_path: Option<String>,
    pub merged_path: Option<String>,
}

pub struct AppState {
    pub merge_state: Mutex<Option<MergeState>>,
    pub app_mode: Mutex<AppMode>,
}

// ── Helpers ────────────────────────────────────────────────────────

fn git_root(path: &str) -> Result<PathBuf, String> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(path)
        .output()
        .map_err(|e| format!("Failed to run git: {}", e))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(PathBuf::from(
        String::from_utf8_lossy(&output.stdout).trim(),
    ))
}

fn detect_operation(repo: &Path) -> (String, String, String) {
    let git_dir = repo.join(".git");
    let actual_git_dir = if git_dir.is_file() {
        if let Ok(content) = fs::read_to_string(&git_dir) {
            let trimmed = content.trim();
            if let Some(path) = trimmed.strip_prefix("gitdir: ") {
                PathBuf::from(path)
            } else {
                git_dir
            }
        } else {
            git_dir
        }
    } else {
        git_dir
    };

    if actual_git_dir.join("rebase-merge").exists() || actual_git_dir.join("rebase-apply").exists()
    {
        let ours = fs::read_to_string(actual_git_dir.join("rebase-merge/head-name"))
            .unwrap_or_else(|_| "HEAD".into())
            .trim()
            .replace("refs/heads/", "");
        let theirs = fs::read_to_string(actual_git_dir.join("rebase-merge/onto-name"))
            .unwrap_or_else(|_| {
                fs::read_to_string(actual_git_dir.join("rebase-merge/onto"))
                    .unwrap_or_else(|_| "incoming".into())
            })
            .trim()
            .to_string();
        ("rebase".into(), ours, theirs)
    } else if actual_git_dir.join("CHERRY_PICK_HEAD").exists() {
        (
            "cherry-pick".into(),
            "HEAD".into(),
            "CHERRY_PICK_HEAD".into(),
        )
    } else if actual_git_dir.join("MERGE_HEAD").exists() {
        let theirs = fs::read_to_string(actual_git_dir.join("MERGE_MSG"))
            .unwrap_or_else(|_| "incoming".into())
            .lines()
            .next()
            .unwrap_or("incoming")
            .replace("Merge branch '", "")
            .replace('\'', "")
            .trim()
            .to_string();

        let ours_output = Command::new("git")
            .args(["branch", "--show-current"])
            .current_dir(repo)
            .output()
            .ok();
        let ours = ours_output
            .and_then(|o| {
                if o.status.success() {
                    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| "HEAD".into());

        ("merge".into(), ours, theirs)
    } else {
        ("merge".into(), "HEAD".into(), "incoming".into())
    }
}

fn get_conflicting_files(repo: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .args(["diff", "--name-only", "--diff-filter=U"])
        .current_dir(repo)
        .output()
        .map_err(|e| format!("Failed to run git diff: {}", e))?;

    if !output.status.success() {
        let output2 = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(repo)
            .output()
            .map_err(|e| format!("Failed to run git status: {}", e))?;
        let text = String::from_utf8_lossy(&output2.stdout);
        let files: Vec<String> = text
            .lines()
            .filter(|l| {
                l.starts_with("UU")
                    || l.starts_with("AA")
                    || l.starts_with("DU")
                    || l.starts_with("UD")
            })
            .map(|l| l[3..].to_string())
            .collect();
        return Ok(files);
    }

    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect())
}

/// Parse a file that contains conflict markers (<<<<<<< / ======= / >>>>>>>)
fn parse_conflict_content(content: &str) -> (Vec<ConflictHunk>, Vec<FileLine>, Vec<FileLine>) {
    let mut hunks: Vec<ConflictHunk> = Vec::new();
    let mut ours_lines: Vec<FileLine> = Vec::new();
    let mut theirs_lines: Vec<FileLine> = Vec::new();

    let mut in_ours = false;
    let mut in_theirs = false;
    let mut current_ours: Vec<String> = Vec::new();
    let mut current_theirs: Vec<String> = Vec::new();
    let mut hunk_index: usize = 0;

    for line in content.lines() {
        if line.starts_with("<<<<<<<") {
            in_ours = true;
            in_theirs = false;
            current_ours.clear();
            current_theirs.clear();
            continue;
        } else if line.starts_with("=======") && in_ours {
            in_ours = false;
            in_theirs = true;
            continue;
        } else if line.starts_with(">>>>>>>") && in_theirs {
            in_theirs = false;

            let hunk = ConflictHunk {
                index: hunk_index,
                ours: current_ours.clone(),
                theirs: current_theirs.clone(),
                resolution: None,
            };

            for l in &current_ours {
                ours_lines.push(FileLine {
                    text: l.clone(),
                    kind: "conflict".into(),
                    hunk_index: Some(hunk_index),
                });
            }
            for _ in current_ours.len()..current_theirs.len() {
                ours_lines.push(FileLine {
                    text: String::new(),
                    kind: "conflict-pad".into(),
                    hunk_index: Some(hunk_index),
                });
            }

            for l in &current_theirs {
                theirs_lines.push(FileLine {
                    text: l.clone(),
                    kind: "conflict".into(),
                    hunk_index: Some(hunk_index),
                });
            }
            for _ in current_theirs.len()..current_ours.len() {
                theirs_lines.push(FileLine {
                    text: String::new(),
                    kind: "conflict-pad".into(),
                    hunk_index: Some(hunk_index),
                });
            }

            hunks.push(hunk);
            hunk_index += 1;
            current_ours.clear();
            current_theirs.clear();
            continue;
        }

        if in_ours {
            current_ours.push(line.to_string());
        } else if in_theirs {
            current_theirs.push(line.to_string());
        } else {
            let fl = FileLine {
                text: line.to_string(),
                kind: "common".into(),
                hunk_index: None,
            };
            ours_lines.push(fl.clone());
            theirs_lines.push(fl);
        }
    }

    (hunks, ours_lines, theirs_lines)
}

fn parse_conflict_file(repo: &Path, rel_path: &str) -> Result<ConflictFile, String> {
    let abs_path = repo.join(rel_path);
    let content =
        fs::read_to_string(&abs_path).map_err(|e| format!("Cannot read {}: {}", rel_path, e))?;

    let (hunks, ours_lines, theirs_lines) = parse_conflict_content(&content);

    Ok(ConflictFile {
        path: rel_path.to_string(),
        abs_path: abs_path.to_string_lossy().to_string(),
        hunks,
        ours_lines,
        theirs_lines,
    })
}

/// Build resolved content from hunks + original conflict-marker file
fn build_resolved_content(original: &str, hunks: &[ConflictHunk]) -> String {
    let mut output = String::new();
    let mut hunk_idx: usize = 0;
    let mut in_ours = false;
    let mut in_theirs = false;

    for line in original.lines() {
        if line.starts_with("<<<<<<<") {
            in_ours = true;
            continue;
        } else if line.starts_with("=======") && in_ours {
            in_ours = false;
            in_theirs = true;
            continue;
        } else if line.starts_with(">>>>>>>") && in_theirs {
            in_theirs = false;

            if let Some(hunk) = hunks.get(hunk_idx) {
                let resolution = hunk.resolution.as_deref().unwrap_or("ours");
                match resolution {
                    "ours" => {
                        for l in &hunk.ours {
                            output.push_str(l);
                            output.push('\n');
                        }
                    }
                    "theirs" => {
                        for l in &hunk.theirs {
                            output.push_str(l);
                            output.push('\n');
                        }
                    }
                    "both_ours_first" => {
                        for l in &hunk.ours {
                            output.push_str(l);
                            output.push('\n');
                        }
                        for l in &hunk.theirs {
                            output.push_str(l);
                            output.push('\n');
                        }
                    }
                    "both_theirs_first" => {
                        for l in &hunk.theirs {
                            output.push_str(l);
                            output.push('\n');
                        }
                        for l in &hunk.ours {
                            output.push_str(l);
                            output.push('\n');
                        }
                    }
                    _ => {
                        for l in &hunk.ours {
                            output.push_str(l);
                            output.push('\n');
                        }
                    }
                }
            }
            hunk_idx += 1;
            continue;
        }

        if !in_ours && !in_theirs {
            output.push_str(line);
            output.push('\n');
        }
    }

    if !original.ends_with('\n') && output.ends_with('\n') {
        output.pop();
    }
    output
}

// ── Tauri commands ─────────────────────────────────────────────────

/// Returns how the app was launched so the frontend can decide its UI
#[tauri::command]
fn get_mode(state: State<'_, AppState>) -> AppMode {
    state.app_mode.lock().unwrap().clone()
}

/// Standalone mode: scan a repo for all conflicting files
#[tauri::command]
fn load_repo(path: String, state: State<'_, AppState>) -> Result<MergeState, String> {
    let repo = git_root(&path)?;
    let (operation, ours_name, theirs_name) = detect_operation(&repo);
    let conflict_paths = get_conflicting_files(&repo)?;

    if conflict_paths.is_empty() {
        return Err("No conflicting files found in this repository.".into());
    }

    let mut files = Vec::new();
    for p in &conflict_paths {
        match parse_conflict_file(&repo, p) {
            Ok(f) => files.push(f),
            Err(e) => eprintln!("Warning: {}", e),
        }
    }

    let ms = MergeState {
        repo_path: repo.to_string_lossy().to_string(),
        files,
        operation,
        ours_name,
        theirs_name,
    };

    *state.merge_state.lock().unwrap() = Some(ms.clone());
    Ok(ms)
}

/// Mergetool mode: load the single $MERGED file that git passed us
#[tauri::command]
fn load_mergetool(state: State<'_, AppState>) -> Result<MergeState, String> {
    let mode = state.app_mode.lock().unwrap().clone();
    if mode.mode != "mergetool" {
        return Err("Not in mergetool mode".into());
    }

    let merged_path = mode
        .merged_path
        .as_ref()
        .ok_or("No MERGED path provided")?;
    let local_label = mode.local_path.as_deref().unwrap_or("LOCAL");
    let remote_label = mode.remote_path.as_deref().unwrap_or("REMOTE");

    // Read the $MERGED file which contains the conflict markers
    let merged_abs = PathBuf::from(merged_path);
    let content = fs::read_to_string(&merged_abs)
        .map_err(|e| format!("Cannot read MERGED file {}: {}", merged_path, e))?;

    let (hunks, ours_lines, theirs_lines) = parse_conflict_content(&content);

    if hunks.is_empty() {
        return Err("No conflict markers found in the MERGED file.".into());
    }

    // Derive a display name from the file path
    let display_name = merged_abs
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| merged_path.clone());

    let file = ConflictFile {
        path: display_name,
        abs_path: merged_abs.to_string_lossy().to_string(),
        hunks,
        ours_lines,
        theirs_lines,
    };

    // Extract short label names from the paths (just the filename or last component)
    let ours_name = Path::new(local_label)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "LOCAL".into());
    let theirs_name = Path::new(remote_label)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "REMOTE".into());

    // Try to detect the operation from the repo if we can find one
    let (operation, final_ours, final_theirs) = if let Ok(repo) = git_root(
        merged_abs
            .parent()
            .unwrap_or(Path::new("."))
            .to_str()
            .unwrap_or("."),
    ) {
        let (op, o, t) = detect_operation(&repo);
        // Prefer the git-detected names if available, fall back to path-based
        let o = if o == "HEAD" { ours_name } else { o };
        let t = if t == "incoming" { theirs_name } else { t };
        (op, o, t)
    } else {
        ("mergetool".into(), ours_name, theirs_name)
    };

    let repo_path = merged_abs
        .parent()
        .unwrap_or(Path::new("."))
        .to_string_lossy()
        .to_string();

    let ms = MergeState {
        repo_path,
        files: vec![file],
        operation,
        ours_name: final_ours,
        theirs_name: final_theirs,
    };

    *state.merge_state.lock().unwrap() = Some(ms.clone());
    Ok(ms)
}

#[tauri::command]
fn resolve_hunk(
    file_index: usize,
    hunk_index: usize,
    resolution: String,
    state: State<'_, AppState>,
) -> Result<MergeState, String> {
    let mut guard = state.merge_state.lock().unwrap();
    let ms = guard.as_mut().ok_or("No merge state loaded")?;
    let file = ms.files.get_mut(file_index).ok_or("Invalid file index")?;
    let hunk = file
        .hunks
        .get_mut(hunk_index)
        .ok_or("Invalid hunk index")?;
    hunk.resolution = Some(resolution);
    Ok(ms.clone())
}

#[tauri::command]
fn accept_whole_file(
    file_index: usize,
    side: String,
    state: State<'_, AppState>,
) -> Result<MergeState, String> {
    let mut guard = state.merge_state.lock().unwrap();
    let ms = guard.as_mut().ok_or("No merge state loaded")?;
    let file = ms.files.get_mut(file_index).ok_or("Invalid file index")?;
    for hunk in &mut file.hunks {
        hunk.resolution = Some(side.clone());
    }
    Ok(ms.clone())
}

#[tauri::command]
fn write_resolved_file(file_index: usize, state: State<'_, AppState>) -> Result<(), String> {
    let guard = state.merge_state.lock().unwrap();
    let ms = guard.as_ref().ok_or("No merge state loaded")?;
    let file = ms.files.get(file_index).ok_or("Invalid file index")?;

    let abs_path = &file.abs_path;
    let original =
        fs::read_to_string(abs_path).map_err(|e| format!("Cannot read file: {}", e))?;
    let output = build_resolved_content(&original, &file.hunks);
    fs::write(abs_path, &output).map_err(|e| format!("Cannot write file: {}", e))?;
    Ok(())
}

/// Standalone mode: stage all files and continue the git operation
#[tauri::command]
fn stage_and_continue(state: State<'_, AppState>) -> Result<String, String> {
    let guard = state.merge_state.lock().unwrap();
    let ms = guard.as_ref().ok_or("No merge state loaded")?;
    let repo_path = &ms.repo_path;

    for file in &ms.files {
        let output = Command::new("git")
            .args(["add", &file.path])
            .current_dir(repo_path)
            .output()
            .map_err(|e| format!("Failed to stage {}: {}", file.path, e))?;
        if !output.status.success() {
            return Err(format!(
                "Failed to stage {}: {}",
                file.path,
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }

    let continue_args = match ms.operation.as_str() {
        "rebase" => vec!["rebase", "--continue"],
        "cherry-pick" => vec!["cherry-pick", "--continue"],
        _ => vec!["merge", "--continue"],
    };

    let output = Command::new("git")
        .args(&continue_args)
        .current_dir(repo_path)
        .env("GIT_EDITOR", "true")
        .output()
        .map_err(|e| format!("Failed to continue {}: {}", ms.operation, e))?;

    if output.status.success() {
        Ok(format!("{} continued successfully!", ms.operation))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if stderr.contains("CONFLICT") || stderr.contains("conflict") {
            Ok("more_conflicts".into())
        } else {
            Err(format!(
                "Failed to continue {}: {}",
                ms.operation, stderr
            ))
        }
    }
}

/// Mergetool mode: write the resolved content to $MERGED and exit 0 (success)
#[tauri::command]
fn save_and_exit(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // Write resolved content
    {
        let guard = state.merge_state.lock().unwrap();
        let ms = guard.as_ref().ok_or("No merge state loaded")?;
        let file = ms.files.first().ok_or("No file loaded")?;

        let abs_path = &file.abs_path;
        let original =
            fs::read_to_string(abs_path).map_err(|e| format!("Cannot read file: {}", e))?;
        let output = build_resolved_content(&original, &file.hunks);
        fs::write(abs_path, &output).map_err(|e| format!("Cannot write file: {}", e))?;
    }

    // Exit with code 0 — tells git the merge was successful
    app.exit(0);
    Ok(())
}

/// Mergetool mode: exit non-zero to tell git the merge was aborted
#[tauri::command]
fn abort_and_exit(app: tauri::AppHandle) -> Result<(), String> {
    app.exit(1);
    Ok(())
}

// ── Entry point ────────────────────────────────────────────────────

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run(args: Vec<String>) {
    // Determine mode from CLI args
    // Usage: twig BASE LOCAL REMOTE MERGED
    let app_mode = if args.len() >= 5 {
        AppMode {
            mode: "mergetool".into(),
            base_path: Some(args[1].clone()),
            local_path: Some(args[2].clone()),
            remote_path: Some(args[3].clone()),
            merged_path: Some(args[4].clone()),
        }
    } else if args.len() == 2 {
        // Single arg = repo path, treat as standalone with auto-open
        AppMode {
            mode: "standalone".into(),
            base_path: None,
            local_path: None,
            remote_path: None,
            merged_path: Some(args[1].clone()), // reuse merged_path to pass the repo path
        }
    } else {
        AppMode {
            mode: "standalone".into(),
            base_path: None,
            local_path: None,
            remote_path: None,
            merged_path: None,
        }
    };

    let state = AppState {
        merge_state: Mutex::new(None),
        app_mode: Mutex::new(app_mode),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_mode,
            load_repo,
            load_mergetool,
            resolve_hunk,
            accept_whole_file,
            write_resolved_file,
            stage_and_continue,
            save_and_exit,
            abort_and_exit,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
