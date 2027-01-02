//! ln6 one-integration-binary: integration tests folded into one test binary (`--test it`).
//!
//! Each `tests/*.rs` file used to be its own binary, and linking ~325 of them was a third of the
//! test build (autonomy/one-integration-binary/impl.md, run 48297698291). A file moved here keeps
//! its name as a module, so its tests are `<file>::<test>` and `cargo test <file>` still finds them;
//! it reaches the shared helpers through `use crate::common;` instead of its own `mod common;`.
//!
//! CI runs these with cargo-nextest, each test in its own process. Plain `cargo test` runs every test
//! here in one process, so a file moves only when that is safe too: no `set_var`/`remove_var`, no
//! Xvfb, no `#[ignore]`, no script that calls it by `--test <name>`, and no process-wide state in
//! kwnt that another file here needs set differently. A `static` lock that only the file's own tests
//! take is fine. The shared helpers' own globals (common's fake claude on PATH, the prompts folder)
//! are set once and already shared by the tests of one file.
//!
//! Two Dev mode files stay out for that last reason:
//! - `dev_map_quiet_failure_test` runs a real drawing turn, and the two `dev_project_map*` files here
//!   hold every drawing turn in the process (`draw::hold_turns_for_tests`).
//! - `dev_backup_test` keeps a backup running in the default space, whose backup state
//!   `dev_floor_test` reads.

#[path = "../common/mod.rs"]
mod common;
#[path = "../support/mock_github.rs"]
mod mock_github;
#[path = "../support/number_browser.rs"]
mod number_browser;

// Group 1: Dev mode
mod dev_any_git_test;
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
mod dev_post_test;
mod dev_project_map_cards_test;
mod dev_project_map_test;
mod dev_stale_guard_test;
mod dev_step_answer_test;
mod dev_team_always_allow_test;
mod dev_team_repos_test;
mod dev_tickets_test;
mod dev_verified_test;
mod dev_web_guidance_test;
mod dev_worktrees_route_test;

// Group 8: what a turn leaves on disk
mod claude_session_files_test;

// Group 2: usage limits
mod limit_5_hour_wording_test;
mod limit_names_its_day_test;
mod every_promised_answer_test;
mod short_claude_limit_test;

// Group 7: a hand-off to a teammate that is at work in the team's chat
mod teammate_at_work_test;

// Group 7: a lasting rule the person gives a whole team
mod team_rule_in_a_team_chat_test;

// Group 3: Settings
mod settings_save_failure_test;
mod team_repo_link_test;
mod work_files_test;

// A mark kwant puts on a reply that is already in the chat
mod a_mark_keeps_the_table_test;

// Group 8: a deleted guest's chat takes everything kept from it along
mod deleted_chats_test;

// Group 8: approvals
mod several_helpers_ask_test;
mod tool_settings_ask_test;

// Group 7: hand-offs between bots
mod unread_list_still_reports_test;
mod waiting_hand_off_keeps_its_place_test;

// Group 8: which message a turn answers
mod waiting_message_test;
mod message_once_in_a_long_chat_test;

// The person's answer on a card counts as their last message in the chat
mod tap_counts_as_the_last_message_test;

// Group 4: signing in
mod cloud_signin_test;

// Group 5: a failed reply in the person's own chat
mod chat_busy_send_test;
mod restart_browser_step_test;
mod unread_page_test;
mod retry_asks_first_test;
mod retry_names_its_item_test;

// A send that lost its answer, sent again
mod message_sent_once_test;

// Group 6: work that runs by itself
mod task_after_a_send_test;
mod unwatched_busy_send_test;

// Groups 5 and 6: what kwant starts by itself after a lead's turn that ended on a busy browser step
mod keep_going_after_a_busy_send_test;
mod next_step_after_a_busy_send_test;

// Groups 5 and 6: a busy browser step in the turns that aren't a plain reply or hand-off
mod busy_send_other_turns_test;
mod check_question_stays_test;
mod dropped_retry_says_so_test;
mod busy_promise_in_plain_words_test;
mod two_steps_two_questions_test;

// Groups 5 and 6: a browser step whose answer never came
mod click_by_number_test;
mod control_a_step_hits_test;
mod enter_can_send_test;
mod hook_says_ask_test;
mod lost_browser_answer_test;
mod open_page_is_picked_up_test;
mod page_is_read_once_per_step_test;
mod step_in_one_world_test;
mod step_waits_for_the_page_test;

// Groups 5 and 6: a hand-off whose turn after a late answer fails, and what waits for it
mod late_answer_fails_test;
mod late_answer_keeps_the_tier_test;

// Groups 5 and 6: a hand-off whose turn after a late answer waits for a limit
mod late_answer_waits_test;

// Groups 5 and 6: kwant stops after the person's answer is saved and before its turn begins
mod answer_survives_a_restart_test;

// Groups 5 and 6: work kwant stopped because it went silent, right after a send it may have made
mod stuck_work_says_check_first_test;

// Groups 5 and 6: a routine run kwant stopped because it went silent
mod stuck_routine_says_went_silent_test;

// Groups 5 and 6: a routine run AutoFix starts again, told what the earlier runs did
mod routine_retry_says_what_was_done_test;

// Groups 5 and 6: which failed routine runs AutoFix starts again
mod routine_runs_again_when_safe_test;

// Groups 5 and 6: which busy looks kwant tries again by itself inside a run
mod busy_look_runs_again_when_safe_test;

// Groups 5 and 6: which failed tasks of the board kwant starts again by itself
mod board_task_runs_again_when_safe_test;

// Groups 5 and 6: a Framework review whose rounds are used up
mod review_rounds_used_up_test;

// Groups 5 and 6: a hand-off that waits for another one's result, and goes on by itself
mod parked_task_moves_on_test;

// Groups 5 and 6: a question kwant answers from the person's standing yes to the same update
mod yes_once_for_the_same_update_test;

// Groups 5 and 6: the turn with the person's answer can't begin, and what waits for its result
mod answer_whose_turn_cant_begin_test;

// Groups 5 and 6: a hand-off whose teammate waits for a step only the person can do
mod hand_off_waits_for_your_step_test;

// What an "Always allow" covers
mod always_allow_app_action_test;

// Groups 5 and 6: a hand-off whose teammate asked in the team chat, not in the hand-off's thread
mod question_in_the_chat_holds_the_review_test;

// only the person answers a question that waits for them
mod only_the_person_answers_test;

// Groups 5 and 6: a finished hand-off that ends with a question, and what waits for its result
mod repeated_question_stops_no_one_test;

// Groups 5 and 6: kwant restarts while a bot's push still waits for its pre-push check
mod held_push_after_a_restart_test;
