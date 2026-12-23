//! Procedural motion for the vector art.
//!
//! * [`Gait`]: the body group bobs per step, leans into motion, breathes,
//!   crouches and trembles on wind-up, and flinches when hit. It publishes a
//!   [`Stride`] on its owner and drops footstep dust.
//! * [`Limb`]: legs and arms swing from the owner's stride (arms counter to
//!   legs); attack limbs raise during the wind-up and crash down on the strike.
//! * [`Facing`], [`Sway`], [`Hover`], [`GlowPulse`]: secondary motion.
//!
//! Nothing is mirrored to show facing (that would flip the top-left light);
//! instead "facing" groups slide toward the aim direction on screen.

use avian2d::prelude::LinearVelocity;
use bevy::prelude::*;

use super::Fx;
use super::life::Corpse;
use crate::view::{Pulse, ViewBasis};
use crate::world::MainCamera;
use crate::world::enemy::{Enemy, EnemyState};
use crate::world::player::Player;
use crate::{PX_PER_M, m};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GaitStyle {
    /// Upright walker: a bob per step, lean into motion.
    Walk,
    /// Heavy: slow deep steps that rock side to side.
    Stomp,
    /// Tiny fast jitter (mites).
    Skitter,
    /// Floats; steps don't matter.
    Glide,
}

/// The body group of a character: bobs, leans and squashes with its owner.
#[derive(Component)]
pub struct Gait {
    pub owner: Entity,
    pub style: GaitStyle,
    /// Per-entity time offset so crowds don't breathe in sync.
    pub seed: f32,
}

impl Gait {
    pub fn new(owner: Entity, style: GaitStyle, seed: f32) -> Self {
        Self { owner, style, seed }
    }
}

/// Walk cycle state, kept on the *owner* so every limb reads the same one.
/// `phase` advances by one per footfall; `moving` is 0..1.
#[derive(Component, Default, Debug, Clone, Copy)]
pub struct Stride {
    pub phase: f32,
    pub moving: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LimbRole {
    /// Swings with the stride.
    Leg,
    /// Swings counter to the legs, with an idle sway.
    Arm,
    /// An arm that raises by `raise` rad during the wind-up and slams down.
    Strike { raise: f32 },
}

/// A limb group pivoting at its hip/shoulder (the group origin).
#[derive(Component)]
pub struct Limb {
    pub owner: Entity,
    /// Phase offset in footfalls (0 or 1 alternates sides).
    pub offset: f32,
    /// Peak swing (rad) at full walking speed.
    pub swing: f32,
    pub role: LimbRole,
    /// Current angle (smoothed toward the target).
    pub angle: f32,
}

impl Limb {
    pub fn new(owner: Entity, offset: f32, swing: f32, role: LimbRole) -> Self {
        Self {
            owner,
            offset,
            swing,
            role,
            angle: 0.0,
        }
    }
}

/// Stands in for an enemy's AI state on logic-free subjects (contact sheets),
/// so wind-up poses can be previewed without running the AI.
#[derive(Component, Clone, Copy)]
pub struct PoseState(pub EnemyState);

/// Slides toward the owner's facing on screen by `reach` px (negative =
/// away: backpacks, tails).
#[derive(Component)]
pub struct Facing {
    pub owner: Entity,
    pub reach: f32,
    pub s: f32,
}

impl Facing {
    pub fn new(owner: Entity, reach: f32) -> Self {
        Self { owner, reach, s: 1.0 }
    }
}

/// Rotates gently around its origin (canopies, grass).
#[derive(Component)]
pub struct Sway {
    pub amp: f32,
    pub freq: f32,
    pub phase: f32,
}

/// Bobs vertically around `base` (pickups, floating shards).
#[derive(Component)]
pub struct Hover {
    pub base: f32,
    pub amp: f32,
    pub freq: f32,
    pub phase: f32,
}

/// Breathes a unique material's emissive between `lo` and `hi` x `base`.
#[derive(Component)]
pub struct GlowPulse {
    pub mat: Handle<ColorMaterial>,
    pub base: LinearRgba,
    pub lo: f32,
    pub hi: f32,
    pub freq: f32,
    pub phase: f32,
}

/// Footsteps further than this from the camera make no dust.
const DUST_RANGE: f32 = 45.0;

pub fn gaits(
    time: Res<Time>,
    basis: Res<ViewBasis>,
    cam: Single<&Transform, (With<MainCamera>, Without<Gait>)>,
    mut owners: Query<
        (
            &Transform,
            Option<&LinearVelocity>,
            Option<&Enemy>,
            Option<&Pulse>,
            Option<&mut Stride>,
            Option<&PoseState>,
        ),
        (Without<Gait>, Without<Corpse>),
    >,
    mut q: Query<(&Gait, &mut Transform)>,
    mut fx: MessageWriter<Fx>,
) {
    let dt = time.delta_secs();
    let t = time.elapsed_secs();
    let cam_pos = cam.translation.truncate();
    for (g, mut tf) in &mut q {
        let Ok((otf, vel, enemy, pulse, stride, pose)) = owners.get_mut(g.owner) else {
            continue;
        };
        let v = vel.map_or(Vec2::ZERO, |v| v.0);
        let speed_m = v.length() / PX_PER_M;
        let moving = (speed_m / 3.0).clamp(0.0, 1.0);
        let screen_v = basis.world_to_screen(v);
        let screen_vx = screen_v.x / screen_v.length().max(1e-3);
        let state = enemy.map(|e| e.state).or(pose.map(|p| p.0));
        let windup = state == Some(EnemyState::Windup);
        let ts = t + g.seed;

        // (footfalls per metre, bob px, lean rad, side-rock rad)
        let (per_m, bob_amp, lean_amp, rock) = match g.style {
            GaitStyle::Walk => (0.9, m(0.16), 0.07, 0.03),
            GaitStyle::Stomp => (0.35, m(0.3), 0.05, 0.06),
            GaitStyle::Skitter => (2.6, m(0.07), 0.1, 0.0),
            GaitStyle::Glide => (0.0, 0.0, 0.12, 0.0),
        };

        // Advance the shared stride; drop dust on each footfall.
        let mut phase = 0.0;
        if let Some(mut s) = stride {
            let before = s.phase.floor();
            s.phase += dt * speed_m * per_m;
            s.moving = moving;
            phase = s.phase;
            if s.phase.floor() != before
                && moving > 0.35
                && g.style != GaitStyle::Glide
                && otf.translation.truncate().distance(cam_pos) < m(DUST_RANGE)
            {
                fx.write(Fx::Footstep {
                    pos: otf.translation.truncate(),
                    heavy: g.style == GaitStyle::Stomp,
                });
            }
        }
        // |sin| peaks mid-stride (body up), dips at each footfall.
        let step = (phase * std::f32::consts::PI).sin();

        let mut y = step.abs() * bob_amp * moving;
        let mut x = 0.0;
        let mut rot = -screen_vx * lean_amp * moving + step * rock * moving;
        let breathe = (ts * 2.1).sin() * 0.018 * (1.0 - moving * 0.7);
        let mut scale = Vec2::new(1.0 - breathe * 0.5, 1.0 + breathe);
        // Squash at each footfall, stretch mid-stride.
        let impact = (1.0 - step.abs()).powi(4) * moving;
        scale *= Vec2::new(1.0 + 0.04 * impact, 1.0 - 0.05 * impact);
        match g.style {
            GaitStyle::Glide => {
                y = m(0.25) + (ts * 2.4).sin() * m(0.15);
                rot += (ts * 1.3).sin() * 0.04;
            }
            GaitStyle::Skitter if moving > 0.05 => x = (ts * 41.0).sin() * m(0.04),
            _ => {}
        }
        if windup {
            // Anticipation: crouch, lean back, tremble.
            scale = Vec2::new(1.08, 0.88);
            x = (ts * 70.0).sin() * m(0.05);
            rot = rot * 0.3 + 0.06;
        }
        if let Some(p) = pulse {
            // Hit flinch: squash and rock back, decaying with the pulse.
            let k = (p.0 / 0.12).clamp(0.0, 1.0);
            scale *= Vec2::new(1.0 + 0.1 * k, 1.0 - 0.14 * k);
            rot += 0.16 * k * if g.seed.fract() > 0.5 { 1.0 } else { -1.0 };
        }
        tf.translation.x = x;
        tf.translation.y = y;
        tf.rotation = Quat::from_rotation_z(rot);
        tf.scale = scale.extend(1.0);
    }
}

pub fn limbs(
    time: Res<Time>,
    owners: Query<(Option<&Stride>, Option<&Enemy>, Option<&PoseState>)>,
    mut q: Query<(&mut Limb, &mut Transform)>,
) {
    let dt = time.delta_secs();
    let t = time.elapsed_secs();
    for (mut limb, mut tf) in &mut q {
        let Ok((stride, enemy, pose)) = owners.get(limb.owner) else {
            continue;
        };
        let s = stride.copied().unwrap_or_default();
        let swing = ((s.phase + limb.offset) * std::f32::consts::PI).sin() * limb.swing * s.moving;
        let state = enemy.map(|e| e.state).or(pose.map(|p| p.0));
        let (target, rate) = match limb.role {
            LimbRole::Leg => (if state == Some(EnemyState::Windup) { 0.0 } else { swing }, 30.0),
            LimbRole::Arm => (swing + (t * 1.4 + limb.offset * 2.0).sin() * 0.05, 20.0),
            LimbRole::Strike { raise } => match state {
                // Slow, heavy raise...
                Some(EnemyState::Windup) => (raise, 7.0),
                // ...then a fast slam that overshoots past rest.
                Some(EnemyState::Recover) => (-raise * 0.12, 32.0),
                _ => (swing + (t * 1.2 + limb.offset * 2.0).sin() * 0.04, 12.0),
            },
        };
        let k = 1.0 - (-rate * dt).exp();
        limb.angle += (target - limb.angle) * k;
        tf.rotation = Quat::from_rotation_z(limb.angle);
    }
}

pub fn facings(
    time: Res<Time>,
    basis: Res<ViewBasis>,
    owners: Query<(Option<&Enemy>, Option<&Player>, Option<&LinearVelocity>)>,
    mut q: Query<(&mut Facing, &mut Transform)>,
) {
    let k = 1.0 - (-10.0 * time.delta_secs()).exp();
    for (mut f, mut tf) in &mut q {
        let Ok((enemy, player, vel)) = owners.get(f.owner) else {
            continue;
        };
        let dir = enemy
            .map(|e| e.facing)
            .or(player.map(|p| p.aim))
            .or(vel.map(|v| v.0))
            .unwrap_or(Vec2::X);
        let screen = basis.world_to_screen(dir);
        if screen.length_squared() > 1e-6 {
            let target = (screen.x / screen.length()).clamp(-1.0, 1.0);
            f.s += (target - f.s) * k;
        }
        tf.translation.x = f.s * f.reach;
    }
}

pub fn sways(time: Res<Time>, mut q: Query<(&Sway, &mut Transform)>) {
    let t = time.elapsed_secs();
    for (s, mut tf) in &mut q {
        // Two detuned sines read as wind gusts rather than a metronome.
        let w = (t * s.freq + s.phase).sin() + 0.35 * (t * s.freq * 2.3 + s.phase * 1.7).sin();
        tf.rotation = Quat::from_rotation_z(w * s.amp * 0.75);
    }
}

pub fn hovers(time: Res<Time>, mut q: Query<(&Hover, &mut Transform)>) {
    let t = time.elapsed_secs();
    for (h, mut tf) in &mut q {
        tf.translation.y = h.base + (t * h.freq + h.phase).sin() * h.amp;
    }
}

pub fn glow_pulses(time: Res<Time>, q: Query<&GlowPulse>, mut mats: ResMut<Assets<ColorMaterial>>) {
    let t = time.elapsed_secs();
    for g in &q {
        let w = 0.5 + 0.5 * (t * g.freq + g.phase).sin();
        let k = g.lo + (g.hi - g.lo) * w;
        if let Some(mut mat) = mats.get_mut(&g.mat) {
            mat.color = Color::linear_rgba(g.base.red * k, g.base.green * k, g.base.blue * k, g.base.alpha);
        }
    }
}
