//! Plays the core's queued [`AudioCommand`]s with `kira`.

use std::collections::HashMap;
use std::io::Cursor;

use kira::sound::PlaybackState;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings};
use kira::{
    AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Frame, PlaybackRate, Tween,
};
use rge_core::{AudioCommand, NodeId, SceneTree, SoundId, SoundSource};

pub(crate) struct AudioBackend {
    /// `None` when no audio device is available; the game then runs silently.
    manager: Option<AudioManager<DefaultBackend>>,
    decoded: HashMap<SoundId, Option<StaticSoundData>>,
    players: HashMap<NodeId, Vec<StaticSoundHandle>>,
}

impl AudioBackend {
    pub(crate) fn new() -> Self {
        let manager = match AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()) {
            Ok(m) => Some(m),
            Err(e) => {
                log::warn!("audio disabled: {e}");
                None
            }
        };
        Self {
            manager,
            decoded: HashMap::new(),
            players: HashMap::new(),
        }
    }

    /// A backend without a device: sounds finish immediately.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn silent() -> Self {
        Self {
            manager: None,
            decoded: HashMap::new(),
            players: HashMap::new(),
        }
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn is_silent(&self) -> bool {
        self.manager.is_none()
    }

    fn decode(source: &SoundSource) -> Option<StaticSoundData> {
        let result = match source {
            SoundSource::File(path) => {
                // `std::fs` is unavailable in browsers; use `SoundSource::Encoded` there.
                std::fs::read(path)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| {
                        StaticSoundData::from_cursor(Cursor::new(bytes)).map_err(|e| e.to_string())
                    })
                    .map_err(|e| format!("{}: {e}", path.display()))
            }
            SoundSource::Encoded(bytes) => {
                StaticSoundData::from_cursor(Cursor::new(bytes.clone())).map_err(|e| e.to_string())
            }
            SoundSource::Pcm {
                sample_rate,
                samples,
            } => Ok(StaticSoundData {
                sample_rate: *sample_rate,
                frames: samples
                    .iter()
                    .map(|&s| Frame { left: s, right: s })
                    .collect(),
                settings: StaticSoundSettings::default(),
                slice: None,
            }),
        };
        result
            .map_err(|e| log::error!("could not decode sound: {e}"))
            .ok()
    }

    fn sound(&mut self, tree: &SceneTree, id: SoundId) -> Option<StaticSoundData> {
        self.decoded
            .entry(id)
            .or_insert_with(|| tree.audio.source(id).and_then(Self::decode))
            .clone()
    }

    /// Executes queued commands and reports finished players back to the tree.
    pub(crate) fn update(&mut self, tree: &mut SceneTree) {
        for command in tree.audio.take_commands() {
            match command {
                AudioCommand::Play {
                    sound,
                    volume_db,
                    pitch,
                    player,
                } => {
                    let Some(data) = self.sound(tree, sound) else {
                        continue;
                    };
                    let Some(manager) = &mut self.manager else {
                        // No device: finish immediately so games waiting on `finished` keep going.
                        if let Some(p) = player {
                            tree.notify_audio_finished(p);
                        }
                        continue;
                    };
                    let data = data
                        .volume(Decibels(volume_db))
                        .playback_rate(PlaybackRate(pitch as f64));
                    match manager.play(data) {
                        Ok(handle) => {
                            if let Some(p) = player {
                                self.players.entry(p).or_default().push(handle);
                            }
                        }
                        Err(e) => log::error!("could not play sound: {e}"),
                    }
                }
                AudioCommand::Stop { player } => {
                    for mut handle in self.players.remove(&player).unwrap_or_default() {
                        handle.stop(Tween::default());
                    }
                }
            }
        }

        let mut finished = Vec::new();
        self.players.retain(|&node, handles| {
            handles.retain(|h| h.state() != PlaybackState::Stopped);
            if handles.is_empty() {
                finished.push(node);
                false
            } else {
                true
            }
        });
        finished.sort();
        for node in finished {
            tree.notify_audio_finished(node);
        }
    }
}
