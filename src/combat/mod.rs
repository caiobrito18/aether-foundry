//! Tools, compile-on-edit, and the one firing pipeline shared by handheld
//! frames and automated machines.
//!
//! * Any tool = `Tool` + [`ChassisGrid`] + [`CompiledTool`] + [`FrameState`].
//!   Handheld frames add [`Carried`]; machines add [`AutomatedExtractor`].
//! * [`compile_tools`] re-bakes `CompiledTool` only when `Changed<ChassisGrid>`.
//! * Pulling a trigger (mouse button or an extractor's 3 s timer) writes a
//!   [`FireTool`] message. [`fire_tool`] is the single system that executes it.
//! * Every hit (beam, projectile, fist, blast, golem slam) is a [`Hit`] message,
//!   resolved by [`resolve_hits`] through `MaterialResistance::apply_hit`.

use aether_foundry::core::economy::{
    BARE_HANDS, NodeKind, Resource, Stockpile, automation, destruction_yield, golem,
};
use aether_foundry::core::force::{ForceVector, HitOutcome, MaterialResistance};
use aether_foundry::core::frame::{AfterFire, FireDecision, FrameKind, FrameState, blast};
use aether_foundry::core::grid::{ChassisGrid, CompiledTool, MuzzleKind, evaluate_grid};
use avian2d::prelude::*;
use bevy::prelude::*;

use crate::fx::{Floater, Fx};
use crate::ui::PointerOverUi;
use crate::world::golem::{Golem, Resonance};
use crate::world::pickups::{Pack, spawn_module_pickup};
use crate::world::player::{PLAYER_RADIUS_M, Player};
use crate::world::{ResourceNode, deplete_node};
use crate::{GameSet, Layer, m};

/// Marks an entity that owns a grid and fires through [`FireTool`].
#[derive(Component, Debug)]
#[require(CompiledTool)]
pub struct Tool;

/// A handheld frame in the player's pack.
#[derive(Component, Debug)]
pub struct Carried;

/// A machine that pulls its own trigger every [`automation::EXTRACTOR_INTERVAL`].
#[derive(Component, Debug)]
pub struct AutomatedExtractor {
    pub timer: Timer,
    /// Yield from nodes this machine broke; collected with F.
    pub hopper: Stockpile,
}

/// "Pull the trigger of `tool`." Written by player input and by machine timers.
#[derive(Message, Clone, Copy, Debug)]
pub struct FireTool {
    pub tool: Entity,
    pub origin: Vec2,
    pub dir: Vec2,
    /// Who is holding/hosting the tool (excluded from its own beams).
    pub shooter: Entity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitSource {
    Player,
    Machine(Entity),
    Blast,
    Golem(Entity),
}

/// One application of force to one target.
#[derive(Message, Clone, Copy, Debug)]
pub struct Hit {
    pub target: Entity,
    pub force: ForceVector,
    pub pos: Vec2,
    pub dir: Vec2,
    /// Extra knockback (m/s) on top of the force's concussive push.
    pub knockback: f32,
    pub source: HitSource,
}

#[derive(Component, Debug)]
pub struct Projectile {
    pub force: ForceVector,
    pub source: HitSource,
    pub life: f32,
}

pub const ARC_WELDER_RANGE_M: f32 = 7.5;
pub const LAUNCHER_SPEED_M: f32 = 45.0;
pub const LAUNCHER_LIFE: f32 = 1.1;
pub const PUNCH_RANGE_M: f32 = 1.8;
const FAN_DEG: f32 = 7.0;

/// Input-stage combat systems (ordered after UI hover tracking).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CombatInput;

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CompileCounter>()
            .init_resource::<PlayerPulls>()
            .add_message::<FireTool>()
            .add_message::<Hit>()
            .add_systems(
                Update,
                (player_trigger, interact)
                    .in_set(GameSet::Input)
                    .in_set(CombatInput),
            )
            .add_systems(Update, compile_tools.in_set(GameSet::Compile))
            .add_systems(Update, fire_tool.in_set(GameSet::Fire))
            .add_systems(
                Update,
                (projectile_hits, resolve_hits)
                    .chain()
                    .in_set(GameSet::Resolve),
            )
            .add_systems(
                FixedUpdate,
                (extractor_timers, projectile_life, tick_frames),
            );
    }
}

/// Spawn a tool entity. Pass a pre-wired grid or start empty.
pub fn spawn_tool(commands: &mut Commands, frame: FrameKind, grid: Option<ChassisGrid>) -> Entity {
    commands
        .spawn((
            Tool,
            grid.unwrap_or_else(|| ChassisGrid::new(frame)),
            FrameState::new(frame),
        ))
        .id()
}

pub fn spawn_carried_frame(commands: &mut Commands, frame: FrameKind) -> Entity {
    let e = spawn_tool(commands, frame, None);
    commands.entity(e).insert(Carried);
    e
}

/// Deploy an extractor hovering over `vein_pos`, aimed straight down at it.
pub fn spawn_extractor(commands: &mut Commands, vein_pos: Vec2) -> Entity {
    let at = vein_pos + Vec2::Y * m(3.4);
    let e = spawn_tool(commands, FrameKind::Regulated, None);
    commands.entity(e).insert((
        AutomatedExtractor {
            timer: Timer::from_seconds(automation::EXTRACTOR_INTERVAL, TimerMode::Repeating),
            hopper: Stockpile::default(),
        },
        MaterialResistance::node(300.0, 0.0, None),
        Transform::from_translation(at.extend(2.0)),
        RigidBody::Static,
        Collider::rectangle(m(2.4), m(2.4)),
        CollisionLayers::new(Layer::Structure, [Layer::Player, Layer::Enemy]),
    ));
    e
}

/// Trigger pulls and punches the player has made (world fire). Lets tests prove
/// that clicks on the workbench never reach the world.
#[derive(Resource, Default, Debug)]
pub struct PlayerPulls(pub u64);

/// How many times any grid has been compiled. Lets tests prove that firing
/// never re-traverses a grid.
#[derive(Resource, Default, Debug)]
pub struct CompileCounter(pub u64);

/// Compile-on-edit: the only place a grid is ever traversed.
pub fn compile_tools(
    mut q: Query<(&ChassisGrid, &mut CompiledTool), Changed<ChassisGrid>>,
    mut count: ResMut<CompileCounter>,
) {
    for (grid, mut compiled) in &mut q {
        *compiled = evaluate_grid(grid);
        count.0 += 1;
    }
}

fn tick_frames(time: Res<Time>, mut frames: Query<&mut FrameState>) {
    for mut f in &mut frames {
        f.tick(time.delta_secs());
    }
}

fn trigger_cooldown(tool: &CompiledTool) -> f32 {
    tool.shots
        .iter()
        .map(|s| match s.muzzle {
            MuzzleKind::ArcWelder => 0.3,
            MuzzleKind::KineticLauncher => 0.55,
        })
        .fold(0.3, f32::max)
}

/// Mouse button -> FireTool for the equipped frame, or a bare-handed punch.
fn player_trigger(
    mouse: Res<ButtonInput<MouseButton>>,
    over_ui: Res<PointerOverUi>,
    spatial: SpatialQuery,
    mut player: Single<(Entity, &mut Player, &Transform)>,
    tools: Query<&CompiledTool>,
    mut fire: MessageWriter<FireTool>,
    mut hits: MessageWriter<Hit>,
    mut fx: MessageWriter<Fx>,
    mut pulls: ResMut<PlayerPulls>,
) {
    let (pe, ref mut p, tf) = *player;
    // UI pointer interactions block world clicks while hovering the workbench.
    if !mouse.pressed(MouseButton::Left) || over_ui.0 || p.cooldown > 0.0 {
        return;
    }
    let origin = tf.translation.truncate();
    pulls.0 += 1;
    match p.equipped.and_then(|e| tools.get(e).ok().map(|t| (e, t))) {
        Some((tool, compiled)) => {
            fire.write(FireTool {
                tool,
                origin,
                dir: p.aim,
                shooter: pe,
            });
            p.cooldown = trigger_cooldown(compiled);
        }
        None => {
            // Bare hands: short ray, 2 kinetic.
            p.cooldown = 0.35;
            let start = origin + p.aim * m(PLAYER_RADIUS_M * 0.5);
            fx.write(Fx::Punch {
                pos: start + p.aim * m(PUNCH_RANGE_M * 0.6),
                dir: p.aim,
            });
            if let Ok(dir) = Dir2::new(p.aim)
                && let Some(hit) =
                    spatial.cast_ray(start, dir, m(PUNCH_RANGE_M), true, &world_filter(pe))
            {
                hits.write(Hit {
                    target: hit.entity,
                    force: BARE_HANDS,
                    pos: start + p.aim * hit.distance,
                    dir: p.aim,
                    knockback: 0.0,
                    source: HitSource::Player,
                });
            }
        }
    }
}

/// F at an extractor empties its hopper into the pack.
fn interact(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut pack: ResMut<Pack>,
    player: Single<&Transform, With<Player>>,
    mut extractors: Query<(&mut AutomatedExtractor, &Transform)>,
) {
    if !keys.just_pressed(KeyCode::KeyF) {
        return;
    }
    let p = player.translation.truncate();
    for (mut ex, tf) in &mut extractors {
        if tf.translation.truncate().distance(p) < m(5.0) {
            let items: Vec<(Resource, u32)> = ex
                .hopper
                .0
                .iter()
                .filter(|(_, n)| **n > 0)
                .map(|(r, n)| (*r, *n))
                .collect();
            ex.hopper = Stockpile::default();
            let text = if items.is_empty() {
                "Hopper empty".to_string()
            } else {
                items
                    .iter()
                    .map(|(r, n)| format!("+{n} {}", r.name()))
                    .collect::<Vec<_>>()
                    .join("  ")
            };
            for (r, n) in items {
                pack.add_resource(r, n);
            }
            commands.spawn(Floater::bundle(
                tf.translation.truncate(),
                text,
                Color::srgb(0.9, 0.95, 0.7),
            ));
        }
    }
}

/// Machines pull their trigger on a fixed cadence, downward, through FireTool.
fn extractor_timers(
    time: Res<Time>,
    mut q: Query<(Entity, &mut AutomatedExtractor, &Transform)>,
    mut fire: MessageWriter<FireTool>,
) {
    for (e, mut ex, tf) in &mut q {
        if ex.timer.tick(time.delta()).just_finished() {
            fire.write(FireTool {
                tool: e,
                origin: tf.translation.truncate(),
                dir: Vec2::NEG_Y,
                shooter: e,
            });
        }
    }
}

/// Beams and punches hit nodes and enemies, never the shooter or structures.
fn world_filter(shooter: Entity) -> SpatialQueryFilter {
    SpatialQueryFilter::from_excluded_entities([shooter]).with_mask([Layer::Node, Layer::Enemy])
}

/// THE firing pipeline. Handheld frames and extractors both end up here.
fn fire_tool(
    mut commands: Commands,
    mut requests: MessageReader<FireTool>,
    spatial: SpatialQuery,
    mut tools: Query<(
        &mut FrameState,
        &CompiledTool,
        &ChassisGrid,
        Has<AutomatedExtractor>,
    )>,
    mut player: Single<(Entity, &mut Player, &Transform, &mut LinearVelocity)>,
    bodies: Query<(Entity, &Transform), (With<MaterialResistance>, Without<Player>)>,
    mut resonance: ResMut<Resonance>,
    mut hits: MessageWriter<Hit>,
    mut fx: MessageWriter<Fx>,
) {
    for req in requests.read() {
        let Ok((mut frame, compiled, grid, is_machine)) = tools.get_mut(req.tool) else {
            continue;
        };
        let decision = frame.pull_trigger(compiled);
        let source = if is_machine {
            HitSource::Machine(req.tool)
        } else {
            HitSource::Player
        };

        let FireDecision::Fire { force_mult, after } = decision else {
            if !is_machine {
                let msg = match decision {
                    FireDecision::Locked { remaining } => format!("LOCKED {remaining:.1}s"),
                    FireDecision::NoOutput => "No output - wire it (Tab)".into(),
                    _ => "Frame destroyed".into(),
                };
                commands.spawn(Floater::bundle(
                    req.origin + Vec2::Y * m(2.5),
                    msg,
                    Color::srgb(0.75, 0.8, 0.9),
                ));
            }
            continue;
        };

        // Spawn every pre-baked shot: no grid traversal here.
        let n = compiled.shots.len();
        for (i, shot) in compiled.shots.iter().enumerate() {
            let fan = if n > 1 {
                (i as f32 - (n - 1) as f32 / 2.0) * FAN_DEG.to_radians()
            } else {
                0.0
            };
            let dir = Vec2::from_angle(fan).rotate(req.dir);
            let force = shot.force * force_mult;
            let start = req.origin + dir * m(1.2);
            let color = crate::fx::force_color(&force);
            fx.write(Fx::Muzzle {
                pos: start,
                dir,
                color,
            });
            match shot.muzzle {
                MuzzleKind::ArcWelder => {
                    let range = m(ARC_WELDER_RANGE_M);
                    let filter = world_filter(req.shooter);
                    let hit = Dir2::new(dir)
                        .ok()
                        .and_then(|d| spatial.cast_ray(start, d, range, true, &filter));
                    let end = start + dir * hit.map_or(range, |h| h.distance);
                    fx.write(Fx::Beam {
                        from: start,
                        to: end,
                        color,
                        power: force.total(),
                    });
                    if let Some(h) = hit {
                        hits.write(Hit {
                            target: h.entity,
                            force,
                            pos: end,
                            dir,
                            knockback: 0.0,
                            source,
                        });
                    }
                }
                MuzzleKind::KineticLauncher => {
                    commands.spawn((
                        Projectile {
                            force,
                            source,
                            life: LAUNCHER_LIFE,
                        },
                        Transform::from_translation(start.extend(6.0))
                            .with_rotation(Quat::from_rotation_z(dir.to_angle())),
                        RigidBody::Dynamic,
                        Collider::circle(m(0.35)),
                        Sensor,
                        SweptCcd::default(),
                        Mass(0.1),
                        AngularInertia(0.01),
                        LockedAxes::ROTATION_LOCKED,
                        LinearVelocity(dir * m(LAUNCHER_SPEED_M)),
                        CollisionEventsEnabled,
                        CollisionLayers::new(Layer::Projectile, [Layer::Node, Layer::Enemy]),
                        crate::fx::ProjectileLook(color),
                    ));
                }
            }
        }

        if is_machine {
            resonance.level += automation::resonance_for_pull(compiled.shot_pressure());
            resonance.source = Some(req.tool);
        }

        match after {
            AfterFire::Clean => {}
            AfterFire::Lockout => {
                fx.write(Fx::Steam { pos: req.origin });
                commands.spawn(Floater::bundle(
                    req.origin + Vec2::Y * m(2.5),
                    "THERMAL LOCKOUT".into(),
                    Color::srgb(0.7, 0.85, 1.0),
                ));
            }
            AfterFire::SelfDamage(d) => {
                commands.spawn(Floater::bundle(
                    req.origin + Vec2::Y * m(2.5),
                    format!("FRAME -{d:.0}"),
                    Color::srgb(1.0, 0.55, 0.3),
                ));
            }
            AfterFire::Detonate { blast: b } => {
                let (_, p, ptf, pvel) = &mut *player;
                detonate(
                    &mut commands,
                    req,
                    grid,
                    b,
                    &bodies,
                    (&mut **p, ptf, &mut **pvel),
                    &mut hits,
                    &mut fx,
                );
            }
        }
    }
}

/// Catastrophic detonation: frame gone, radial blast, every module scattered.
fn detonate(
    commands: &mut Commands,
    req: &FireTool,
    grid: &ChassisGrid,
    blast_amount: f32,
    bodies: &Query<(Entity, &Transform), (With<MaterialResistance>, Without<Player>)>,
    player: (&mut Player, &Transform, &mut LinearVelocity),
    hits: &mut MessageWriter<Hit>,
    fx: &mut MessageWriter<Fx>,
) {
    let origin = req.origin;
    let radius = m(blast::RADIUS_M);
    fx.write(Fx::Explosion {
        pos: origin,
        radius,
    });

    // Blast every material body in range through the shared hit path.
    for (e, tf) in bodies {
        let pos = tf.translation.truncate();
        let d = pos.distance(origin);
        if d < radius && e != req.tool {
            let dir = (pos - origin).normalize_or_zero();
            hits.write(Hit {
                target: e,
                force: blast::force_at(blast_amount, d / crate::PX_PER_M),
                pos,
                dir,
                knockback: blast::KNOCKBACK * (1.0 - d / radius),
                source: HitSource::Blast,
            });
        }
    }

    // The wielder (or anyone standing next to an exploding machine) eats the backblast.
    let (p, ptf, pvel) = player;
    let ppos = ptf.translation.truncate();
    let d = ppos.distance(origin);
    if d < radius {
        let falloff = 1.0 - d / radius;
        let dmg = blast::wielder_damage(blast_amount) * falloff.max(0.3);
        p.hp -= dmg;
        let away = if d > 1.0 {
            (ppos - origin) / d
        } else {
            -req.dir
        };
        pvel.0 += away * m(blast::KNOCKBACK) * falloff.max(0.5);
        fx.write(Fx::PlayerHurt { amount: dmg });
    }
    if p.equipped == Some(req.tool) {
        p.equipped = None;
    }

    // Scatter every installed module as a physical pickup.
    let mut k = 0.0;
    for (_, module) in grid.modules() {
        let fling = Vec2::from_angle(k * 2.399).rotate(Vec2::X) * m(10.0 + (k * 3.7) % 8.0);
        spawn_module_pickup(commands, module.kind, origin, fling);
        k += 1.0;
    }
    commands.entity(req.tool).despawn();
    commands.spawn(Floater::bundle(
        origin + Vec2::Y * m(3.0),
        "CATASTROPHIC DETONATION".into(),
        Color::srgb(1.0, 0.3, 0.1),
    ));
}

fn projectile_life(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut Projectile)>,
) {
    for (e, mut p) in &mut q {
        p.life -= time.delta_secs();
        if p.life <= 0.0 {
            commands.entity(e).despawn();
        }
    }
}

/// Launcher projectiles stop at the first thing they touch.
fn projectile_hits(
    mut commands: Commands,
    mut events: MessageReader<CollisionStart>,
    mut projectiles: Query<(&mut Projectile, &Transform, &LinearVelocity)>,
    mut hits: MessageWriter<Hit>,
) {
    for ev in events.read() {
        let (pe, other) = if projectiles.contains(ev.collider1) {
            (ev.collider1, ev.collider2)
        } else if projectiles.contains(ev.collider2) {
            (ev.collider2, ev.collider1)
        } else {
            continue;
        };
        let Ok((mut p, tf, v)) = projectiles.get_mut(pe) else {
            continue;
        };
        if p.life <= 0.0 {
            continue;
        }
        p.life = 0.0;
        hits.write(Hit {
            target: other,
            force: p.force,
            pos: tf.translation.truncate(),
            dir: v.0.normalize_or_zero(),
            knockback: 0.0,
            source: p.source,
        });
        commands.entity(pe).try_despawn();
    }
}

/// The single hit-resolution path for every source and every target.
fn resolve_hits(
    mut commands: Commands,
    mut hits: MessageReader<Hit>,
    mut pack: ResMut<Pack>,
    mut targets: Query<(
        &mut MaterialResistance,
        Option<&mut ResourceNode>,
        Option<&mut LinearVelocity>,
        Option<&ChassisGrid>,
        Has<Golem>,
        Has<AutomatedExtractor>,
    )>,
    mut extractors: Query<&mut AutomatedExtractor>,
    mut fx: MessageWriter<Fx>,
) {
    let mut deposits: Vec<(Entity, Resource, u32)> = vec![];
    for hit in hits.read() {
        let Ok((mut mat, node, vel, grid, is_golem, is_machine)) = targets.get_mut(hit.target)
        else {
            continue;
        };
        if mat.is_destroyed() || node.as_ref().is_some_and(|n| !n.is_available()) {
            continue;
        }
        let report = mat.apply_hit(&hit.force);
        match report.outcome {
            HitOutcome::Deflected => {
                fx.write(Fx::Deflect {
                    pos: hit.pos,
                    dir: hit.dir,
                });
                if hit.source != HitSource::Blast {
                    commands.spawn(Floater::bundle(
                        hit.pos,
                        "DEFLECT".into(),
                        Color::srgb(0.65, 0.65, 0.7),
                    ));
                }
            }
            HitOutcome::PureYield => {
                fx.write(Fx::Hit {
                    pos: hit.pos,
                    target: hit.target,
                    color: crate::fx::force_color(&hit.force),
                    power: report.damage,
                });
                commands.spawn(Floater::bundle(
                    hit.pos,
                    format!("{:.0}", report.damage),
                    Color::srgb(0.95, 0.95, 0.9),
                ));
            }
            HitOutcome::OverkillSlag => {
                fx.write(Fx::Hit {
                    pos: hit.pos,
                    target: hit.target,
                    color: Color::srgb(1.0, 0.5, 0.2),
                    power: report.damage,
                });
                commands.spawn(Floater::bundle(
                    hit.pos,
                    format!("{:.0} OVERKILL", report.damage),
                    Color::srgb(1.0, 0.55, 0.2),
                ));
            }
        }
        if report.outcome != HitOutcome::Deflected
            && let Some(mut v) = vel
        {
            let push = hit.knockback + hit.force.concussive * 0.05;
            v.0 += hit.dir * m(push);
        }

        let mut node = node;
        if let Some(n) = node.as_deref_mut()
            && report.outcome == HitOutcome::OverkillSlag
        {
            n.overkilled = true;
        }
        if !report.destroyed {
            continue;
        }

        // ---- Destruction ----
        if let Some(mut n) = node {
            let (res, amount) = destruction_yield(n.kind.yield_spec(), n.overkilled);
            match hit.source {
                HitSource::Machine(m_e) => deposits.push((m_e, res, amount)),
                _ => pack.add_resource(res, amount),
            }
            let tint = if n.overkilled {
                Color::srgb(0.5, 0.4, 0.35)
            } else {
                node_color(n.kind)
            };
            fx.write(Fx::Burst {
                pos: hit.pos,
                color: tint,
            });
            let label = if n.overkilled {
                format!("+{amount} {} (vaporized)", res.name())
            } else {
                format!("+{amount} {}", res.name())
            };
            commands.spawn(Floater::bundle(
                hit.pos + Vec2::Y * m(1.5),
                label,
                Color::srgb(0.6, 1.0, 0.6),
            ));
            deplete_node(&mut commands, hit.target, &mut n, &mut mat);
        } else if is_golem {
            let (res, amount) = golem::SALVAGE;
            pack.add_resource(res, amount);
            fx.write(Fx::Burst {
                pos: hit.pos,
                color: Color::srgb(0.6, 0.45, 0.3),
            });
            commands.spawn(Floater::bundle(
                hit.pos + Vec2::Y * m(2.0),
                format!("Golem down! +{amount} {}", res.name()),
                Color::srgb(1.0, 0.85, 0.4),
            ));
            commands.entity(hit.target).despawn();
        } else if is_machine {
            // A wrecked machine spills its wiring.
            if let Some(g) = grid {
                for (i, (_, module)) in g.modules().enumerate() {
                    spawn_module_pickup(
                        &mut commands,
                        module.kind,
                        hit.pos,
                        Vec2::from_angle(i as f32 * 2.4) * m(8.0),
                    );
                }
            }
            commands.spawn(Floater::bundle(
                hit.pos,
                "Extractor wrecked".into(),
                Color::srgb(1.0, 0.4, 0.3),
            ));
            fx.write(Fx::Explosion {
                pos: hit.pos,
                radius: m(3.0),
            });
            commands.entity(hit.target).despawn();
        }
    }
    for (e, res, amount) in deposits {
        if let Ok(mut ex) = extractors.get_mut(e) {
            ex.hopper.add(res, amount);
        }
    }
}

pub fn node_color(kind: NodeKind) -> Color {
    match kind {
        NodeKind::LooseBranch => Color::srgb(0.55, 0.38, 0.2),
        NodeKind::TimberTree => Color::srgb(0.3, 0.6, 0.3),
        NodeKind::IronVein => Color::srgb(0.75, 0.45, 0.3),
    }
}
