//! Holds ⌥⌘K through tauri-plugin-global-shortcut, as the Mac app does, and prints what arrives:
//! P pressed, R released, H held past the threshold, T let go before it.
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const HOLD: Duration = Duration::from_millis(275);

extern "C" {
    fn clock_gettime_nsec_np(clock: i32) -> u64;
}
fn now() -> u64 {
    // CLOCK_UPTIME_RAW, the harness's clock
    unsafe { clock_gettime_nsec_np(8) }
}

#[derive(Default)]
struct Key {
    generation: u64,
    down: bool,
    held: bool,
}

fn main() {
    let key = Arc::new(Mutex::new(Key::default()));
    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(move |app| {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let key = key.clone();
            app.global_shortcut()
                .on_shortcut("Alt+Super+K", move |_app, _shortcut, event| {
                    let at = now();
                    let mut k = key.lock().unwrap();
                    match event.state {
                        ShortcutState::Pressed => {
                            println!("P {at}");
                            if k.down {
                                return;
                            }
                            k.generation += 1;
                            k.down = true;
                            k.held = false;
                            let (mine, shared) = (k.generation, key.clone());
                            std::thread::spawn(move || {
                                std::thread::sleep(HOLD);
                                let mut k = shared.lock().unwrap();
                                if k.down && k.generation == mine {
                                    k.held = true;
                                    println!("H {}", now());
                                }
                            });
                        }
                        ShortcutState::Released => {
                            println!("R {at}");
                            if k.down && !k.held {
                                println!("T {at}");
                            }
                            k.down = false;
                        }
                    }
                })?;
            println!("ready");
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("tauri")
        .run(|_app, event| {
            if let tauri::RunEvent::ExitRequested { api, code: None, .. } = event {
                api.prevent_exit();
            }
        });
}
