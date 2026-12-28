use clap::{Parser, Subcommand};
use displaycontrol_core::{
    default_data_dir, default_profiles, match_display, EventCategory, EventEntry, EventLog,
};
use displaycontrol_display::default_backend;

#[derive(Parser)]
#[command(
    name = "displayctl",
    version,
    about = "Safe macOS display switching and fallback CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// List online and app-disabled displays
    List {
        #[arg(long)]
        json: bool,
    },
    /// Safely turn off a display (builtin, external, CGID, UUID, or name)
    Off {
        target: String,
        #[arg(long)]
        yes: bool,
    },
    /// Turn on a display or restore all displays
    On {
        /// Display selector or "all"
        target: String,
    },
    /// Toggle a display safely
    Toggle { target: String },
    /// Promote an active display to Primary (main)
    Primary { target: String },
    /// Show current active display count, pixel load, and GPU info
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Manage display profiles
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },
}

#[derive(Subcommand)]
enum ProfileAction {
    /// List built-in switching profiles
    List,
}

fn main() {
    let cli = Cli::parse();
    let backend = default_backend();
    let log = EventLog::new(default_data_dir().join("events.jsonl"), 200);

    let result = match cli.command {
        Commands::List { json } => backend.topology().map(|topo| {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&topo).unwrap_or_default()
                );
            } else {
                for d in &topo.displays {
                    let state = if !d.is_active {
                        "OFF"
                    } else if d.is_primary {
                        "PRIMARY"
                    } else {
                        "ACTIVE"
                    };
                    println!(
                        "#{:<2} {:<26} {:<8} {}x{} @ {}Hz  uuid={}",
                        d.cg_id,
                        d.name,
                        state,
                        d.native_width,
                        d.native_height,
                        d.refresh_hz,
                        d.persistent_uuid
                    );
                }
            }
        }),
        Commands::Off { target, yes: _ } => backend.topology().and_then(|topo| {
            let disp = match_display(&topo, &target)?;
            backend.set_display_enabled(disp.cg_id, false)?;
            let _ = log.append(&EventEntry::now(
                EventCategory::Switch,
                "displayctl",
                format!("Turned OFF {}", disp.name),
                "OFF",
            ));
            println!("Turned OFF {} (#{})", disp.name, disp.cg_id);
            Ok(())
        }),
        Commands::On { target } => {
            if target.eq_ignore_ascii_case("all") {
                backend.restore_all().map(|_| {
                    let _ = log.append(&EventEntry::now(
                        EventCategory::Safety,
                        "displayctl",
                        "Restored all connected displays",
                        "RESTORED",
                    ));
                    println!("Restored all connected displays.");
                })
            } else {
                backend.topology().and_then(|topo| {
                    let disp = match_display(&topo, &target)?;
                    backend.set_display_enabled(disp.cg_id, true)?;
                    let _ = log.append(&EventEntry::now(
                        EventCategory::Switch,
                        "displayctl",
                        format!("Turned ON {}", disp.name),
                        "ACTIVE",
                    ));
                    println!("Turned ON {} (#{})", disp.name, disp.cg_id);
                    Ok(())
                })
            }
        }
        Commands::Toggle { target } => backend.topology().and_then(|topo| {
            let disp = match_display(&topo, &target)?;
            let next = !disp.is_active;
            backend.set_display_enabled(disp.cg_id, next)?;
            println!(
                "Toggled {} (#{}) -> {}",
                disp.name,
                disp.cg_id,
                if next { "ON" } else { "OFF" }
            );
            Ok(())
        }),
        Commands::Primary { target } => backend.topology().and_then(|topo| {
            let disp = match_display(&topo, &target)?;
            backend.set_primary(disp.cg_id)?;
            println!("Set {} (#{}) as primary display.", disp.name, disp.cg_id);
            Ok(())
        }),
        Commands::Status { json } => backend.topology().map(|topo| {
            let active = topo.active_count();
            let pixels_m = topo.active_pixel_count() as f64 / 1_000_000.0;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "active_displays": active,
                        "active_pixels": topo.active_pixel_count(),
                        "gpu_renderer": topo.gpu_renderer,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!(
                    "Active Displays: {} | Pixel Load: {:.2}M px | GPU: {}",
                    active, pixels_m, topo.gpu_renderer
                );
            }
        }),
        Commands::Profile {
            action: ProfileAction::List,
        } => {
            for p in default_profiles() {
                println!("{:<18} {:<22} {}", p.id, p.name, p.description);
            }
            Ok(())
        }
    };

    if let Err(err) = result {
        eprintln!("displayctl error: {err}");
        std::process::exit(1);
    }
}
