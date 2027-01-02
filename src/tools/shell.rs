use super::ToolError;
use crate::drivers::cli::{own_process_group, ProcessGroup};
use serde_json::{json, Value};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::timeout;

pub async fn execute_shell(workspace: &Path, args: &Value) -> Result<Value, ToolError> {
    execute_shell_env(workspace, args, &[]).await
}

/// [`execute_shell`] with extra environment variables, for kwant's own callers (outcome checks
/// pass KWANT_TASK_ID and friends). Bots reach only [`execute_shell`], which adds none.
pub async fn execute_shell_env(workspace: &Path, args: &Value, env: &[(String, String)]) -> Result<Value, ToolError> {
    let command_str = args["command"]
        .as_str()
        .ok_or_else(|| ToolError::InvalidArgs("Missing 'command' argument".into()))?;

    let timeout_secs = args["timeout_secs"].as_u64().unwrap_or(30);

    let mut cmd = Command::new(shell_program()?);
    cmd.arg("-c").arg(command_str);
    cmd.current_dir(workspace);
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // A cancelled turn drops this future; neither bash nor anything it started may outlive it
    cmd.kill_on_drop(true);
    own_process_group(&mut cmd);

    // Read before the spawn: a kill the system made while the command ran raises it
    let oom_before = oom_kills();
    let mut child = crate::goes_first::spawn(&mut cmd)
        .map_err(|e| ToolError::Execution(format!("Failed to execute shell: {}", e)))?;
    // Declared after the child, so on cancel it drops first and kills the group while bash is unreaped
    let mut group = ProcessGroup::of(&child);
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let run = async {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let read_out = async {
            if let Some(p) = stdout_pipe.as_mut() {
                let _ = p.read_to_end(&mut stdout).await;
            }
        };
        let read_err = async {
            if let Some(p) = stderr_pipe.as_mut() {
                let _ = p.read_to_end(&mut stderr).await;
            }
        };
        let (status, _, _) = tokio::join!(child.wait(), read_out, read_err);
        (status, stdout, stderr)
    };

    let (status, stdout, stderr) = match timeout(Duration::from_secs(timeout_secs), run).await {
        Ok(done) => done,
        Err(_) => {
            // Kill the whole group (background jobs too) before bash can be reaped and its id reused
            drop(group);
            let _ = child.kill().await;
            let mut why = format!("Command timed out after {timeout_secs}s and was stopped, with everything it started");
            if memory_ran_out(oom_before, oom_kills()) {
                why.push_str(". ");
                why.push_str(MEMORY_RAN_OUT);
            }
            return Err(ToolError::Execution(why));
        }
    };
    // Finished normally: anything it deliberately left running in the background is kept
    group.disarm();
    let status = status.map_err(|e| ToolError::Execution(format!("Failed to execute shell: {}", e)))?;

    let stdout = String::from_utf8_lossy(&stdout).to_string();
    let mut stderr = String::from_utf8_lossy(&stderr).to_string();
    let exit_code = status.code().unwrap_or(-1);
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal: Option<i32> = None;
    // kwant's own timeout returned above, so a kill seen here came from outside the command
    let oom_after = oom_kills();
    let note = killed_note(signal, oom_before, oom_after);
    // bash lived on, but something was stopped meanwhile: whatever the exit code, it says so
    if let Some(note) = note.or_else(|| memory_ran_out(oom_before, oom_after).then_some(MEMORY_RAN_OUT)) {
        if !stderr.is_empty() && !stderr.ends_with('\n') {
            stderr.push('\n');
        }
        stderr.push_str(note);
        stderr.push('\n');
    }

    let mut out = json!({
        "command": command_str,
        "stdout": stdout,
        "stderr": stderr,
        "exit_code": exit_code,
        "success": status.success()
    });
    if let Some(n) = signal {
        out["signal"] = json!(n);
    }
    Ok(out)
}

/// SIGKILL: what the out-of-memory killer sends, and what nothing can catch.
const KILLED: i32 = 9;

/// Told to the bot when the system stopped its command for lack of memory.
pub const OOM_KILLED: &str = "kwant: the computer ran out of memory, so the system stopped this command and everything it started. kwant kept running. Try a smaller job (for example fewer parallel build jobs).";

/// Told to the bot when something else killed its command.
pub const KILLED_FROM_OUTSIDE: &str = "kwant: this command was killed (signal 9) by something outside it.";

/// Told to the bot when the system stopped some program for lack of memory while its command ran,
/// and the command itself went on. Every command running at that moment gets it, so it says "may".
pub const MEMORY_RAN_OUT: &str = "kwant: the computer ran out of memory while this command ran, so the system stopped a program. It may be one this command started, so this result may be incomplete or wrong. Check it before you rely on it. If you need to run the command again, start fewer programs at once.";

/// Whether the count [`oom_kills`] rose between two readings.
pub(crate) fn memory_ran_out(before: Option<u64>, after: Option<u64>) -> bool {
    matches!((before, after), (Some(before), Some(after)) if after > before)
}

/// The line added to stderr for a command that ended on `signal`: only a SIGKILL gets one, and
/// it says out of memory when the count of [`oom_kills`] went up while the command ran. Another
/// program's kill at the same moment would read the same; that is rare enough here. With no count
/// (not Linux, unreadable) it is the outside line.
pub fn killed_note(signal: Option<i32>, oom_before: Option<u64>, oom_after: Option<u64>) -> Option<&'static str> {
    if signal != Some(KILLED) {
        return None;
    }
    Some(if memory_ran_out(oom_before, oom_after) { OOM_KILLED } else { KILLED_FROM_OUTSIDE })
}

/// How many programs the system has stopped for lack of memory among those that run with kwnt: its
/// container, or its service or login on a server without one (`oom_kill` in the cgroup's
/// memory.events). Where there is no such count (an older system) it is the whole server's.
/// Starts at 0 with the container, so only two readings of one kwnt can be compared.
pub(crate) fn oom_kills() -> Option<u64> {
    match COUNTED_IN.get_or_init(own_events) {
        Some(events) => oom_kill_line(&std::fs::read_to_string(events).ok()?),
        None => server_oom_kills(),
    }
}

/// The file [`oom_kills`] reads, found once: two readings always come from the same one.
static COUNTED_IN: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();

/// A test's own file in place of the system's, for its whole program: nothing else can make the
/// count rise without using up a computer's memory. False when a count was already read.
pub fn count_kills_in_for_test(file: std::path::PathBuf) -> bool {
    COUNTED_IN.set(Some(file)).is_ok()
}

fn own_events() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    return events_of(Path::new("/sys/fs/cgroup"), &std::fs::read_to_string("/proc/self/cgroup").ok()?);
    #[cfg(not(target_os = "linux"))]
    None
}

/// The memory.events of the group named in `cgroup` (/proc/self/cgroup), or of the nearest one
/// above it that counts memory.
#[cfg(any(target_os = "linux", test))]
fn events_of(root: &Path, cgroup: &str) -> Option<std::path::PathBuf> {
    let own = cgroup.lines().find_map(|l| l.strip_prefix("0::/"))?;
    // Outside what kwnt can see of the tree
    if own.split('/').any(|part| part == "..") {
        return None;
    }
    let counts = |file: &std::path::PathBuf| std::fs::read_to_string(file).is_ok_and(|t| oom_kill_line(&t).is_some());
    Path::new(own).ancestors().map(|group| root.join(group).join("memory.events")).find(counts)
}

/// How many processes the kernel's out-of-memory killer has stopped since boot, on the whole server
/// (`oom_kill` in /proc/vmstat); None outside Linux or when it can't be read.
pub(crate) fn server_oom_kills() -> Option<u64> {
    #[cfg(target_os = "linux")]
    return oom_kill_line(&std::fs::read_to_string("/proc/vmstat").ok()?);
    #[cfg(not(target_os = "linux"))]
    None
}

/// The `oom_kill` line of /proc/vmstat or of a memory.events.
fn oom_kill_line(text: &str) -> Option<u64> {
    text.lines().find_map(|l| l.strip_prefix("oom_kill ")).and_then(|n| n.trim().parse().ok())
}

/// The bash that runs bot commands. On Windows this is Git for Windows' `bash.exe`, never
/// WSL's `System32\bash.exe` (plan decision 2); without Git, the command is refused with
/// [`GIT_MISSING`].
fn shell_program() -> Result<std::path::PathBuf, ToolError> {
    #[cfg(windows)]
    return git_bash().ok_or_else(|| ToolError::Execution(GIT_MISSING.into()));
    #[cfg(not(windows))]
    Ok("bash".into())
}

/// Shown when Git for Windows (and so its bash) is missing.
pub const GIT_MISSING: &str = "Bot commands need Git for Windows. Install it with: winget install --id Git.Git -e";

/// Git for Windows' `bash.exe`, looked up once: from `git --exec-path`, else the usual install
/// folders. Never WSL's bash in `C:\Windows\System32`.
#[cfg(windows)]
pub fn git_bash() -> Option<std::path::PathBuf> {
    // Only a hit is kept, so Git installed while kwnt runs is found on the next command
    static FOUND: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    if let Some(hit) = FOUND.get() {
        return Some(hit.clone());
    }
    let found = {
            // Through the one git helper (D4c): no system config, hooks or stray GIT_* here either
            let exec_path = crate::server::dev::git::host_git_command_blocking("git")
                .arg("--exec-path")
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
            let env = |k: &str| std::env::var_os(k).map(std::path::PathBuf::from);
            git_bash_candidates(exec_path.as_deref(), env("ProgramFiles"), env("LOCALAPPDATA"))
                .into_iter()
                .find(|p| p.is_file())
    }?;
    Some(FOUND.get_or_init(|| found).clone())
}

/// Where Git for Windows' bash may be, best first: `<git --exec-path>\..\..\..\bin\bash.exe`
/// (exec-path is `<Git>\mingw64\libexec\git-core`), then the machine-wide and per-user
/// install folders. WSL's bash is never a candidate.
#[cfg(any(windows, test))]
fn git_bash_candidates(
    exec_path: Option<&str>,
    program_files: Option<std::path::PathBuf>,
    local_app_data: Option<std::path::PathBuf>,
) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Some(root) = exec_path.filter(|p| !p.is_empty()).and_then(|p| Path::new(p).ancestors().nth(3)) {
        out.push(root.join("bin").join("bash.exe"));
    }
    if let Some(pf) = program_files {
        out.push(pf.join("Git").join("bin").join("bash.exe"));
    }
    if let Some(local) = local_app_data {
        out.push(local.join("Programs").join("Git").join("bin").join("bash.exe"));
    }
    out.retain(|p| !is_wsl_bash(p));
    out
}

/// `C:\Windows\System32\bash.exe` (or SysWOW64/Sysnative) is WSL's launcher, not a bash.
#[cfg(any(windows, test))]
fn is_wsl_bash(path: &Path) -> bool {
    let p = path.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    ["\\windows\\system32\\", "\\windows\\syswow64\\", "\\windows\\sysnative\\"].iter().any(|d| p.contains(d))
}

#[cfg(test)]
mod windows_path_tests {
    use super::*;
    use std::path::PathBuf;

    // Forward slashes so the same paths split the same way on Linux, Mac and Windows.
    #[test]
    fn git_bash_comes_from_git_s_own_folder_first_and_never_from_wsl() {
        let got = git_bash_candidates(
            Some("C:/Program Files/Git/mingw64/libexec/git-core"),
            Some(PathBuf::from("C:/Program Files")),
            Some(PathBuf::from("C:/Users/someone/AppData/Local")),
        );
        let git = |root: &str| Path::new(root).join("bin").join("bash.exe");
        assert_eq!(
            got,
            vec![
                git("C:/Program Files/Git"),
                Path::new("C:/Program Files").join("Git").join("bin").join("bash.exe"),
                Path::new("C:/Users/someone/AppData/Local").join("Programs").join("Git").join("bin").join("bash.exe"),
            ]
        );
        assert!(git_bash_candidates(None, None, None).is_empty());
        assert!(git_bash_candidates(Some(""), None, None).is_empty());
        // A git whose folder is in System32 would point at WSL's bash: dropped
        assert!(git_bash_candidates(Some("C:/Windows/System32/a/b/c"), None, None).is_empty());
    }

    #[test]
    fn wsl_s_launcher_is_not_git_bash() {
        for wsl in ["C:\\Windows\\System32\\bash.exe", "c:/windows/sysnative/bash.exe", "C:\\WINDOWS\\SysWOW64\\bash.exe"] {
            assert!(is_wsl_bash(Path::new(wsl)), "{wsl}");
        }
        for git in ["C:\\Program Files\\Git\\bin\\bash.exe", "D:/tools/Git/bin/bash.exe"] {
            assert!(!is_wsl_bash(Path::new(git)), "{git}");
        }
    }

    #[test]
    fn missing_git_says_how_to_install_it() {
        assert!(GIT_MISSING.contains("winget install --id Git.Git -e"));
    }
}

#[cfg(test)]
mod killed_tests {
    use super::*;

    #[test]
    fn a_kill_while_the_oom_count_rose_says_out_of_memory_and_any_other_kill_says_outside() {
        assert_eq!(killed_note(Some(9), Some(3), Some(4)), Some(OOM_KILLED));
        assert_eq!(killed_note(Some(9), Some(3), Some(3)), Some(KILLED_FROM_OUTSIDE));
        // No count to compare (not Linux, /proc unreadable): never a guess at memory
        assert_eq!(killed_note(Some(9), None, Some(4)), Some(KILLED_FROM_OUTSIDE));
        assert_eq!(killed_note(Some(9), Some(3), None), Some(KILLED_FROM_OUTSIDE));
        assert_eq!(killed_note(Some(9), None, None), Some(KILLED_FROM_OUTSIDE));
        // A normal exit, or another signal (SIGTERM, SIGSEGV), gets no line
        assert_eq!(killed_note(None, Some(3), Some(4)), None);
        assert_eq!(killed_note(Some(15), Some(3), Some(4)), None);
        assert_eq!(killed_note(Some(11), None, None), None);
        assert!(OOM_KILLED.contains("ran out of memory") && OOM_KILLED.contains("kwant kept running"));
        assert!(KILLED_FROM_OUTSIDE.contains("signal 9"));
    }

    #[test]
    fn the_oom_kill_count_is_read_from_vmstat() {
        assert_eq!(oom_kill_line("pgfault 12\noom_kill 7\nnr_free_pages 1\n"), Some(7));
        // oom_kill_x is another counter; a missing line or a non-number is no count
        assert_eq!(oom_kill_line("oom_kill_x 7\n"), None);
        assert_eq!(oom_kill_line("oom_kill x\n"), None);
        assert_eq!(oom_kill_line(""), None);
        // memory.events, where `oom` counts the times memory ran out and not what was stopped
        assert_eq!(oom_kill_line("low 0\nhigh 0\nmax 67936\noom 9\noom_kill 6\noom_group_kill 0\n"), Some(6));
    }

    #[test]
    fn the_count_is_that_of_kwnts_own_group_or_the_nearest_above_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(events_of(root, "0::/\n"), None, "an older system, or no container");
        std::fs::create_dir_all(root.join("system.slice/kwant.service/inner")).unwrap();
        let events = |group: &str| root.join(group).join("memory.events");
        std::fs::write(events("system.slice"), "oom_kill 3\n").unwrap();
        assert_eq!(events_of(root, "0::/system.slice/kwant.service\n"), Some(events("system.slice")));
        std::fs::write(events("system.slice/kwant.service"), "oom 1\noom_kill 1\n").unwrap();
        for own in ["0::/system.slice/kwant.service\n", "0::/system.slice/kwant.service/inner\n", "4:memory:/x\n0::/system.slice/kwant.service\n"] {
            assert_eq!(events_of(root, own), Some(events("system.slice/kwant.service")), "{own}");
        }
        // In a container the group is the root of what it sees
        std::fs::write(events(""), "oom_kill 0\n").unwrap();
        assert_eq!(events_of(root, "0::/\n"), Some(events("")));
        for none in ["0::/../system.slice\n", "4:memory:/system.slice\n", ""] {
            assert_eq!(events_of(root, none), None, "{none}");
        }
    }
}
