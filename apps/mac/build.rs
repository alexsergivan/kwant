/// The app's own commands (connect.rs, share/window.rs). Listing them turns on Tauri's access
/// control for them: only capabilities/connect.json and share.json grant them, both local-only.
const COMMANDS: &[&str] = &[
    "places_state",
    "check_server",
    "add_server",
    "remove_server",
    "set_this_mac",
    "close_connect",
    "retry_start",
    "share_state",
    "share_set",
    "share_space",
    "share_add",
    "share_remove",
    "share_use_new",
    "share_details",
    "share_choose_bots",
    "share_sign_in",
    "share_update",
    "strip_state",
    "strip_stop",
    "strip_resume",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}
