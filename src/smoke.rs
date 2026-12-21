//! Scripted end-to-end verification of the 15-minute loop:
//! `AETHER_SMOKE=<dir> cargo run`
//!
//! Plays the real game (same systems, physics, UI) through every milestone,
//! asserting outcomes, saving screenshots to `<dir>`, writing `<dir>/results.txt`,
//! and exiting non-zero if any check fails.
//!
//! The workbench part is driven like a person would: a dedicated script pointer
//! (`PointerId::Custom`, fed through `PointerInput`, so a real mouse resting on
//! the window can't disturb it) hovers and clicks the real fabrication buttons,
//! palette entries and grid cells, while the left mouse button is held through
//! `ButtonInput`. That also checks no world shot or punch fires during the click.

use std::collections::VecDeque;
use std::path::PathBuf;

use aether_foundry::core::economy::{Craftable, NodeKind, RECIPES, Resource as Raw};
use aether_foundry::core::force::MaterialResistance;
use aether_foundry::core::frame::{FrameKind, FrameState};
use aether_foundry::core::grid::{CardinalDir, ChassisGrid, CompiledTool, ModuleKind, MuzzleKind};
use aether_foundry::core::rigs;
use avian2d::prelude::*;
use bevy::asset::uuid::Uuid;
use bevy::camera::RenderTarget;
use bevy::ecs::world::CommandQueue;
use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::ui::UiGlobalTransform;
use bevy::window::{PrimaryWindow, WindowRef};

use crate::combat::{AutomatedExtractor, Carried, CompileCounter};
use crate::ui::{
    Cell, FabButton, PaletteButton, PointerOverUi, Selection, deploy_extractor, fabricate,
};
use crate::world::ResourceNode;
use crate::world::golem::{Golem, Resonance, spawn_golem};
use crate::world::pickups::{ModulePickup, Pack};
use crate::world::player::Player;
use crate::{GameSet, m};

/// Present while a script steers the player (disables mouse aim).
#[derive(Resource)]
pub struct Scripted;

/// The script's own picking pointer.
const SCRIPT_POINTER: PointerId =
    PointerId::Custom(Uuid::from_u128(0xAE7E_F0D2_0000_0000_0000_0000_5C21_7700));

pub struct SmokePlugin;

impl Plugin for SmokePlugin {
    fn build(&self, app: &mut App) {
        let Ok(dir) = std::env::var("AETHER_SMOKE") else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("create smoke dir");
        app.insert_resource(Scripted)
            .insert_resource(Script::new(dir))
            .add_systems(Startup, |mut commands: Commands| {
                commands.spawn(SCRIPT_POINTER);
            })
            .add_systems(Update, drive.before(GameSet::Input));
    }
}

#[derive(Debug)]
enum Act {
    Move(Vec2),
    /// Move to a UI element's *current* center (layouts shift as things are built).
    MoveTo(Entity),
    MarkPulls,
    Press(MouseButton),
    Release(MouseButton),
    Key(KeyCode),
    KeyUp(KeyCode),
    Wait(u32),
    /// While the button is held over the workbench: no world fire may happen.
    AssertBlocked,
}

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

#[derive(Resource)]
struct Script {
    dir: PathBuf,
    stage: usize,
    timer: f32,
    frames: u32,
    queue: VecDeque<Act>,
    checks: Vec<Check>,
    target: Option<Entity>,
    count: u32,
    mark: f32,
    mark_u: u64,
    flag: bool,
    flag2: bool,
    regulated: Option<Entity>,
    volatile: Option<Entity>,
    extractor: Option<Entity>,
    golem: Option<Entity>,
    blast_at: Vec2,
    finished: bool,
    cursor: Vec2,
    raid_seen: bool,
}

impl Script {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            stage: 0,
            timer: 0.0,
            frames: 0,
            queue: VecDeque::new(),
            checks: vec![],
            target: None,
            count: 0,
            mark: 0.0,
            mark_u: 0,
            flag: false,
            flag2: false,
            regulated: None,
            volatile: None,
            extractor: None,
            golem: None,
            blast_at: Vec2::ZERO,
            finished: false,
            cursor: Vec2::ZERO,
            raid_seen: false,
        }
    }

    fn check(&mut self, name: &str, ok: bool, detail: impl Into<String>) {
        let detail = detail.into();
        info!(
            "smoke: [{}] {name} - {detail}",
            if ok { "PASS" } else { "FAIL" }
        );
        self.checks.push(Check {
            name: name.into(),
            ok,
            detail,
        });
    }
}

enum Flow {
    Stay,
    Next,
    Fail(String),
}

// ---- World helpers ------------------------------------------------------------

fn player_e(world: &mut World) -> Entity {
    world
        .query_filtered::<Entity, With<Player>>()
        .single(world)
        .expect("one player")
}

fn player_pos(world: &mut World) -> Vec2 {
    let e = player_e(world);
    world.get::<Transform>(e).unwrap().translation.truncate()
}

fn teleport(world: &mut World, pos: Vec2) {
    let e = player_e(world);
    let mut tf = world.get_mut::<Transform>(e).unwrap();
    tf.translation = pos.extend(tf.translation.z);
    world.get_mut::<LinearVelocity>(e).unwrap().0 = Vec2::ZERO;
}

fn aim_at(world: &mut World, at: Vec2) {
    let pos = player_pos(world);
    let e = player_e(world);
    let mut p = world.get_mut::<Player>(e).unwrap();
    p.aim = (at - pos).normalize_or(Vec2::X);
    p.cursor_world = at;
}

fn hold_fire(world: &mut World, on: bool) {
    let mut mouse = world.resource_mut::<ButtonInput<MouseButton>>();
    if on {
        mouse.press(MouseButton::Left);
    } else {
        mouse.release(MouseButton::Left);
    }
}

fn equipped(world: &mut World) -> Option<Entity> {
    let e = player_e(world);
    world.get::<Player>(e).unwrap().equipped
}

fn equip(world: &mut World, tool: Entity) {
    let e = player_e(world);
    world.get_mut::<Player>(e).unwrap().equipped = Some(tool);
}

fn stock(world: &World, r: Raw) -> u32 {
    world.resource::<Pack>().stock.count(r)
}

fn modules(world: &World, k: ModuleKind) -> u32 {
    world.resource::<Pack>().module_count(k)
}

fn compiled(world: &World, tool: Entity) -> CompiledTool {
    world.get::<CompiledTool>(tool).cloned().unwrap_or_default()
}

fn nearest_node(world: &mut World, kind: NodeKind, from: Vec2) -> Option<(Entity, Vec2)> {
    let mut q = world.query::<(Entity, &ResourceNode, &Transform)>();
    q.iter(world)
        .filter(|(_, n, _)| n.kind == kind && n.is_available())
        .map(|(e, _, tf)| (e, tf.translation.truncate()))
        .min_by(|a, b| a.1.distance(from).total_cmp(&b.1.distance(from)))
}

fn screenshot(world: &mut World, dir: &std::path::Path, name: &str) {
    let path = dir.join(name);
    info!("smoke: screenshot {}", path.display());
    world
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(path));
}

/// Run the real `fabricate` (the same function the UI buttons call).
fn fab(world: &mut World, item: Craftable) -> Result<String, String> {
    let pe = player_e(world);
    let mut pack = world.remove_resource::<Pack>().unwrap();
    let mut tmp = {
        let p = world.get::<Player>(pe).unwrap();
        Player {
            hp: p.hp,
            aim: p.aim,
            cursor_world: p.cursor_world,
            cooldown: p.cooldown,
            equipped: p.equipped,
        }
    };
    let mut queue = CommandQueue::default();
    let result = {
        let mut commands = Commands::new(&mut queue, world);
        fabricate(&mut commands, &mut pack, &mut tmp, item)
    };
    queue.apply(world);
    world.get_mut::<Player>(pe).unwrap().equipped = tmp.equipped;
    world.insert_resource(pack);
    result
}

/// Swap a tool's wiring for `rig`, moving modules between grid and pack.
fn install(world: &mut World, tool: Entity, rig: ChassisGrid) -> Result<(), String> {
    let current: Vec<ModuleKind> = world
        .get::<ChassisGrid>(tool)
        .ok_or("no grid")?
        .modules()
        .map(|(_, m)| m.kind)
        .collect();
    let mut pack = world.resource_mut::<Pack>();
    for k in current {
        pack.add_module(k);
    }
    for (_, module) in rig.modules() {
        if !pack.take_module(module.kind) {
            return Err(format!("missing {} for rig", module.kind.name()));
        }
    }
    let mut grid = world.get_mut::<ChassisGrid>(tool).ok_or("no grid")?;
    if grid.frame != rig.frame {
        return Err("frame mismatch".into());
    }
    *grid = rig; // trips Changed<ChassisGrid> -> recompiled by compile_tools
    Ok(())
}

fn ui_center(world: &mut World, e: Entity) -> Option<Vec2> {
    let scale = world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .single(world)
        .ok()?
        .scale_factor();
    let t = world.get::<UiGlobalTransform>(e)?;
    Some(t.translation / scale)
}

fn find_fab(world: &mut World, item: Craftable) -> Option<Entity> {
    let idx = RECIPES.iter().position(|r| r.item == item)?;
    world
        .query::<(Entity, &FabButton)>()
        .iter(world)
        .find(|(_, f)| f.0 == idx)
        .map(|(e, _)| e)
}

fn find_palette(world: &mut World, sel: Selection) -> Option<Entity> {
    world
        .query::<(Entity, &PaletteButton)>()
        .iter(world)
        .find(|(_, p)| p.0 == sel)
        .map(|(e, _)| e)
}

fn find_cell(world: &mut World, x: i32, y: i32) -> Option<Entity> {
    world
        .query::<(Entity, &Cell)>()
        .iter(world)
        .find(|(_, c)| c.x == x && c.y == y)
        .map(|(e, _)| e)
}

/// Queue a click on a UI element. Its position is resolved when the pointer
/// moves, and input lands the frame after it's injected, hence the waits.
fn click_entity(
    _world: &mut World,
    s: &mut Script,
    e: Option<Entity>,
    button: MouseButton,
) -> Result<(), String> {
    let e = e.ok_or("UI element not found")?;
    s.queue.extend([
        Act::MoveTo(e),
        Act::Wait(2),
        Act::MarkPulls,
        Act::Press(button),
        Act::Wait(2),
    ]);
    if button == MouseButton::Left {
        s.queue.push_back(Act::AssertBlocked);
    }
    s.queue.extend([Act::Release(button), Act::Wait(3)]);
    Ok(())
}

fn pointer(world: &mut World, s: &mut Script, action: PointerAction) {
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap();
    let Some(target) = RenderTarget::Window(WindowRef::Entity(window)).normalize(Some(window))
    else {
        return;
    };
    world.write_message(PointerInput::new(
        SCRIPT_POINTER,
        Location {
            target,
            position: s.cursor,
        },
        action,
    ));
}

fn pointer_button(b: MouseButton) -> PointerButton {
    match b {
        MouseButton::Right => PointerButton::Secondary,
        MouseButton::Middle => PointerButton::Middle,
        _ => PointerButton::Primary,
    }
}

fn apply(world: &mut World, s: &mut Script, act: Act) {
    match act {
        Act::Move(position) => {
            let delta = position - s.cursor;
            s.cursor = position;
            pointer(world, s, PointerAction::Move { delta });
        }
        Act::MoveTo(e) => match ui_center(world, e) {
            Some(position) => {
                let delta = position - s.cursor;
                s.cursor = position;
                pointer(world, s, PointerAction::Move { delta });
            }
            None => s.check("UI element lost its layout", false, format!("{e:?}")),
        },
        // A held left button is visible to world firing through ButtonInput, as with a real mouse.
        Act::Press(button) => {
            if button == MouseButton::Left {
                world
                    .resource_mut::<ButtonInput<MouseButton>>()
                    .press(MouseButton::Left);
            }
            pointer(world, s, PointerAction::Press(pointer_button(button)));
        }
        Act::Release(button) => {
            if button == MouseButton::Left {
                world
                    .resource_mut::<ButtonInput<MouseButton>>()
                    .release(MouseButton::Left);
            }
            pointer(world, s, PointerAction::Release(pointer_button(button)));
        }
        Act::MarkPulls => s.mark_u = world.resource::<crate::combat::PlayerPulls>().0,
        Act::Key(k) => world.resource_mut::<ButtonInput<KeyCode>>().press(k),
        Act::KeyUp(k) => world.resource_mut::<ButtonInput<KeyCode>>().release(k),
        Act::Wait(n) => {
            if n > 1 {
                s.queue.push_front(Act::Wait(n - 1));
            }
        }
        Act::AssertBlocked => {
            let over = world.resource::<PointerOverUi>().0;
            let held = world
                .resource::<ButtonInput<MouseButton>>()
                .pressed(MouseButton::Left);
            let fired = world.resource::<crate::combat::PlayerPulls>().0 - s.mark_u;
            let ok = over && held && fired == 0;
            if !s.flag2 {
                s.flag2 = true;
                s.check(
                    "Phase 3 gate: workbench hover blocks world firing",
                    ok,
                    format!("pointer over UI = {over}, LMB held = {held}, world trigger pulls during the click = {fired}"),
                );
            } else if !ok {
                s.check(
                    "UI click leaked into the world",
                    false,
                    format!("over={over} held={held} pulls={fired}"),
                );
            }
        }
    }
}

/// Fire the equipped tool at the nearest available node of `kind` until `done`.
fn harvest(world: &mut World, s: &mut Script, kind: NodeKind, standoff_m: f32) -> Option<Entity> {
    let target_ok = s
        .target
        .and_then(|t| world.get::<ResourceNode>(t))
        .is_some_and(|n| n.is_available());
    if !target_ok {
        let from = player_pos(world);
        s.target = nearest_node(world, kind, from).map(|(e, _)| e);
    }
    let t = s.target?;
    let tpos = world.get::<Transform>(t)?.translation.truncate();
    teleport(world, tpos + Vec2::new(-m(standoff_m), m(0.3)));
    aim_at(world, tpos);
    hold_fire(world, true);
    Some(t)
}

// ---- The script -----------------------------------------------------------------

fn drive(world: &mut World) {
    let mut s = world.remove_resource::<Script>().unwrap();
    if s.finished {
        world.insert_resource(s);
        return;
    }
    if let Some(act) = s.queue.pop_front() {
        apply(world, &mut s, act);
        world.insert_resource(s);
        return;
    }
    s.timer += world.resource::<Time<Real>>().delta_secs();
    s.frames += 1;
    let game_t = world.resource::<Time<Virtual>>().elapsed_secs();
    let flow = stage(world, &mut s, game_t);
    let flow = if s.timer > 90.0 {
        Flow::Fail("stage timed out".into())
    } else {
        flow
    };
    match flow {
        Flow::Stay => {}
        Flow::Next | Flow::Fail(_) => {
            if let Flow::Fail(msg) = flow {
                let name = format!("stage {} aborted", s.stage);
                s.check(&name, false, msg);
                s.stage = FINISH;
            } else {
                s.stage += 1;
            }
            hold_fire(world, false);
            s.timer = 0.0;
            s.frames = 0;
            s.target = None;
            s.count = 0;
            s.flag = false;
        }
    }
    world.insert_resource(s);
}

const FINISH: usize = 100;

fn stage(world: &mut World, s: &mut Script, _game_t: f32) -> Flow {
    let dir = s.dir.clone();
    match s.stage {
        // 0. Settle, then look at the clearing.
        0 => {
            if s.timer > 1.0 {
                screenshot(world, &dir, "00_camp.png");
                return Flow::Next;
            }
            Flow::Stay
        }

        // 1. Bare-handed bootstrap: punch loose branches for 10 Wood.
        1 => {
            if stock(world, Raw::Wood) >= 10 {
                let w = stock(world, Raw::Wood);
                s.check(
                    "Step 1: punch branches bare-handed (2 force vs 1 hardness)",
                    true,
                    format!("{w} Wood"),
                );
                return Flow::Next;
            }
            if harvest(world, s, NodeKind::LooseBranch, 1.3).is_none() {
                return Flow::Fail("no branches available".into());
            }
            Flow::Stay
        }

        // 2. Open the workbench (Tab) and let the layout settle.
        2 => {
            s.queue.extend([
                Act::Key(KeyCode::Tab),
                Act::Wait(1),
                Act::KeyUp(KeyCode::Tab),
                Act::Wait(4),
            ]);
            Flow::Next
        }

        // 3. Click the fabrication buttons for the starter kit.
        3 => {
            for item in [
                Craftable::Frame(FrameKind::Regulated),
                Craftable::Module(ModuleKind::PowerCore),
                Craftable::Module(ModuleKind::ThermalValve),
                Craftable::Module(ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder)),
            ] {
                let b = find_fab(world, item);
                if let Err(e) = click_entity(world, s, b, MouseButton::Left) {
                    return Flow::Fail(format!("fab button {}: {e}", item.name()));
                }
            }
            s.queue.push_back(Act::Wait(3));
            Flow::Next
        }

        // 4. Verify the clicks fabricated everything.
        4 => {
            let eq = equipped(world);
            s.regulated = eq;
            let ok = eq.is_some()
                && modules(world, ModuleKind::PowerCore) == 1
                && modules(world, ModuleKind::ThermalValve) == 1
                && modules(world, ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder)) == 1;
            let w = stock(world, Raw::Wood);
            s.check(
                "UI: fabrication buttons build the starter kit",
                ok,
                format!("frame equipped = {}, wood left {w}", eq.is_some()),
            );
            Flow::Next
        }

        // 5. Wire Core -> Thermal Valve -> Arc Welder by clicking palette + cells.
        5 => {
            let steps = [
                (Selection::Module(ModuleKind::PowerCore), 0, 1),
                (Selection::Module(ModuleKind::ThermalValve), 1, 1),
                (
                    Selection::Module(ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder)),
                    2,
                    1,
                ),
            ];
            for (sel, x, y) in steps {
                let p = find_palette(world, sel);
                let c = find_cell(world, x, y);
                if let Err(e) = click_entity(world, s, p, MouseButton::Left)
                    .and_then(|_| click_entity(world, s, c, MouseButton::Left))
                {
                    return Flow::Fail(format!("wiring click: {e}"));
                }
            }
            // Right-click rotates the muzzle (East -> South).
            let c = find_cell(world, 2, 1);
            let _ = click_entity(world, s, c, MouseButton::Right);
            s.queue.push_back(Act::Wait(3));
            Flow::Next
        }

        // 6. The click-wired grid compiled to the expected 85-force welder.
        6 => {
            let Some(tool) = s.regulated else {
                return Flow::Fail("no frame".into());
            };
            let c = compiled(world, tool);
            let total = c.shots.first().map_or(0.0, |s| s.force.total());
            let thermal = c.shots.first().map_or(0.0, |s| s.force.thermal);
            s.check(
                "UI: clicked wiring compiles (Changed<ChassisGrid>)",
                c.shots.len() == 1 && total == 85.0 && thermal == 50.0,
                format!(
                    "{} shot(s), total force {total}, thermal {thermal}, net dmg {:.1}",
                    c.shots.len(),
                    c.net_chassis_damage
                ),
            );
            let facing = world
                .get::<ChassisGrid>(tool)
                .and_then(|g| g.get(2, 1))
                .map(|m| m.facing);
            s.check(
                "UI: right-click rotates a module",
                facing == Some(CardinalDir::South),
                format!("muzzle facing {facing:?}"),
            );
            screenshot(world, &dir, "01_workbench_welder.png");
            s.queue.extend([
                Act::Wait(5),
                Act::Key(KeyCode::Tab),
                Act::Wait(1),
                Act::KeyUp(KeyCode::Tab),
                Act::Move(Vec2::new(500.0, 450.0)),
                Act::Wait(2),
            ]);
            Flow::Next
        }

        // 7. Step 2a: welder harvests a Timber Tree at 100% yield.
        7 => {
            if s.frames == 1 {
                s.mark = stock(world, Raw::Wood) as f32;
                s.mark_u = world.resource::<CompileCounter>().0;
            }
            let wood = stock(world, Raw::Wood) as f32;
            if wood >= s.mark + 10.0 {
                let compiles = world.resource::<CompileCounter>().0 - s.mark_u;
                s.check(
                    "Step 2: Core->Valve->Welder fells timber at 100% yield",
                    stock(world, Raw::Charcoal) == 0,
                    format!("+{} Wood, 0 Charcoal", wood - s.mark),
                );
                s.check(
                    "Compile-on-edit: sustained firing never recompiles",
                    compiles == 0,
                    format!("{compiles} compiles while firing"),
                );
                return Flow::Next;
            }
            harvest(world, s, NodeKind::TimberTree, 4.0);
            Flow::Stay
        }

        // 8. Step 2b: Chem Overclocker overkill vaporizes a tree into 10% charcoal.
        8 => {
            if s.frames == 1 {
                if let Err(e) = fab(world, Craftable::Module(ModuleKind::ChemOverclocker)) {
                    return Flow::Fail(e);
                }
                if let Err(e) = install(world, s.regulated.unwrap(), rigs::overkill()) {
                    return Flow::Fail(e);
                }
                s.mark = stock(world, Raw::Wood) as f32;
                return Flow::Stay;
            }
            let tool = s.regulated.unwrap();
            if world
                .get::<FrameState>(tool)
                .is_some_and(|f| f.lockout > 0.0)
                && !s.flag
            {
                s.flag = true;
                screenshot(world, &dir, "02_overkill_lockout.png");
            }
            if stock(world, Raw::Charcoal) >= 1 {
                let wood_gain = stock(world, Raw::Wood) as f32 - s.mark;
                s.check(
                    "Step 2: overclocked shot (135 > 100 ceiling) vaporizes timber to 10% charcoal",
                    wood_gain == 0.0,
                    format!("+1 Charcoal, +{wood_gain} Wood"),
                );
                s.check(
                    "Regulated frame: net > 0 fires, then thermal lockout",
                    s.flag,
                    "lockout observed",
                );
                return Flow::Next;
            }
            harvest(world, s, NodeKind::TimberTree, 4.0);
            Flow::Stay
        }

        // 9. Step 3a: a weak shot (bare Core -> Welder, 50 force) deflects off iron.
        9 => {
            if s.frames == 1 {
                let bare = ChassisGrid::new(FrameKind::Regulated)
                    .with(0, 1, ModuleKind::PowerCore, CardinalDir::East)
                    .with(
                        1,
                        1,
                        ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder),
                        CardinalDir::East,
                    );
                if let Err(e) = install(world, s.regulated.unwrap(), bare) {
                    return Flow::Fail(e);
                }
                return Flow::Stay;
            }
            let t = harvest(world, s, NodeKind::IronVein, 4.0);
            if s.timer > 1.5 {
                let hp = t
                    .and_then(|t| world.get::<MaterialResistance>(t))
                    .map(|m| (m.hp, m.max_hp));
                s.check(
                    "Step 3: weak shot (50) deflects off Iron (floor 65)",
                    hp.is_some_and(|(h, mx)| h == mx),
                    format!("vein hp {hp:?}"),
                );
                return Flow::Next;
            }
            Flow::Stay
        }

        // 10. Step 3b: rewire Core -> Kinetic Amp -> Valve -> Welder and mine 15 Iron.
        10 => {
            if s.frames == 1 {
                if let Err(e) = fab(world, Craftable::Module(ModuleKind::KineticAmp)) {
                    return Flow::Fail(e);
                }
                if let Err(e) = install(world, s.regulated.unwrap(), rigs::breaker()) {
                    return Flow::Fail(e);
                }
                return Flow::Stay;
            }
            if stock(world, Raw::Iron) >= 15 {
                let slag = stock(world, Raw::Slag);
                s.check(
                    "Step 3: rewired breaker (125) mines pure Iron",
                    slag == 0,
                    format!("{} Iron, {slag} Slag", stock(world, Raw::Iron)),
                );
                return Flow::Next;
            }
            harvest(world, s, NodeKind::IronVein, 4.0);
            Flow::Stay
        }

        // 11. Craft the Unthrottled 4x4 Volatile Frame from 15 Iron.
        11 => {
            let before = world
                .query_filtered::<Entity, With<Carried>>()
                .iter(world)
                .count();
            let r = fab(world, Craftable::Frame(FrameKind::Volatile));
            let after: Vec<Entity> = world
                .query_filtered::<Entity, With<Carried>>()
                .iter(world)
                .collect();
            s.volatile = after.iter().copied().find(|&e| Some(e) != s.regulated);
            s.check(
                "Step 3: craft the Volatile 4x4 frame from 15 Iron",
                r.is_ok() && after.len() == before + 1,
                format!("{r:?}"),
            );
            Flow::Next
        }

        // 12-13. Farm materials for the bomb rig and the extractor (renewable nodes).
        12 => {
            if s.frames == 1
                && let Err(e) = install(world, s.regulated.unwrap(), rigs::welder())
            {
                return Flow::Fail(e);
            }
            if stock(world, Raw::Wood) >= 24 {
                return Flow::Next;
            }
            harvest(world, s, NodeKind::TimberTree, 4.0);
            Flow::Stay
        }
        13 => {
            if s.frames == 1
                && let Err(e) = install(world, s.regulated.unwrap(), rigs::breaker())
            {
                return Flow::Fail(e);
            }
            if stock(world, Raw::Iron) >= 13 {
                let (w, i) = (stock(world, Raw::Wood), stock(world, Raw::Iron));
                s.check(
                    "Economy: wood and iron are renewable",
                    true,
                    format!("farmed to {w} Wood, {i} Iron"),
                );
                return Flow::Next;
            }
            harvest(world, s, NodeKind::IronVein, 4.0);
            Flow::Stay
        }

        // 14. Build the TSplitter + Chem Overclocker convergence bomb in the volatile frame.
        14 => {
            let _ = install(
                world,
                s.regulated.unwrap(),
                ChassisGrid::new(FrameKind::Regulated),
            );
            for item in [
                ModuleKind::ChemOverclocker,
                ModuleKind::TSplitter,
                ModuleKind::Conduit,
                ModuleKind::Conduit,
                ModuleKind::MuzzleEmitter(MuzzleKind::KineticLauncher),
            ] {
                if let Err(e) = fab(world, Craftable::Module(item)) {
                    return Flow::Fail(format!("{}: {e}", item.name()));
                }
            }
            let Some(v) = s.volatile else {
                return Flow::Fail("no volatile frame".into());
            };
            if let Err(e) = install(world, v, rigs::convergence_bomb()) {
                return Flow::Fail(e);
            }
            equip(world, v);
            Flow::Next
        }

        // 15. Step 4: one-shot a Scrap-Golem, detonate in hand, survive, salvage.
        15 => {
            let v = s.volatile.unwrap();
            if s.frames == 1 {
                let c = compiled(world, v);
                s.check(
                    "Step 4: convergence rig compiles to one merged shot, net dmg > 60",
                    c.shots.len() == 1 && !c.convergences.is_empty() && c.net_chassis_damage > 60.0,
                    format!(
                        "shot force {:.0}, net chassis damage {:.1}",
                        c.shots.first().map_or(0.0, |s| s.force.total()),
                        c.net_chassis_damage
                    ),
                );
                let spot = Vec2::new(m(-10.0), m(70.0));
                teleport(world, spot);
                let mut q = CommandQueue::default();
                let g = spawn_golem(
                    &mut Commands::new(&mut q, world),
                    spot + Vec2::X * m(8.0),
                    None,
                );
                q.apply(world);
                s.golem = Some(g);
                s.blast_at = spot;
                return Flow::Stay;
            }
            let g = s.golem.unwrap();
            if s.count == 0 && s.timer > 0.6 {
                // Pull the trigger exactly once.
                let gpos = world.get::<Transform>(g).map(|t| t.translation.truncate());
                if let Some(gp) = gpos {
                    aim_at(world, gp);
                }
                let pe = player_e(world);
                s.mark = world.get::<Player>(pe).unwrap().hp;
                hold_fire(world, true);
                s.count = 1;
                return Flow::Stay;
            }
            if s.count == 1 {
                hold_fire(world, false);
                s.count = 2;
                s.mark_u = s.frames as u64;
                return Flow::Stay;
            }
            if s.count == 2 && s.frames as u64 == s.mark_u + 6 {
                screenshot(world, &dir, "03_detonation.png");
                let pickups = world.query::<&ModulePickup>().iter(world).count();
                s.check(
                    "Step 4: detonation scatters every module as a pickup",
                    pickups >= 9,
                    format!("{pickups} module pickups"),
                );
            }
            if s.count == 2 && s.timer > 2.5 {
                let frame_gone = world.get_entity(v).is_err();
                let golem_gone = world.get_entity(g).is_err();
                let pe = player_e(world);
                let hp = world.get::<Player>(pe).unwrap().hp;
                s.check(
                    "Step 4: frame catastrophically detonates",
                    frame_gone,
                    format!("volatile frame entity despawned = {frame_gone}"),
                );
                s.check(
                    "Step 4: the amplified shot one-shots a 400 HP Scrap-Golem",
                    golem_gone,
                    format!("golem gone = {golem_gone}"),
                );
                s.check(
                    "Step 4: player survives the backblast",
                    hp > 0.0 && hp < s.mark,
                    format!("HP {:.0} -> {hp:.0}", s.mark),
                );
                // Walk back over the debris to collect it.
                teleport(world, s.blast_at);
                s.count = 3;
                s.timer = 0.0;
                return Flow::Stay;
            }
            if s.count == 3 && s.timer > 3.0 {
                let left = world.query::<&ModulePickup>().iter(world).count();
                let launchers = modules(
                    world,
                    ModuleKind::MuzzleEmitter(MuzzleKind::KineticLauncher),
                );
                s.check(
                    "Step 4: salvage - scattered modules are looted back",
                    left == 0 && launchers >= 1,
                    format!("{left} pickups left on the ground"),
                );
                return Flow::Next;
            }
            Flow::Stay
        }

        // 16. Step 5: deploy an Automated Extractor over a vein with a regulated Kinetic Amp circuit.
        16 => {
            for item in [
                Craftable::AutomatedExtractor,
                Craftable::Module(ModuleKind::RegulatorValve),
            ] {
                if let Err(e) = fab(world, item) {
                    return Flow::Fail(format!("{}: {e}", item.name()));
                }
            }
            let Some((_, vpos)) =
                nearest_node(world, NodeKind::IronVein, Vec2::new(m(60.0), m(-20.0)))
            else {
                return Flow::Fail("no vein".into());
            };
            teleport(world, vpos + Vec2::new(-m(4.0), 0.0));
            let pos = player_pos(world);
            let mut pack = world.remove_resource::<Pack>().unwrap();
            let veins: Vec<(Vec2, NodeKind)> = world
                .query::<(&Transform, &ResourceNode)>()
                .iter(world)
                .map(|(t, n)| (t.translation.truncate(), n.kind))
                .collect();
            let existing: Vec<Vec2> = world
                .query_filtered::<&Transform, With<AutomatedExtractor>>()
                .iter(world)
                .map(|t| t.translation.truncate())
                .collect();
            let mut q = CommandQueue::default();
            let r = deploy_extractor(
                &mut Commands::new(&mut q, world),
                &mut pack,
                pos,
                veins.into_iter(),
                existing.into_iter(),
            );
            q.apply(world);
            world.insert_resource(pack);
            let Ok(ex) = r else {
                return Flow::Fail(format!("deploy: {r:?}"));
            };
            s.extractor = Some(ex);
            if let Err(e) = install(world, ex, rigs::extractor_circuit()) {
                return Flow::Fail(e);
            }
            // Head back to camp; let the machine work. Fast-forward time 3x.
            teleport(world, Vec2::new(0.0, m(-4.0)));
            world
                .resource_mut::<Time<Virtual>>()
                .set_relative_speed(3.0);
            Flow::Next
        }

        // 17. The extractor fires through FireTool, fills its hopper, resonates, and draws a raid.
        17 => {
            let ex = s.extractor.unwrap();
            if s.frames == 2 {
                let c = compiled(world, ex);
                let f = c.shots.first().map_or(0.0, |s| s.force.total());
                s.check(
                    "Step 5: extractor circuit is in iron's window (65-200)",
                    (65.0..=200.0).contains(&f) && c.net_chassis_damage == 0.0,
                    format!("{f:.0} force, net dmg {:.1}", c.net_chassis_damage),
                );
            }
            let hopper = world
                .get::<AutomatedExtractor>(ex)
                .map_or(0, |x| x.hopper.count(Raw::Iron));
            if hopper >= 5 && !s.flag {
                s.flag = true;
                s.check(
                    "Step 5: extractor harvests pure Iron via the shared FireTool path",
                    true,
                    format!("hopper {hopper} Iron"),
                );
            }
            let raids = world.resource::<Resonance>().raids;
            if s.frames.is_multiple_of(120) {
                let r = world.resource::<Resonance>();
                let (lvl, src) = (r.level, r.source);
                let golems: Vec<String> = world
                    .query::<&Golem>()
                    .iter(world)
                    .map(|g| format!("{:?}->{:?}", g.state, g.target))
                    .collect();
                let ehp = world.get::<MaterialResistance>(ex).map(|m| m.hp);
                info!(
                    "smoke: diag t={:.1} resonance={lvl:.1} source={src:?} ex={ex:?} raids={raids} hopper={hopper} ex_hp={ehp:?} golems={golems:?}",
                    s.timer
                );
            }
            let raiders = world
                .query::<&Golem>()
                .iter(world)
                .filter(|g| g.target == Some(ex))
                .count();
            if raids >= 1 && !s.raid_seen && raiders >= 2 {
                s.raid_seen = true;
                s.mark = s.timer;
                s.check(
                    "Step 5: Aether Resonance spawns a 2-Golem raid on the extractor",
                    raiders == 2,
                    format!("{raiders} raiders targeting the extractor"),
                );
                screenshot(world, &dir, "04_raid_spawned.png");
            }
            if s.raid_seen {
                let hp = world.get::<MaterialResistance>(ex).map(|m| m.hp);
                let hit = hp.is_none_or(|h| h < 300.0);
                if hit {
                    // Follow the action for the final screenshot.
                    if let Some(tf) = world.get::<Transform>(ex) {
                        let p = tf.translation.truncate() + Vec2::new(-m(4.0), m(1.0));
                        teleport(world, p);
                    }
                    if s.timer > s.mark + 1.5 {
                        s.check(
                            "Step 5: raiders reach and slam the extractor",
                            true,
                            format!("extractor hp {hp:?}"),
                        );
                        screenshot(world, &dir, "05_raid_on_extractor.png");
                        world
                            .resource_mut::<Time<Virtual>>()
                            .set_relative_speed(1.0);
                        return Flow::Next;
                    }
                }
            }
            Flow::Stay
        }

        // 18. Toggle the camera to top-down (F1) and back: both views render the same game.
        18 => {
            if s.frames == 1 {
                screenshot(world, &dir, "06_iso.png");
                s.queue
                    .extend([Act::Key(KeyCode::F1), Act::Wait(1), Act::KeyUp(KeyCode::F1)]);
                return Flow::Stay;
            }
            if s.timer > 1.5 && s.count == 0 {
                s.count = 1;
                let mode = world.resource::<crate::view::ViewBasis>().mode;
                s.check(
                    "F1 toggles the top-down view",
                    mode == crate::view::ViewMode::TopDown,
                    format!("{mode:?}"),
                );
                screenshot(world, &dir, "07_topdown.png");
            }
            // Give the last screenshot time to be written before exiting.
            if s.timer > 4.0 {
                s.stage = FINISH;
            }
            Flow::Stay
        }

        _ => {
            // Report and exit.
            let passed = s.checks.iter().filter(|c| c.ok).count();
            let failed: Vec<&Check> = s.checks.iter().filter(|c| !c.ok).collect();
            let mut report = format!(
                "Aether-Foundry loop verification: {passed}/{} checks passed\n\n",
                s.checks.len()
            );
            for c in &s.checks {
                report += &format!(
                    "[{}] {}\n       {}\n",
                    if c.ok { "PASS" } else { "FAIL" },
                    c.name,
                    c.detail
                );
            }
            let _ = std::fs::write(dir.join("results.txt"), &report);
            info!("smoke: {}", report.lines().next().unwrap_or_default());
            s.finished = true;
            world.write_message(if failed.is_empty() && !s.checks.is_empty() {
                AppExit::Success
            } else {
                AppExit::error()
            });
            Flow::Stay
        }
    }
}
