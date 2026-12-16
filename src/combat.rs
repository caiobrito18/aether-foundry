//! Firing, projectiles, unified hit resolution, detonations.
//!
//! Trees, ore, base walls and enemies all go through the *same* path:
//! `ForceVector` → `MaterialResistance::evaluate` → damage + (maybe) yield.

use aether_core::force::{Channel, ForceVector, HitOutcome, MaterialResistance};
use aether_core::frame::FireResult;
use aether_core::grid::{Emission, EmitterKind, Trigger};
use avian2d::prelude::*;
use bevy::prelude::*;

use crate::machines::{BuildState, HarvestedBy, Machine};
use crate::enemy::{Enemy, Resonance};
use crate::gfx::Fx;
use crate::items::{Item, spawn_pickup};
use crate::player::{Loadout, PLAYER_RADIUS, Player};
use crate::world::{PlayerBuilt, Harvestable, Wall, WorldRng, spawn_floater};
use crate::{GameSet, Layer};

#[derive(Component)]
pub struct Health {
    pub hp: f32,
    pub max_hp: f32,
    pub material: MaterialResistance,
}

impl Health {
    pub fn new(hp: f32, material: MaterialResistance) -> Self {
        Self { hp, max_hp: hp, material }
    }
}

#[derive(Component)]
pub struct Projectile {
    pub force: ForceVector,
    pub kind: EmitterKind,
    pub life: f32,
    pub ricochets: u32,
    /// Harmonic Frequency Keys: phase through player-built walls.
    pub phase_player_built: bool,
    pub pierce: u32,
    pub hit: Vec<Entity>,
}

/// Bare hands: 2 Kinetic (GDD §3).
pub const BARE_HANDS: ForceVector = ForceVector::new(2.0, 0.0, 0.0, 0.0);

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, player_fire.in_set(GameSet::Simulate)).add_systems(
            Update,
            (projectile_hits, projectile_lifetime, deaths).chain().in_set(GameSet::Resolve),
        );
    }
}

fn emitter_cooldown(kind: EmitterKind) -> f32 {
    match kind {
        EmitterKind::Bolt => 0.22,
        EmitterKind::Disc => 0.45,
        EmitterKind::Torch => 0.10,
        EmitterKind::Ram => 0.55,
    }
}

/// HDR (>1) projectile color so bloom makes shots glow.
fn projectile_color(f: &ForceVector) -> Color {
    let c = channel_color(f).to_linear();
    let k = 2.2 + (f.total() / 60.0).min(3.0);
    Color::linear_rgb(c.red * k, c.green * k, c.blue * k)
}

pub fn channel_color(f: &ForceVector) -> Color {
    match f.dominant() {
        Channel::Kinetic => Color::srgb(1.0, 0.95, 0.6),
        Channel::Thermal => Color::srgb(1.0, 0.45, 0.15),
        Channel::Severing => Color::srgb(0.6, 0.95, 1.0),
        Channel::Concussive => Color::srgb(0.75, 0.5, 1.0),
    }
}

#[allow(clippy::too_many_arguments)]
fn player_fire(
    mut commands: Commands,
    mouse: Res<ButtonInput<MouseButton>>,
    mut loadout: ResMut<Loadout>,
    mut resonance: ResMut<Resonance>,
    mut rng: ResMut<WorldRng>,
    build: Res<BuildState>,
    mut player: Single<(&mut Player, &Transform)>,
    mut targets: Query<(Entity, &Transform, &mut Health), Without<Player>>,
    mut fx: MessageWriter<Fx>,
) {
    let (ref mut p, tf) = *player;
    let trigger = if mouse.pressed(MouseButton::Left) {
        Trigger::Primary
    } else if mouse.pressed(MouseButton::Right) {
        Trigger::Secondary
    } else {
        return;
    };
    if p.fire_cooldown > 0.0 || build.active {
        return;
    }
    let origin = tf.translation.truncate();
    let jitter = rng.range(-1.0, 1.0) * p.trauma.aim_jitter_deg().to_radians();
    let aim = Vec2::from_angle(jitter).rotate(p.aim);

    let Some(chassis) = loadout.active_mut() else {
        // Bare-handed: a punch is just a tiny, very short-lived ram packet.
        if trigger == Trigger::Primary {
            spawn_projectile(&mut commands, origin, aim, BARE_HANDS, EmitterKind::Ram, 1.0, false);
            p.fire_cooldown = 0.4;
        }
        return;
    };

    let harmonic = chassis.spec.harmonic_keys;
    let profile = chassis.profile(trigger).clone();
    let result = chassis.fire(trigger);
    let cooldown = profile
        .emissions
        .iter()
        .map(|e| emitter_cooldown(e.kind))
        .fold(0.12f32, f32::max);

    match result {
        FireResult::Fired { damage_mult } => {
            let color = channel_color(&profile.total_force());
            fx.write(Fx::Muzzle { pos: origin + aim * 26.0, dir: aim, color });
            spawn_emissions(&mut commands, origin, aim, &profile.emissions, damage_mult, harmonic);
            resonance.0 += profile.emitted_pressure() * 0.15;
            p.fire_cooldown = cooldown;
            if profile.bleed() > 0.0 {
                spawn_floater(&mut commands, origin, format!("BLEED -{:.0}", profile.bleed()), Color::srgb(1.0, 0.3, 0.3));
            }
        }
        FireResult::LockedOut => {
            spawn_floater(&mut commands, origin, "THERMAL LOCKOUT".into(), Color::srgb(0.7, 0.85, 1.0));
            fx.write(Fx::Steam { pos: origin + aim * 20.0 });
            p.fire_cooldown = 0.3;
        }
        FireResult::StillLocked => {}
        FireResult::Detonated { damage_mult, blast } => {
            // The amplified shot still goes out at full power...
            spawn_emissions(&mut commands, origin, aim, &profile.emissions, damage_mult, harmonic);
            resonance.0 += blast;
            // ...while the frame explodes in-hand.
            let dead = loadout.remove_active().expect("active frame exists");
            let seed = (origin.x.to_bits() as u64) << 32 | origin.y.to_bits() as u64;
            let salvage = dead.salvage(seed, 0.6);
            let lost = dead.parts().len() - salvage.len();
            let radius = detonate(&mut commands, origin, blast, &mut targets);
            fx.write(Fx::Explosion { pos: origin, radius });
            let self_dmg = (blast * 0.6).max(8.0);
            p.hp -= self_dmg;
            p.trauma.add();
            scatter(&mut commands, origin, salvage.into_iter().map(Item::from_tile), &mut rng);
            spawn_floater(
                &mut commands,
                origin,
                format!("DETONATION! -{self_dmg:.0} HP, {lost} parts destroyed"),
                Color::srgb(1.0, 0.25, 0.1),
            );
            p.fire_cooldown = 0.5;
        }
        FireResult::Cracked => {
            let dead = loadout.remove_active().expect("active frame exists");
            scatter(&mut commands, origin, dead.parts().into_iter().map(Item::from_tile), &mut rng);
            spawn_floater(&mut commands, origin, "Frame cracked - parts intact".into(), Color::srgb(1.0, 0.7, 0.3));
            p.fire_cooldown = 0.5;
        }
        FireResult::Dead => {
            spawn_floater(&mut commands, origin, "No output - wire it (Tab)".into(), Color::srgb(0.8, 0.8, 0.8));
            p.fire_cooldown = 0.6;
        }
    }
}

fn scatter(
    commands: &mut Commands,
    origin: Vec2,
    items: impl Iterator<Item = Item>,
    rng: &mut WorldRng,
) {
    for item in items {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let r = rng.range(40.0, 110.0);
        spawn_pickup(commands, origin + Vec2::from_angle(a) * r, item);
    }
}

/// Fan multiple emissions; a Range Lens' spread splits an emission into pellets.
fn spawn_emissions(
    commands: &mut Commands,
    origin: Vec2,
    aim: Vec2,
    emissions: &[Emission],
    mult: f32,
    harmonic: bool,
) {
    let n = emissions.len();
    let fan = 12f32.to_radians() * (n.saturating_sub(1)) as f32;
    for (i, e) in emissions.iter().enumerate() {
        let base = if n > 1 { -fan / 2.0 + fan * i as f32 / (n - 1) as f32 } else { 0.0 };
        let pellets = 1 + (e.spread_deg / 25.0).round() as usize;
        let spread = e.spread_deg.to_radians();
        let pellet_force = if pellets > 1 { 0.7 } else { 1.0 };
        for j in 0..pellets {
            let off = if pellets > 1 { -spread / 2.0 + spread * j as f32 / (pellets - 1) as f32 } else { 0.0 };
            let dir = Vec2::from_angle(base + off).rotate(aim);
            spawn_projectile(commands, origin, dir, e.force * (mult * pellet_force), e.kind, e.range, harmonic);
        }
    }
}

pub fn spawn_projectile(
    commands: &mut Commands,
    origin: Vec2,
    dir: Vec2,
    force: ForceVector,
    kind: EmitterKind,
    range: f32,
    harmonic: bool,
) {
    // (speed, base life, radius, ricochets, pierce)
    let (speed, life, radius, ricochets, pierce) = match kind {
        EmitterKind::Bolt => (720.0, 0.65, 4.0, 0, 0),
        EmitterKind::Disc => (460.0, 1.5, 8.0, 3, 3),
        EmitterKind::Torch => (320.0, 0.28, 10.0, 0, 6),
        EmitterKind::Ram => (700.0, 0.06, 15.0, 0, 6),
    };
    let size = match kind {
        EmitterKind::Bolt => Vec2::new(12.0, 4.0),
        _ => Vec2::splat(radius * 2.0),
    };
    let start = origin + dir * (PLAYER_RADIUS + radius + 2.0);
    commands.spawn((
        Projectile { force, kind, life: life * range, ricochets, phase_player_built: harmonic, pierce, hit: vec![] },
        Sprite::from_color(projectile_color(&force), size),
        Transform::from_translation(start.extend(6.0)).with_rotation(Quat::from_rotation_z(dir.to_angle())),
        RigidBody::Dynamic,
        Collider::circle(radius),
        Sensor,
        Mass(0.1),
        AngularInertia(0.1),
        LockedAxes::ROTATION_LOCKED,
        LinearVelocity(dir * speed),
        CollisionEventsEnabled,
        CollisionLayers::new(Layer::Projectile, [Layer::World, Layer::Enemy]),
    ));
}

/// Apply one hit of `force` to a target. Returns the outcome for feedback.
pub fn apply_hit(health: &mut Health, harvest: Option<&mut Harvestable>, force: &ForceVector) -> HitOutcome {
    let outcome = health.material.evaluate(force);
    let dmg = outcome.damage();
    health.hp -= dmg;
    if let Some(h) = harvest {
        match outcome {
            HitOutcome::Pure { .. } => h.pure_weight += dmg,
            HitOutcome::Overkill { slag_fraction, .. } => h.slag_weight += dmg * slag_fraction,
            HitOutcome::Deflected => {}
        }
        h.total_weight += dmg;
    }
    outcome
}

#[allow(clippy::type_complexity)]
fn projectile_hits(
    mut commands: Commands,
    mut events: MessageReader<CollisionStart>,
    mut projectiles: Query<(&mut Projectile, &Transform, &mut LinearVelocity), Without<Enemy>>,
    walls: Query<(&Wall, &Transform), Without<Projectile>>,
    player_built: Query<(), With<PlayerBuilt>>,
    mut targets: Query<
        (&mut Health, Option<&mut Harvestable>, &Transform, Option<&mut LinearVelocity>),
        Without<Projectile>,
    >,
    mut fx: MessageWriter<Fx>,
) {
    for ev in events.read() {
        let (proj_e, other) = if projectiles.contains(ev.collider1) {
            (ev.collider1, ev.collider2)
        } else if projectiles.contains(ev.collider2) {
            (ev.collider2, ev.collider1)
        } else {
            continue;
        };
        let Ok((mut proj, ptf, mut pvel)) = projectiles.get_mut(proj_e) else { continue };
        if proj.life <= 0.0 || proj.hit.contains(&other) {
            continue;
        }
        let ppos = ptf.translation.truncate();

        if let Ok((wall, wtf)) = walls.get(other) {
            if proj.ricochets > 0 {
                proj.ricochets -= 1;
                let local = ppos - wtf.translation.truncate();
                let n = if (local.x / wall.half.x).abs() > (local.y / wall.half.y).abs() {
                    Vec2::new(local.x.signum(), 0.0)
                } else {
                    Vec2::new(0.0, local.y.signum())
                };
                let v = pvel.0;
                pvel.0 = v - 2.0 * v.dot(n) * n;
            } else {
                proj.life = 0.0;
            }
            continue;
        }
        if proj.phase_player_built && player_built.contains(other) {
            continue;
        }
        let Ok((mut health, harvest, ttf, tvel)) = targets.get_mut(other) else { continue };
        let force = proj.force;
        let is_node = harvest.is_some();
        let outcome = apply_hit(&mut health, harvest.map(|h| h.into_inner()), &force);
        let tpos = ttf.translation.truncate();
        match outcome {
            HitOutcome::Deflected => {
                spawn_floater(&mut commands, tpos, "DEFLECTED".into(), Color::srgb(0.6, 0.6, 0.6));
                fx.write(Fx::Deflect { pos: ppos });
            }
            HitOutcome::Pure { damage } => {
                let c = if is_node { Color::srgb(0.5, 1.0, 0.5) } else { Color::WHITE };
                spawn_floater(&mut commands, tpos, format!("{damage:.0}"), c);
            }
            HitOutcome::Overkill { damage, .. } => {
                spawn_floater(&mut commands, tpos, format!("{damage:.0} SLAG"), Color::srgb(1.0, 0.55, 0.2));
            }
        }
        if outcome != HitOutcome::Deflected {
            fx.write(Fx::Hit { pos: ppos, color: channel_color(&force), strength: outcome.damage(), target: other });
        }
        // Concussive + some kinetic → knockback on anything that can move.
        if let Some(mut v) = tvel {
            let push = force.concussive * 9.0 + force.kinetic * 1.5;
            v.0 += pvel.0.normalize_or_zero() * push;
        }
        proj.hit.push(other);
        if proj.pierce == 0 || outcome == HitOutcome::Deflected {
            proj.life = 0.0;
        } else {
            proj.pierce -= 1;
        }
    }
}

fn projectile_lifetime(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut Projectile, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (e, mut p, mut sprite) in &mut q {
        p.life -= dt;
        if p.kind == EmitterKind::Torch {
            sprite.color.set_alpha((p.life * 4.0).clamp(0.0, 1.0));
        }
        if p.life <= 0.0 {
            commands.entity(e).despawn();
        }
    }
}

/// Catastrophic detonation: concussive + thermal blast against everything nearby.
fn detonate(
    _commands: &mut Commands,
    origin: Vec2,
    blast: f32,
    targets: &mut Query<(Entity, &Transform, &mut Health), Without<Player>>,
) -> f32 {
    let radius = 90.0 + blast.sqrt() * 12.0;
    for (_, tf, mut h) in targets.iter_mut() {
        let d = tf.translation.truncate().distance(origin);
        if d < radius {
            let falloff = 1.0 - d / radius;
            let f = ForceVector::new(0.0, blast * 0.8, 0.0, blast * 1.2) * falloff;
            // Blasts vaporize nodes (no yield tracking) — they just destroy.
            h.hp -= h.material.evaluate(&f).damage();
        }
    }
    radius
}

type Dying<'a> = (Entity, &'a Health, &'a Transform, Option<&'a Harvestable>, Option<&'a Enemy>, Option<&'a HarvestedBy>);

/// Generic deaths (machines handle their own in `machines::machine_deaths`).
pub fn deaths(
    mut commands: Commands,
    mut rng: ResMut<WorldRng>,
    q: Query<Dying, Without<Machine>>,
    mut machines: Query<&mut Machine>,
    mut fx: MessageWriter<Fx>,
) {
    for (e, h, tf, harvest, enemy, by) in &q {
        if h.hp > 0.0 {
            continue;
        }
        let pos = tf.translation.truncate();
        let chip = match (harvest, enemy) {
            (Some(n), _) => n.pure.color(),
            (_, Some(_)) => Color::srgb(0.9, 0.3, 0.25),
            _ => Color::srgb(0.5, 0.55, 0.6),
        };
        fx.write(Fx::Burst { pos, color: chip, count: 16 });
        if let Some(node) = harvest {
            let drops = node.drops();
            if drops.is_empty() {
                spawn_floater(&mut commands, pos, format!("{} vaporized", node.kind.name()), Color::srgb(0.6, 0.4, 0.3));
            }
            // Drill-harvested nodes deposit straight into the drill's buffer.
            match by.and_then(|b| machines.get_mut(b.0).ok()) {
                Some(mut m) => {
                    for d in drops {
                        if let Item::Raw(r, n) = d {
                            *m.output.entry(r).or_default() += n;
                        }
                    }
                }
                None => scatter(&mut commands, pos, drops.into_iter(), &mut rng),
            }
        }
        if let Some(enemy) = enemy {
            scatter(&mut commands, pos, enemy.loot(&mut rng).into_iter(), &mut rng);
        }
        commands.entity(e).despawn();
    }
}
