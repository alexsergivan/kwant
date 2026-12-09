//! ln6 one-integration-binary: integration tests folded into one test binary (`--test it`).
//!
//! Each `tests/*.rs` file used to be its own binary, and linking ~325 of them was a third of the
//! test build (autonomy/one-integration-binary/impl.md, run 48297698291). A file moved here keeps
//! its name as a module, so its tests are `<file>::<test>` and `cargo test <file>` still finds them;
//! it reaches the shared helpers through `use crate::common;` instead of its own `mod common;`.
//!
//! Only files with no process-wide state of their own move while CI runs plain `cargo test`, which
//! runs every test here in one process: no `set_var`/`remove_var`, no `static`/`OnceLock`, no Xvfb,
//! no `#[ignore]`, and no script that calls them by `--test <name>`. The shared helpers' own globals
//! (common's fake claude on PATH, the prompts folder) are set once and already shared by the tests
//! of one file.

#[path = "../common/mod.rs"]
mod common;
#[path = "../support/mock_github.rs"]
mod mock_github;

// Group 1: Dev mode
mod dev_any_git_test;
mod dev_backup_test;
mod dev_card_route_test;
mod dev_desk_seen_test;
mod dev_fix_it_any_pr_test;
mod dev_fix_it_send_to_test;
mod dev_fix_it_test;
mod dev_floor_test;
mod dev_forges_test;
mod dev_framework_files_test;
mod dev_framework_offers_test;
mod dev_fresh_reviews_test;
mod dev_line_notes_test;
mod dev_map_quiet_failure_test;
mod dev_post_test;
mod dev_project_map_test;
mod dev_stale_guard_test;
mod dev_team_repos_test;
mod dev_tickets_test;
mod dev_verified_test;
mod dev_web_guidance_test;
mod dev_worktrees_route_test;
