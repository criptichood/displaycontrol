#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--snapshot-json") {
        if let Some(pos) = args.iter().position(|arg| arg == "--anchor-id") {
            if let Some(id) = args.get(pos + 1).and_then(|v| v.parse::<u32>().ok()) {
                displaycontrol_display::hint_anchor_display_id(id);
            }
        }
        match displaycontrol_display::snapshot_payload() {
            Ok(snapshot) => {
                println!("{}", serde_json::to_string(&snapshot).unwrap_or_default());
            }
            Err(err) => {
                eprintln!("snapshot error: {err}");
                std::process::exit(1);
            }
        }
        return;
    }
    displaycontrol_app_lib::run();
}
