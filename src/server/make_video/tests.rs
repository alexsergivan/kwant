use super::*;

const GOOD: &str = r#"<!doctype html><html><body>
<div id="root" data-composition-id="main" data-start="0" data-duration="5" data-width="1280" data-height="720" data-fps="30" data-no-timeline>
  <svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"></svg>
  <div class="clip" data-start="0" data-duration="5">kwant made this</div>
</div></body></html>"#;

fn with_root(attrs: &str) -> String {
    format!("<html><body><div data-composition-id=\"main\" {attrs}><p>hi</p></div></body></html>")
}

#[test]
fn a_good_page_gives_its_size_rate_and_length() {
    let s = read_spec(GOOD).unwrap();
    assert_eq!(s, Spec { width: 1280, height: 720, fps: 30, secs: 5.0 });
    assert_eq!(s.frames(), 150);
    // single quotes and unquoted values count too; "5s" is 5 seconds
    let s = read_spec(&with_root("data-width='640' data-height=360 data-fps='24' data-duration=\"2.5s\"")).unwrap();
    assert_eq!(s, Spec { width: 640, height: 360, fps: 24, secs: 2.5 });
}

#[test]
fn an_attribute_is_matched_by_its_whole_name() {
    let tag = r#"<div xdata-width="1" data-width2="2" data-width = "3">"#;
    assert_eq!(attr(tag, "data-width"), Some("3"));
    assert_eq!(attr(r#"<div data-fps="30">"#, "data-width"), None);
}

#[test]
fn an_empty_or_oversized_page_is_refused() {
    assert!(read_spec("  ").unwrap_err().contains("empty"));
    let big = format!("{GOOD}{}", " ".repeat(MAX_HTML_BYTES));
    assert!(read_spec(&big).unwrap_err().contains("256 KB"));
}

#[test]
fn outside_addresses_are_refused_but_xml_namespaces_are_names() {
    for bad in [
        r#"<img src="https://example.com/a.png">"#,
        r#"<style>body{background:url(http://169.254.169.254/x)}</style>"#,
        r#"<img src="FILE:///etc/passwd">"#,
        r#"<script>new WebSocket("wss://x.example")</script>"#,
        r#"<link rel="stylesheet" href="HTTPS://fonts.example/x.css">"#,
    ] {
        let page = GOOD.replace("<p>", bad).replace("</body>", &format!("{bad}</body>"));
        let why = read_spec(&page).unwrap_err();
        assert!(why.contains("outside address") && why.contains("network is off"), "{bad}: {why}");
    }
    // a namespace in inline SVG is fine
    assert!(read_spec(GOOD).is_ok());
    // a w3.org look-alike host isn't a namespace
    let page = GOOD.replace("http://www.w3.org/2000/svg", "http://www.w3.org.evil.example/x");
    assert!(read_spec(&page).is_err());
    let page = GOOD.replace("http://www.w3.org/2000/svg", "http://evil.example/www.w3.org/");
    assert!(read_spec(&page).is_err());    // the address quoted back is cut on a character, never inside one
    let page = GOOD.replace("http://www.w3.org/2000/svg", &format!("https://{}", "é".repeat(40)));
    let why = read_spec(&page).unwrap_err();
    assert!(why.contains(&format!("https://{}…", "é".repeat(32))), "{why}");
}

#[test]
fn another_composition_file_is_refused() {
    let page = GOOD.replace("<div class=\"clip\"", "<div data-composition-src=\"intro.html\" class=\"clip\"");
    assert!(read_spec(&page).unwrap_err().contains("data-composition-src"));
}

#[test]
fn the_root_and_each_number_are_required() {
    assert!(read_spec("<html><body><div>hi</div></body></html>").unwrap_err().contains("data-composition-id"));
    assert!(read_spec(&with_root("data-height=\"720\" data-fps=\"30\" data-duration=\"5\"")).unwrap_err().contains("data-width"));
    assert!(read_spec(&with_root("data-width=\"1280\" data-height=\"720\" data-fps=\"30\"")).unwrap_err().contains("data-duration"));
    assert!(read_spec(&with_root("data-width=\"wide\" data-height=\"720\" data-fps=\"30\" data-duration=\"5\"")).unwrap_err().contains("whole number"));
    assert!(read_spec(&with_root("data-width=\"1280\" data-height=\"720\" data-fps=\"30\" data-duration=\"five\"")).unwrap_err().contains("seconds"));
}

#[test]
fn length_rate_and_size_are_capped() {
    let page = |w: u32, h: u32, fps: u32, d: &str| with_root(&format!("data-width=\"{w}\" data-height=\"{h}\" data-fps=\"{fps}\" data-duration=\"{d}\""));
    assert!(read_spec(&page(1280, 720, 30, "30")).is_ok());
    assert!(read_spec(&page(1280, 720, 30, "30.5")).unwrap_err().contains("at most 30 seconds"));
    assert!(read_spec(&page(1280, 720, 30, "0")).unwrap_err().contains("more than 0"));
    assert!(read_spec(&page(1280, 720, 30, "-1")).unwrap_err().contains("more than 0"));
    assert!(read_spec(&page(1280, 720, 30, "NaN")).is_err());
    assert!(read_spec(&page(1280, 720, 0, "5")).unwrap_err().contains("data-fps"));
    assert!(read_spec(&page(1280, 720, 31, "5")).unwrap_err().contains("data-fps"));
    assert!(read_spec(&page(1080, 1920, 30, "5")).is_ok(), "portrait 1080x1920");
    assert!(read_spec(&page(1920, 1920, 30, "5")).unwrap_err().contains("1920x1080"));
    assert!(read_spec(&page(3840, 2160, 30, "5")).is_err());
    assert!(read_spec(&page(8, 720, 30, "5")).is_err());
    assert!(read_spec(&page(1281, 720, 30, "5")).unwrap_err().contains("even"));
}

#[test]
fn the_name_is_cleaned_and_always_webm() {
    assert_eq!(video_name("launch-teaser.webm"), "launch-teaser.webm");
    assert_eq!(video_name("launch.mp4"), "launch.webm");
    assert_eq!(video_name("teaser"), "teaser.webm");
    assert_eq!(video_name(""), "video.webm");
    let n = video_name("../../etc/passwd");
    assert!(n.ends_with(".webm") && !n.contains('/'), "{n}");
}

#[test]
fn the_runtime_is_offered_only_when_all_three_parts_are_installed() {
    let d = tempfile::tempdir().unwrap();
    assert!(runtime(d.path()).is_none());
    let base = d.path().join(DIR);
    for f in ["node/bin/node", "hyperframes/node_modules/hyperframes/dist/cli.js", "chrome/chrome-headless-shell"] {
        assert!(runtime(d.path()).is_none(), "missing {f}");
        std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
        std::fs::write(base.join(f), "x").unwrap();
    }
    if cfg!(windows) {
        // the tool is off on Windows: never offered, even with all three there
        assert!(runtime(d.path()).is_none(), "off on Windows");
        return;
    }
    let rt = runtime(d.path()).expect("all three there");
    assert!(rt.chrome.ends_with("chrome/chrome-headless-shell"));
}

#[test]
fn the_jail_path_is_quoted_for_node_options() {
    let at = |p: &str| node_options(Path::new(p)).to_string_lossy().into_owned();
    assert_eq!(at("/Users/a b/Application Support/kwnt/jail.cjs"), r#"--require "/Users/a b/Application Support/kwnt/jail.cjs""#);
    assert_eq!(at(r#"/odd"dir\x/jail.cjs"#), r#"--require "/odd\"dir\\x/jail.cjs""#);
}

fn rt() -> Runtime {
    Runtime { node: "/vm/node/bin/node".into(), cli: "/vm/hf/cli.js".into(), chrome: "/vm/chrome/chrome-headless-shell".into() }
}

#[test]
fn a_render_gets_only_its_own_environment_with_the_network_cut() {
    let tools = video::Tools { ffmpeg: "/k/ffmpeg".into(), ffprobe: "/k/ffprobe".into() };
    let env = render_env(&rt(), Path::new("/job"), &tools);
    let get = |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string_lossy().into_owned());
    // the jail is the job's own copy, quoted (Windows joins it with `\`; the tool is off there)
    let jail = node_options(&Path::new("/job").join("jail.cjs")).to_string_lossy().into_owned();
    assert_eq!(get("NODE_OPTIONS"), Some(jail));
    if cfg!(unix) {
        assert_eq!(get("NODE_OPTIONS").as_deref(), Some("--require \"/job/jail.cjs\""));
    }
    assert_eq!(get("PRODUCER_RESTRICT_PAGE_NETWORK").as_deref(), Some("true"));
    for off in ["HYPERFRAMES_NO_TELEMETRY", "DO_NOT_TRACK", "HYPERFRAMES_NO_UPDATE_CHECK", "HYPERFRAMES_SKIP_SKILLS", "HYPERFRAMES_NO_AUTO_INSTALL", "HYPERFRAMES_NO_OPTIONAL_INSTALL", "HYPERFRAMES_NO_CAPTURE_DOTENV"] {
        assert_eq!(get(off).as_deref(), Some("1"), "{off}");
    }
    for k in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "https_proxy"] {
        assert_eq!(get(k).as_deref(), Some("http://127.0.0.1:9"), "{k}");
    }
    assert_eq!(get("NO_PROXY").as_deref(), Some(""));
    // home, temp (Chrome's profile) and HyperFrames' own folders are inside the job
    for k in ["HOME", "TMPDIR", "HYPERFRAMES_CONFIG_DIR", "HYPERFRAMES_CACHE_DIR", "XDG_CACHE_HOME"] {
        let v = get(k).unwrap();
        assert!(Path::new(&v).starts_with("/job") && v.len() > "/job/".len(), "{k}: {v}");
    }
    assert_eq!(get("PRODUCER_HEADLESS_SHELL_PATH").as_deref(), Some("/vm/chrome/chrome-headless-shell"));
    assert_eq!(get("HYPERFRAMES_FFMPEG_PATH").as_deref(), Some("/k/ffmpeg"));
    assert!(get("PATH").unwrap().starts_with("/vm/node/bin:"));
    // nothing else: no key, token or proxy of kwant's own reaches it
    let mut names: Vec<_> = env.iter().map(|(n, _)| *n).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), env.len(), "no name twice");
    assert!(names.iter().all(|n| !n.contains("KEY") && !n.contains("TOKEN")));
}

#[test]
fn a_render_makes_frames_with_one_worker_and_nothing_from_outside() {
    let a: Vec<String> = render_args(&rt()).iter().map(|s| s.to_string_lossy().into_owned()).collect();
    assert_eq!(a[0], "/vm/hf/cli.js");
    assert_eq!(&a[1..], ["render", "comp", "--format", "png-sequence", "-w", "1", "--refuse-outside-files", "-o", "frames"]);
}

#[test]
fn the_encode_is_vp9_webm_from_local_frames_only() {
    let spec = Spec { width: 1280, height: 720, fps: 30, secs: 5.0 };
    let a: Vec<String> = encode_args(&spec).iter().map(|s| s.to_string_lossy().into_owned()).collect();
    let after = |k: &str| a[a.iter().position(|x| x == k).unwrap() + 1].clone();
    assert_eq!(after("-protocol_whitelist"), "file");
    assert_eq!(after("-f"), "image2");
    assert_eq!(after("-framerate"), "30");
    assert_eq!(after("-frames:v"), "150");
    assert_eq!(after("-c:v"), "libvpx-vp9");
    assert_eq!(after("-pix_fmt"), "yuv420p");
    assert_eq!(after("-threads"), "2");
    assert!(a.contains(&"-an".to_string()) && a.contains(&"-nostdin".to_string()));
    assert_eq!(a.last().unwrap(), "out.webm");
}

#[test]
fn the_deadline_grows_with_the_length() {
    assert_eq!(render_deadline(&Spec { width: 2, height: 2, fps: 1, secs: 5.0 }), Duration::from_secs(110));
    assert_eq!(render_deadline(&Spec { width: 2, height: 2, fps: 1, secs: 30.0 }), Duration::from_secs(360));
}

#[test]
fn frames_are_all_there_named_in_order_and_nothing_else() {
    let spec = Spec { width: 16, height: 16, fps: 2, secs: 2.0 };
    let d = tempfile::tempdir().unwrap();
    assert!(check_frames(&d.path().join("none"), &spec).is_err());
    for i in 1..=4 {
        std::fs::write(d.path().join(format!("frame_{i:06}.png")), "png").unwrap();
    }
    assert_eq!(check_frames(d.path(), &spec), Ok(4));
    std::fs::write(d.path().join("frame_000005.png"), "png").unwrap();
    assert_eq!(check_frames(d.path(), &spec), Ok(5), "one off is fine (rounding)");
    std::fs::write(d.path().join("frame_000006.png"), "png").unwrap();
    assert!(check_frames(d.path(), &spec).unwrap_err().contains("6 frames; 4"));
    std::fs::remove_file(d.path().join("frame_000006.png")).unwrap();
    std::fs::write(d.path().join("notes.txt"), "x").unwrap();
    assert!(check_frames(d.path(), &spec).unwrap_err().contains("other than frames"));
}

#[test]
fn an_error_shows_the_last_lines_without_kwants_paths() {
    // the last 6 lines that say something: blanks and the result line don't count, CRLF is a line end
    let out = "a\nb\n\nc\r\nd\ne\nf\n@hf-result {}\nError at /data/tmp/make-video-1/comp/index.html: bad\r\n";
    let lines = error_lines(out, Path::new("/data/tmp/make-video-1"));
    assert_eq!(lines, "b\nc\nd\ne\nf\nError at ./comp/index.html: bad");
}

#[cfg(unix)]
#[tokio::test]
async fn a_run_gets_only_the_given_environment() {
    let d = tempfile::tempdir().unwrap();
    std::env::set_var("KWANT_MAKE_VIDEO_LEAK_TEST", "secret");
    let env = vec![("ONLY", OsString::from("this"))];
    let script = |s: &str| vec![OsString::from("-c"), OsString::from(s)];
    let r = run(Path::new("/bin/sh"), &script("test \"$ONLY\" = this && test -z \"$KWANT_MAKE_VIDEO_LEAK_TEST\""), &env, d.path(), Instant::now() + Duration::from_secs(10), 1 << 20, None).await;
    assert_eq!(r, Ok(()));
}

#[cfg(unix)]
#[tokio::test]
async fn a_run_past_its_deadline_is_stopped_with_everything_it_started() {
    let d = tempfile::tempdir().unwrap();
    let marker = d.path().join("child-still-ran");
    let s = format!("(sleep 3; touch {}) & sleep 30", marker.display());
    let started = Instant::now();
    let r = run(Path::new("/bin/sh"), &[OsString::from("-c"), OsString::from(s)], &[], d.path(), Instant::now() + Duration::from_secs(1), 1 << 20, None).await;
    assert_eq!(r, Err(RunError::Timeout));
    assert!(started.elapsed() < Duration::from_secs(5));
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(!marker.exists(), "the process group was killed, its background child too");
}

#[cfg(unix)]
#[tokio::test]
async fn a_run_cannot_write_a_file_past_its_cap() {
    let d = tempfile::tempdir().unwrap();
    let s = "head -c 3000000 /dev/zero > big";
    let r = run(Path::new("/bin/sh"), &[OsString::from("-c"), OsString::from(s)], &[], d.path(), Instant::now() + Duration::from_secs(10), 1 << 20, None).await;
    assert!(matches!(r, Err(RunError::Failed(_))), "{r:?}");
    assert!(std::fs::metadata(d.path().join("big")).map(|m| m.len()).unwrap_or(0) <= 1 << 20);
}

/// A Node on this machine, for the jail test (CI's runner may have none: then it is skipped).
#[cfg(unix)]
fn node() -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join("node")).find(|n| n.is_file()))
}

#[cfg(unix)]
#[tokio::test]
async fn the_jail_lets_node_reach_loopback_only() {
    let Some(node) = node() else {
        crate::test_skip::skip_or_fail("node (Node.js 22 or newer) on PATH", "install Node.js 22, as CI's rust job does with actions/setup-node");
        return;
    };
    // loaded the way a render loads it: NODE_OPTIONS, from a folder with a space in its path
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("Application Support");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("jail.cjs"), JAIL).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            use std::io::{Read, Write};
            let mut s = s;
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        }
    });
    let js = format!(
        "const r = [];\
         const t = (n, p) => p.then(() => r.push(n + ':out'), e => r.push(n + ':refused'));\
         Promise.all([\
           t('name', fetch('https://example.com/')),\
           t('ip', fetch('http://93.184.215.14/')),\
           t('v6', fetch('http://[2606:2800:21f:cb07:6820:80da:af6b:8b2c]/')),\
           t('dns', require('dns').promises.resolve4('example.com')),\
           t('loop', fetch('http://127.0.0.1:{port}/')),\
           t('prefix', new Promise((ok, no) => {{\
             const lookup = (h, o, cb) => o && o.all ? cb(null, [{{address: '127.0.0.1', family: 4}}]) : cb(null, '127.0.0.1', 4);\
             const s = require('net').connect({{host: '127.example.com', port: {port}, lookup}}, () => {{ s.destroy(); ok(); }});\
             s.on('error', no);\
           }})),\
         ]).then(() => console.log(r.join(' ')));"
    );
    let out = tokio::process::Command::new(node)
        .args(["-e", &js])
        .current_dir(d.path())
        .env_clear()
        .env("NODE_OPTIONS", node_options(&dir.join("jail.cjs")))
        .output()
        .await
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    for line in ["name:refused", "ip:refused", "v6:refused", "dns:refused", "loop:out", "prefix:refused"] {
        assert!(said.contains(line), "{line} in {said} / {}", String::from_utf8_lossy(&out.stderr));
    }
}
