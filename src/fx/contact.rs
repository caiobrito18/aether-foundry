//! Art-spec contact sheets: `AETHER_CONTACT=<dir> cargo run`.
//!
//! First captures full-window scenes of the live game (`scene_camp.png`,
//! `scene_mid.png`, `scene_outer.png`, moving the player between biomes), then
//! lays out every look on a `#2b362e` backdrop at real in-game scale (iso
//! view, gameplay zoom), saves 512x512 crops, then exits:
//! * `contact_world.png`: trees, crystal, vein, beacon, boulder, props, camp
//! * `contact_units.png`: golem, warden, stalker, player, mite, sapper,
//!   extractor, pickup
//! * `contact_tech.png`: extractors (top) and players (bottom) in each tech
//!   style, left to right: steampunk, magipunk, cyberpunk, chempunk
//! * `contact_poses.png`: animation poses. Top: golem walking, golem winding
//!   up a slam. Bottom: player, mite, sapper, warden walking in place,
//!   stalker raising its blades.
//!
//! Subjects are logic-free entities painted directly (no AI, no physics), so
//! the sheet is deterministic and gameplay never sees it.

use std::path::PathBuf;

use aether_foundry::core::bestiary::EnemyKind;
use aether_foundry::core::economy::NodeKind;
use aether_foundry::core::worldgen::Biome;
use bevy::prelude::*;
use avian2d::prelude::LinearVelocity;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk};
use bevy::window::PrimaryWindow;

use super::anim::PoseState;
use super::paint::{Art, MatCache, Painted, Painter, TechStyle, hash, pal, root};
use super::terrain::{CampProp, CloudShadow, Mote, Prop, paint_camp_prop, paint_prop};
use super::units::{
    paint_beacon, paint_boulder, paint_enemy, paint_extractor, paint_node, paint_pickup, paint_player,
};
use crate::view::{ViewBasis, VisualRoot};
use crate::world::MainCamera;
use crate::world::enemy::EnemyState;
use crate::world::player::Player;
use crate::{GameSet, m};

#[derive(Resource)]
struct Contact {
    dir: PathBuf,
    frame: u32,
}

/// Everything spawned for the current sheet.
#[derive(Component)]
struct SheetItem;

const SHEETS: [&str; 4] = [
    "contact_world.png",
    "contact_units.png",
    "contact_tech.png",
    "contact_poses.png",
];
/// Frames between sheets (time to spawn, settle into poses, and capture).
const STEP: u32 = 90;
/// Live scenes: (player position in metres, file). Each gets `SCENE_STEP` frames.
const SCENES: [((f32, f32), &str); 6] = [
    ((0.0, -4.0), "scene_camp.png"),
    ((236.0, 70.0), "scene_mid.png"),
    ((610.0, -30.0), "scene_outer.png"),
    // Workbench open with a pinned tooltip (on a Modifiers tile).
    ((0.0, -4.0), "scene_workbench.png"),
    // Touch layout forced on (sticks, action buttons, moved HUD).
    ((40.0, 2.0), "scene_touch.png"),
    // Pause menu with settings.
    ((40.0, 2.0), "scene_pause.png"),
];
const SCENE_STEP: u32 = 90;
const START: u32 = 40 + SCENE_STEP * SCENES.len() as u32;

pub fn plugin(app: &mut App) {
    if let Ok(dir) = std::env::var("AETHER_CONTACT") {
        let dir = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        app.insert_resource(Contact { dir, frame: 0 })
            .add_systems(Update, (hide_world, run).chain().after(GameSet::Present));
    }
}

/// Keep the live world (and ambience) out of the shot.
fn hide_world(
    contact: Res<Contact>,
    mut roots: Query<(&mut Visibility, Option<&SheetItem>), Or<(With<VisualRoot>, With<CloudShadow>, With<Mote>)>>,
) {
    if contact.frame < START {
        return;
    }
    for (mut v, item) in &mut roots {
        if item.is_none() && *v != Visibility::Hidden {
            *v = Visibility::Hidden;
        }
    }
}

fn run(
    mut commands: Commands,
    mut contact: ResMut<Contact>,
    art: Res<Art>,
    mut mats: ResMut<Assets<ColorMaterial>>,
    mut cache: ResMut<MatCache>,
    basis: Res<ViewBasis>,
    cam: Single<&Transform, With<MainCamera>>,
    window: Single<&Window, With<PrimaryWindow>>,
    items: Query<Entity, (With<SheetItem>, Without<ChildOf>)>,
    painted: Query<&Painted, With<SheetItem>>,
    mut shadows: Query<&mut Transform, (Without<MainCamera>, Without<Player>)>,
    mut player: Single<(&mut Transform, &mut LinearVelocity), (With<Player>, Without<MainCamera>)>,
    mut wb: ResMut<crate::ui::Workbench>,
    mut ui_state: (ResMut<crate::ui::pause::Settings>, ResMut<crate::ui::pause::Paused>),
    mut exit: MessageWriter<AppExit>,
) {
    contact.frame += 1;
    let f = contact.frame;
    let (ref mut settings, ref mut paused) = ui_state;
    if f < START {
        if f >= 40 {
            let (i, t) = (((f - 40) / SCENE_STEP) as usize, (f - 40) % SCENE_STEP);
            let ((x, y), file) = SCENES[i];
            if t == 0 {
                player.0.translation = Vec2::new(m(x), m(y)).extend(player.0.translation.z);
                // Undo the previous scene's UI state.
                wb.open = false;
                commands.remove_resource::<crate::ui::tooltip::ForceTip>();
                if file == "scene_touch.png" {
                    settings.touch = crate::ui::pause::TouchMode::On;
                }
                if file == "scene_pause.png" {
                    paused.0 = true;
                }
                if file == "scene_workbench.png" {
                    wb.open = true;
                    let tip = crate::ui::tooltip::Tip::Craft(6); // Chem Overclocker
                    commands.insert_resource(crate::ui::tooltip::ForceTip { tip, at: Vec2::new(1180.0, 560.0) });
                }
            }
            player.1.0 = Vec2::ZERO;
            if t == SCENE_STEP - 10 {
                let path = contact.dir.join(file);
                info!("contact: {}", path.display());
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
            }
            if i == SCENES.len() - 1 && t == SCENE_STEP - 2 {
                paused.0 = false;
                settings.touch = crate::ui::pause::TouchMode::Auto;
                wb.open = false;
                commands.remove_resource::<crate::ui::tooltip::ForceTip>();
                player.0.translation = Vec2::new(0.0, m(-4.0)).extend(player.0.translation.z);
            }
        }
        return;
    }
    let k = (f - START) / STEP;
    let phase = (f - START) % STEP;
    if k as usize >= SHEETS.len() {
        if phase == STEP / 2 {
            info!("contact: done");
            exit.write(AppExit::Success);
        }
        return;
    }
    match phase {
        0 => {
            for e in &items {
                commands.entity(e).despawn();
            }
            let centre = cam.translation.truncate();
            let mut p = Painter::new(&art, &mut mats, &mut cache);
            // Backdrop: a screen-aligned #2b362e card above the ground.
            let (rot, scale) = basis.billboard();
            commands.spawn((
                SheetItem,
                Sprite::from_color(pal::MEADOW, Vec2::splat(900.0 * basis.zoom)),
                Transform {
                    translation: centre.extend(0.3),
                    rotation: rot,
                    scale,
                },
            ));
            let at = |sx: f32, sy: f32| centre + basis.screen_to_world(Vec2::new(sx, sy) * basis.zoom);
            match k {
                0 => sheet_world(&mut commands, &mut p, &at),
                1 => sheet_units(&mut commands, &mut p, &at),
                2 => sheet_tech(&mut commands, &mut p, &at),
                _ => sheet_poses(&mut commands, &mut p, &at),
            }
        }
        3 => {
            // Lift subject shadows above the backdrop.
            for pt in &painted {
                if let Ok(mut tf) = shadows.get_mut(pt.shadow) {
                    tf.translation.z = 0.35 - 1.0;
                }
            }
        }
        p if p == STEP - 10 => {
            let path = contact.dir.join(SHEETS[k as usize]);
            let side = (512.0 * window.scale_factor()).round() as u32;
            info!("contact: {}", path.display());
            commands
                .spawn(Screenshot::primary_window())
                .observe(move |shot: On<ScreenshotCaptured>| {
                    let Ok(img) = shot.image.clone().try_into_dynamic() else {
                        error!("contact: unreadable screenshot");
                        return;
                    };
                    let (w, h) = (img.width(), img.height());
                    let s = side.min(w).min(h);
                    let crop = img.crop_imm((w - s) / 2, (h - s) / 2, s, s).to_rgb8();
                    if let Err(e) = crop.save(&path) {
                        error!("contact: {e}");
                    }
                });
        }
        _ => {}
    }
}

/// A logic-free subject at a world position (z 1 like real entities).
fn subject(commands: &mut Commands, at: Vec2) -> Entity {
    commands
        .spawn((SheetItem, Transform::from_translation(at.extend(1.0)), Visibility::default()))
        .id()
}

/// A position whose hash satisfies `pred` (picks tree variants).
fn variant(pred: impl Fn(f32) -> bool) -> Vec2 {
    (0..500)
        .map(|i| Vec2::new(i as f32 * 3.3 + 1.0, i as f32 * 1.7 - 2.0))
        .find(|p| pred(hash(*p)))
        .unwrap_or(Vec2::ZERO)
}

fn node(commands: &mut Commands, p: &mut Painter, at: Vec2, kind: NodeKind, hash_pos: Vec2) {
    let e = subject(commands, at);
    paint_node(commands, p, e, 1.0, kind, hash_pos);
    mark_root(commands, e);
}

/// Tag a subject's visual root and shadow (found via its `Painted` record
/// once the spawn commands have applied) so `hide_world` leaves them alone.
fn mark_root(commands: &mut Commands, e: Entity) {
    commands.queue(move |world: &mut World| {
        if let Some(pt) = world.get::<Painted>(e) {
            let (r, s) = (pt.root, pt.shadow);
            world.entity_mut(r).insert(SheetItem);
            world.entity_mut(s).insert(SheetItem);
        }
    });
}

fn prop(commands: &mut Commands, p: &mut Painter, at: Vec2, kind: Prop, h: f32, biome: Biome, shadow_m: f32) {
    let e = subject(commands, at);
    let v = root(commands, p, e, 1.0, m(shadow_m));
    mark_root(commands, e);
    commands.entity(v).with_children(|c| paint_prop(c, p, kind, h, biome));
}

fn camp(commands: &mut Commands, p: &mut Painter, at: Vec2, kind: CampProp, r: f32) {
    let e = subject(commands, at);
    let v = root(commands, p, e, 1.0, m(r));
    mark_root(commands, e);
    commands.entity(v).with_children(|c| paint_camp_prop(c, p, kind, TechStyle::Magipunk));
}

fn sheet_world(commands: &mut Commands, p: &mut Painter, at: &dyn Fn(f32, f32) -> Vec2) {
    node(commands, p, at(-185.0, 40.0), NodeKind::TimberTree, variant(|h| h < 0.3));
    node(commands, p, at(-95.0, 40.0), NodeKind::TimberTree, variant(|h| h > 0.7));
    node(commands, p, at(-10.0, 40.0), NodeKind::AetherCrystal, Vec2::ONE);
    node(commands, p, at(85.0, 40.0), NodeKind::IronVein, Vec2::new(4.0, 9.0));
    let e = subject(commands, at(190.0, 40.0));
    paint_beacon(commands, p, e, 1.0, TechStyle::Magipunk);
    mark_root(commands, e);

    let e = subject(commands, at(-200.0, -75.0));
    paint_boulder(commands, p, e, 1.0, 2.0, Vec2::ONE);
    mark_root(commands, e);
    camp(commands, p, at(-120.0, -75.0), CampProp::Tent, 1.6);
    prop(commands, p, at(-40.0, -75.0), Prop::Ruin, 0.6, Biome::MidRing, 1.0);
    prop(commands, p, at(30.0, -75.0), Prop::SlateSpire, 0.7, Biome::OuterRing, 0.7);
    prop(commands, p, at(100.0, -75.0), Prop::SlagHeap, 0.5, Biome::OuterRing, 1.1);
    camp(commands, p, at(160.0, -75.0), CampProp::Lantern, 0.3);
    camp(commands, p, at(215.0, -75.0), CampProp::Crates, 0.8);

    let row = -195.0;
    prop(commands, p, at(-215.0, row), Prop::Bush, 0.7, Biome::MidRing, 0.9);
    prop(commands, p, at(-150.0, row), Prop::Log, 0.5, Biome::MidRing, 1.1);
    prop(commands, p, at(-95.0, row), Prop::Stump, 0.5, Biome::MidRing, 0.45);
    prop(commands, p, at(-55.0, row), Prop::Rock, 0.3, Biome::MidRing, 0.45);
    prop(commands, p, at(-20.0, row), Prop::Mushrooms, 0.5, Biome::MidRing, 0.3);
    prop(commands, p, at(15.0, row), Prop::CrystalShard, 0.5, Biome::OuterRing, 0.45);
    prop(commands, p, at(50.0, row), Prop::Tuft, 0.4, Biome::MidRing, 0.2);
    prop(commands, p, at(75.0, row), Prop::Tuft, 0.9, Biome::OuterRing, 0.2);
    prop(commands, p, at(100.0, row), Prop::Flower, 0.1, Biome::MidRing, 0.15);
    prop(commands, p, at(120.0, row), Prop::Flower, 0.6, Biome::MidRing, 0.15);
    camp(commands, p, at(160.0, row), CampProp::Barrels, 0.6);
    node(commands, p, at(215.0, row), NodeKind::LooseBranch, Vec2::ONE);
}

fn enemy(commands: &mut Commands, p: &mut Painter, at: Vec2, kind: EnemyKind) {
    let e = subject(commands, at);
    paint_enemy(commands, p, e, 1.0, kind, false);
    mark_root(commands, e);
}

fn sheet_units(commands: &mut Commands, p: &mut Painter, at: &dyn Fn(f32, f32) -> Vec2) {
    enemy(commands, p, at(-150.0, -40.0), EnemyKind::ScrapGolem);
    enemy(commands, p, at(30.0, -40.0), EnemyKind::ShieldWarden);
    enemy(commands, p, at(170.0, -40.0), EnemyKind::ResonanceStalker);
    let e = subject(commands, at(-200.0, -215.0));
    paint_player(commands, p, e, 1.0, TechStyle::Magipunk, false);
    mark_root(commands, e);
    enemy(commands, p, at(-130.0, -215.0), EnemyKind::SwarmMite);
    enemy(commands, p, at(-65.0, -215.0), EnemyKind::VolatileSapper);
    let e = subject(commands, at(30.0, -215.0));
    paint_extractor(commands, p, e, 1.0, TechStyle::Magipunk, false);
    mark_root(commands, e);
    let e = subject(commands, at(120.0, -215.0));
    paint_pickup(commands, p, e, 1.0, "W");
    mark_root(commands, e);
    enemy(commands, p, at(180.0, -215.0), EnemyKind::SwarmMite);
}

fn sheet_tech(commands: &mut Commands, p: &mut Painter, at: &dyn Fn(f32, f32) -> Vec2) {
    for (i, style) in TechStyle::ALL.into_iter().enumerate() {
        let x = -180.0 + 120.0 * i as f32;
        let e = subject(commands, at(x, 0.0));
        paint_extractor(commands, p, e, 1.0, style, false);
        mark_root(commands, e);
        let e = subject(commands, at(x, -200.0));
        paint_player(commands, p, e, 1.0, style, false);
        mark_root(commands, e);
    }
}

/// A subject that walks in place (a velocity with no rigid body is inert, but
/// the gait reads it) or holds an AI state.
fn posed(commands: &mut Commands, p: &mut Painter, at: Vec2, kind: Option<EnemyKind>, walk: bool, state: Option<EnemyState>) {
    let e = subject(commands, at);
    if walk {
        commands.entity(e).insert(LinearVelocity(Vec2::new(m(2.6), m(-0.6))));
    }
    if let Some(s) = state {
        commands.entity(e).insert(PoseState(s));
    }
    match kind {
        Some(k) => paint_enemy(commands, p, e, 1.0, k, false),
        None => paint_player(commands, p, e, 1.0, TechStyle::Magipunk, false),
    }
    mark_root(commands, e);
}

fn sheet_poses(commands: &mut Commands, p: &mut Painter, at: &dyn Fn(f32, f32) -> Vec2) {
    posed(commands, p, at(-150.0, -40.0), Some(EnemyKind::ScrapGolem), true, None);
    posed(commands, p, at(110.0, -40.0), Some(EnemyKind::ScrapGolem), false, Some(EnemyState::Windup));
    posed(commands, p, at(-205.0, -215.0), None, true, None);
    posed(commands, p, at(-135.0, -215.0), Some(EnemyKind::SwarmMite), true, None);
    posed(commands, p, at(-70.0, -215.0), Some(EnemyKind::VolatileSapper), true, None);
    posed(commands, p, at(40.0, -215.0), Some(EnemyKind::ShieldWarden), true, None);
    posed(commands, p, at(185.0, -215.0), Some(EnemyKind::ResonanceStalker), false, Some(EnemyState::Windup));
}
