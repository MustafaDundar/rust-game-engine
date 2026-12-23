//! Running a scene in another process, so that nothing in it can stop or crash
//! the editor.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

/// So many lines of output are kept.
pub const MAX_LINES: usize = 2000;
/// Longer lines are cut.
const MAX_LINE: usize = 4000;
/// How long a program gets to end by itself.
const PATIENCE: Duration = Duration::from_secs(2);

/// The program that runs the scene, and what it wrote.
#[derive(Default)]
pub struct Runner {
    child: Option<Running>,
    lines: VecDeque<String>,
    /// How many lines there were in all.
    count: usize,
}

struct Running {
    process: Child,
    output: Receiver<String>,
    /// When it is ended the hard way.
    kill_at: Option<Instant>,
}

/// What to start.
#[derive(Clone, Debug, PartialEq)]
pub struct Start<'a> {
    pub program: String,
    pub args: Vec<String>,
    pub folder: &'a Path,
    /// The scene, for `RGE_SCENE`.
    pub scene: &'a Path,
}

/// Divides a command into words at spaces. Quotes keep spaces in a word. There
/// is no shell: nothing else has a meaning.
pub fn words(command: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in command.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.get_or_insert_default().push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    if let Some(quote) = quote {
        return Err(format!("a {quote} is not closed"));
    }
    words.extend(word);
    Ok(words)
}

impl<'a> Start<'a> {
    /// A command from the project's settings, run in the project's folder.
    /// `{scene}` in it stands for the path of the scene.
    pub fn command(command: &str, folder: &'a Path, scene: &'a Path) -> Result<Self, String> {
        let path = scene.to_string_lossy();
        let words = words(command)?;
        let mut words = words.into_iter().map(|w| w.replace("{scene}", &path));
        Ok(Self {
            program: words.next().ok_or("the command is empty")?,
            args: words.collect(),
            folder,
            scene,
        })
    }

    /// The command as text, for the output.
    fn text(&self) -> String {
        let all = std::iter::once(&self.program).chain(&self.args);
        let quoted = |w: &String| match w.is_empty() || w.contains(char::is_whitespace) {
            true => format!("\"{w}\""),
            false => w.clone(),
        };
        all.map(quoted).collect::<Vec<_>>().join(" ")
    }
}

impl Runner {
    pub fn is_running(&self) -> bool {
        self.child.is_some()
    }

    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().map(String::as_str)
    }

    /// Goes up with every line, also when old ones are dropped.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Adds a line of the editor's own.
    pub fn say(&mut self, line: impl Into<String>) {
        self.count += 1;
        self.lines.push_back(line.into());
        if self.lines.len() > MAX_LINES {
            self.lines.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.count += 1;
    }

    /// Starts a program after the last one was ended.
    pub fn start(&mut self, start: &Start) -> Result<(), String> {
        self.end();
        self.lines.clear();
        self.say(format!("> {}", start.text()));
        let mut command = Command::new(&start.program);
        command
            .args(&start.args)
            .current_dir(start.folder)
            .env("RGE_SCENE", start.scene)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // What it starts itself is ended together with it.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut process = command.spawn().map_err(|e| {
            let text = format!("{} cannot be started: {e}", start.program);
            self.say(&*text);
            text
        })?;
        // A program that writes faster than the lines are taken has to wait.
        let (sender, output) = sync_channel(4 * MAX_LINES);
        if let Some(out) = process.stdout.take() {
            read(out, sender.clone());
        }
        if let Some(err) = process.stderr.take() {
            read(err, sender);
        }
        self.child = Some(Running {
            process,
            output,
            kill_at: None,
        });
        Ok(())
    }

    /// Takes new output and looks whether the program ended. Call it in every
    /// frame. Returns how it ended, once.
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        let running = self.child.as_mut()?;
        // Not all at once: a program can write faster than this reads.
        let lines: Vec<String> = running.output.try_iter().take(MAX_LINES).collect();
        let status = running.process.try_wait();
        let stopped = running.kill_at.is_some();
        if running.kill_at.is_some_and(|at| Instant::now() >= at) {
            signal(running.process.id(), true);
            // Where that did not work.
            running.process.kill().ok();
            running.kill_at = Some(Instant::now() + PATIENCE);
        }
        let ended = match status {
            Ok(None) => None,
            Ok(Some(status)) if status.success() => Some(Ok("ended".to_owned())),
            Ok(Some(_)) if stopped => Some(Ok("stopped".to_owned())),
            Ok(Some(status)) => Some(Err(status.to_string())),
            Err(e) => Some(Err(e.to_string())),
        };
        let left = match &ended {
            // What it wrote last may still be on the way. What it started may
            // go on writing, though.
            Some(_) => {
                let output = &running.output;
                let until = Instant::now() + Duration::from_millis(100);
                let next = || output.recv_timeout(until - Instant::now().min(until));
                std::iter::from_fn(|| next().ok()).take(MAX_LINES).collect()
            }
            None => Vec::new(),
        };
        for line in lines.into_iter().chain(left) {
            self.say(line);
        }
        let ended = ended?;
        if let Some(running) = self.child.take() {
            // Its own children do not outlive it.
            signal(running.process.id(), true);
        }
        Some(match ended {
            Ok(how) => {
                self.say(format!("> {how}"));
                Ok(())
            }
            Err(how) => {
                self.say(format!("> failed: {how}"));
                Err(how)
            }
        })
    }

    /// Asks the program to end. It is killed if it does not.
    pub fn stop(&mut self) {
        if let Some(running) = self.child.as_mut().filter(|r| r.kill_at.is_none()) {
            signal(running.process.id(), false);
            running.kill_at = Some(Instant::now() + PATIENCE);
        }
    }

    /// Ends the program now, with everything it started.
    pub fn end(&mut self) {
        if let Some(mut running) = self.child.take() {
            signal(running.process.id(), true);
            running.process.kill().ok();
            running.process.wait().ok();
        }
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.end();
    }
}

/// Reads lines on a thread of their own.
fn read(from: impl Read + Send + 'static, to: SyncSender<String>) {
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        loop {
            line.clear();
            // Limited: a program may never end its line.
            let limit = (&mut from)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut line);
            if !limit.is_ok_and(|n| n > 0) {
                return;
            }
            let text = String::from_utf8_lossy(&line);
            if to.send(plain(text.trim_end())).is_err() {
                return;
            }
        }
    });
}

/// Without the codes that color text in a terminal.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' if chars.clone().next() == Some('[') => {
                chars.next();
                chars.find(|c| c.is_ascii_alphabetic());
            }
            '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Ends a program and what it started, politely or not.
#[cfg(unix)]
fn signal(process: u32, hard: bool) {
    let how = if hard { "-KILL" } else { "-TERM" };
    let group = format!("-{process}");
    let mut kill = Command::new("kill");
    kill.args([how, "--", &group]);
    kill.stdout(Stdio::null()).stderr(Stdio::null());
    kill.status().ok();
}

/// Ends a program and what it started.
#[cfg(not(unix))]
fn signal(process: u32, _hard: bool) {
    let mut kill = Command::new("taskkill");
    kill.args(["/T", "/F", "/PID", &process.to_string()]);
    kill.stdout(Stdio::null()).stderr(Stdio::null());
    kill.status().ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_divided_without_a_shell() {
        let ok = |text| words(text).expect("words");
        assert_eq!(ok("cargo run  -p game"), ["cargo", "run", "-p", "game"]);
        assert_eq!(
            ok("a \"b c\" 'd \"e' f\"g h\""),
            ["a", "b c", "d \"e", "fg h"]
        );
        assert_eq!(ok("a '' $X; > b"), ["a", "", "$X;", ">", "b"]);
        assert_eq!(ok("  "), [""; 0]);
        assert!(words("a \"b").is_err());

        let (folder, scene) = (Path::new("/game"), Path::new("/my scenes/a.ron"));
        let start = Start::command("run --scene={scene} x", folder, scene).expect("good");
        assert_eq!(start.args, ["--scene=/my scenes/a.ron", "x"]);
        assert_eq!(start.text(), "run \"--scene=/my scenes/a.ron\" x");
        assert!(Start::command(" ", folder, scene).is_err());
    }

    #[test]
    fn output_has_no_codes() {
        assert_eq!(
            plain("\x1b[1;32m   Compiling\x1b[0m a\tb\r"),
            "   Compiling a\tb"
        );
    }

    #[test]
    fn only_the_last_lines_are_kept() {
        let mut runner = Runner::default();
        for i in 0..MAX_LINES + 5 {
            runner.say(i.to_string());
        }
        assert_eq!(runner.lines().count(), MAX_LINES);
        assert_eq!(runner.lines().next(), Some("5"));
    }
}
