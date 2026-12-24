//! Runs scenes frame by frame, with a limit on the time each may take.

use std::time::{Duration, Instant};

use rge_core::{Counters, SceneTree};

/// The fixed step and frame time.
pub const DT: f32 = 1.0 / 60.0;

/// Frames that run before measuring starts.
const WARM_UP: usize = 10;

#[derive(Clone, Debug)]
pub struct Options {
    /// Measure fewer frames.
    pub quick: bool,
    /// The most time to spend on the frames of one scenario.
    pub budget: Duration,
    /// Only scenarios whose name, or a row of theirs, contains this text.
    pub only: Option<String>,
}

/// Frame times of one scenario.
#[derive(Clone, Debug, Default)]
pub struct Samples(Vec<Duration>);

impl Samples {
    pub fn push(&mut self, time: Duration) {
        self.0.push(time);
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The smallest sample that at least `percent` % of all samples do not
    /// exceed (nearest rank): with fewer than 100 samples, p99 is the slowest.
    pub fn percentile(&self, percent: f64) -> Option<Duration> {
        let mut sorted = self.0.clone();
        sorted.sort();
        let rank = (percent / 100.0 * sorted.len() as f64).ceil() as usize;
        sorted.get(rank.max(1) - 1).copied()
    }
}

/// One line of the table.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub scenario: String,
    pub size: String,
    pub samples: Samples,
    /// How many frames were asked for.
    pub planned: usize,
    /// Work per frame; `None` where the engine counts nothing.
    pub nodes: Option<u64>,
    pub transforms: Option<u64>,
    pub pairs: Option<u64>,
    pub draw_items: Option<u64>,
    pub draw_calls: Option<u64>,
    /// What went differently than planned.
    pub note: String,
}

impl Row {
    fn count(&mut self, total: Counters, frames: usize) {
        let per_frame = |n: u64| Some((n as f64 / frames.max(1) as f64).round() as u64);
        self.nodes = per_frame(total.nodes_visited);
        self.transforms = per_frame(total.transforms_updated);
        self.pairs = per_frame(total.pairs_tested);
        self.draw_items = per_frame(total.draw_items);
    }
}

/// The rows as a Markdown table.
pub fn table(rows: &[Row]) -> String {
    let mut out = String::from(
        "| Scenario | Size | Frames | Median ms | p99 ms | Nodes visited | Transforms updated | Pairs tested | Draw items | Draw calls | Notes |\n\
         |---|---|--:|--:|--:|--:|--:|--:|--:|--:|---|\n",
    );
    for r in rows {
        let time = |percent| match r.samples.percentile(percent) {
            Some(t) => format!("{:.3}", ms(t)),
            None => "–".to_owned(),
        };
        let frames = if r.samples.len() < r.planned {
            format!("{} of {}", r.samples.len(), r.planned)
        } else {
            r.samples.len().to_string()
        };
        let count = |n: Option<u64>| n.map_or("–".to_owned(), thousands);
        out += &format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            r.scenario,
            r.size,
            frames,
            time(50.0),
            time(99.0),
            count(r.nodes),
            count(r.transforms),
            count(r.pairs),
            count(r.draw_items),
            count(r.draw_calls),
            r.note,
        );
    }
    out
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// `1234567` as `1,234,567`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// One frame of the game loop, without drawing.
pub fn step(tree: &mut SceneTree) {
    tree.physics_step(DT);
    tree.process_step(DT);
}

fn timed<T>(f: impl FnOnce() -> T) -> (Duration, T) {
    let start = Instant::now();
    let result = f();
    (start.elapsed(), result)
}

/// Collects the rows.
pub struct Bench {
    pub options: Options,
    pub rows: Vec<Row>,
    /// The scenarios that `Options::only` left out.
    pub left_out: Vec<String>,
}

impl Bench {
    pub fn new(options: Options) -> Self {
        Self {
            options,
            rows: Vec::new(),
            left_out: Vec::new(),
        }
    }

    /// Whether to run this scenario, whose rows are called `rows`; says so,
    /// since some take a while.
    fn starts(&mut self, scenario: &str, rows: &[&str], size: &str) -> bool {
        let only = self.options.only.as_deref().unwrap_or("").to_lowercase();
        let mut names = rows.iter().chain([&scenario]);
        let runs = names.any(|name| name.to_lowercase().contains(&only));
        if runs {
            eprintln!("{scenario} ({size}) ...");
        } else {
            self.left_out.push(format!("{scenario} ({size})"));
        }
        runs
    }

    fn frames(&self, full: usize) -> usize {
        if self.options.quick {
            (full / 5).max(1)
        } else {
            full
        }
    }

    /// Runs the warm-up frames, which count toward the time limit.
    fn warm_up(&self, start: Instant, mut frame: impl FnMut()) {
        for _ in 0..WARM_UP {
            // Leaves half the time for frames that count.
            if start.elapsed() * 2 >= self.options.budget {
                break;
            }
            frame();
        }
    }

    /// Measures whole frames: a physics step, a process step and the draw list.
    /// The note tells the draw list's part.
    pub fn scene(
        &mut self,
        scenario: &str,
        size: &str,
        frames: usize,
        build: impl FnOnce() -> SceneTree,
    ) {
        if !self.starts(scenario, &[], size) {
            return;
        }
        let mut tree = build();
        // Returns the time that the draw list took.
        let frame = |tree: &mut SceneTree| {
            step(tree);
            let (time, _) = timed(|| std::hint::black_box(tree.draw_list()));
            tree.input.end_frame();
            time
        };
        let start = Instant::now();
        self.warm_up(start, || {
            frame(&mut tree);
        });
        let mut row = Row {
            scenario: scenario.to_owned(),
            size: size.to_owned(),
            planned: self.frames(frames),
            ..Default::default()
        };
        let mut lists = Samples::default();
        let before = tree.counters();
        for _ in 0..row.planned {
            let (time, list) = timed(|| frame(&mut tree));
            row.samples.push(time);
            lists.push(list);
            if start.elapsed() >= self.options.budget {
                break;
            }
        }
        row.count(tree.counters().since(before), row.samples.len());
        if let Some(time) = lists.percentile(50.0) {
            row.note = format!("of which draw_list {:.3} ms", ms(time));
        }
        self.rows.push(row);
    }

    /// Measures the parts of a frame that draws, one row each. The last one,
    /// `render`, needs a graphics adapter.
    pub fn drawn_scene(
        &mut self,
        scenario: &str,
        size: &str,
        frames: usize,
        renderer: Option<&mut rge_render::Renderer>,
        build: impl FnOnce() -> SceneTree,
    ) {
        let names = ["step", "draw_list", "render"].map(|part| format!("{scenario}: {part}"));
        if !self.starts(scenario, &names.each_ref().map(String::as_str), size) {
            return;
        }
        let mut tree = build();
        let planned = self.frames(frames);
        let mut rows = names.map(|name| Row {
            scenario: name,
            size: size.to_owned(),
            planned,
            ..Default::default()
        });
        let mut totals = [Counters::default(); 2];
        let (mut draw_calls, mut meshes) = (0, 0);
        let mut renderer = renderer;
        let start = Instant::now();
        let mut frame = |tree: &mut SceneTree, measured: bool| {
            let before = tree.counters();
            let (step_time, ()) = timed(|| step(tree));
            let stepped = tree.counters();
            let (list_time, list) = timed(|| tree.draw_list());
            let listed = tree.counters();
            let render_time = renderer.as_deref_mut().map(|r| {
                let textures = tree.textures.take_pending();
                let time = timed(|| r.render(&list, textures)).0;
                // The GPU (here maybe the CPU's other cores) must not still be
                // busy when the next frame is measured.
                r.wait_for_gpu();
                draw_calls = u64::from(r.draw_calls());
                meshes = u64::from(r.meshes_drawn());
                time
            });
            tree.input.end_frame();
            if measured {
                rows[0].samples.push(step_time);
                rows[1].samples.push(list_time);
                rows[2].samples.0.extend(render_time);
                add(&mut totals[0], stepped.since(before));
                add(&mut totals[1], listed.since(stepped));
            }
        };
        self.warm_up(start, || frame(&mut tree, false));
        for _ in 0..planned {
            frame(&mut tree, true);
            if start.elapsed() >= self.options.budget {
                break;
            }
        }
        for (row, total) in rows.iter_mut().zip(totals) {
            row.count(total, row.samples.len());
        }
        if rows[2].samples.is_empty() {
            rows[2].note = "no graphics adapter".to_owned();
        } else {
            rows[2].draw_calls = Some(draw_calls);
            if meshes > 0 {
                rows[2].note = format!("{} meshes in the last frame", thousands(meshes));
            }
        }
        self.rows.extend(rows);
    }

    /// Measures frames in which `count` children are added to one node, and
    /// frames in which they are all freed.
    pub fn add_and_remove(&mut self, count: usize, own_names: bool) {
        let scenario = |what: &str| {
            let names = if own_names { "" } else { ", one name" };
            format!("{what} nodes{names}")
        };
        let size = thousands(count as u64);
        let names = [scenario("Add"), scenario("Remove")];
        let names = names.each_ref().map(String::as_str);
        if !self.starts(&scenario("Add and remove"), &names, &size) {
            return;
        }
        let row = |what: &str, planned| Row {
            scenario: scenario(what),
            size: size.clone(),
            planned,
            ..Default::default()
        };
        let planned = self.frames(20);
        let (mut adding, mut removing) = (row("Add", planned), row("Remove", planned));
        let mut totals = [Counters::default(); 2];
        let (mut tree, parent) = crate::scenes::crowd();
        step(&mut tree);
        let start = Instant::now();
        for _ in 0..planned {
            let before = tree.counters();
            let mut added = Vec::with_capacity(count);
            let (time, ()) = timed(|| {
                for i in 0..count {
                    // Reading the clock all the time would cost something too.
                    if i % 64 == 0 && start.elapsed() >= self.options.budget {
                        return;
                    }
                    let node = crate::scenes::crowd_member(i, own_names);
                    added.push(tree.add_child(parent, node));
                }
                step(&mut tree);
            });
            if added.len() < count {
                // A part of a frame is no sample.
                if adding.samples.is_empty() {
                    adding.note = format!(
                        "stopped after {:.1} s with {} of {size} nodes added",
                        time.as_secs_f64(),
                        thousands(added.len() as u64),
                    );
                    removing.note = "nothing to remove".to_owned();
                }
                break;
            }
            adding.samples.push(time);
            let between = tree.counters();
            add(&mut totals[0], between.since(before));
            let (time, ()) = timed(|| {
                for id in added {
                    tree.queue_free(id);
                }
                step(&mut tree);
            });
            removing.samples.push(time);
            add(&mut totals[1], tree.counters().since(between));
            if start.elapsed() >= self.options.budget {
                break;
            }
        }
        for (mut row, total) in [adding, removing].into_iter().zip(totals) {
            if !row.samples.is_empty() {
                row.count(total, row.samples.len());
                row.draw_items = None;
            }
            self.rows.push(row);
        }
    }
}

fn add(total: &mut Counters, more: Counters) {
    total.nodes_visited += more.nodes_visited;
    total.transforms_updated += more.transforms_updated;
    total.transforms_walked += more.transforms_walked;
    total.pairs_tested += more.pairs_tested;
    total.boxes_tested += more.boxes_tested;
    total.draw_items += more.draw_items;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(ms: impl IntoIterator<Item = u64>) -> Samples {
        Samples(ms.into_iter().map(Duration::from_millis).collect())
    }

    #[test]
    fn percentiles_are_measured_values() {
        let ms = Duration::from_millis;
        let s = samples((1..=200).rev());
        assert_eq!(s.percentile(50.0), Some(ms(100)));
        assert_eq!(s.percentile(99.0), Some(ms(198)));
        // Too few samples for a real p99: the slowest frame.
        let s = samples([3, 9, 1]);
        assert_eq!(s.percentile(50.0), Some(ms(3)));
        assert_eq!(s.percentile(99.0), Some(ms(9)));
        assert_eq!(samples([]).percentile(50.0), None);
    }

    #[test]
    fn the_table_tells_what_was_not_measured() {
        let row = Row {
            scenario: "Rigid bodies".to_owned(),
            size: "2,000".to_owned(),
            samples: samples([10, 20, 30]),
            planned: 300,
            pairs: Some(1_999_000),
            ..Default::default()
        };
        let text = table(&[row]);
        let last = text.lines().last().unwrap();
        assert_eq!(
            last,
            "| Rigid bodies | 2,000 | 3 of 300 | 20.000 | 30.000 | – | – | 1,999,000 | – | – |  |"
        );
    }

    /// The names of the rows that a small run with `--only` prints.
    fn rows_with(only: &str) -> Vec<String> {
        let mut bench = Bench::new(Options {
            quick: true,
            budget: Duration::from_secs(60),
            only: Some(only.to_owned()),
        });
        let nodes = || crate::scenes::idle_nodes(10);
        bench.scene("Idle nodes", "10", 5, nodes);
        bench.add_and_remove(10, true);
        bench.add_and_remove(10, false);
        bench.drawn_scene("Sprites", "10", 5, None, || crate::scenes::sprites(10));
        let scenarios = 4;
        assert_eq!(bench.rows.is_empty(), bench.left_out.len() == scenarios);
        bench.rows.into_iter().map(|r| r.scenario).collect()
    }

    #[test]
    fn only_takes_names_from_the_table() {
        let all = rows_with("");
        assert_eq!(all.len(), 8);
        for name in &all {
            assert!(rows_with(name).contains(name), "{name}");
        }
        // A scenario runs whole, since its rows are measured together.
        assert_eq!(rows_with("sprites: draw").len(), 3);
        assert_eq!(rows_with("one name").len(), 2);
        assert_eq!(rows_with("add and remove").len(), 4);
        assert!(rows_with("nothing").is_empty());
    }

    #[test]
    fn whole_frames_tell_the_draw_list_part() {
        let mut bench = Bench::new(Options {
            quick: false,
            budget: Duration::from_secs(60),
            only: None,
        });
        bench.scene("Idle nodes", "10", 5, || crate::scenes::idle_nodes(10));
        let note = &bench.rows[0].note;
        assert!(note.starts_with("of which draw_list "), "{note}");
    }

    #[test]
    fn numbers_get_separators() {
        let texts = [0, 999, 1000, 1_234_567].map(thousands);
        assert_eq!(texts, ["0", "999", "1,000", "1,234,567"]);
    }
}
