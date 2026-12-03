//! Plays the core's queued [`AudioCommand`]s with `kira`.

use std::collections::HashMap;
use std::io::Cursor;

use kira::backend::Backend;
use kira::sound::PlaybackState;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings};
use kira::track::{TrackBuilder, TrackHandle};
use kira::{
    AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Frame, Panning, PlaybackRate,
    Tween,
};
use rge_core::{Audio, AudioCommand, MASTER_BUS, NodeId, SceneTree, SoundId, SoundSource};

pub(crate) struct AudioBackend<B: Backend = DefaultBackend> {
    /// `None` when no audio device is available; the game then runs silently.
    manager: Option<AudioManager<B>>,
    decoded: HashMap<SoundId, Option<StaticSoundData>>,
    players: HashMap<NodeId, Vec<StaticSoundHandle>>,
    /// One kira track per engine bus; its volume is the bus's total volume.
    tracks: HashMap<String, TrackHandle>,
    bus_version: Option<u64>,
    /// Without a device: looping players' sounds, kept to start once audio
    /// opens (in browsers, at the first click or key press).
    held: Vec<AudioCommand>,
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
        Self::with_manager(manager)
    }
}

impl<B: Backend> AudioBackend<B> {
    fn with_manager(manager: Option<AudioManager<B>>) -> Self {
        Self {
            manager,
            decoded: HashMap::new(),
            players: HashMap::new(),
            tracks: HashMap::new(),
            bus_version: None,
            held: Vec::new(),
        }
    }

    /// The looping sounds held back while silent, to play on a real device.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn take_held(&mut self) -> Vec<AudioCommand> {
        std::mem::take(&mut self.held)
    }

    /// A backend without a device: sounds finish immediately.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn silent() -> Self {
        Self::with_manager(None)
    }

    /// Creates missing tracks and applies bus volumes and mutes.
    fn sync_buses(&mut self, audio: &Audio) {
        let Some(manager) = &mut self.manager else {
            return;
        };
        if self.bus_version == Some(audio.bus_version()) {
            return;
        }
        self.bus_version = Some(audio.bus_version());
        for bus in audio.buses() {
            let volume = match audio.effective_volume_db(&bus.name) {
                Some(db) if db > rge_core::SILENT_DB => Decibels(db),
                _ => Decibels::SILENCE,
            };
            match self.tracks.get_mut(&bus.name) {
                Some(track) => track.set_volume(volume, Tween::default()),
                None => match manager.add_sub_track(TrackBuilder::new().volume(volume)) {
                    Ok(track) => {
                        self.tracks.insert(bus.name.clone(), track);
                    }
                    Err(e) => log::error!("could not create audio bus '{}': {e}", bus.name),
                },
            }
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
        self.sync_buses(&tree.audio);
        for command in tree.audio.take_commands() {
            match command {
                AudioCommand::Play {
                    sound,
                    volume_db,
                    pitch,
                    player,
                    bus,
                    panning,
                } => {
                    let Some(data) = self.sound(tree, sound) else {
                        continue;
                    };
                    let Some(manager) = &mut self.manager else {
                        // No device: loops wait for one (music, ambience); other
                        // sounds finish now so games waiting on `finished` go on.
                        match player {
                            Some(p) if tree.audio.loop_start(sound).is_some() => {
                                self.held.retain(|c| !matches!(c, AudioCommand::Play { player: Some(q), .. } if *q == p));
                                self.held.push(AudioCommand::Play {
                                    sound,
                                    volume_db,
                                    pitch,
                                    player,
                                    bus,
                                    panning,
                                });
                            }
                            Some(p) => tree.notify_audio_finished(p),
                            None => {}
                        }
                        continue;
                    };
                    let mut data = data
                        .volume(Decibels(volume_db))
                        .panning(Panning(panning))
                        .playback_rate(PlaybackRate(pitch as f64));
                    if let Some(start) = tree.audio.loop_start(sound) {
                        data = data.loop_region(start..);
                    }
                    // Unknown buses play on Master, like in Godot.
                    let track = match self.tracks.get(&bus) {
                        Some(_) => bus,
                        None => MASTER_BUS.to_owned(),
                    };
                    let result = match self.tracks.get_mut(&track) {
                        Some(t) => t.play(data).map_err(|e| e.to_string()),
                        None => manager.play(data).map_err(|e| e.to_string()),
                    };
                    match result {
                        Ok(handle) => {
                            if let Some(p) = player {
                                self.players.entry(p).or_default().push(handle);
                            }
                        }
                        Err(e) => log::error!("could not play sound: {e}"),
                    }
                }
                AudioCommand::SetMix {
                    player,
                    volume_db,
                    panning,
                } => {
                    for held in &mut self.held {
                        if let AudioCommand::Play {
                            player: Some(p),
                            volume_db: v,
                            panning: pan,
                            ..
                        } = held
                            && *p == player
                        {
                            (*v, *pan) = (volume_db, panning);
                        }
                    }
                    // A short glide hides the steps between frames.
                    let glide = Tween {
                        duration: std::time::Duration::from_millis(40),
                        ..Tween::default()
                    };
                    for handle in self.players.get_mut(&player).into_iter().flatten() {
                        handle.set_volume(Decibels(volume_db), glide);
                        handle.set_panning(Panning(panning), glide);
                    }
                }
                AudioCommand::Stop { player } => {
                    self.held
                        .retain(|c| !matches!(c, AudioCommand::Play { player: Some(p), .. } if *p == player));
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

#[cfg(test)]
mod tests {
    use kira::backend::mock::{MockBackend, MockBackendSettings};
    use rge_core::prelude::*;

    use super::*;

    fn backend() -> AudioBackend<MockBackend> {
        let manager = AudioManager::<MockBackend>::new(AudioManagerSettings {
            backend_settings: MockBackendSettings { sample_rate: 100 },
            ..Default::default()
        })
        .unwrap();
        AudioBackend::with_manager(Some(manager))
    }

    /// Renders `frames` audio frames on the mock device.
    fn run(backend: &mut AudioBackend<MockBackend>, tree: &mut SceneTree, frames: usize) {
        let mock = backend.manager.as_mut().unwrap().backend_mut();
        mock.on_start_processing();
        for _ in 0..frames {
            mock.process();
        }
        backend.update(tree);
    }

    #[test]
    fn silent_backend_holds_loops_until_a_device_opens() {
        let mut tree = SceneTree::new();
        let ambience = tree.audio.load_pcm(100, vec![0.1; 50]);
        let blip = tree.audio.load_pcm(100, vec![0.1; 50]);
        tree.audio.set_looping(ambience, true);
        let root = tree.root();
        let fire = tree.add_child(root, Node::audio_player_2d("Fire", ambience));
        let sfx = tree.add_child(root, Node::audio_player("Blip", blip));
        tree.flush_ready();
        tree.play_audio(fire);
        tree.play_audio(sfx);
        let mut silent = AudioBackend::<MockBackend>::with_manager(None);
        silent.update(&mut tree);
        // The one-shot finished; the loop is still "playing", held back.
        assert!(matches!(
            tree.node(sfx).unwrap().kind,
            NodeKind::AudioStreamPlayer { playing: false, .. }
        ));
        assert!(matches!(
            tree.node(fire).unwrap().kind,
            NodeKind::AudioStreamPlayer { playing: true, .. }
        ));
        // Moving it updates the held mix.
        tree.node_mut(fire).unwrap().transform.position = vec2(5000.0, 0.0);
        tree.process_step(0.016);
        silent.update(&mut tree);
        let held = silent.take_held();
        assert!(matches!(
            held.as_slice(),
            [AudioCommand::Play { volume_db, .. }] if *volume_db == rge_core::SILENT_DB
        ));
        // A device opens: the loop plays there.
        tree.audio.requeue(held);
        let mut real = backend();
        real.update(&mut tree);
        assert!(real.players.contains_key(&fire));
        tree.node_mut(fire).unwrap().transform.position = vec2(640.0, 360.0);
        tree.process_step(0.016);
        real.update(&mut tree);
        assert!(real.players.contains_key(&fire));
    }

    #[test]
    fn buses_become_tracks_and_music_loops() {
        let mut tree = SceneTree::new();
        tree.audio.add_bus("Music", "Master");
        tree.audio.add_bus("SFX", "Master");
        // Half a second of sound at 100 Hz.
        let music = tree.audio.load_pcm(100, vec![0.1; 50]);
        let blip = tree.audio.load_pcm(100, vec![0.1; 50]);
        tree.audio.set_looping(music, true);
        let root = tree.root();
        let player = tree.add_child(root, Node::audio_player("Music", music).with_bus("Music"));
        let sfx = tree.add_child(root, Node::audio_player("Blip", blip).with_bus("SFX"));
        tree.play_audio(player);
        tree.play_audio(sfx);

        let mut b = backend();
        b.update(&mut tree);
        assert_eq!(b.tracks.len(), 3, "Master, Music and SFX");
        assert_eq!(b.players.len(), 2);

        // Three seconds later the effect has ended and the music is still playing.
        run(&mut b, &mut tree, 300);
        run(&mut b, &mut tree, 1);
        assert!(
            b.players.contains_key(&player),
            "looping music keeps playing"
        );
        assert!(!b.players.contains_key(&sfx), "one-shot finished");

        // Changing a bus is picked up on the next update.
        let version = b.bus_version;
        tree.audio.set_bus_mute("Music", true);
        b.update(&mut tree);
        assert_ne!(b.bus_version, version);
    }
}
