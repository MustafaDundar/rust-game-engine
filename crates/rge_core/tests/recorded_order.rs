//! Plays random scenes whose scripts edit the tree from inside their callbacks,
//! and compares everything that happens (callbacks, signals, drawing, focus,
//! where nodes are, the current camera and listener) with a recording.
//!
//! The recording was made with the engine as it was before it kept global
//! transforms (commit 7a4c304), which still matched one from before the tree
//! order was kept: it holds the engine to the order and the places it had then.
//! Each number in it is the hash of one frame's log. After an intended change
//! of behaviour:
//!
//! ```text
//! RGE_UPDATE_RECORDING=1 cargo test -p rge_core --test recorded_order
//! ```
//!
//! `RGE_ORDER_LOG=some/file` writes the logs themselves, to compare two versions.
//! With `RGE_ORDER_SCENES=64` too, it writes those of so many scenes with nodes
//! of all kinds and all there is to know about them, and compares nothing: how
//! those round sines depends on the machine.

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
    let full = std::env::var("RGE_ORDER_SCENES").ok();
    let full: Option<u64> = full.map(|n| n.parse().unwrap());
    let purpose = || Purpose {
        every_kind: full.is_some(),
        all_details: full.is_some(),
    };
    let play = |seed| play(SceneTree::new(), seed, purpose());
    let logs: Vec<Vec<String>> = (0..full.unwrap_or(SEEDS)).map(play).collect();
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
    if full.is_some() {
        return;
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
