#[test]
fn test_default_config() {
    let cfg = kwnt::config::Config::default();
    assert_eq!(cfg.port, 8799);
    assert_eq!(cfg.host, "127.0.0.1");
    assert_eq!(cfg.laya_url, "http://127.0.0.1:8000");
    assert!(cfg.data_dir.ends_with(".kwnt"));
}

#[test]
fn test_env_override() {
    std::env::set_var("KWNT_PORT", "9999");
    std::env::set_var("LAYA_URL", "http://router.local:8000");
    let cfg = kwnt::config::Config::from_env_or_default();
    assert_eq!(cfg.port, 9999);
    assert_eq!(cfg.laya_url, "http://router.local:8000");
}

#[test]
fn the_data_folder_is_dot_kwnt_in_the_home_folder() {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).expect("a home folder");
    let folder = std::path::Path::new(&home).join(".kwnt");
    assert_eq!(kwnt::config::default_data_dir(), folder);
    assert_eq!(kwnt::config::Config::default().data_dir, folder);
}

/// What kwant 0.12.36 (toml 0.8) wrote with `Config::save`, byte for byte.
const SAVED_BY_0_12_36: &str = r#"host = "0.0.0.0"
port = 9000
data_dir = '/srv/Jane "J" Müller/.kwnt'
laya_url = "http://127.0.0.1:8000"
laya_managed = false
laya_models = "english"
default_fallback_model = "grok-beta"
browser_cdp_url = "ws://127.0.0.1:9222"
pocket_port = 8800
domain = "kwant.example.net"

[agents_in_vm]
request_limit = 50
memory_mb = 2048
max_turns = 3
"#;

fn read(text: &str) -> Result<kwnt::config::Config, kwnt::config::ConfigError> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, text).unwrap();
    kwnt::config::Config::from_file(&path)
}

#[test]
fn a_saved_config_reads_the_same_and_is_written_back_unchanged() {
    let cfg = read(SAVED_BY_0_12_36).unwrap();
    assert_eq!((cfg.host.as_str(), cfg.port, cfg.pocket_port), ("0.0.0.0", 9000, Some(8800)));
    assert_eq!(cfg.data_dir, std::path::Path::new("/srv/Jane \"J\" Müller/.kwnt"));
    assert!(!cfg.laya_managed && !cfg.hosted);
    assert_eq!(cfg.browser_cdp_url.as_deref(), Some("ws://127.0.0.1:9222"));
    assert_eq!(cfg.domain.as_deref(), Some("kwant.example.net"));
    let vm = &cfg.agents_in_vm;
    assert_eq!((vm.request_limit, vm.memory_mb, vm.max_turns), (50, 2048, 3));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    cfg.save(&path).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), SAVED_BY_0_12_36);
}

#[test]
fn a_config_written_by_hand_reads_the_same() {
    // A comment, Windows line ends and paths, a key kwant doesn't know, a dotted key
    let cfg = read("# mine\r\nport = 9_000 # odd\r\ndata_dir = 'C:\\Users\\Jane\\.kwnt'\r\nold_setting = true\r\nagents_in_vm.max_turns = 1\r\n").unwrap();
    assert_eq!(cfg.port, 9000);
    assert_eq!(cfg.data_dir, std::path::Path::new("C:\\Users\\Jane\\.kwnt"));
    assert_eq!((cfg.agents_in_vm.max_turns, cfg.agents_in_vm.memory_mb), (1, 1024));
    assert_eq!(cfg.host, "127.0.0.1");
    assert_eq!(read("").unwrap(), kwnt::config::Config::default());

    // Still refused, never read as something else
    for bad in ["port = \"9000\"", "port = 70000", "port = 1\nport = 2", "host = nope", "data_dir = \"C:\\Users\\Jane\""] {
        let error = read(bad).expect_err(bad).to_string();
        assert!(error.starts_with("Failed to parse TOML configuration: TOML parse error at line "), "{bad}: {error}");
    }
}
