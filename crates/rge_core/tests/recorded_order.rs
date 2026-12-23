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
//! `RGE_ORDER_LOG=some/file` writes the logs themselves, to compare two versions
//! (to `some/file.order` and `some/file.bodies`).
//! With `RGE_ORDER_SCENES=64` (or `64..128`) too, it writes those of so many
//! scenes with nodes of all kinds and all there is to know about them, and
//! compares nothing: how those round sines depends on the machine.

mod random_scenes;

use std::fmt::Write;

use rge_core::SceneTree;

use random_scenes::{Purpose, bodies, play};

const SEEDS: u64 = 40;

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

type Play = fn(SceneTree, u64, Purpose) -> Vec<String>;

/// Compares `play` with `tests/recorded/{name}.txt`, or records it.
fn check(name: &str, play: Play) {
    let file = format!("{}/tests/recorded/{name}.txt", env!("CARGO_MANIFEST_DIR"));
    let full = std::env::var("RGE_ORDER_SCENES").ok();
    let full = full.map(|n| match n.split_once("..") {
        Some((from, to)) => from.parse().unwrap()..to.parse().unwrap(),
        None => 0..n.parse().unwrap(),
    });
    let purpose = || Purpose {
        every_kind: full.is_some(),
        all_details: full.is_some(),
    };
    let play = |seed| play(SceneTree::new(), seed, purpose());
    let seeds = full.clone().unwrap_or(0..SEEDS);
    let logs: Vec<Vec<String>> = seeds.clone().map(play).collect();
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
        for (seed, frames) in seeds.zip(&logs) {
            for (i, f) in frames.iter().enumerate() {
                write!(out, "== scene {seed}, frame {i}\n{f}").unwrap();
            }
        }
        std::fs::write(format!("{path}.{name}"), out).unwrap();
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
            logs[seed][frame.min(logs[seed].len() - 1)]
        );
    }
}

#[test]
fn everything_happens_in_the_recorded_order() {
    check("order", play);
}

/// Recorded with the engine as it was when it compared every pair of shapes
/// (commit 9037623).
#[test]
fn bodies_meet_as_recorded() {
    check("bodies", bodies::play);
}
