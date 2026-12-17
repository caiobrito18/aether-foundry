//! The live workbench: a `Display::Grid` view of the active `ChassisGrid`.
//!
//! * Tab / E toggles it. The world keeps running underneath.
//! * Palette: pick a module (or Erase). Left-click a cell to place / clear,
//!   right-click to rotate (right-click an empty cell to turn the placement facing).
//! * Fabrication: one click per recipe.
//! * Telemetry strip: output force per channel, net chassis damage, status badge.
//!
//! Edits go through `&mut ChassisGrid`, which trips `Changed<ChassisGrid>` and
//! recompiles the tool; nothing here evaluates the grid itself.

use aether_foundry::core::economy::{Craftable, NodeKind, RECIPES};
use aether_foundry::core::force::{Channel, MaterialResistance};
use aether_foundry::core::frame::FrameState;
use aether_foundry::core::grid::{
    BleedCause, CardinalDir, ChassisGrid, CompiledTool, Module, ModuleKind,
};
use aether_foundry::core::telemetry::{StatusBadge, status_badge};
use bevy::prelude::*;

use super::{PANEL_BG, PANEL_BORDER, TEXT, TEXT_DIM, label};
use crate::combat::{AutomatedExtractor, Carried, spawn_carried_frame, spawn_extractor};
use crate::fx::Floater;
use crate::world::ResourceNode;
use crate::world::golem::Golem;
use crate::world::pickups::Pack;
use crate::world::player::Player;
use crate::{GameSet, m};

const CELL: f32 = 62.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The frame in the player's hand.
    Hand,
    /// A machine (extractor) the player is standing at.
    Machine(Entity),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Module(ModuleKind),
    Erase,
}

#[derive(Resource, Debug)]
pub struct Workbench {
    pub open: bool,
    pub target: Target,
    pub selected: Selection,
    /// Facing given to newly placed modules.
    pub facing: CardinalDir,
}

impl Default for Workbench {
    fn default() -> Self {
        Self {
            open: false,
            target: Target::Hand,
            selected: Selection::Module(ModuleKind::PowerCore),
            facing: CardinalDir::East,
        }
    }
}

impl Workbench {
    pub fn target_entity(&self, player: &Player) -> Option<Entity> {
        match self.target {
            Target::Hand => player.equipped,
            Target::Machine(e) => Some(e),
        }
    }
}

#[derive(Component)]
struct Root;
#[derive(Component)]
struct GridHost {
    built: Option<(Entity, i32, i32)>,
}
#[derive(Component)]
pub(crate) struct Cell {
    pub x: i32,
    pub y: i32,
}
#[derive(Component)]
struct CellText {
    x: i32,
    y: i32,
}
#[derive(Component)]
pub(crate) struct PaletteButton(pub Selection);
#[derive(Component)]
struct PaletteText(Selection);
#[derive(Component)]
pub(crate) struct FabButton(pub usize);
#[derive(Component)]
struct FabText(usize);
#[derive(Component)]
struct TargetText;
#[derive(Component)]
struct TelemetryText;
#[derive(Component)]
struct Badge;
#[derive(Component)]
struct BadgeText;
#[derive(Component)]
struct FacingText;

pub struct WorkbenchPlugin;

impl Plugin for WorkbenchPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Workbench>()
            .add_systems(Startup, spawn_workbench)
            .add_systems(Update, toggle.in_set(GameSet::Input))
            .add_systems(
                Update,
                (rebuild_grid, refresh).chain().in_set(GameSet::Present),
            );
    }
}

// ---- Actions (also used by the scripted smoke run) ---------------------------

/// Pay for and produce one craftable. Returns a message for the player.
pub fn fabricate(
    commands: &mut Commands,
    pack: &mut Pack,
    player: &mut Player,
    item: Craftable,
) -> Result<String, String> {
    let recipe = aether_foundry::core::economy::recipe(item).ok_or("no recipe")?;
    if !pack.stock.pay(recipe.cost) {
        let need: Vec<String> = recipe
            .cost
            .iter()
            .map(|(r, n)| format!("{n} {}", r.name()))
            .collect();
        return Err(format!("Need {}", need.join(" + ")));
    }
    match item {
        Craftable::Frame(kind) => {
            let e = spawn_carried_frame(commands, kind);
            if player.equipped.is_none() {
                player.equipped = Some(e);
            }
        }
        Craftable::Module(kind) => pack.add_module(kind),
        Craftable::AutomatedExtractor => pack.extractors += 1,
    }
    Ok(format!("Fabricated {}", item.name()))
}

/// Deploy a fabricated extractor over the nearest free iron vein within 10 m.
pub fn deploy_extractor(
    commands: &mut Commands,
    pack: &mut Pack,
    player_pos: Vec2,
    veins: impl Iterator<Item = (Vec2, NodeKind)>,
    existing: impl Iterator<Item = Vec2> + Clone,
) -> Result<Entity, String> {
    if pack.extractors == 0 {
        return Err("Fabricate an Automated Extractor first".into());
    }
    let vein = veins
        .filter(|(_, k)| *k == NodeKind::IronVein)
        .map(|(p, _)| p)
        .filter(|p| p.distance(player_pos) < m(10.0))
        .filter(|p| {
            existing
                .clone()
                .all(|x| x.distance(*p + Vec2::Y * m(3.4)) > m(1.0))
        })
        .min_by(|a, b| a.distance(player_pos).total_cmp(&b.distance(player_pos)))
        .ok_or("Stand within 10 m of a free Iron Ore Vein")?;
    pack.extractors -= 1;
    Ok(spawn_extractor(commands, vein))
}

/// Place / clear / rotate on a grid cell, moving modules between pack and grid.
pub fn edit_cell(
    grid: &mut ChassisGrid,
    pack: &mut Pack,
    wb: &mut Workbench,
    x: i32,
    y: i32,
    primary: bool,
) -> Result<(), String> {
    let current = grid.get(x, y);
    if !primary {
        match current {
            Some(_) => grid.rotate_cw(x, y),
            None => wb.facing = wb.facing.cw(),
        }
        return Ok(());
    }
    let clear = match (wb.selected, current) {
        (Selection::Erase, _) => true,
        (Selection::Module(k), Some(m)) => m.kind == k,
        _ => false,
    };
    if clear {
        if let Some(old) = grid.set(x, y, None) {
            pack.add_module(old.kind);
        }
        return Ok(());
    }
    let Selection::Module(kind) = wb.selected else {
        return Ok(());
    };
    if !pack.take_module(kind) {
        return Err(format!("No {} in pack - fabricate one", kind.name()));
    }
    let facing = current.map_or(wb.facing, |m| m.facing);
    if let Some(old) = grid.set(x, y, Some(Module::new(kind, facing))) {
        pack.add_module(old.kind);
    }
    Ok(())
}

// ---- UI construction ---------------------------------------------------------

fn button_node() -> Node {
    Node {
        padding: UiRect::axes(px(8), px(4)),
        border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(4)),
        justify_content: JustifyContent::FlexStart,
        align_items: AlignItems::Center,
        ..default()
    }
}

fn spawn_workbench(mut commands: Commands) {
    commands
        .spawn((
            Root,
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                right: px(10),
                top: px(10),
                width: px(600),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(12)),
                row_gap: px(8),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(PANEL_BG),
            BorderColor::all(PANEL_BORDER),
        ))
        .with_children(|root| {
            // Header: what we're editing + target controls.
            root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: px(8), align_items: AlignItems::Center, ..default() })
                .with_children(|row| {
                    row.spawn((TargetText, label("", 15.0, Color::srgb(1.0, 0.9, 0.6)), Node { flex_grow: 1.0, ..default() }));
                    row.spawn((button_node(), BackgroundColor(Color::srgb(0.15, 0.18, 0.24)), BorderColor::all(PANEL_BORDER)))
                        .with_child(label("Next frame (Q)", 12.0, TEXT))
                        .observe(|_: On<PointerClick>, mut player: Single<&mut Player>, carried: Query<Entity, With<Carried>>, mut wb: ResMut<Workbench>| {
                            wb.target = Target::Hand;
                            crate::world::player::equip_next(&mut player, carried.iter());
                        });
                    row.spawn((button_node(), BackgroundColor(Color::srgb(0.15, 0.18, 0.24)), BorderColor::all(PANEL_BORDER)))
                        .with_child(label("Hand / Machine", 12.0, TEXT))
                        .observe(
                            |_: On<PointerClick>, mut wb: ResMut<Workbench>, player: Single<&Transform, With<Player>>, machines: Query<(Entity, &Transform), With<AutomatedExtractor>>| {
                                wb.target = match wb.target {
                                    Target::Machine(_) => Target::Hand,
                                    Target::Hand => nearest_machine(player.translation.truncate(), &machines).map_or(Target::Hand, Target::Machine),
                                };
                            },
                        );
                });

            // Grid + palette side by side.
            root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: px(12), ..default() }).with_children(|row| {
                row.spawn((
                    GridHost { built: None },
                    Node {
                        display: Display::Grid,
                        grid_template_columns: RepeatedGridTrack::px(3, CELL),
                        grid_template_rows: RepeatedGridTrack::px(3, CELL),
                        row_gap: px(3),
                        column_gap: px(3),
                        padding: UiRect::all(px(4)),
                        border_radius: BorderRadius::all(px(6)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.35)),
                ));
                row.spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(3), flex_grow: 1.0, ..default() }).with_children(|pal| {
                    pal.spawn(label("PALETTE  (L-click cell: place/clear, R-click: rotate)", 11.0, TEXT_DIM));
                    let entries = ModuleKind::ALL.iter().map(|&k| Selection::Module(k)).chain([Selection::Erase]);
                    for sel in entries {
                        pal.spawn((PaletteButton(sel), button_node(), BackgroundColor(Color::NONE), BorderColor::all(PANEL_BORDER)))
                            .with_child((PaletteText(sel), label("", 12.0, TEXT)))
                            .observe(move |_: On<PointerClick>, mut wb: ResMut<Workbench>| wb.selected = sel);
                    }
                    pal.spawn((FacingText, label("", 11.0, TEXT_DIM)));
                });
            });

            // Telemetry strip.
            root.spawn(Node { flex_direction: FlexDirection::Row, column_gap: px(10), align_items: AlignItems::Center, ..default() })
                .with_children(|row| {
                    row.spawn((
                        Badge,
                        Node { padding: UiRect::axes(px(10), px(6)), border_radius: BorderRadius::all(px(5)), min_width: px(150), justify_content: JustifyContent::Center, ..default() },
                        BackgroundColor(Color::srgb(0.2, 0.2, 0.2)),
                    ))
                    .with_child((BadgeText, label("", 13.0, Color::WHITE)));
                    row.spawn((TelemetryText, label("", 12.0, TEXT), Node { flex_grow: 1.0, ..default() }));
                });

            // Fabrication.
            root.spawn(label("FABRICATE  (one click)", 11.0, TEXT_DIM));
            root.spawn(Node {
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::flex(2, 1.0),
                row_gap: px(3),
                column_gap: px(6),
                ..default()
            })
            .with_children(|grid| {
                for (i, r) in RECIPES.iter().enumerate() {
                    let item = r.item;
                    grid.spawn((FabButton(i), button_node(), BackgroundColor(Color::NONE), BorderColor::all(PANEL_BORDER)))
                        .with_child((FabText(i), label("", 12.0, TEXT)))
                        .observe(move |_: On<PointerClick>, mut commands: Commands, mut pack: ResMut<Pack>, mut player: Single<(&mut Player, &Transform)>| {
                            let (ref mut p, tf) = *player;
                            let (msg, color) = match fabricate(&mut commands, &mut pack, p, item) {
                                Ok(m) => (m, Color::srgb(0.6, 1.0, 0.6)),
                                Err(e) => (e, Color::srgb(1.0, 0.5, 0.4)),
                            };
                            commands.spawn(Floater::bundle(tf.translation.truncate(), msg, color));
                        });
                }
            });
            root.spawn((button_node(), BackgroundColor(Color::srgb(0.16, 0.2, 0.16)), BorderColor::all(PANEL_BORDER)))
                .with_child(label("Deploy Extractor at nearest Iron Vein", 12.0, TEXT))
                .observe(
                    |_: On<PointerClick>,
                     mut commands: Commands,
                     mut pack: ResMut<Pack>,
                     mut wb: ResMut<Workbench>,
                     player: Single<&Transform, With<Player>>,
                     nodes: Query<(&Transform, &ResourceNode)>,
                     machines: Query<&Transform, With<AutomatedExtractor>>| {
                        let pos = player.translation.truncate();
                        let veins = nodes.iter().map(|(tf, n)| (tf.translation.truncate(), n.kind));
                        let existing = machines.iter().map(|tf| tf.translation.truncate()).collect::<Vec<_>>();
                        match deploy_extractor(&mut commands, &mut pack, pos, veins, existing.into_iter()) {
                            Ok(e) => {
                                wb.target = Target::Machine(e);
                                commands.spawn(Floater::bundle(pos, "Extractor deployed - wire its grid".into(), Color::srgb(0.6, 1.0, 0.6)));
                            }
                            Err(msg) => {
                                commands.spawn(Floater::bundle(pos, msg, Color::srgb(1.0, 0.5, 0.4)));
                            }
                        }
                    },
                );
            root.spawn(label("Tab/E close - the world keeps running.  F at an extractor: collect hopper.", 11.0, TEXT_DIM));
        });
}

fn nearest_machine(
    pos: Vec2,
    machines: &Query<(Entity, &Transform), With<AutomatedExtractor>>,
) -> Option<Entity> {
    machines
        .iter()
        .map(|(e, tf)| (e, tf.translation.truncate().distance(pos)))
        .filter(|(_, d)| *d < m(8.0))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(e, _)| e)
}

fn toggle(
    keys: Res<ButtonInput<KeyCode>>,
    mut wb: ResMut<Workbench>,
    player: Single<&Transform, With<Player>>,
    machines: Query<(Entity, &Transform), With<AutomatedExtractor>>,
) {
    if keys.just_pressed(KeyCode::Tab) || keys.just_pressed(KeyCode::KeyE) {
        wb.open = !wb.open;
        if wb.open {
            // Standing at a machine? Edit its grid; otherwise the frame in hand.
            wb.target = nearest_machine(player.translation.truncate(), &machines)
                .map_or(Target::Hand, Target::Machine);
        }
    }
    if let Target::Machine(e) = wb.target
        && machines.get(e).is_err()
    {
        wb.target = Target::Hand; // machine destroyed
    }
}

/// (Re)build the cell grid when the edited tool or its dimensions change.
fn rebuild_grid(
    mut commands: Commands,
    wb: Res<Workbench>,
    player: Single<&Player>,
    grids: Query<&ChassisGrid>,
    mut host: Single<(Entity, &mut GridHost, &mut Node)>,
) {
    let target = wb
        .target_entity(&player)
        .and_then(|e| grids.get(e).ok().map(|g| (e, g.width, g.height)));
    let (host_e, ref mut gh, ref mut node) = *host;
    if gh.built == target {
        return;
    }
    gh.built = target;
    commands.entity(host_e).despawn_children();
    let Some((_, w, h)) = target else { return };
    node.grid_template_columns = RepeatedGridTrack::px(w as u16, CELL);
    node.grid_template_rows = RepeatedGridTrack::px(h as u16, CELL);
    commands.entity(host_e).with_children(|g| {
        for y in 0..h {
            for x in 0..w {
                g.spawn((
                    Cell { x, y },
                    Node {
                        border: UiRect::all(px(2)),
                        border_radius: BorderRadius::all(px(5)),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    BackgroundColor(Color::srgb(0.1, 0.1, 0.12)),
                    BorderColor::all(Color::srgb(0.2, 0.2, 0.25)),
                ))
                .with_child((
                    CellText { x, y },
                    label("", 11.0, Color::WHITE),
                    TextLayout::justify(Justify::Center),
                ))
                .observe(
                    move |ev: On<PointerClick>,
                          mut commands: Commands,
                          mut wb: ResMut<Workbench>,
                          mut pack: ResMut<Pack>,
                          player: Single<(&Player, &Transform)>,
                          mut grids: Query<&mut ChassisGrid>| {
                        let primary = match ev.button {
                            PointerButton::Primary => true,
                            PointerButton::Secondary => false,
                            PointerButton::Middle => return,
                        };
                        let (p, tf) = *player;
                        let Some(e) = wb.target_entity(p) else { return };
                        let Ok(mut grid) = grids.get_mut(e) else {
                            return;
                        };
                        if let Err(msg) = edit_cell(&mut grid, &mut pack, &mut wb, x, y, primary) {
                            commands.spawn(Floater::bundle(
                                tf.translation.truncate(),
                                msg,
                                Color::srgb(1.0, 0.5, 0.4),
                            ));
                        }
                    },
                );
            }
        }
    });
}

fn module_color(kind: ModuleKind) -> Color {
    match kind {
        ModuleKind::PowerCore => Color::srgb(0.5, 0.4, 0.12),
        ModuleKind::Conduit => Color::srgb(0.22, 0.24, 0.28),
        ModuleKind::TSplitter => Color::srgb(0.12, 0.38, 0.38),
        ModuleKind::ThermalValve => Color::srgb(0.5, 0.22, 0.1),
        ModuleKind::KineticAmp => Color::srgb(0.42, 0.4, 0.14),
        ModuleKind::ChemOverclocker => Color::srgb(0.45, 0.12, 0.35),
        ModuleKind::RegulatorValve => Color::srgb(0.14, 0.26, 0.45),
        ModuleKind::MuzzleEmitter(_) => Color::srgb(0.16, 0.42, 0.2),
    }
}

fn badge_color(b: StatusBadge, t: f32) -> Color {
    match b {
        StatusBadge::DetonationCritical => {
            Color::srgb(0.6 + 0.3 * (t * 8.0).sin().abs(), 0.08, 0.05)
        }
        StatusBadge::LockoutRisk => Color::srgb(0.15, 0.35, 0.65),
        StatusBadge::NoOutput => Color::srgb(0.2, 0.2, 0.22),
        StatusBadge::Deflect => Color::srgb(0.38, 0.38, 0.42),
        StatusBadge::OptimalYield => Color::srgb(0.12, 0.5, 0.2),
        StatusBadge::OverkillSlag => Color::srgb(0.7, 0.35, 0.08),
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_srgba(), b.to_srgba());
    let t = t.clamp(0.0, 1.0);
    Color::srgb(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
    )
}

/// What the telemetry badge is measured against: the nearest live node or golem.
fn reference_target(
    from: Vec2,
    targets: &Query<
        (
            &Transform,
            &MaterialResistance,
            Option<&ResourceNode>,
            Has<Golem>,
        ),
        Without<Player>,
    >,
) -> Option<(String, MaterialResistance)> {
    targets
        .iter()
        .filter(|(_, mat, node, golem)| {
            (*golem || node.is_some_and(|n| n.is_available())) && !mat.is_destroyed()
        })
        .map(|(tf, mat, node, _)| (tf.translation.truncate().distance(from), mat, node))
        .filter(|(d, _, _)| *d < m(20.0))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, mat, node)| {
            (
                node.map_or("Scrap-Golem".to_string(), |n| n.kind.name().to_string()),
                *mat,
            )
        })
}

fn refresh(
    time: Res<Time>,
    wb: Res<Workbench>,
    pack: Res<Pack>,
    player: Single<(&Player, &Transform)>,
    tools: Query<(&ChassisGrid, &CompiledTool, &FrameState, Option<&Transform>)>,
    targets: Query<
        (
            &Transform,
            &MaterialResistance,
            Option<&ResourceNode>,
            Has<Golem>,
        ),
        Without<Player>,
    >,
    mut root: Single<&mut Node, With<Root>>,
    mut texts: ParamSet<(
        Query<(&CellText, &mut Text)>,
        Query<(&PaletteText, &mut Text)>,
        Query<(&FabText, &mut Text, &mut TextColor)>,
        Single<&mut Text, With<TargetText>>,
        Single<&mut Text, With<TelemetryText>>,
        Single<&mut Text, With<BadgeText>>,
        Single<&mut Text, With<FacingText>>,
    )>,
    mut cells: Query<
        (&Cell, &mut BackgroundColor, &mut BorderColor),
        (Without<PaletteButton>, Without<Badge>, Without<FabButton>),
    >,
    mut palette: Query<
        (&PaletteButton, &mut BackgroundColor),
        (Without<Cell>, Without<Badge>, Without<FabButton>),
    >,
    mut fabs: Query<
        (&FabButton, &mut BackgroundColor),
        (Without<Cell>, Without<Badge>, Without<PaletteButton>),
    >,
    mut badge: Single<
        &mut BackgroundColor,
        (
            With<Badge>,
            Without<Cell>,
            Without<PaletteButton>,
            Without<FabButton>,
        ),
    >,
) {
    let want = if wb.open {
        Display::Flex
    } else {
        Display::None
    };
    if root.display != want {
        root.display = want;
    }
    if !wb.open {
        return;
    }
    let (p, ptf) = *player;
    let tool = wb.target_entity(p).and_then(|e| tools.get(e).ok());

    // Header.
    let header = match (wb.target, tool) {
        (_, None) => "Bare hands - fabricate a Regulated Frame below".to_string(),
        (Target::Hand, Some((g, _, f, _))) => format!(
            "IN HAND: {}  HP {:.0}/{:.0}",
            g.frame.spec().name,
            f.hp,
            g.frame.spec().max_hp
        ),
        (Target::Machine(_), Some((g, _, f, _))) => format!(
            "EXTRACTOR: {}  HP {:.0}  (fires down every 3 s)",
            g.frame.spec().name,
            f.hp
        ),
    };
    texts.p3().0 = header;
    texts.p6().0 = format!(
        "Placement facing: {}  (R-click an empty cell to turn)",
        wb.facing.arrow()
    );

    // Palette.
    for (pb, mut bg) in &mut palette {
        bg.0 = if pb.0 == wb.selected {
            Color::srgb(0.25, 0.32, 0.45)
        } else {
            Color::NONE
        };
    }
    for (pt, mut text) in &mut texts.p1() {
        text.0 = match pt.0 {
            Selection::Module(k) => {
                format!("{:<5} {}  x{}", k.glyph(), k.name(), pack.module_count(k))
            }
            Selection::Erase => "ERASE  (return module to pack)".into(),
        };
    }
    // Fabrication affordability.
    for (fb, mut bg) in &mut fabs {
        bg.0 = if pack.stock.can_afford(RECIPES[fb.0].cost) {
            Color::srgba(0.2, 0.4, 0.25, 0.5)
        } else {
            Color::NONE
        };
    }
    for (ft, mut text, mut color) in &mut texts.p2() {
        let r = &RECIPES[ft.0];
        let cost: Vec<String> = r
            .cost
            .iter()
            .map(|(res, n)| format!("{n} {}", res.name()))
            .collect();
        text.0 = format!("{}  [{}]", r.item.name(), cost.join(", "));
        color.0 = if pack.stock.can_afford(r.cost) {
            TEXT
        } else {
            TEXT_DIM
        };
    }

    let Some((grid, compiled, frame, machine_tf)) = tool else {
        texts.p4().0 = String::new();
        texts.p5().0 = "NO FRAME".into();
        badge.0 = Color::srgb(0.2, 0.2, 0.22);
        return;
    };

    // Cells: module color, packet-trace heat, bleed (red) and convergence (magenta).
    let mut heat = std::collections::HashMap::<(i32, i32), f32>::new();
    for hop in &compiled.trace {
        for c in [hop.from, hop.to] {
            let e = heat.entry(c).or_default();
            *e = e.max(hop.pressure);
        }
    }
    for (cell, mut bg, mut border) in &mut cells {
        let module = grid.get(cell.x, cell.y);
        let mut c = module.map_or(Color::srgb(0.09, 0.09, 0.11), |m| module_color(m.kind));
        if let Some(&pr) = heat.get(&(cell.x, cell.y)) {
            c = mix(c, Color::srgb(1.0, 0.55, 0.1), (pr / 60.0).clamp(0.12, 0.7));
        }
        if compiled
            .bleeds
            .iter()
            .any(|b| b.cell == (cell.x, cell.y) && b.cause != BleedCause::OutOfBounds)
        {
            c = Color::srgb(0.7, 0.12, 0.12);
        }
        bg.0 = c;
        *border = BorderColor::all(if compiled.convergences.contains(&(cell.x, cell.y)) {
            Color::srgb(1.0, 0.2, 0.9)
        } else {
            Color::srgba(1.0, 1.0, 1.0, 0.12)
        });
    }
    for (ct, mut text) in &mut texts.p0() {
        text.0 = grid.get(ct.x, ct.y).map_or(String::new(), |m| {
            format!("{}\n{}", m.kind.glyph(), m.facing.arrow())
        });
    }

    // Telemetry strip.
    let mult = frame.force_mult();
    let total = compiled.total_force() * mult;
    let chans: Vec<String> = Channel::ALL
        .iter()
        .map(|&c| format!("{} {:.0}", c.label(), total.get(c)))
        .collect();
    let spec = grid.frame.spec();
    let from = machine_tf.map_or(ptf.translation.truncate(), |tf| {
        tf.translation.truncate() - Vec2::Y * m(3.4)
    });
    let reference = reference_target(from, &targets);
    let b = status_badge(compiled, frame, reference.as_ref().map(|(_, mat)| mat));
    let vs = match &reference {
        Some((name, mat)) => format!(
            "vs {name}: needs {:.0}{}",
            mat.threshold(),
            mat.vaporization_ceiling
                .map_or(String::new(), |c| format!(", vaporizes > {c:.0}"))
        ),
        None => "no target in range (20 m)".into(),
    };
    let peak = compiled.peak_shot().map_or(0.0, |s| s.force.total() * mult);
    texts.p4().0 = format!(
        "OUTPUT  {}  | peak shot {:.0}{}\nNET CHASSIS DMG {:.1}  = shots {:.1} + bleed {:.1} - dissipation {:.0}   (frame HP {:.0})\n{}",
        chans.join("  "),
        peak,
        if mult > 1.0 {
            format!("  (x{mult:.2} volatile boost)")
        } else {
            String::new()
        },
        compiled.net_chassis_damage,
        compiled.shot_pressure(),
        compiled.bleed_pressure,
        spec.dissipation,
        frame.hp,
        vs,
    );
    texts.p5().0 = b.label().into();
    badge.0 = badge_color(b, time.elapsed_secs());
}
