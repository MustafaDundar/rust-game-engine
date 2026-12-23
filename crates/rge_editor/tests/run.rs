//! Runs programs as the editor does. This test itself is the program: the
//! "scene" tells it what to do.

use std::path::Path;
use std::time::{Duration, Instant};

use rge_editor::run::{MAX_LINES, Runner, Start};

/// Not a test: what the others start.
#[test]
#[ignore = "started by the other tests"]
fn helper() {
    let Ok(todo) = std::env::var("RGE_SCENE") else {
        return;
    };
    match &*todo {
        "speak" => {
            println!("\x1b[32mhello\x1b[0m");
            eprintln!("careful");
        }
        "fail" => {
            println!("last words");
            std::process::exit(3);
        }
        "flood" => loop {
            println!("{}", "x".repeat(50));
        },
        // Something that goes on for longer than this test, with a child that
        // does as well.
        "wait" => {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["helper", "--exact", "--ignored", "--nocapture"])
                .env("RGE_SCENE", "wait alone")
                .spawn()
                .unwrap();
            println!("child {}", child.id());
            child.wait().ok();
        }
        "wait alone" => std::thread::sleep(Duration::from_secs(120)),
        _ => {}
    }
}

fn start(runner: &mut Runner, todo: &str) {
    let program = std::env::current_exe().unwrap();
    let start = Start {
        program: program.to_string_lossy().into_owned(),
        args: ["helper", "--exact", "--ignored", "--nocapture"]
            .map(str::to_owned)
            .to_vec(),
        folder: Path::new("."),
        scene: Path::new(todo),
    };
    runner.start(&start).unwrap();
}

/// Waits like the editor: frame by frame.
fn until<T>(runner: &mut Runner, mut done: impl FnMut(&mut Runner) -> Option<T>) -> T {
    let from = Instant::now();
    loop {
        if let Some(result) = done(runner) {
            return result;
        }
        let lines: Vec<&str> = runner.lines().collect();
        assert!(from.elapsed().as_secs() < 30, "{lines:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn shows_what_a_program_writes_and_how_it_ends() {
    let mut runner = Runner::default();
    start(&mut runner, "speak");
    assert!(runner.is_running());
    assert_eq!(until(&mut runner, Runner::poll), Ok(()));
    assert!(!runner.is_running());
    let lines: Vec<&str> = runner.lines().collect();
    assert!(lines.iter().any(|l| l.contains("hello")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains('\x1b')));
    assert!(lines.contains(&"careful"), "{lines:?}");
    assert_eq!(lines.last(), Some(&"> ended"));

    start(&mut runner, "fail");
    let how = until(&mut runner, Runner::poll).unwrap_err();
    assert!(how.contains('3'), "{how}");
    let lines: Vec<&str> = runner.lines().collect();
    assert!(lines.iter().any(|l| l.contains("last words")), "{lines:?}");
    assert!(!lines.contains(&"careful"), "from the run before");
}

#[test]
fn a_program_that_is_not_there_is_an_error() {
    let mut runner = Runner::default();
    let start = Start {
        program: "no such program".to_owned(),
        args: Vec::new(),
        folder: Path::new("."),
        scene: Path::new("a.ron"),
    };
    assert!(
        runner
            .start(&start)
            .unwrap_err()
            .contains("no such program")
    );
    assert!(!runner.is_running());
    assert_eq!(runner.poll(), None);
}

#[test]
fn a_flood_of_lines_does_not_fill_the_memory() {
    let mut runner = Runner::default();
    start(&mut runner, "flood");
    until(&mut runner, |r| {
        let from = Instant::now();
        assert_eq!(r.poll(), None);
        assert!(from.elapsed().as_secs() < 2, "the editor waited");
        (r.count() > 3 * MAX_LINES).then_some(())
    });
    assert_eq!(runner.lines().count(), MAX_LINES);
    runner.stop();
    assert_eq!(until(&mut runner, Runner::poll), Ok(()));
}

#[test]
fn stop_ends_a_program_and_its_children() {
    let mut runner = Runner::default();
    start(&mut runner, "wait");
    let child = until(&mut runner, |r| {
        assert_eq!(r.poll(), None);
        r.lines()
            .find_map(|l| l.split("child ").nth(1)?.parse::<u32>().ok())
    });
    assert!(runs(child));
    runner.stop();
    assert!(runner.is_running(), "it gets time to end");
    assert_eq!(until(&mut runner, Runner::poll), Ok(()));
    until(&mut runner, |_| (!runs(child)).then_some(()));

    // Also when the editor goes away.
    start(&mut runner, "wait");
    let child = until(&mut runner, |r| {
        assert_eq!(r.poll(), None);
        r.lines()
            .find_map(|l| l.split("child ").nth(1)?.parse::<u32>().ok())
    });
    drop(runner);
    until(&mut Runner::default(), |_| (!runs(child)).then_some(()));
}

/// Whether a process is there and has not ended.
fn runs(process: u32) -> bool {
    let process = process.to_string();
    let output = |program: &str, args: &[&str]| {
        let output = std::process::Command::new(program).args(args).output();
        String::from_utf8_lossy(&output.unwrap().stdout).into_owned()
    };
    if cfg!(windows) {
        let filter = format!("PID eq {process}");
        output("tasklist", &["/FI", &filter]).contains(&process)
    } else {
        // Without a parent that asks for it, an ended one stays as a zombie.
        let state = output("ps", &["-o", "stat=", "-p", &process]);
        !state.trim().is_empty() && !state.contains('Z')
    }
}
