//! Plays random scenes whose scripts edit the tree from inside their callbacks,
//! and compares everything that happens (callbacks, signals, drawing, focus,
//! the current camera and listener) with a recording.
//!
//! The recording was made before the tree order was cached (commit 57ce86c),
//! with nodes moved away from a queued parent staying alive, as they do since:
//! it holds the engine to the order it had then. Each number in it is the
//! hash of one frame's log. After an intended change of behaviour:
//!
//! ```text
//! RGE_UPDATE_RECORDING=1 cargo test -p rge_core --test recorded_order
//! ```
//!
//! `RGE_ORDER_LOG=some/file` writes the logs themselves, to compare two versions.

mod random_scenes;

use std::fmt::Write;

use rge_core::SceneTree;

use random_scenes::{FRAMES, Purpose, play};

const SEEDS: u64 = 40;

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

#[test]
fn everything_happens_in_the_recorded_order() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/recorded/order.txt");
    let purpose = || Purpose {
        every_kind: false,
        all_details: false,
    };
    let play = |seed| play(SceneTree::new(), seed, purpose());
    let logs: Vec<Vec<String>> = (0..SEEDS).map(play).collect();
    let lines: Vec<String> = logs
        .iter()
        .map(|frames| {
            let hashes: Vec<String> = frames
                .iter()
                .map(|f| format!("{:08x}", hash(f) as u32))
                .collect();
            hashes.join(" ")
        })
        .collect();
    if let Ok(path) = std::env::var("RGE_ORDER_LOG") {
        let mut out = String::new();
        for (seed, frames) in logs.iter().enumerate() {
            for (i, f) in frames.iter().enumerate() {
                write!(out, "== scene {seed}, frame {i}\n{f}").unwrap();
            }
        }
        std::fs::write(path, out).unwrap();
    }
    if std::env::var_os("RGE_UPDATE_RECORDING").is_some() {
        std::fs::write(file, lines.join("\n") + "\n").unwrap();
        return;
    }
    let recorded = std::fs::read_to_string(file).unwrap();
    let recorded: Vec<&str> = recorded.lines().collect();
    assert_eq!(recorded.len(), lines.len(), "number of scenes");
    for (seed, (old, new)) in recorded.iter().zip(&lines).enumerate() {
        let same = old.split(' ').zip(new.split(' '));
        let frame = same.take_while(|(a, b)| a == b).count();
        assert!(
            *old == new,
            "scene {seed} differs from frame {frame} on:\n{}",
            logs[seed][frame.min(FRAMES - 1)]
        );
    }
}
