//! Backend-independent audio API.
//!
//! Game code registers sounds and queues play/stop commands here. The `rge`
//! crate drains the queue each frame and plays the sounds with `kira`, so the
//! core stays free of audio-device dependencies (and testable).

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
    },
    Stop {
        player: NodeId,
    },
}

/// Sound registry and command queue. Lives in [`crate::SceneTree::audio`].
#[derive(Debug, Default)]
pub struct Audio {
    sources: Vec<SoundSource>,
    commands: Vec<AudioCommand>,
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

    /// Plays a one-shot sound at full volume.
    pub fn play(&mut self, sound: SoundId) {
        self.play_with(sound, 0.0, 1.0);
    }

    /// Plays a one-shot sound. `volume_db` is in decibels (0 = unchanged), `pitch` 1 = normal.
    pub fn play_with(&mut self, sound: SoundId, volume_db: f32, pitch: f32) {
        self.commands.push(AudioCommand::Play {
            sound,
            volume_db,
            pitch,
            player: None,
        });
    }

    pub(crate) fn push(&mut self, command: AudioCommand) {
        self.commands.push(command);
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
                player: None
            }]
        );
        assert!(audio.take_commands().is_empty());
    }
}
