//! Always-on HUD: health, the frame in hand, pack, resonance, context hints.
//! Click-through (`Pickable::IGNORE`) so it never blocks firing.

use aether_foundry::core::economy::{PLAYER_MAX_HP, Resource, automation};
use aether_foundry::core::frame::{FrameKind, FrameState};
use aether_foundry::core::grid::{ChassisGrid, CompiledTool};
use bevy::picking::Pickable;
use bevy::prelude::*;

use super::{PANEL_BG, PANEL_BORDER, TEXT, TEXT_DIM, label};
use crate::combat::AutomatedExtractor;
use crate::world::golem::Resonance;
use crate::world::pickups::Pack;
use crate::world::player::Player;
use crate::{GameSet, m};

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Bar {
    Hp,
    Frame,
    Resonance,
}

#[derive(Component)]
struct Fill(Bar);
#[derive(Component)]
struct BarValue(Bar);
#[derive(Component)]
struct Body;
#[derive(Component)]
struct Hint;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_hud)
            .add_systems(Update, update_hud.in_set(GameSet::Present));
    }
}

fn spawn_hud(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(10),
                top: px(10),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(px(10), px(8)),
                row_gap: px(4),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(6)),
                ..default()
            },
            BackgroundColor(PANEL_BG.with_alpha(0.75)),
            BorderColor::all(PANEL_BORDER),
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            for (bar, name) in [
                (Bar::Hp, "HP"),
                (Bar::Frame, "FRAME"),
                (Bar::Resonance, "RESONANCE"),
            ] {
                p.spawn((
                    Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: px(8),
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|row| {
                    row.spawn((
                        label(name, 11.0, TEXT_DIM),
                        Node {
                            width: px(78),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                    row.spawn((
                        Node {
                            width: px(180),
                            height: px(9),
                            border_radius: BorderRadius::all(px(3)),
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.08)),
                        Pickable::IGNORE,
                    ))
                    .with_child((
                        Fill(bar),
                        Node {
                            width: percent(0),
                            height: percent(100),
                            ..default()
                        },
                        BackgroundColor(Color::WHITE),
                        Pickable::IGNORE,
                    ));
                    row.spawn((BarValue(bar), label("", 11.0, TEXT), Pickable::IGNORE));
                });
            }
            p.spawn((Body, label("", 13.0, TEXT), Pickable::IGNORE));
        });
    commands.spawn((
        Hint,
        label("", 14.0, Color::srgb(1.0, 0.95, 0.75)),
        Node {
            position_type: PositionType::Absolute,
            bottom: px(14),
            left: percent(30),
            ..default()
        },
        Pickable::IGNORE,
    ));
}

fn update_hud(
    pack: Res<Pack>,
    resonance: Res<Resonance>,
    player: Single<(&Player, &Transform)>,
    tools: Query<(&ChassisGrid, &CompiledTool, &FrameState)>,
    extractors: Query<(&AutomatedExtractor, &Transform)>,
    mut fills: Query<(&Fill, &mut Node, &mut BackgroundColor)>,
    mut texts: ParamSet<(
        Query<(&BarValue, &mut Text)>,
        Single<&mut Text, With<Body>>,
        Single<&mut Text, With<Hint>>,
    )>,
) {
    let (p, ptf) = *player;
    let held = p.equipped.and_then(|e| tools.get(e).ok());
    let (fv, fmax, fcol) = match held {
        Some((g, _, f)) if f.lockout > 0.0 => {
            (f.hp, g.frame.spec().max_hp, Color::srgb(0.6, 0.8, 1.0))
        }
        Some((g, _, f)) => (
            f.hp,
            g.frame.spec().max_hp,
            if g.frame == FrameKind::Volatile {
                Color::srgb(0.95, 0.45, 0.2)
            } else {
                Color::srgb(0.55, 0.65, 0.8)
            },
        ),
        None => (0.0, 1.0, Color::NONE),
    };
    for (Fill(bar), mut node, mut bg) in &mut fills {
        let (v, max, c) = match bar {
            Bar::Hp => (
                p.hp,
                PLAYER_MAX_HP,
                Color::srgb(
                    1.0 - p.hp / PLAYER_MAX_HP,
                    0.3 + 0.55 * p.hp / PLAYER_MAX_HP,
                    0.3,
                ),
            ),
            Bar::Frame => (fv, fmax, fcol),
            Bar::Resonance => (
                resonance.level,
                automation::RAID_THRESHOLD,
                Color::srgb(0.9, 0.3, 0.75),
            ),
        };
        node.width = percent((v / max).clamp(0.0, 1.0) * 100.0);
        bg.0 = c;
    }
    for (BarValue(bar), mut t) in &mut texts.p0() {
        t.0 = match bar {
            Bar::Hp => format!("{:.0}/{PLAYER_MAX_HP:.0}", p.hp),
            Bar::Frame => match held {
                Some((_, _, f)) if f.lockout > 0.0 => format!("LOCKOUT {:.1}s", f.lockout),
                Some(_) => format!("{fv:.0}/{fmax:.0}"),
                None => "bare hands".into(),
            },
            Bar::Resonance => format!("{:.0}/{:.0}", resonance.level, automation::RAID_THRESHOLD),
        };
    }

    let mut s = match held {
        Some((g, c, _)) => {
            let peak = c.peak_shot().map_or(0.0, |s| s.force.total());
            format!(
                "IN HAND: {}  ({} shot(s), peak {:.0}, net dmg {:.1})\n",
                g.frame.spec().name,
                c.shots.len(),
                peak,
                c.net_chassis_damage
            )
        }
        None => "IN HAND: bare hands (2 kinetic) - punch branches for Wood\n".into(),
    };
    let res: Vec<String> = Resource::ALL
        .iter()
        .filter(|&&r| pack.stock.count(r) > 0)
        .map(|&r| format!("{} {}", r.name(), pack.stock.count(r)))
        .collect();
    s += &format!(
        "Pack: {}\n",
        if res.is_empty() {
            "-".into()
        } else {
            res.join("  ")
        }
    );
    let mods: Vec<String> = pack
        .modules
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(k, n)| format!("{}x{n}", k.glyph()))
        .collect();
    if !mods.is_empty() {
        s += &format!("Modules: {}\n", mods.join(" "));
    }
    if pack.extractors > 0 {
        s += &format!("Extractors ready to deploy: {}\n", pack.extractors);
    }
    if resonance.raids > 0 {
        s += &format!("Raids survived/triggered: {}\n", resonance.raids);
    }
    s += "\nWASD move | LMB fire/punch | Tab/E workbench | Q next frame | F collect | F1 view";
    texts.p1().0 = s;

    let pos = ptf.translation.truncate();
    let hint = extractors
        .iter()
        .find(|(_, tf)| tf.translation.truncate().distance(pos) < m(5.0))
        .map(|(ex, _)| {
            let h: Vec<String> = ex
                .hopper
                .0
                .iter()
                .filter(|(_, n)| **n > 0)
                .map(|(r, n)| format!("{n} {}", r.name()))
                .collect();
            format!(
                "Extractor hopper: {}   [F] collect   [Tab] edit its grid",
                if h.is_empty() {
                    "empty".into()
                } else {
                    h.join(", ")
                }
            )
        })
        .unwrap_or_default();
    texts.p2().0 = hint;
}
