pub mod file_ops;
pub mod sandbox;
pub mod shell;
pub mod web;

use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ToolError {
    #[error("I/O error during tool execution: {0}")]
    Io(#[from] std::io::Error),

    #[error("Security violation: {0}")]
    Security(String),

    #[error("Invalid tool arguments: {0}")]
    InvalidArgs(String),

    #[error("Tool execution failed: {0}")]
    Execution(String),

    #[error("Unknown tool '{0}'")]
    UnknownTool(String),
}

#[derive(Clone, Debug)]
pub struct ToolRunner {
    pub workspace_dir: PathBuf,
    pub sandbox_manager: Option<Arc<crate::sandbox::SandboxManager>>,
    pub browser_controller: Option<crate::sandbox::BrowserController>,
    /// Why there is no [`Self::browser_controller`], said in a browser step's own failure instead
    /// of the generic fallback (computer-mode-honest, #1799). `None` keeps the fallback.
    pub browser_unavailable_reason: Option<String>,
}

impl ToolRunner {
    pub fn new(workspace_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&workspace_dir);
        Self {
            workspace_dir,
            sandbox_manager: None,
            browser_controller: None,
            browser_unavailable_reason: None,
        }
    }

    pub fn with_sandbox(mut self, manager: Arc<crate::sandbox::SandboxManager>) -> Self {
        self.sandbox_manager = Some(manager);
        self
    }

    pub fn with_browser(mut self, controller: crate::sandbox::BrowserController) -> Self {
        self.browser_controller = Some(controller);
        self
    }

    pub fn with_browser_unavailable_reason(mut self, reason: String) -> Self {
        self.browser_unavailable_reason = Some(reason);
        self
    }

    pub async fn execute(&self, tool_name: &str, args: &Value) -> Result<Value, ToolError> {
        self.execute_in_workspace(&self.workspace_dir, tool_name, args).await
    }

    pub async fn execute_in_workspace(&self, target_dir: &std::path::Path, tool_name: &str, args: &Value) -> Result<Value, ToolError> {
        match tool_name {
            "write_file" => file_ops::write_file(target_dir, args),
            "read_file" => file_ops::read_file(target_dir, args),
            "list_dir" => file_ops::list_dir(target_dir, args),
            "execute_shell" => shell::execute_shell(target_dir, args).await,
            "web_fetch" => web::web_fetch(args).await,
            "browser_navigate" => sandbox::browser_navigate_with_controller(self.browser_controller.as_ref(), self.browser_unavailable_reason.as_deref(), args).await,
            "browser_screenshot" => sandbox::browser_screenshot_with_controller(self.browser_controller.as_ref(), self.browser_unavailable_reason.as_deref(), args).await,
            "browser_extract" => sandbox::browser_extract_with_controller(self.browser_controller.as_ref(), self.browser_unavailable_reason.as_deref(), args).await,
            "browser_click" => sandbox::browser_click_with_controller(self.browser_controller.as_ref(), self.browser_unavailable_reason.as_deref(), args).await,
            "browser_type" => sandbox::browser_type_with_controller(self.browser_controller.as_ref(), self.browser_unavailable_reason.as_deref(), args).await,
            other => Err(ToolError::UnknownTool(other.to_string())),
        }
    }
}

/// The working folder of a bot outside any team: `<space data>/bot-workspaces/<kwant id>`,
/// created on first use. Its file tools write there without asking.
pub fn bot_workspace(space_data_dir: &std::path::Path, kwant_id: &str) -> PathBuf {
    let dir = bot_workspace_path(space_data_dir, kwant_id);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// [`bot_workspace`]'s path, without creating it.
pub fn bot_workspace_path(space_data_dir: &std::path::Path, kwant_id: &str) -> PathBuf {
    let safe: String = kwant_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    space_data_dir.join("bot-workspaces").join(safe)
}

/// The folder a team works in, as [`resolve_or_prepare_workspace`] picks it, without creating or
/// cloning anything: its own path (`~/` expanded), its repo's clone, else the space's shared folder.
pub fn team_workspace_path(base_data_dir: &std::path::Path, team_name: &str, workspace_path: Option<&str>, repo_url: Option<&str>) -> PathBuf {
    if let Some(ws) = workspace_path.filter(|s| !s.trim().is_empty()) {
        let trimmed = ws.trim();
        if let Some(rest) = trimmed.strip_prefix("~/") {
            if let Ok(home) = std::env::var("HOME") {
                PathBuf::from(home).join(rest)
            } else {
                PathBuf::from(trimmed)
            }
        } else {
            PathBuf::from(trimmed)
        }
    } else if repo_url.filter(|s| !s.trim().is_empty()).is_some() {
        base_data_dir.join("workspaces").join(team_name)
    } else {
        base_data_dir.join("workspace")
    }
}

pub async fn resolve_or_prepare_workspace(
    base_data_dir: &std::path::Path,
    team_name: &str,
    workspace_path: Option<&str>,
    repo_url: Option<&str>,
) -> PathBuf {
    let target_dir = team_workspace_path(base_data_dir, team_name, workspace_path, repo_url);

    if let Some(repo) = repo_url.filter(|s| !s.trim().is_empty()) {
        let git_dir = target_dir.join(".git");
        if !git_dir.exists() {
            let _ = std::fs::create_dir_all(&target_dir);
            // The shared host git rules (D4c); `--` so an address can't be read as an option
            let clone_res = crate::server::dev::git::host_git_command("git")
                .args(["-c", "protocol.ext.allow=never", "clone", "--"])
                .arg(repo.trim())
                .arg(&target_dir)
                .output()
                .await;
            if let Err(e) = clone_res {
                tracing::warn!("Failed to run git clone for team {}: {}", team_name, e);
            }
        }
    } else {
        let _ = std::fs::create_dir_all(&target_dir);
    }

    target_dir
}
