//! Backend-independent audio API.
//!
//! Game code registers sounds and queues play/stop commands here. The `rge`
//! crate drains the queue each frame and plays the sounds with `kira`, so the
//! core stays free of audio-device dependencies (and testable).
//!
//! # Buses
//!
//! Like Godot's AudioServer, sounds play on named **buses** that route into
//! each other and end in `"Master"`. Give music and effects their own buses
//! and an options menu can set their volumes separately:
//!
//! ```
//! # let mut audio = rge_core::Audio::default();
//! audio.add_bus("Music", "Master");
//! audio.add_bus("SFX", "Master");
//! audio.set_bus_volume_linear("Music", 0.5); // about -6 dB
//! audio.set_bus_mute("SFX", true);
//! assert_eq!(audio.effective_volume_db("SFX"), None);
//! ```

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::NodeId;

/// Handle to a registered sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SoundId(pub u32);

/// Where a sound's data comes from. Decoding happens in the audio backend.
#[derive(Clone, Debug)]
pub enum SoundSource {
    /// An audio file on disk (WAV, OGG, MP3, FLAC).
    File(PathBuf),
    /// An encoded audio file in memory, e.g. from `include_bytes!`.
    Encoded(Arc<[u8]>),
    /// Raw mono samples in `-1.0..=1.0`, e.g. generated in code.
    Pcm {
        sample_rate: u32,
        samples: Arc<[f32]>,
    },
}

/// A request for the audio backend.
#[derive(Clone, Debug, PartialEq)]
pub enum AudioCommand {
    Play {
        sound: SoundId,
        volume_db: f32,
        pitch: f32,
        /// The `AudioStreamPlayer` that owns this playback, if any.
        player: Option<NodeId>,
        /// Bus name; unknown names play on `"Master"` (like Godot).
        bus: String,
        /// Stereo position, -1 (left) to 1 (right).
        panning: f32,
    },
    Stop {
        player: NodeId,
    },
    /// New volume and panning for a positional player's sounds (sent as it
    /// or the listener moves).
    SetMix {
        player: NodeId,
        volume_db: f32,
        panning: f32,
    },
}

/// How an `AudioStreamPlayer2D` fades with distance and pans (Godot's
/// properties of that node).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spatial2D {
    /// Silent beyond this distance from the listener (Godot: 2000).
    pub max_distance: f32,
    /// Fade curve exponent: volume × (1 − distance / max_distance)^attenuation.
    pub attenuation: f32,
    /// Multiplies [`Audio::panning_strength_2d`].
    pub panning_strength: f32,
}

impl Default for Spatial2D {
    fn default() -> Self {
        Self {
            max_distance: 2000.0,
            attenuation: 1.0,
            panning_strength: 1.0,
        }
    }
}

impl Spatial2D {
    /// Godot's formula: the volume factor (0..1) and the panning (-1..1) of a
    /// sound at `offset` from the listener, `rel_x` pixels right of it on a
    /// screen `screen_width` wide.
    pub fn mix(
        &self,
        distance: f32,
        rel_x: f32,
        screen_width: f32,
        global_strength: f32,
    ) -> (f32, f32) {
        if self.max_distance <= 0.0 || distance > self.max_distance {
            return (0.0, 0.0);
        }
        let gain = (1.0 - distance / self.max_distance)
            .max(0.0)
            .powf(self.attenuation);
        let pan = (rel_x / screen_width.max(1.0)).clamp(-1.0, 1.0)
            * self.panning_strength
            * global_strength;
        (gain, pan.clamp(-1.0, 1.0))
    }
}

/// A mixer channel (Godot's audio bus).
#[derive(Clone, Debug, PartialEq)]
pub struct AudioBus {
    pub name: String,
    /// Volume in decibels; 0 leaves it unchanged, -6 is about half.
    pub volume_db: f32,
    pub mute: bool,
    /// The bus this one feeds into (ignored for `"Master"`).
    pub send: String,
}

/// Name of the bus every other bus ends in.
pub const MASTER_BUS: &str = "Master";

/// Volumes at or below this are treated as silence.
pub const SILENT_DB: f32 = -80.0;

/// Sound registry, buses and command queue. Lives in [`crate::SceneTree::audio`].
#[derive(Debug)]
pub struct Audio {
    sources: Vec<SoundSource>,
    commands: Vec<AudioCommand>,
    buses: Vec<AudioBus>,
    bus_version: u64,
    /// Looping sounds and where the loop starts (seconds).
    loops: HashMap<SoundId, f64>,
    /// How far positional sounds pan at the screen's edge (Godot's project
    /// setting `audio/general/2d_panning_strength`, 0.5).
    pub panning_strength_2d: f32,
    /// The mix last sent for each positional player.
    pub(crate) last_mix: HashMap<NodeId, (f32, f32)>,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            commands: Vec::new(),
            buses: vec![AudioBus {
                name: MASTER_BUS.into(),
                volume_db: 0.0,
                mute: false,
                send: String::new(),
            }],
            bus_version: 0,
            loops: HashMap::new(),
            panning_strength_2d: 0.5,
            last_mix: HashMap::new(),
        }
    }
}

/// Converts a 0..1 volume to decibels (0 → silence).
pub fn linear_to_db(linear: f32) -> f32 {
    if linear <= 0.0 {
        SILENT_DB
    } else {
        (20.0 * linear.log10()).max(SILENT_DB)
    }
}

/// Converts decibels to a 0..1 (or higher) volume.
pub fn db_to_linear(db: f32) -> f32 {
    if db <= SILENT_DB {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

impl Audio {
    fn register(&mut self, source: SoundSource) -> SoundId {
        self.sources.push(source);
        SoundId((self.sources.len() - 1) as u32)
    }

    /// Registers an audio file (once per path). It is decoded the first time it plays.
    pub fn load_file(&mut self, path: impl Into<PathBuf>) -> SoundId {
        let path = path.into();
        if let Some(i) = self
            .sources
            .iter()
            .position(|s| matches!(s, SoundSource::File(p) if *p == path))
        {
            return SoundId(i as u32);
        }
        self.register(SoundSource::File(path))
    }

    /// The file a sound was loaded from, if it came from a file.
    pub fn path_of(&self, id: SoundId) -> Option<&std::path::Path> {
        match self.source(id)? {
            SoundSource::File(p) => Some(p),
            _ => None,
        }
    }

    /// Registers an encoded audio file held in memory.
    pub fn load_bytes(&mut self, bytes: impl Into<Arc<[u8]>>) -> SoundId {
        self.register(SoundSource::Encoded(bytes.into()))
    }

    /// Registers raw mono samples.
    pub fn load_pcm(&mut self, sample_rate: u32, samples: impl Into<Arc<[f32]>>) -> SoundId {
        self.register(SoundSource::Pcm {
            sample_rate,
            samples: samples.into(),
        })
    }

    pub fn source(&self, id: SoundId) -> Option<&SoundSource> {
        self.sources.get(id.0 as usize)
    }

    /// Plays a one-shot sound at full volume on the `"Master"` bus.
    pub fn play(&mut self, sound: SoundId) {
        self.play_with(sound, 0.0, 1.0);
    }

    /// Plays a one-shot sound. `volume_db` is in decibels (0 = unchanged), `pitch` 1 = normal.
    pub fn play_with(&mut self, sound: SoundId, volume_db: f32, pitch: f32) {
        self.play_on(sound, MASTER_BUS, volume_db, pitch);
    }

    /// Plays a one-shot sound on a bus.
    pub fn play_on(&mut self, sound: SoundId, bus: &str, volume_db: f32, pitch: f32) {
        self.commands.push(AudioCommand::Play {
            sound,
            volume_db,
            pitch,
            player: None,
            bus: bus.to_owned(),
            panning: 0.0,
        });
    }

    /// Makes a sound loop (music, ambience). Its next playbacks restart at
    /// `loop_start` seconds after reaching the end.
    pub fn set_looping(&mut self, sound: SoundId, looping: bool) {
        if looping {
            self.loops.entry(sound).or_insert(0.0);
        } else {
            self.loops.remove(&sound);
        }
    }

    /// Loops from `seconds` instead of the beginning (an intro that plays once).
    pub fn set_loop_start(&mut self, sound: SoundId, seconds: f64) {
        self.loops.insert(sound, seconds.max(0.0));
    }

    /// Where the sound loops from, if it loops.
    pub fn loop_start(&self, sound: SoundId) -> Option<f64> {
        self.loops.get(&sound).copied()
    }

    // ----- buses -----

    /// Adds a bus feeding into `send` (or changes where an existing one goes).
    pub fn add_bus(&mut self, name: &str, send: &str) {
        match self.buses.iter_mut().find(|b| b.name == name) {
            Some(b) => b.send = send.to_owned(),
            None => self.buses.push(AudioBus {
                name: name.to_owned(),
                volume_db: 0.0,
                mute: false,
                send: send.to_owned(),
            }),
        }
        self.bus_version += 1;
    }

    pub fn buses(&self) -> &[AudioBus] {
        &self.buses
    }

    pub fn bus(&self, name: &str) -> Option<&AudioBus> {
        self.buses.iter().find(|b| b.name == name)
    }

    fn bus_mut(&mut self, name: &str) -> Option<&mut AudioBus> {
        self.bus_version += 1;
        let found = self.buses.iter_mut().find(|b| b.name == name);
        if found.is_none() {
            log::warn!("unknown audio bus '{name}'");
        }
        found
    }

    pub fn set_bus_volume_db(&mut self, name: &str, volume_db: f32) {
        if let Some(b) = self.bus_mut(name) {
            b.volume_db = volume_db;
        }
    }

    pub fn bus_volume_db(&self, name: &str) -> Option<f32> {
        self.bus(name).map(|b| b.volume_db)
    }

    /// Sets a bus volume from 0 (silent) to 1 (unchanged), e.g. from a slider.
    pub fn set_bus_volume_linear(&mut self, name: &str, volume: f32) {
        self.set_bus_volume_db(name, linear_to_db(volume));
    }

    pub fn bus_volume_linear(&self, name: &str) -> Option<f32> {
        self.bus_volume_db(name).map(db_to_linear)
    }

    pub fn set_bus_mute(&mut self, name: &str, mute: bool) {
        if let Some(b) = self.bus_mut(name) {
            b.mute = mute;
        }
    }

    pub fn is_bus_mute(&self, name: &str) -> bool {
        self.bus(name).is_some_and(|b| b.mute)
    }

    /// Total volume of a bus including every bus it feeds into, or `None` if
    /// it (or one of them) is muted. Unknown buses count as `"Master"`.
    pub fn effective_volume_db(&self, name: &str) -> Option<f32> {
        let mut total = 0.0;
        let mut current = self.bus(name).unwrap_or(&self.buses[0]);
        // Bounded walk, so a loop in the routing cannot hang the game.
        for _ in 0..=self.buses.len() {
            if current.mute {
                return None;
            }
            total += current.volume_db;
            if current.name == MASTER_BUS {
                break;
            }
            current = self.bus(&current.send).unwrap_or(&self.buses[0]);
        }
        Some(total)
    }

    /// Changes every time a bus setting changes (lets the backend update lazily).
    pub fn bus_version(&self) -> u64 {
        self.bus_version
    }

    pub(crate) fn push(&mut self, command: AudioCommand) {
        self.commands.push(command);
    }

    /// Queues commands again (backends use it to replay sounds held back
    /// while no audio device was open).
    pub fn requeue(&mut self, commands: impl IntoIterator<Item = AudioCommand>) {
        self.commands.extend(commands);
    }

    /// Hands queued commands to the backend.
    pub fn take_commands(&mut self) -> Vec<AudioCommand> {
        std::mem::take(&mut self.commands)
    }
}

/// Generates simple sound effects in code, handy for prototypes.
pub mod synth {
    /// A tone that slides from `start_hz` to `end_hz` with a quick fade-out.
    /// `square` gives a retro, chiptune-like timbre.
    pub fn sweep(
        sample_rate: u32,
        seconds: f32,
        start_hz: f32,
        end_hz: f32,
        square: bool,
    ) -> Vec<f32> {
        let n = (sample_rate as f32 * seconds) as usize;
        let mut phase = 0.0f32;
        (0..n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let hz = start_hz + (end_hz - start_hz) * t;
                phase = (phase + hz / sample_rate as f32).fract();
                let wave = if square {
                    if phase < 0.5 { 1.0 } else { -1.0 }
                } else {
                    (phase * std::f32::consts::TAU).sin()
                };
                let envelope = (1.0 - t).powi(2);
                wave * envelope * 0.35
            })
            .collect()
    }

    /// A little tune: each note is `(frequency in Hz, beats)`, 0 Hz is a rest.
    /// Uses a soft square wave with short attack/release, so it loops cleanly
    /// as background music.
    pub fn melody(sample_rate: u32, bpm: f32, notes: &[(f32, f32)]) -> Vec<f32> {
        let beat = 60.0 / bpm.max(1.0);
        let mut out = Vec::new();
        let mut phase = 0.0f32;
        for &(hz, beats) in notes {
            let n = (sample_rate as f32 * beat * beats) as usize;
            let fade = (sample_rate as f32 * 0.01) as usize; // 10 ms
            for i in 0..n {
                if hz <= 0.0 {
                    out.push(0.0);
                    continue;
                }
                phase = (phase + hz / sample_rate as f32).fract();
                // Square plus its octave below, softened (less harsh than a pure square).
                let square = if phase < 0.5 { 1.0 } else { -1.0 };
                let sine = (phase * std::f32::consts::TAU).sin();
                let env = (i.min(n - i) as f32 / fade.max(1) as f32).min(1.0);
                out.push((square * 0.4 + sine * 0.6) * env * 0.2);
            }
        }
        out
    }

    /// White noise with a fade-out, good for hits and explosions.
    pub fn noise(sample_rate: u32, seconds: f32, seed: u32) -> Vec<f32> {
        let n = (sample_rate as f32 * seconds) as usize;
        let mut state = seed.max(1);
        (0..n)
            .map(|i| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let v = state as f32 / u32::MAX as f32 * 2.0 - 1.0;
                let t = i as f32 / n as f32;
                v * (1.0 - t).powi(3) * 0.4
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synth_lengths_and_range() {
        let s = synth::sweep(44_100, 0.1, 440.0, 880.0, true);
        assert_eq!(s.len(), 4_410);
        assert!(s.iter().all(|v| v.abs() <= 1.0));
        let n = synth::noise(22_050, 0.2, 7);
        assert_eq!(n.len(), 4_410);
        // Two beats at 120 bpm = 1 second.
        let m = synth::melody(1000, 120.0, &[(440.0, 1.0), (0.0, 0.5), (220.0, 0.5)]);
        assert_eq!(m.len(), 1000);
        assert!(m.iter().all(|v| v.abs() <= 1.0));
        assert!(m[500..750].iter().all(|v| *v == 0.0), "rest");
        assert_eq!(m[0], 0.0, "starts silent: no click when looping");
    }

    #[test]
    fn play_queues_commands() {
        let mut audio = Audio::default();
        let id = audio.load_pcm(8_000, vec![0.0; 10]);
        audio.play(id);
        assert_eq!(
            audio.take_commands(),
            vec![AudioCommand::Play {
                sound: id,
                volume_db: 0.0,
                pitch: 1.0,
                player: None,
                bus: MASTER_BUS.into(),
                panning: 0.0,
            }]
        );
        assert!(audio.take_commands().is_empty());
    }
}

#[cfg(test)]
mod bus_tests {
    use super::*;

    #[test]
    fn buses_route_into_master() {
        let mut a = Audio::default();
        a.add_bus("Music", MASTER_BUS);
        a.add_bus("Ambience", "Music");
        a.set_bus_volume_db("Master", -3.0);
        a.set_bus_volume_db("Music", -6.0);
        a.set_bus_volume_db("Ambience", -1.0);
        assert_eq!(a.effective_volume_db("Ambience"), Some(-10.0));
        assert_eq!(
            a.effective_volume_db("Nope"),
            Some(-3.0),
            "unknown -> Master"
        );
        a.set_bus_mute("Music", true);
        assert_eq!(a.effective_volume_db("Ambience"), None);
        assert_eq!(a.effective_volume_db("Master"), Some(-3.0));
        // A routing loop does not hang.
        a.add_bus("A", "B");
        a.add_bus("B", "A");
        let _ = a.effective_volume_db("A");
    }

    #[test]
    fn linear_volume_matches_the_6_db_rule() {
        assert!((linear_to_db(0.5) + 6.02).abs() < 0.01);
        assert_eq!(linear_to_db(0.0), SILENT_DB);
        assert!((db_to_linear(-6.0206) - 0.5).abs() < 1e-3);
        let mut a = Audio::default();
        a.set_bus_volume_linear("Master", 0.25);
        assert!((a.bus_volume_linear("Master").unwrap() - 0.25).abs() < 1e-4);
        let v = a.bus_version();
        a.set_bus_mute("Master", true);
        assert!(a.bus_version() > v);
    }

    #[test]
    fn looping_and_bus_commands() {
        let mut a = Audio::default();
        let s = a.load_pcm(8000, vec![0.0; 8]);
        a.set_looping(s, true);
        assert_eq!(a.loop_start(s), Some(0.0));
        a.set_loop_start(s, 2.5);
        assert_eq!(a.loop_start(s), Some(2.5));
        a.set_looping(s, false);
        assert_eq!(a.loop_start(s), None);
        a.play_on(s, "SFX", -2.0, 1.5);
        a.play(s);
        let cmds = a.take_commands();
        assert!(
            matches!(&cmds[0], AudioCommand::Play { bus, volume_db, .. } if bus == "SFX" && *volume_db == -2.0)
        );
        assert!(matches!(&cmds[1], AudioCommand::Play { bus, .. } if bus == "Master"));
    }
}
