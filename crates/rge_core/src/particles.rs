//! CPU particles, modelled on Godot's `CPUParticles2D`.
//!
//! The emission timing follows Godot: particle `i` of `amount` (re)starts at
//! phase `i / amount * (1 - explosiveness)` of each `lifetime` cycle, so
//! `explosiveness = 1` emits everything at once and `0` spreads it evenly.

use glam::{Affine2, Vec2};

use crate::{Color, TextureId};

/// Where new particles appear, relative to the emitter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EmissionShape {
    Point,
    /// Anywhere inside a circle.
    Circle {
        radius: f32,
    },
    /// Anywhere inside a rectangle with these half extents.
    Rect {
        extents: Vec2,
    },
    /// Between two radii.
    Ring {
        inner: f32,
        outer: f32,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Particle {
    active: bool,
    position: Vec2,
    velocity: Vec2,
    rotation: f32,
    angular_velocity: f32,
    damping: f32,
    scale: f32,
    age: f32,
    lifetime: f32,
}

/// State of a [`crate::NodeKind::CpuParticles2D`]. Defaults match Godot where it has an equivalent.
#[derive(Clone, Debug, PartialEq)]
pub struct Particles {
    pub emitting: bool,
    pub amount: u32,
    /// Seconds each particle lives.
    pub lifetime: f32,
    /// Emit one cycle, then stop and emit `finished`.
    pub one_shot: bool,
    /// 0 = evenly spread over the lifetime, 1 = all at once.
    pub explosiveness: f32,
    /// Shortens random particles' lifetimes by up to this ratio.
    pub lifetime_randomness: f32,
    pub emission_shape: EmissionShape,
    /// Main direction of travel.
    pub direction: Vec2,
    /// Random deviation from `direction`, in degrees either way.
    pub spread: f32,
    /// Pixels per second squared.
    pub gravity: Vec2,
    /// Initial speed range in pixels per second.
    pub initial_velocity: (f32, f32),
    /// Spin range in degrees per second.
    pub angular_velocity: (f32, f32),
    /// Speed lost per second (pixels per second).
    pub damping: (f32, f32),
    /// Size multiplier range at birth.
    pub scale_amount: (f32, f32),
    /// Size multiplier reached at the end of life (1 = constant size).
    pub scale_end: f32,
    pub color: Color,
    /// Color at the end of life; `None` keeps `color`.
    pub color_end: Option<Color>,
    /// Texture for each particle; `None` draws soft circles.
    pub texture: Option<TextureId>,
    /// Base particle size in pixels.
    pub size: f32,
    /// If true, particles move with the emitter; otherwise they stay where they were emitted.
    pub local_coords: bool,
    pub speed_scale: f32,
    pub seed: u32,
    /// Simulation state, managed by the engine.
    pub state: ParticleState,
}

/// Internal simulation state of a [`Particles`] emitter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleState {
    time: f32,
    cycle: u32,
    particles: Vec<Particle>,
    finished_emitted: bool,
}

impl Default for Particles {
    fn default() -> Self {
        Self {
            emitting: true,
            amount: 8,
            lifetime: 1.0,
            one_shot: false,
            explosiveness: 0.0,
            lifetime_randomness: 0.0,
            emission_shape: EmissionShape::Point,
            direction: Vec2::X,
            spread: 45.0,
            gravity: Vec2::new(0.0, 980.0),
            initial_velocity: (0.0, 0.0),
            angular_velocity: (0.0, 0.0),
            damping: (0.0, 0.0),
            scale_amount: (1.0, 1.0),
            scale_end: 1.0,
            color: Color::WHITE,
            color_end: None,
            texture: None,
            size: 8.0,
            local_coords: false,
            speed_scale: 1.0,
            seed: 0,
            state: ParticleState::default(),
        }
    }
}

/// Small deterministic hash -> [0, 1).
fn rand01(state: &mut u32) -> f32 {
    *state = state.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let mut x = *state;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

fn lerp(range: (f32, f32), t: f32) -> f32 {
    range.0 + (range.1 - range.0) * t
}

impl Particles {
    /// Number of particles currently alive.
    pub fn active_count(&self) -> usize {
        self.state.particles.iter().filter(|p| p.active).count()
    }

    /// Restarts emission from the beginning (useful for one-shot bursts).
    pub fn restart(&mut self) {
        self.state.time = 0.0;
        self.state.cycle = 0;
        self.state.particles.clear();
        self.emitting = true;
        self.state.finished_emitted = false;
    }

    fn spawn(&mut self, i: usize, emitter: &Affine2) {
        let mut rng = self
            .seed
            .wrapping_add((i as u32).wrapping_mul(7919))
            .wrapping_add(self.state.cycle.wrapping_mul(104_729));
        let mut r = || rand01(&mut rng);
        let offset = match self.emission_shape {
            EmissionShape::Point => Vec2::ZERO,
            EmissionShape::Circle { radius } => {
                // sqrt for a uniform distribution over the disc.
                Vec2::from_angle(r() * std::f32::consts::TAU) * radius * r().sqrt()
            }
            EmissionShape::Rect { extents } => {
                Vec2::new(r() * 2.0 - 1.0, r() * 2.0 - 1.0) * extents
            }
            EmissionShape::Ring { inner, outer } => {
                Vec2::from_angle(r() * std::f32::consts::TAU) * (inner + (outer - inner) * r())
            }
        };
        let angle = self.direction.to_angle() + ((r() * 2.0 - 1.0) * self.spread).to_radians();
        let velocity = Vec2::from_angle(angle) * lerp(self.initial_velocity, r());
        let p = &mut self.state.particles[i];
        p.active = true;
        p.age = 0.0;
        p.lifetime = self.lifetime * (1.0 - r() * self.lifetime_randomness);
        p.angular_velocity = lerp(self.angular_velocity, r()).to_radians();
        p.damping = lerp(self.damping, r());
        p.scale = lerp(self.scale_amount, r());
        p.rotation = 0.0;
        if self.local_coords {
            p.position = offset;
            p.velocity = velocity;
        } else {
            // World space: place at the emitter and rotate the velocity with it.
            p.position = emitter.transform_point2(offset);
            p.velocity = emitter.transform_vector2(velocity);
        }
    }

    fn integrate(&mut self, i: usize, dt: f32) {
        let gravity = self.gravity;
        let p = &mut self.state.particles[i];
        p.age += dt;
        if p.age >= p.lifetime {
            p.active = false;
            return;
        }
        p.velocity += gravity * dt;
        if p.damping > 0.0 {
            let speed = p.velocity.length();
            let new_speed = (speed - p.damping * dt).max(0.0);
            p.velocity = p.velocity.normalize_or_zero() * new_speed;
        }
        p.position += p.velocity * dt;
        p.rotation += p.angular_velocity * dt;
    }

    /// Advances the simulation. Returns true when a one-shot emitter has just finished.
    pub(crate) fn update(&mut self, delta: f32, emitter: &Affine2) -> bool {
        let delta = delta * self.speed_scale;
        // More would need gigabytes.
        let count = self.amount.clamp(1, 10_000_000) as usize;
        if self.state.particles.len() != count {
            self.state.particles = vec![Particle::default(); count];
        }
        let lifetime = self.lifetime.max(1e-3);
        if !self.emitting && self.state.particles.iter().all(|p| !p.active) {
            return false;
        }

        let prev = self.state.time;
        self.state.time += delta;
        let mut wrapped = false;
        if self.state.time > lifetime {
            self.state.time %= lifetime;
            self.state.cycle += 1;
            wrapped = true;
            if self.one_shot {
                self.emitting = false;
            }
        }

        for i in 0..count {
            let restart_time = i as f32 / count as f32 * (1.0 - self.explosiveness) * lifetime;
            // Does this particle's birth time fall inside (prev, time]?
            let mut born_ago = None;
            if !wrapped {
                if restart_time >= prev && restart_time < self.state.time {
                    born_ago = Some(self.state.time - restart_time);
                }
            } else if restart_time >= prev {
                born_ago = Some(lifetime - restart_time + self.state.time);
            } else if restart_time < self.state.time {
                born_ago = Some(self.state.time - restart_time);
            }

            // Like Godot, a one-shot emitter stops (re)spawning as soon as its first cycle wraps.
            match born_ago {
                Some(ago) if self.emitting => {
                    self.spawn(i, emitter);
                    self.integrate(i, ago.min(delta));
                }
                _ => {
                    if self.state.particles[i].active {
                        self.integrate(i, delta);
                    }
                }
            }
        }

        let done = self.one_shot
            && !self.emitting
            && !self.state.finished_emitted
            && self.state.particles.iter().all(|p| !p.active);
        if done {
            self.state.finished_emitted = true;
        }
        done
    }

    /// Visible particles as (world transform of a unit quad, color), oldest first.
    pub(crate) fn quads(&self, emitter: &Affine2) -> impl Iterator<Item = (Affine2, Color)> + '_ {
        let emitter = *emitter;
        self.state
            .particles
            .iter()
            .filter(|p| p.active)
            .map(move |p| {
                let t = (p.age / p.lifetime).clamp(0.0, 1.0);
                let scale = p.scale * (1.0 + (self.scale_end - 1.0) * t);
                let size = self.size * scale;
                let color = match self.color_end {
                    Some(end) => Color::rgba(
                        self.color.r + (end.r - self.color.r) * t,
                        self.color.g + (end.g - self.color.g) * t,
                        self.color.b + (end.b - self.color.b) * t,
                        self.color.a + (end.a - self.color.a) * t,
                    ),
                    None => self.color,
                };
                let local = Affine2::from_angle_translation(p.rotation, p.position)
                    * Affine2::from_scale_angle_translation(
                        Vec2::splat(size),
                        0.0,
                        Vec2::splat(-size * 0.5),
                    );
                let world = if self.local_coords {
                    emitter * local
                } else {
                    local
                };
                (world, color)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_emission_fills_up_over_one_lifetime() {
        let mut p = Particles {
            amount: 10,
            ..Default::default()
        };
        let e = Affine2::IDENTITY;
        p.update(0.25, &e);
        assert_eq!(p.active_count(), 3, "births at 0, 0.1, 0.2");
        p.update(0.5, &e);
        assert_eq!(p.active_count(), 8);
        p.update(0.5, &e);
        assert_eq!(p.active_count(), 10, "steady state");
    }

    #[test]
    fn explosive_one_shot_bursts_then_finishes_once() {
        let mut p = Particles {
            amount: 20,
            one_shot: true,
            explosiveness: 1.0,
            lifetime: 0.5,
            ..Default::default()
        };
        let e = Affine2::IDENTITY;
        assert!(!p.update(0.016, &e));
        assert_eq!(p.active_count(), 20, "all at once");
        let mut finished = 0;
        for _ in 0..60 {
            if p.update(0.016, &e) {
                finished += 1;
            }
        }
        assert_eq!(finished, 1);
        assert_eq!(p.active_count(), 0);
        assert!(!p.emitting);
    }

    #[test]
    fn particles_fly_in_world_space_with_gravity() {
        let mut p = Particles {
            amount: 1,
            direction: Vec2::X,
            spread: 0.0,
            initial_velocity: (100.0, 100.0),
            gravity: Vec2::ZERO,
            lifetime: 2.0,
            ..Default::default()
        };
        let emitter = Affine2::from_translation(Vec2::new(500.0, 0.0));
        p.update(0.5, &emitter);
        let (quad, _) = p.quads(&emitter).next().unwrap();
        // Spawned at x = 500, flew 50 px; quad is centered on the particle.
        assert!((quad.translation.x + 4.0 - 550.0).abs() < 1e-3, "{quad:?}");
    }

    #[test]
    fn color_and_scale_ramp_over_life() {
        let mut p = Particles {
            amount: 1,
            lifetime: 1.0,
            gravity: Vec2::ZERO,
            color: Color::WHITE,
            color_end: Some(Color::rgba(1.0, 0.0, 0.0, 0.0)),
            scale_end: 0.0,
            ..Default::default()
        };
        let e = Affine2::IDENTITY;
        p.update(0.5, &e);
        let (quad, color) = p.quads(&e).next().unwrap();
        assert!((color.g - 0.5).abs() < 1e-3 && (color.a - 0.5).abs() < 1e-3);
        assert!((quad.matrix2.x_axis.x - 4.0).abs() < 1e-3, "half of 8px");
    }
}
