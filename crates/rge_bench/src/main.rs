//! Measures RGE and prints a Markdown table:
//!
//! ```text
//! cargo run --release -p rge_bench -- --quick
//! ```
//!
//! See docs/benchmarks.md.

use std::time::Duration;

use rge_bench::{Bench, Options, scenes, table};
use rge_render::Renderer;

const HELP: &str = "\
Usage: cargo run --release -p rge_bench -- [options]

  --quick            fewer frames: about a minute instead of several
  --budget SECONDS   the most time for one scenario (quick: 3, else 20)
  --only TEXT        only scenarios with TEXT in their name or in a row's
";

fn main() {
    let options = match parse(std::env::args().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            print!("{HELP}");
            return;
        }
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    let (width, height) = (scenes::WINDOW.x as u32, scenes::WINDOW.y as u32);
    let mut renderer = match pollster::block_on(Renderer::new_headless(width, height, false)) {
        Ok(renderer) => Some(renderer),
        Err(e) => {
            eprintln!("nothing will be rendered: {e}");
            None
        }
    };

    println!(
        "RGE {}, {} build, {} run, at most {} s per scenario",
        env!("CARGO_PKG_VERSION"),
        if cfg!(debug_assertions) {
            "DEBUG (do not compare these numbers)"
        } else {
            "release"
        },
        if options.quick { "quick" } else { "full" },
        options.budget.as_secs_f32(),
    );
    println!("CPU: {}", cpu());
    let adapter = renderer.as_ref().map(Renderer::adapter_name);
    println!("Graphics: {}", adapter.as_deref().unwrap_or("none"));
    println!();

    let mut bench = Bench::new(options);
    bench.scene("Idle nodes", "50,000", 300, || scenes::idle_nodes(50_000));
    bench.scene("Moving nodes", "10,000", 300, || {
        scenes::moving_nodes(10_000)
    });
    bench.add_and_remove(16_000, true);
    bench.add_and_remove(50_000, true);
    bench.add_and_remove(16_000, false);
    bench.scene("Rigid bodies", "2,000", 300, || scenes::rigid_bodies(2_000));
    bench.scene("Moving characters", "1,000", 300, || {
        scenes::characters(1_000)
    });
    bench.scene("Ray casts", "10,000 among 1,000 bodies", 300, || {
        scenes::ray_casts(10_000, 1_000)
    });
    bench.drawn_scene("Sprites", "20,000", 300, renderer.as_mut(), || {
        scenes::sprites(20_000)
    });
    bench.drawn_scene("Tile map", "1,000 x 1,000", 300, renderer.as_mut(), || {
        scenes::tile_map(1_000)
    });
    bench.scene(
        "Characters on a tile map",
        "100 on 1,000 x 1,000",
        300,
        || scenes::tile_map_characters(1_000, 100),
    );
    bench.scene("3D rigid bodies", "1,000", 300, || {
        scenes::rigid_bodies_3d(1_000)
    });
    bench.scene("3D characters", "200 among 2,000 boxes", 300, || {
        scenes::characters_3d(200)
    });
    bench.scene("Idle 3D nodes", "50,000", 300, || {
        scenes::idle_nodes_3d(50_000)
    });
    bench.scene("Moving 3D nodes", "10,000", 300, || {
        scenes::moving_nodes_3d(10_000)
    });
    bench.scene("3D nodes under one moving parent", "10,000", 300, || {
        scenes::moving_parent_3d(10_000)
    });
    bench.drawn_scene("3D meshes", "10,000", 300, renderer.as_mut(), || {
        scenes::meshes_3d(10_000)
    });
    bench.drawn_scene(
        "Normal mapped 3D meshes",
        "10,000",
        300,
        renderer.as_mut(),
        || scenes::normal_maps_3d(10_000),
    );
    bench.drawn_scene("3D material maps", "10,000", 300, renderer.as_mut(), || {
        scenes::material_maps_3d(10_000)
    });
    bench.drawn_scene(
        "3D meshes, camera turns",
        "10,000",
        300,
        renderer.as_mut(),
        || scenes::meshes_3d_around(10_000),
    );
    bench.drawn_scene("Moving 3D meshes", "10,000", 300, renderer.as_mut(), || {
        scenes::moving_meshes_3d(10_000)
    });
    for (name, lamps) in [
        ("3D meshes, sun shadows", false),
        ("3D meshes, lamp shadows", true),
    ] {
        bench.drawn_scene(name, "1,000", 300, renderer.as_mut(), || {
            scenes::shadows_3d(1_000, lamps)
        });
    }
    if bench.rows.is_empty() {
        let only = bench.options.only.unwrap_or_default();
        let names = bench.left_out.join("\n  ");
        eprintln!("no scenario has \"{only}\" in its name; there are:\n  {names}");
        std::process::exit(2);
    }
    print!("{}", table(&bench.rows));
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Options>, String> {
    let (mut quick, mut budget, mut only) = (false, None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--quick" => quick = true,
            "--budget" => {
                let seconds = args.next().and_then(|s| s.parse().ok());
                let time = seconds.and_then(|s| Duration::try_from_secs_f32(s).ok());
                budget = Some(time.ok_or("--budget needs a number of seconds")?);
            }
            "--only" => only = Some(args.next().ok_or("--only needs a text")?),
            "--help" | "-h" => return Ok(None),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let default = Duration::from_secs(if quick { 3 } else { 20 });
    Ok(Some(Options {
        quick,
        budget: budget.unwrap_or(default),
        only,
    }))
}

/// The processor's name (where the system tells) and its number of threads.
fn cpu() -> String {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let name = info
        .lines()
        .find_map(|l| l.strip_prefix("model name")?.split_once(": "))
        .map_or(std::env::consts::ARCH, |(_, name)| name);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    format!("{name}, {threads} threads, {}", std::env::consts::OS)
}
