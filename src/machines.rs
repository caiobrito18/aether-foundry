//! Stationary machines, fuel, conveyor links, auto-assembly and blueprint
//! synthesis (GDD §5 stages 3–4).
//!
//! A machine is a world entity that owns an ordinary [`Chassis`]. Instead of a
//! trigger pull, a cycle timer fires its Primary path. The very same rules
//! apply: emissions hit nodes through the material system, pressure can lock
//! the machine out, and an unthrottled machine can detonate in your base.

use std::collections::BTreeMap;

use aether_core::force::materials;
use aether_core::frame::{Chassis, FireResult, FrameSpec, frames};
use aether_core::grid::{ChassisGrid, Part, Tile, Trigger, machine_presets};
use avian2d::prelude::*;
use bevy::prelude::*;

use crate::combat::{Health, apply_hit};
use crate::editor::EditorState;
use crate::enemy::Resonance;
use crate::gfx::Fx;
use crate::items::{Inventory, Item, Raw, blueprint_cost, spawn_pickup};
use crate::player::{Loadout, Player};
use crate::world::{Harvestable, PlayerBuilt, WORLD_HALF, Workbench, WorldRng, spawn_floater};
use crate::{GameSet, Layer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachineKind {
    Drill,
    Refinery,
    Depot,
    Bench,
    Assembler,
    Replicator,
}

impl MachineKind {
    pub const ALL: [MachineKind; 6] = [
        MachineKind::Drill,
        MachineKind::Refinery,
        MachineKind::Depot,
        MachineKind::Bench,
        MachineKind::Assembler,
        MachineKind::Replicator,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MachineKind::Drill => "Auto-Drill",
            MachineKind::Refinery => "Refinery",
            MachineKind::Depot => "Storage Depot",
            MachineKind::Bench => "Diagnostic Bench",
            MachineKind::Assembler => "Auto-Assembler",
            MachineKind::Replicator => "Replicator",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            MachineKind::Drill => "fires its grid at the nearest node; yield goes to its buffer",
            MachineKind::Refinery => "Slag/Scrap -> Iron, Wood -> Charcoal; recipes gated by Thermal",
            MachineKind::Depot => "stores anything linked into it; F withdraws all",
            MachineKind::Bench => "F: weld the frame in hand back to full (3 Scrap)",
            MachineKind::Assembler => "G: copy hand frame as blueprint; builds wired copies",
            MachineKind::Replicator => "G: pick a discovered part; prints fragile synthetic clones",
        }
    }

    pub fn cost(self) -> &'static [(Raw, u32)] {
        use Raw::*;
        match self {
            MachineKind::Drill => &[(Stone, 4), (Scrap, 4), (Wood, 2)],
            MachineKind::Refinery => &[(Stone, 6), (Scrap, 4)],
            MachineKind::Depot => &[(Wood, 4), (Stone, 4)],
            MachineKind::Bench => &[(Scrap, 4), (Stone, 2)],
            MachineKind::Assembler => &[(Iron, 10), (Scrap, 8), (Crystal, 4)],
            MachineKind::Replicator => &[(Iron, 12), (Crystal, 6), (Slag, 4)],
        }
    }

    #[allow(dead_code)]
    fn color(self) -> Color {
        match self {
            MachineKind::Drill => Color::srgb(0.55, 0.50, 0.30),
            MachineKind::Refinery => Color::srgb(0.70, 0.30, 0.15),
            MachineKind::Depot => Color::srgb(0.35, 0.30, 0.25),
            MachineKind::Bench => Color::srgb(0.25, 0.50, 0.55),
            MachineKind::Assembler => Color::srgb(0.40, 0.40, 0.65),
            MachineKind::Replicator => Color::srgb(0.30, 0.65, 0.60),
        }
    }

    pub const SIZE: Vec2 = Vec2::new(40.0, 40.0);

    fn cycle_secs(self) -> f32 {
        match self {
            MachineKind::Drill => 1.5,
            MachineKind::Refinery => 3.0,
            MachineKind::Assembler => 6.0,
            MachineKind::Replicator => 5.0,
            MachineKind::Depot | MachineKind::Bench => 1.0,
        }
    }

    fn preset(self) -> Option<ChassisGrid> {
        match self {
            MachineKind::Drill => Some(machine_presets::drill()),
            MachineKind::Refinery => Some(machine_presets::refinery()),
            MachineKind::Assembler | MachineKind::Replicator => Some(machine_presets::power_line()),
            MachineKind::Depot | MachineKind::Bench => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Working,
    NoFuel,
    NoTarget,
    Deflected,
    NoInput,
    Full,
    NoBlueprint,
    Lockout,
    NoOutput,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Idle => "idle",
            Status::Working => "working",
            Status::NoFuel => "NO FUEL",
            Status::NoTarget => "no node in range",
            Status::Deflected => "DEFLECTING (below hardness floor)",
            Status::NoInput => "waiting for input",
            Status::Full => "output full",
            Status::NoBlueprint => "no blueprint (G)",
            Status::Lockout => "THERMAL LOCKOUT",
            Status::NoOutput => "grid has no output",
        }
    }
}

/// Fuel units per point of pressure a cycle burns.
pub const FUEL_PER_PRESSURE: f32 = 0.35;
pub const FUEL_CAP: f32 = 200.0;
const DRILL_RANGE: f32 = 110.0;
const LINK_RANGE: f32 = 500.0;
const OUTPUT_CAP: u32 = 60;
const DEPOT_CAP: u32 = 400;
const RACK_CAP: usize = 3;
const CLONE_COST: &[(Raw, u32)] = &[(Raw::Iron, 6), (Raw::Scrap, 4)];

pub fn fuel_value(r: Raw) -> Option<f32> {
    match r {
        Raw::Wood => Some(20.0),
        Raw::Charcoal => Some(60.0),
        _ => None,
    }
}

#[derive(Component)]
pub struct Machine {
    pub kind: MachineKind,
    pub chassis: Option<Chassis>,
    pub timer: Timer,
    pub fuel: f32,
    pub input: BTreeMap<Raw, u32>,
    pub output: BTreeMap<Raw, u32>,
    pub parts_out: Vec<Part>,
    pub frames_out: Vec<Chassis>,
    pub blueprint: Option<(FrameSpec, ChassisGrid)>,
    pub clone_target: Option<Part>,
    pub status: Status,
    /// Recent pressure burned — how loudly this machine resonates.
    pub heat: f32,
    /// Conveyor links: outputs are pushed to these machines.
    pub links: Vec<Entity>,
}

impl Machine {
    pub fn new(kind: MachineKind) -> Self {
        Self {
            kind,
            chassis: kind.preset().map(|g| Chassis::new(frames::MACHINE_3X3, g)),
            timer: Timer::from_seconds(kind.cycle_secs(), TimerMode::Repeating),
            fuel: 0.0,
            input: BTreeMap::new(),
            output: BTreeMap::new(),
            parts_out: vec![],
            frames_out: vec![],
            blueprint: None,
            clone_target: None,
            status: Status::Idle,
            heat: 0.0,
            links: vec![],
        }
    }

    fn have(map: &BTreeMap<Raw, u32>, r: Raw) -> u32 {
        map.get(&r).copied().unwrap_or(0)
    }

    pub fn output_total(&self) -> u32 {
        self.output.values().sum()
    }

    fn assembly_cost(&self) -> Vec<(Raw, u32)> {
        self.blueprint.as_ref().map(|(spec, grid)| blueprint_cost(spec, grid)).unwrap_or_default()
    }

    /// How many more units of `r` this machine wants as a processing input.
    fn input_room(&self, r: Raw) -> u32 {
        let have = Self::have(&self.input, r);
        let cap = match self.kind {
            MachineKind::Refinery if matches!(r, Raw::Wood | Raw::Slag | Raw::Scrap) => 30,
            MachineKind::Replicator if r == Raw::Iron => 24,
            MachineKind::Replicator if r == Raw::Scrap => 16,
            MachineKind::Assembler => {
                self.assembly_cost().iter().find(|(x, _)| *x == r).map_or(0, |(_, n)| n * 2)
            }
            _ => 0,
        };
        cap.saturating_sub(have)
    }

    /// Offer `n` units of `r`. Returns how many were accepted. Inputs take
    /// priority, then fuel; depots store anything.
    pub fn offer(&mut self, r: Raw, n: u32) -> u32 {
        let mut accepted = 0;
        for _ in 0..n {
            if self.kind == MachineKind::Depot {
                if self.output_total() >= DEPOT_CAP {
                    break;
                }
                *self.output.entry(r).or_default() += 1;
            } else if self.input_room(r) > 0 {
                *self.input.entry(r).or_default() += 1;
            } else if let Some(v) = fuel_value(r)
                && self.chassis.is_some()
                && self.fuel + v <= FUEL_CAP
            {
                self.fuel += v;
            } else {
                break;
            }
            accepted += 1;
        }
        accepted
    }

    fn pay_input(&mut self, cost: &[(Raw, u32)]) -> bool {
        if !cost.iter().all(|&(r, n)| Self::have(&self.input, r) >= n) {
            return false;
        }
        for &(r, n) in cost {
            *self.input.get_mut(&r).unwrap() -= n;
        }
        true
    }

    fn can_pay(&self, cost: &[(Raw, u32)]) -> bool {
        cost.iter().all(|&(r, n)| Self::have(&self.input, r) >= n)
    }

    /// Refinery recipes in priority order: (input, amount, output, min Thermal).
    const REFINE: [(Raw, u32, Raw, f32); 3] = [
        (Raw::Slag, 3, Raw::Iron, 45.0),
        (Raw::Scrap, 3, Raw::Iron, 70.0),
        (Raw::Wood, 2, Raw::Charcoal, 15.0),
    ];

    fn refine_possible(&self, thermal: f32) -> bool {
        Self::REFINE.iter().any(|&(i, n, _, t)| thermal >= t && Self::have(&self.input, i) >= n)
    }

    /// Everything inside (wiring + buffers), for dropping when destroyed.
    fn contents(&self, survival_seed: Option<u64>) -> Vec<Item> {
        let mut items: Vec<Item> = vec![];
        if let Some(c) = &self.chassis {
            let tiles = match survival_seed {
                Some(seed) => c.salvage(seed, 0.6),
                None => c.parts(),
            };
            items.extend(tiles.into_iter().map(Item::from_tile));
        }
        for map in [&self.input, &self.output] {
            for (&r, &n) in map {
                if n > 0 {
                    items.push(Item::Raw(r, n));
                }
            }
        }
        items.extend(self.parts_out.iter().map(|&p| Item::Synthetic(p)));
        for f in &self.frames_out {
            items.extend(f.parts().into_iter().map(Item::from_tile));
        }
        items
    }
}

/// Marks a node a drill has worked on, so its drops land in that drill.
#[derive(Component)]
pub struct HarvestedBy(pub Entity);

#[derive(Component)]
struct MachineLabel;

#[derive(Component)]
struct BuildGhost;

#[derive(Component)]
struct MachinePanel;

#[derive(Resource, Default)]
pub struct BuildState {
    pub active: bool,
    pub kind: usize,
    pub pending_link: Option<Entity>,
}

#[derive(Resource)]
struct LinkTimer(Timer);

pub struct MachinesPlugin;

impl Plugin for MachinesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BuildState>()
            .insert_resource(LinkTimer(Timer::from_seconds(0.4, TimerMode::Repeating)))
            .add_systems(Startup, spawn_panel)
            .add_systems(Update, (build_mode, interact).in_set(GameSet::Input))
            .add_systems(Update, (machine_cycles, conveyor_links).chain().in_set(GameSet::Simulate))
            .add_systems(Update, machine_deaths.in_set(GameSet::Resolve).before(crate::combat::deaths))
            .add_systems(Update, (labels, panel, gizmos).in_set(GameSet::Present));
    }
}

pub fn spawn_machine(commands: &mut Commands, kind: MachineKind, pos: Vec2) -> Entity {
    let size = MachineKind::SIZE;
    commands
        .spawn((
            Machine::new(kind),
            Health::new(160.0, materials::BASE_WALL),
            PlayerBuilt,
            Transform::from_translation(pos.extend(1.5)),
            RigidBody::Static,
            Collider::rectangle(size.x, size.y),
            CollisionLayers::new(Layer::World, [Layer::Player, Layer::Enemy, Layer::Projectile]),
        ))
        .with_children(|c| {
            c.spawn((
                MachineLabel,
                Text2d::new(kind.name()),
                TextFont { font_size: FontSize::Px(11.0), ..default() },
                TextColor(Color::srgb(0.85, 0.85, 0.8)),
                Transform::from_xyz(0.0, 32.0, 10.0),
            ));
        })
        .id()
}

fn nearest_machine<'a>(
    pos: Vec2,
    range: f32,
    machines: impl Iterator<Item = (Entity, &'a Transform)>,
) -> Option<Entity> {
    machines
        .map(|(e, tf)| (e, tf.translation.truncate().distance(pos)))
        .filter(|(_, d)| *d < range)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(e, _)| e)
}

#[allow(clippy::too_many_arguments)]
fn build_mode(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut build: ResMut<BuildState>,
    editor: Res<EditorState>,
    mut inv: ResMut<Inventory>,
    player: Single<(&Player, &Transform)>,
    blockers: Query<&Transform, Or<(With<Machine>, With<Harvestable>, With<Workbench>)>>,
    mut ghost: Query<(Entity, &mut Transform, &mut Sprite), (With<BuildGhost>, Without<Player>, Without<Machine>, Without<Harvestable>, Without<Workbench>)>,
) {
    if keys.just_pressed(KeyCode::KeyB) && !editor.open {
        build.active = !build.active;
    }
    if build.active && (keys.just_pressed(KeyCode::Escape) || mouse.just_pressed(MouseButton::Right)) {
        build.active = false;
    }
    if !build.active {
        for (e, ..) in &ghost {
            commands.entity(e).despawn();
        }
        return;
    }
    for (i, key) in [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6]
        .into_iter()
        .enumerate()
    {
        if keys.just_pressed(key) {
            build.kind = i;
        }
    }
    let kind = MachineKind::ALL[build.kind];
    let (p, ptf) = *player;
    let at = p.cursor_world;
    let in_reach = at.distance(ptf.translation.truncate()) < 260.0;
    let in_world = at.abs().max_element() < WORLD_HALF - 40.0;
    let clear = blockers.iter().all(|tf| tf.translation.truncate().distance(at) > 50.0)
        && at.distance(ptf.translation.truncate()) > 36.0;
    let affordable = inv.can_afford(kind.cost());
    let ok = in_reach && in_world && clear && affordable;
    let color = if ok { Color::srgba(0.3, 1.0, 0.4, 0.4) } else { Color::srgba(1.0, 0.3, 0.3, 0.4) };

    match ghost.single_mut() {
        Ok((_, mut tf, mut sprite)) => {
            tf.translation = at.extend(30.0);
            sprite.color = color;
        }
        Err(_) => {
            commands.spawn((BuildGhost, Sprite::from_color(color, MachineKind::SIZE), Transform::from_translation(at.extend(30.0))));
        }
    }

    if mouse.just_pressed(MouseButton::Left) {
        if ok && inv.pay(kind.cost()) {
            spawn_machine(&mut commands, kind, at);
            spawn_floater(&mut commands, at, format!("Built {}", kind.name()), Color::WHITE);
        } else {
            let why = if !affordable {
                "Not enough materials"
            } else if !in_reach {
                "Too far"
            } else {
                "Blocked"
            };
            spawn_floater(&mut commands, at, why.into(), Color::srgb(1.0, 0.5, 0.4));
        }
    }
}

/// F: service the nearest machine. G: set blueprint / clone target. L: link.
#[allow(clippy::too_many_arguments)]
fn interact(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut build: ResMut<BuildState>,
    mut inv: ResMut<Inventory>,
    mut loadout: ResMut<Loadout>,
    player: Single<&Transform, With<Player>>,
    mut machines: Query<(Entity, &mut Machine, &Transform)>,
) {
    let pos = player.translation.truncate();
    let near = nearest_machine(pos, 80.0, machines.iter().map(|(e, _, tf)| (e, tf)));
    if keys.just_pressed(KeyCode::Escape) {
        build.pending_link = None;
    }

    // Conveyor links.
    if keys.just_pressed(KeyCode::KeyL)
        && let Some(target) = near
    {
        match build.pending_link.take() {
            None => {
                build.pending_link = Some(target);
                spawn_floater(&mut commands, pos, "Link from here - press L at the destination (L again here clears)".into(), Color::srgb(0.6, 0.9, 1.0));
            }
            Some(src) if src == target => {
                if let Ok((_, mut m, _)) = machines.get_mut(src) {
                    m.links.clear();
                }
                spawn_floater(&mut commands, pos, "Links cleared".into(), Color::srgb(0.6, 0.9, 1.0));
            }
            Some(src) => {
                let positions = machines.get(src).ok().map(|(_, _, a)| a.translation).zip(machines.get(target).ok().map(|(_, _, b)| b.translation));
                if let Some((a, b)) = positions
                    && a.truncate().distance(b.truncate()) <= LINK_RANGE
                    && let Ok((_, mut m, _)) = machines.get_mut(src)
                {
                    if let Some(i) = m.links.iter().position(|&e| e == target) {
                        m.links.remove(i);
                        spawn_floater(&mut commands, pos, "Link removed".into(), Color::srgb(0.6, 0.9, 1.0));
                    } else {
                        m.links.push(target);
                        spawn_floater(&mut commands, pos, "Conveyor linked".into(), Color::srgb(0.6, 0.9, 1.0));
                    }
                } else {
                    spawn_floater(&mut commands, pos, format!("Out of conveyor range ({LINK_RANGE:.0})"), Color::srgb(1.0, 0.5, 0.4));
                }
            }
        }
    }

    let Some(target) = near else { return };
    let Ok((_, mut m, _)) = machines.get_mut(target) else { return };

    if keys.just_pressed(KeyCode::KeyG) {
        match m.kind {
            MachineKind::Assembler => match loadout.active() {
                Some(c) => {
                    // Assembled copies are built from raw materials: always genuine parts.
                    let mut grid = c.grid().clone();
                    for ((x, y), t) in c.grid().tiles() {
                        grid.set(x, y, Some(Tile::new(t.kind, t.facing)));
                    }
                    m.blueprint = Some((c.spec, grid));
                    m.input.clear(); // Refund-free reset keeps the rule simple.
                    spawn_floater(&mut commands, pos, format!("Blueprint set: {}", c.spec.name), Color::WHITE);
                }
                None => spawn_floater(&mut commands, pos, "Hold a frame to copy it".into(), Color::srgb(1.0, 0.5, 0.4)),
            },
            MachineKind::Replicator => {
                let options: Vec<Part> = inv.discovered.iter().copied().collect();
                if options.is_empty() {
                    spawn_floater(&mut commands, pos, "Discover a part first".into(), Color::srgb(1.0, 0.5, 0.4));
                } else {
                    let next = match m.clone_target.and_then(|t| options.iter().position(|&o| o == t)) {
                        Some(i) => options[(i + 1) % options.len()],
                        None => options[0],
                    };
                    m.clone_target = Some(next);
                    spawn_floater(&mut commands, pos, format!("Cloning: {}", next.name()), Color::WHITE);
                }
            }
            _ => {}
        }
    }

    if keys.just_pressed(KeyCode::KeyF) {
        let mut log: Vec<String> = vec![];
        // Withdraw outputs.
        let out: Vec<(Raw, u32)> = std::mem::take(&mut m.output).into_iter().filter(|(_, n)| *n > 0).collect();
        for &(r, n) in &out {
            inv.add(Item::Raw(r, n));
            log.push(format!("+{n} {}", r.name()));
        }
        for p in std::mem::take(&mut m.parts_out) {
            inv.add(Item::Synthetic(p));
            log.push(format!("+ synthetic {}", p.name()));
        }
        for c in std::mem::take(&mut m.frames_out) {
            log.push(format!("+ {}", c.spec.name));
            loadout.add(c);
        }
        if m.kind == MachineKind::Bench {
            match loadout.active_mut() {
                Some(c) if c.hp < c.spec.max_hp || c.lockout > 0.0 => {
                    if inv.pay(&[(Raw::Scrap, 3)]) {
                        c.repair();
                        log.push(format!("{} welded to full", c.spec.name));
                    } else {
                        log.push("Need 3 Scrap".into());
                    }
                }
                Some(_) => log.push("Frame already sound".into()),
                None => log.push("Nothing in hand".into()),
            }
        }
        // Deposit inputs and fuel (never into depots; those are fed by links).
        if m.kind != MachineKind::Depot {
            for r in [Raw::Slag, Raw::Scrap, Raw::Iron, Raw::Stone, Raw::Crystal, Raw::Wood, Raw::Charcoal] {
                let offered = inv.count(r);
                let took = m.offer(r, offered);
                if took > 0 {
                    inv.take(r, took);
                    log.push(format!("-{took} {}", r.name()));
                }
            }
        }
        let msg = if log.is_empty() { "Nothing to exchange".to_string() } else { log.join("  ") };
        spawn_floater(&mut commands, pos, msg, Color::srgb(0.9, 0.9, 0.6));
    }
}

type Targets<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Transform, &'static mut Health, Option<&'static mut Harvestable>),
    (Without<Machine>, Without<Player>),
>;

#[allow(clippy::too_many_arguments)]
fn machine_cycles(
    mut commands: Commands,
    time: Res<Time>,
    mut resonance: ResMut<Resonance>,
    mut machines: Query<(Entity, &mut Machine, &Transform, &mut Health)>,
    mut targets: Targets,
    mut player: Single<(&mut Player, &Transform)>,
    mut fx: MessageWriter<Fx>,
) {
    let dt = time.delta_secs();
    let mut blasts: Vec<(Vec2, f32, Entity)> = vec![];

    for (me, mut m, tf, mut health) in &mut machines {
        let pos = tf.translation.truncate();
        m.heat *= (-dt / 30.0).exp();
        let Some(chassis) = m.chassis.as_mut() else {
            continue;
        };
        chassis.tick(dt);
        if !m.timer.tick(time.delta()).just_finished() {
            continue;
        }
        let chassis = m.chassis.as_ref().unwrap();
        let profile = chassis.profile(Trigger::Primary).clone();
        let burn = (profile.emitted_pressure() + profile.bleed()) * FUEL_PER_PRESSURE;
        let thermal = profile.total_force().thermal;

        // Preconditions first, so idle machines don't waste fuel.
        let drill_target = if m.kind == MachineKind::Drill {
            let t = targets
                .iter()
                .filter(|(_, _, _, h)| h.is_some())
                .map(|(e, ttf, _, _)| (e, ttf.translation.truncate().distance(pos)))
                .filter(|(_, d)| *d < DRILL_RANGE)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(e, _)| e);
            if t.is_none() {
                m.status = Status::NoTarget;
                continue;
            }
            if m.output_total() >= OUTPUT_CAP {
                m.status = Status::Full;
                continue;
            }
            t
        } else {
            None
        };
        let blocked = match m.kind {
            MachineKind::Refinery if m.output_total() >= OUTPUT_CAP => Some(Status::Full),
            MachineKind::Refinery if !m.refine_possible(thermal) => Some(Status::NoInput),
            MachineKind::Assembler if m.blueprint.is_none() => Some(Status::NoBlueprint),
            MachineKind::Assembler if m.frames_out.len() >= RACK_CAP => Some(Status::Full),
            MachineKind::Assembler if !m.can_pay(&m.assembly_cost()) => Some(Status::NoInput),
            MachineKind::Replicator if m.clone_target.is_none() => Some(Status::NoBlueprint),
            MachineKind::Replicator if m.parts_out.len() >= 8 => Some(Status::Full),
            MachineKind::Replicator if !m.can_pay(CLONE_COST) => Some(Status::NoInput),
            _ => None,
        };
        if let Some(s) = blocked {
            m.status = s;
            continue;
        }
        if m.fuel < burn {
            m.status = Status::NoFuel;
            continue;
        }

        let result = m.chassis.as_mut().unwrap().fire(Trigger::Primary);
        match result {
            FireResult::Fired { damage_mult } => {
                m.fuel -= burn;
                m.heat += burn;
                resonance.0 += burn * 0.12;
                m.status = Status::Working;
                match m.kind {
                    MachineKind::Drill => {
                        let target = drill_target.unwrap();
                        if let Ok((_, ttf, mut th, harvest)) = targets.get_mut(target) {
                            let tpos = ttf.translation.truncate();
                            let mut harvest = harvest;
                            let mut deflected = true;
                            for e in &profile.emissions {
                                let out = apply_hit(&mut th, harvest.as_deref_mut(), &(e.force * damage_mult));
                                deflected &= out.damage() == 0.0;
                            }
                            if deflected {
                                m.status = Status::Deflected;
                                fx.write(Fx::Deflect { pos: tpos });
                            } else {
                                let force = profile.total_force();
                                let color = crate::combat::channel_color(&force);
                                fx.write(Fx::Hit { pos: tpos, color, strength: force.total(), target });
                            }
                            commands.entity(target).insert(HarvestedBy(me));
                        }
                    }
                    MachineKind::Refinery => {
                        let t = thermal * damage_mult;
                        let mut batches = 1 + (t / 60.0) as u32;
                        while batches > 0 {
                            let Some(&(i, n, o, _)) = Machine::REFINE
                                .iter()
                                .find(|&&(i, n, _, min)| t >= min && Machine::have(&m.input, i) >= n)
                            else {
                                break;
                            };
                            *m.input.get_mut(&i).unwrap() -= n;
                            *m.output.entry(o).or_default() += 1;
                            batches -= 1;
                        }
                    }
                    MachineKind::Assembler => {
                        let cost = m.assembly_cost();
                        if m.pay_input(&cost) {
                            let (spec, grid) = m.blueprint.clone().unwrap();
                            m.frames_out.push(Chassis::new(spec, grid));
                            spawn_floater(&mut commands, pos, format!("Assembled {}", spec.name), Color::srgb(0.7, 0.8, 1.0));
                        }
                    }
                    MachineKind::Replicator => {
                        if m.pay_input(CLONE_COST) {
                            let p = m.clone_target.unwrap();
                            m.parts_out.push(p);
                        }
                    }
                    MachineKind::Depot | MachineKind::Bench => {}
                }
            }
            FireResult::LockedOut => {
                m.status = Status::Lockout;
                fx.write(Fx::Steam { pos });
            }
            FireResult::StillLocked => m.status = Status::Lockout,
            FireResult::Dead => m.status = Status::NoOutput,
            FireResult::Detonated { blast, .. } => {
                health.hp = 0.0;
                blasts.push((pos, blast, me));
                resonance.0 += blast;
                spawn_floater(&mut commands, pos, format!("{} DETONATED", m.kind.name()), Color::srgb(1.0, 0.3, 0.1));
            }
            FireResult::Cracked => {
                health.hp = 0.0;
                spawn_floater(&mut commands, pos, format!("{} cracked", m.kind.name()), Color::srgb(1.0, 0.6, 0.3));
            }
        }
    }

    // Detonations hurt everything nearby: nodes, enemies, other machines, you.
    for (origin, blast, src) in blasts {
        let radius = 90.0 + blast.sqrt() * 12.0;
        fx.write(Fx::Explosion { pos: origin, radius });
        let force_at = |d: f32| {
            let k = (1.0 - d / radius).max(0.0);
            aether_core::force::ForceVector::new(0.0, blast * 0.8, 0.0, blast * 1.2) * k
        };
        for (_, ttf, mut h, _) in &mut targets {
            let d = ttf.translation.truncate().distance(origin);
            if d < radius {
                h.hp -= h.material.evaluate(&force_at(d)).damage();
            }
        }
        for (e, _, mtf, mut h) in &mut machines {
            let d = mtf.translation.truncate().distance(origin);
            if e != src && d < radius {
                h.hp -= h.material.evaluate(&force_at(d)).damage();
            }
        }
        let (ref mut p, ptf) = *player;
        let d = ptf.translation.truncate().distance(origin);
        if d < radius {
            p.hp -= blast * 0.6 * (1.0 - d / radius);
            p.trauma.add();
        }
    }
}

/// Push one unit along each conveyor link per tick. Links to machines that no
/// longer exist are pruned.
fn conveyor_links(time: Res<Time>, mut timer: ResMut<LinkTimer>, mut machines: Query<(Entity, &mut Machine)>) {
    if !timer.0.tick(time.delta()).just_finished() {
        return;
    }
    let jobs: Vec<(Entity, Entity)> =
        machines.iter().flat_map(|(e, m)| m.links.iter().map(move |&d| (e, d))).collect();
    for (src, dst) in jobs {
        let Ok((_, s)) = machines.get(src) else { continue };
        let avail: Vec<Raw> = s.output.iter().filter(|(_, n)| **n > 0).map(|(r, _)| *r).collect();
        let moved = match machines.get_mut(dst) {
            Ok((_, mut d)) => avail.into_iter().find(|&r| d.offer(r, 1) == 1),
            Err(_) => {
                if let Ok((_, mut s)) = machines.get_mut(src) {
                    s.links.retain(|&e| e != dst);
                }
                continue;
            }
        };
        if let Some(r) = moved
            && let Ok((_, mut s)) = machines.get_mut(src)
        {
            *s.output.get_mut(&r).unwrap() -= 1;
        }
    }
}

fn machine_deaths(
    mut commands: Commands,
    mut rng: ResMut<WorldRng>,
    q: Query<(Entity, &Machine, &Health, &Transform)>,
) {
    for (e, m, h, tf) in &q {
        if h.hp > 0.0 {
            continue;
        }
        let pos = tf.translation.truncate();
        let seed = rng.0.next_u64();
        for item in m.contents(Some(seed)) {
            let off = Vec2::from_angle(rng.range(0.0, std::f32::consts::TAU)) * rng.range(30.0, 90.0);
            spawn_pickup(&mut commands, pos + off, item);
        }
        commands.entity(e).despawn();
    }
}

fn labels(machines: Query<(&Machine, &Children)>, mut texts: Query<(&mut Text2d, &mut TextColor), With<MachineLabel>>) {
    for (m, children) in &machines {
        for c in children.iter() {
            if let Ok((mut t, mut color)) = texts.get_mut(c) {
                let line = if m.chassis.is_some() {
                    format!("{}\n{}", m.kind.name(), m.status.label())
                } else {
                    m.kind.name().to_string()
                };
                if t.0 != line {
                    t.0 = line;
                }
                color.0 = match m.status {
                    Status::Working => Color::srgb(0.6, 1.0, 0.6),
                    Status::Lockout | Status::NoFuel | Status::Deflected => Color::srgb(1.0, 0.5, 0.4),
                    _ => Color::srgb(0.8, 0.8, 0.75),
                };
            }
        }
    }
}

fn spawn_panel(mut commands: Commands) {
    commands
        .spawn((crate::hud::panel_node(None, Some(10.0), None, Some(10.0)), crate::hud::panel_style(), crate::gfx::AutoHide))
        .with_children(|p| {
            p.spawn((
                MachinePanel,
                Text::new(""),
                TextFont { font_size: FontSize::Px(13.0), ..default() },
                TextColor(Color::srgb(0.85, 0.9, 0.95)),
            ));
        });
}

fn fmt_map(map: &BTreeMap<Raw, u32>) -> String {
    let v: Vec<String> = map.iter().filter(|(_, n)| **n > 0).map(|(r, n)| format!("{n} {}", r.name())).collect();
    if v.is_empty() { "-".into() } else { v.join(", ") }
}

fn panel(
    build: Res<BuildState>,
    editor: Res<EditorState>,
    inv: Res<Inventory>,
    player: Single<&Transform, With<Player>>,
    machines: Query<(Entity, &Machine, &Transform)>,
    mut text: Single<&mut Text, With<MachinePanel>>,
) {
    let mut s = String::new();
    if build.active {
        s += "BUILD MODE  (1-6 pick, LMB place, RMB/Esc/B exit)\n";
        for (i, k) in MachineKind::ALL.iter().enumerate() {
            let cost: Vec<String> = k.cost().iter().map(|(r, n)| format!("{n} {}", r.name())).collect();
            let sel = if i == build.kind { ">" } else { " " };
            let ok = if inv.can_afford(k.cost()) { " " } else { "x" };
            s += &format!("{sel}{ok} {} {:<17} {}\n", i + 1, k.name(), cost.join(", "));
        }
        s += &format!("  {}\n", MachineKind::ALL[build.kind].blurb());
    } else if !editor.open {
        let pos = player.translation.truncate();
        if let Some(e) = nearest_machine(pos, 80.0, machines.iter().map(|(e, _, tf)| (e, tf)))
            && let Ok((_, m, _)) = machines.get(e)
        {
            s += &format!("{}  - {}\n", m.kind.name(), m.kind.blurb());
            if let Some(c) = &m.chassis {
                let prof = c.profile(Trigger::Primary);
                let burn = (prof.emitted_pressure() + prof.bleed()) * FUEL_PER_PRESSURE;
                s += &format!(
                    "Status: {}   Hull {:.0}/{:.0}   Pressure {:.0}/{:.0}\nFuel {:.0}/{:.0} ({:.1}/cycle, Wood=20 Charcoal=60)   Resonance heat {:.0}\n",
                    m.status.label(),
                    c.hp,
                    c.spec.max_hp,
                    c.pressure,
                    c.spec.pressure_cap,
                    m.fuel,
                    FUEL_CAP,
                    burn,
                    m.heat
                );
            }
            if !m.input.is_empty() {
                s += &format!("Input:  {}\n", fmt_map(&m.input));
            }
            if m.kind != MachineKind::Bench {
                s += &format!("Output: {}\n", fmt_map(&m.output));
            }
            if let Some((spec, grid)) = &m.blueprint {
                let cost: Vec<String> = blueprint_cost(spec, grid).iter().map(|(r, n)| format!("{n} {}", r.name())).collect();
                s += &format!("Blueprint: {} ({} parts) costs {}\nRack: {}/{RACK_CAP}\n", spec.name, grid.tiles().count(), cost.join(", "), m.frames_out.len());
            }
            if m.kind == MachineKind::Replicator {
                s += &format!(
                    "Cloning: {}  (6 Iron + 4 Scrap each)  printed: {}\n",
                    m.clone_target.map_or("none", |p| p.name()),
                    m.parts_out.len()
                );
            }
            s += &format!("Links out: {}\n", m.links.len());
            let mut keys = vec!["F service"];
            if m.chassis.is_some() {
                keys.push("Tab edit grid");
            }
            if matches!(m.kind, MachineKind::Assembler | MachineKind::Replicator) {
                keys.push("G set target");
            }
            keys.push("L link");
            s += &keys.join(" | ");
        }
        if build.pending_link.is_some() {
            s += "\nLINKING: walk to the destination machine and press L (Esc cancels)";
        }
        if s.is_empty() {
            s = "B build machines".into();
        }
    }
    text.0 = s;
}

fn gizmos(
    mut gizmos: Gizmos,
    time: Res<Time>,
    machines: Query<(&Machine, &Transform)>,
    positions: Query<&Transform, With<Machine>>,
) {
    let t = time.elapsed_secs();
    for (m, tf) in &machines {
        let a = tf.translation.truncate();
        for &dst in &m.links {
            if let Ok(btf) = positions.get(dst) {
                let b = btf.translation.truncate();
                gizmos.line_2d(a, b, Color::srgba(0.6, 0.8, 1.0, 0.35));
                // Moving "items" along the belt.
                for k in 0..3 {
                    let f = ((t * 0.6) + k as f32 / 3.0).fract();
                    gizmos.circle_2d(a.lerp(b, f), 3.0, Color::srgb(0.7, 0.9, 1.0));
                }
            }
        }
        if m.kind == MachineKind::Drill {
            gizmos.circle_2d(a, DRILL_RANGE, Color::srgba(1.0, 1.0, 0.6, 0.06));
        }
    }
}
