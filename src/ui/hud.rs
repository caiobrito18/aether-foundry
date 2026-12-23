//! Always-on HUD, laid out like a game screen rather than a debug readout:
//!
//! * top-left: zone card + compass needle pointing home to camp
//! * top-centre: Aether Resonance threat meter (raids trigger at the threshold)
//! * bottom-left: vitals (HP, frame integrity) and the tech-style badge
//! * bottom-centre: the tool in hand, its modules, and a context prompt
//! * bottom-right: pack resources as chips, and keycap hints
//! * a soft vignette framing the scene
//!
//! Everything is click-through (`Pickable::IGNORE`) so it never blocks firing.

use aether_foundry::core::economy::{PLAYER_MAX_HP, Resource, automation};
use aether_foundry::core::frame::{FrameKind, FrameState};
use aether_foundry::core::grid::{ChassisGrid, CompiledTool};
use aether_foundry::core::worldgen::{Biome, ChunkCoord, biome_of};
use bevy::picking::Pickable;
use bevy::prelude::*;

use super::{ACCENT, PANEL_BG, PANEL_BORDER, TEXT, TEXT_DIM, label, panel};
use crate::combat::AutomatedExtractor;
use crate::fx::paint::{TechStyle, pal};
use crate::view::ViewBasis;
use crate::world::enemy::Resonance;
use crate::world::pickups::Pack;
use crate::world::player::Player;
use crate::{GameSet, PX_PER_M, m};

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
struct ZoneName;
#[derive(Component)]
struct ZoneSub;
#[derive(Component)]
struct Needle;
#[derive(Component)]
struct StyleBadge;
#[derive(Component)]
struct StyleText;
#[derive(Component)]
struct HandTitle;
#[derive(Component)]
struct HandStats;
#[derive(Component)]
struct Modules;
#[derive(Component)]
struct PackChips;
#[derive(Component)]
struct Prompt;
#[derive(Component)]
struct PromptText;
#[derive(Component)]
struct RaidText;
/// Panels that move out of the thumbs' way in touch mode.
#[derive(Component)]
struct VitalsPanel;
#[derive(Component)]
struct PackColumn;
#[derive(Component)]
struct KeyHints;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_hud)
            .add_systems(Update, (update_hud, update_chips, touch_layout).in_set(GameSet::Present));
    }
}

fn abs(node: Node) -> Node {
    Node {
        position_type: PositionType::Absolute,
        ..node
    }
}

fn bar(p: &mut ChildSpawnerCommands, bar: Bar, width: f32, height: f32) {
    p.spawn((
        Node {
            width: px(width),
            height: px(height),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(3)),
            overflow: Overflow::clip(),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
        BorderColor::all(Color::srgba(1.0, 1.0, 1.0, 0.08)),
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
}

fn keycap(p: &mut ChildSpawnerCommands, key: &str, what: &str) {
    p.spawn((
        Node {
            align_items: AlignItems::Center,
            column_gap: px(4),
            ..default()
        },
        Pickable::IGNORE,
    ))
    .with_children(|k| {
        k.spawn((
            Node {
                padding: UiRect::axes(px(5), px(1)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(3)),
                ..default()
            },
            BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.06)),
            BorderColor::all(TEXT_DIM.with_alpha(0.5)),
            Pickable::IGNORE,
        ))
        .with_child((label(key, 10.0, TEXT), Pickable::IGNORE));
        k.spawn((label(what, 10.0, TEXT_DIM), Pickable::IGNORE));
    });
}

fn spawn_hud(mut commands: Commands) {
    // Vignette.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        BackgroundGradient::from(RadialGradient::new(
            UiPosition::CENTER,
            RadialGradientShape::FarthestCorner,
            vec![
                ColorStop::percent(Color::NONE, 55),
                ColorStop::percent(pal::INK.with_alpha(0.55), 100),
            ],
        )),
        Pickable::IGNORE,
    ));

    // Zone card + compass.
    commands
        .spawn((
            abs(Node {
                left: px(14),
                top: px(12),
                align_items: AlignItems::Center,
                column_gap: px(10),
                padding: UiRect::new(px(8), px(14), px(8), px(8)),
                ..panel()
            }),
            BackgroundColor(PANEL_BG),
            BorderColor::all(PANEL_BORDER),
            BoxShadow::new(Color::BLACK.with_alpha(0.45), px(0), px(3), px(0), px(8)),
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            p.spawn((
                Node {
                    width: px(34),
                    height: px(34),
                    border: UiRect::all(px(2)),
                    border_radius: BorderRadius::MAX,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.4)),
                BorderColor::all(ACCENT),
                Pickable::IGNORE,
            ))
            .with_children(|c| {
                c.spawn((
                    Needle,
                    Node {
                        width: px(4),
                        height: px(24),
                        ..default()
                    },
                    BackgroundGradient::from(LinearGradient::to_top(vec![
                        ColorStop::percent(TEXT_DIM.with_alpha(0.6), 0),
                        ColorStop::percent(TEXT_DIM.with_alpha(0.6), 50),
                        ColorStop::percent(pal::CRIT, 50),
                        ColorStop::percent(pal::CRIT, 100),
                    ])),
                    UiTransform::default(),
                    Pickable::IGNORE,
                ));
            });
            p.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|c| {
                c.spawn((ZoneName, label("", 15.0, ACCENT), Pickable::IGNORE));
                c.spawn((ZoneSub, label("", 11.0, TEXT_DIM), Pickable::IGNORE));
            });
        });

    // Resonance meter.
    commands
        .spawn((
            abs(Node {
                top: px(12),
                left: percent(50),
                margin: UiRect::left(px(-200)),
                width: px(400),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(4),
                padding: UiRect::axes(px(12), px(7)),
                ..panel()
            }),
            BackgroundColor(PANEL_BG.with_alpha(0.8)),
            BorderColor::all(PANEL_BORDER),
            BoxShadow::new(Color::BLACK.with_alpha(0.4), px(0), px(3), px(0), px(8)),
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            p.spawn((
                Node {
                    width: percent(100),
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|r| {
                r.spawn((label("AETHER RESONANCE", 10.0, TEXT_DIM), Pickable::IGNORE));
                r.spawn((RaidText, label("", 10.0, TEXT_DIM), Pickable::IGNORE));
                r.spawn((BarValue(Bar::Resonance), label("", 10.0, TEXT), Pickable::IGNORE));
            });
            bar(p, Bar::Resonance, 376.0, 8.0);
        });

    // Vitals.
    commands
        .spawn((
            VitalsPanel,
            abs(Node {
                left: px(14),
                bottom: px(14),
                flex_direction: FlexDirection::Column,
                row_gap: px(6),
                padding: UiRect::axes(px(12), px(10)),
                ..panel()
            }),
            BackgroundColor(PANEL_BG),
            BorderColor::all(PANEL_BORDER),
            BoxShadow::new(Color::BLACK.with_alpha(0.45), px(0), px(3), px(0), px(10)),
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            p.spawn((
                Node {
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    column_gap: px(12),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|r| {
                r.spawn((label("ENGINEER", 12.0, TEXT), Pickable::IGNORE));
                r.spawn((
                    StyleBadge,
                    Node {
                        padding: UiRect::axes(px(7), px(2)),
                        border: UiRect::all(px(1)),
                        border_radius: BorderRadius::all(px(9)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    BorderColor::all(ACCENT),
                    Pickable::IGNORE,
                ))
                .with_child((StyleText, label("", 9.0, ACCENT), Pickable::IGNORE));
            });
            for (b, name, w, h) in [(Bar::Hp, "HP", 260.0, 14.0), (Bar::Frame, "FRAME", 260.0, 8.0)] {
                p.spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: px(2),
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|c| {
                    c.spawn((
                        Node {
                            justify_content: JustifyContent::SpaceBetween,
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|r| {
                        r.spawn((label(name, 10.0, TEXT_DIM), Pickable::IGNORE));
                        r.spawn((BarValue(b), label("", 10.0, TEXT), Pickable::IGNORE));
                    });
                    bar(c, b, w, h);
                });
            }
        });

    // Tool in hand + context prompt.
    commands
        .spawn((
            abs(Node {
                bottom: px(14),
                left: percent(50),
                margin: UiRect::left(px(-170)),
                width: px(340),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(8),
                ..default()
            }),
            Pickable::IGNORE,
        ))
        .with_children(|col| {
            col.spawn((
                Prompt,
                Node {
                    padding: UiRect::axes(px(12), px(5)),
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(px(12)),
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(PANEL_BG),
                BorderColor::all(ACCENT),
                Pickable::IGNORE,
            ))
            .with_child((PromptText, label("", 12.0, Color::srgb(1.0, 0.93, 0.75)), Pickable::IGNORE));
            col.spawn((
                Node {
                    width: percent(100),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(3),
                    padding: UiRect::axes(px(12), px(8)),
                    ..panel()
                },
                BackgroundColor(PANEL_BG),
                BorderColor::all(PANEL_BORDER),
                BoxShadow::new(Color::BLACK.with_alpha(0.45), px(0), px(3), px(0), px(10)),
                Pickable::IGNORE,
            ))
            .with_children(|c| {
                c.spawn((label("IN HAND", 9.0, TEXT_DIM), Pickable::IGNORE));
                c.spawn((HandTitle, label("", 14.0, ACCENT), Pickable::IGNORE));
                c.spawn((HandStats, label("", 10.0, TEXT_DIM), Pickable::IGNORE));
                c.spawn((
                    Modules,
                    Node {
                        column_gap: px(4),
                        flex_wrap: FlexWrap::Wrap,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    Pickable::IGNORE,
                ));
            });
        });

    // Pack + key hints.
    commands
        .spawn((
            PackColumn,
            abs(Node {
                right: px(14),
                bottom: px(14),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                row_gap: px(8),
                ..default()
            }),
            Pickable::IGNORE,
        ))
        .with_children(|col| {
            col.spawn((
                PackChips,
                Node {
                    column_gap: px(5),
                    row_gap: px(5),
                    flex_wrap: FlexWrap::Wrap,
                    justify_content: JustifyContent::FlexEnd,
                    max_width: px(420),
                    ..default()
                },
                Pickable::IGNORE,
            ));
            col.spawn((
                KeyHints,
                Node {
                    column_gap: px(10),
                    flex_wrap: FlexWrap::Wrap,
                    justify_content: JustifyContent::FlexEnd,
                    max_width: px(460),
                    padding: UiRect::axes(px(10), px(6)),
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
                BackgroundColor(PANEL_BG.with_alpha(0.6)),
                Pickable::IGNORE,
            ))
            .with_children(|k| {
                for (key, what) in [
                    ("WASD", "move"),
                    ("LMB", "fire"),
                    ("Tab", "workbench"),
                    ("Q", "frame"),
                    ("F", "collect"),
                    ("F1", "view"),
                    ("F2", "style"),
                ] {
                    keycap(k, key, what);
                }
            });
        });
}

/// Touch mode: the lower corners belong to the sticks, so vitals move under
/// the zone card, the pack goes top-right beside the action buttons, and the
/// keyboard hints hide.
fn touch_layout(
    touch: Res<crate::ui::touch::TouchIntent>,
    mut last: Local<Option<bool>>,
    mut vitals: Single<&mut Node, (With<VitalsPanel>, Without<PackColumn>, Without<KeyHints>)>,
    mut pack: Single<&mut Node, (With<PackColumn>, Without<VitalsPanel>, Without<KeyHints>)>,
    mut hints: Single<&mut Node, (With<KeyHints>, Without<VitalsPanel>, Without<PackColumn>)>,
) {
    if *last == Some(touch.active) {
        return;
    }
    *last = Some(touch.active);
    if touch.active {
        vitals.top = px(74);
        vitals.bottom = Val::Auto;
        pack.top = px(12);
        pack.bottom = Val::Auto;
        pack.right = px(84);
        hints.display = Display::None;
    } else {
        vitals.top = Val::Auto;
        vitals.bottom = px(14);
        pack.top = Val::Auto;
        pack.bottom = px(14);
        pack.right = px(14);
        hints.display = Display::Flex;
    }
}

fn zone(pos_m: (f32, f32)) -> (&'static str, &'static str) {
    match biome_of(ChunkCoord::of(pos_m)) {
        Biome::Origin => ("THE CLEARING", "Camp grounds - timber west, iron east"),
        Biome::MidRing => ("FRONTIER WILDS", "Golem patrols - mite packs"),
        Biome::OuterRing => ("SLATE BADLANDS", "Aether crystals - Wardens, Stalkers"),
    }
}

fn update_hud(
    style: Res<TechStyle>,
    basis: Res<ViewBasis>,
    resonance: Res<Resonance>,
    player: Single<(&Player, &Transform)>,
    tools: Query<(&ChassisGrid, &CompiledTool, &FrameState)>,
    extractors: Query<(&AutomatedExtractor, &Transform)>,
    mut fills: Query<(&Fill, &mut Node, &mut BackgroundColor), Without<Prompt>>,
    mut needle: Single<&mut UiTransform, With<Needle>>,
    mut prompt: Single<&mut Node, (With<Prompt>, Without<Fill>)>,
    mut badge: Single<&mut BorderColor, With<StyleBadge>>,
    mut texts: ParamSet<(
        Query<(&BarValue, &mut Text)>,
        Single<&mut Text, With<ZoneName>>,
        Single<&mut Text, With<ZoneSub>>,
        Single<(&mut Text, &mut TextColor), With<StyleText>>,
        Single<&mut Text, With<HandTitle>>,
        Single<&mut Text, With<HandStats>>,
        Single<&mut Text, With<PromptText>>,
        Single<&mut Text, With<RaidText>>,
    )>,
) {
    let (p, ptf) = *player;
    let pos = ptf.translation.truncate();
    let t = style.palette();
    let held = p.equipped.and_then(|e| tools.get(e).ok());
    let (fv, fmax, fcol) = match held {
        Some((g, _, f)) if f.lockout > 0.0 => (f.hp, g.frame.spec().max_hp, pal::KINETIC),
        Some((g, _, f)) => (
            f.hp,
            g.frame.spec().max_hp,
            if g.frame == FrameKind::Volatile { pal::WARN } else { t.glow.mix(&pal::REGULATED, 0.35) },
        ),
        None => (0.0, 1.0, Color::NONE),
    };
    let raid_hot = resonance.level / automation::RAID_THRESHOLD > 0.8;
    for (Fill(bar), mut node, mut bg) in &mut fills {
        let (v, max, c) = match bar {
            Bar::Hp => {
                let k = (p.hp / PLAYER_MAX_HP).clamp(0.0, 1.0);
                (p.hp, PLAYER_MAX_HP, pal::CRIT.mix(&Color::srgb(0.45, 0.85, 0.4), k))
            }
            Bar::Frame => (fv, fmax, fcol),
            Bar::Resonance => (
                resonance.level,
                automation::RAID_THRESHOLD,
                if raid_hot { pal::CRIT } else { pal::RESONANCE },
            ),
        };
        node.width = percent((v / max).clamp(0.0, 1.0) * 100.0);
        bg.0 = c;
    }
    for (BarValue(bar), mut txt) in &mut texts.p0() {
        txt.0 = match bar {
            Bar::Hp => format!("{:.0} / {PLAYER_MAX_HP:.0}", p.hp),
            Bar::Frame => match held {
                Some((_, _, f)) if f.lockout > 0.0 => format!("LOCKOUT {:.1}s", f.lockout),
                Some(_) => format!("{fv:.0} / {fmax:.0}"),
                None => "bare hands".into(),
            },
            Bar::Resonance => format!("{:.0} / {:.0}", resonance.level, automation::RAID_THRESHOLD),
        };
    }

    // Zone + compass home.
    let pos_m = (pos.x / PX_PER_M, pos.y / PX_PER_M);
    let (name, sub) = zone(pos_m);
    texts.p1().0 = name.into();
    let dist = pos.length() / PX_PER_M;
    texts.p2().0 = if dist < 12.0 { sub.to_string() } else { format!("Camp {dist:.0} m  -  {sub}") };
    let home = basis.world_to_screen(-pos);
    // UiTransform rotates clockwise; the needle points up at rest.
    let angle = if home.length_squared() > 1.0 {
        std::f32::consts::FRAC_PI_2 - home.to_angle()
    } else {
        0.0
    };
    needle.rotation = Rot2::radians(angle);

    // Tech style badge.
    {
        let mut st = texts.p3();
        let (ref mut txt, ref mut col) = *st;
        txt.0 = t.name.into();
        col.0 = t.glow.mix(&TEXT, 0.25);
    }
    **badge = BorderColor::all(t.glow.with_alpha(0.7));

    // In hand.
    match held {
        Some((g, c, _)) => {
            let peak = c.peak_shot().map_or(0.0, |s| s.force.total());
            texts.p4().0 = g.frame.spec().name.to_uppercase();
            texts.p5().0 = format!(
                "{} shot(s)  |  peak {:.0}  |  net dmg {:.1}",
                c.shots.len(),
                peak,
                c.net_chassis_damage
            );
        }
        None => {
            texts.p4().0 = "BARE HANDS".into();
            texts.p5().0 = "2 kinetic - punch branches for Wood".into();
        }
    }

    let raids = if resonance.raids > 0 { format!("RAIDS {}", resonance.raids) } else { String::new() };
    texts.p7().0 = raids;

    // Context prompt near an extractor.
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
                "Hopper: {}    [F] collect    [Tab] edit grid",
                if h.is_empty() { "empty".into() } else { h.join(", ") }
            )
        });
    prompt.display = if hint.is_some() { Display::Flex } else { Display::None };
    texts.p6().0 = hint.unwrap_or_default();
}

fn resource_color(r: Resource) -> Color {
    match r {
        Resource::Wood => pal::BARK.mix(&pal::BRASS, 0.3),
        Resource::Iron => pal::IRON,
        Resource::Charcoal => pal::SLAG.mix(&Color::WHITE, 0.15),
        Resource::Slag => pal::RUST,
        Resource::Crystal => pal::AETHER,
    }
}

fn chip(p: &mut ChildSpawnerCommands, swatch: Color, text: String, border: Color) {
    p.spawn((
        Node {
            align_items: AlignItems::Center,
            column_gap: px(6),
            padding: UiRect::new(px(6), px(9), px(4), px(4)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(5)),
            ..default()
        },
        BackgroundColor(PANEL_BG),
        BorderColor::all(border),
        Pickable::IGNORE,
    ))
    .with_children(|c| {
        c.spawn((
            Node {
                width: px(10),
                height: px(10),
                border_radius: BorderRadius::all(px(2)),
                ..default()
            },
            BackgroundColor(swatch),
            Pickable::IGNORE,
        ));
        c.spawn((label(text, 11.0, TEXT), Pickable::IGNORE));
    });
}

/// Rebuild the pack/module chips only when their contents change.
fn update_chips(
    mut commands: Commands,
    pack: Res<Pack>,
    style: Res<TechStyle>,
    pack_row: Single<Entity, With<PackChips>>,
    modules_row: Single<Entity, With<Modules>>,
    mut last: Local<String>,
) {
    let res: Vec<(Resource, u32)> = Resource::ALL
        .iter()
        .map(|&r| (r, pack.stock.count(r)))
        .filter(|(_, n)| *n > 0)
        .collect();
    let mods: Vec<(String, u32)> = pack
        .modules
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(k, n)| (k.glyph().to_string(), *n))
        .collect();
    let key = format!("{res:?}{mods:?}{}{:?}", pack.extractors, *style);
    if *last == key {
        return;
    }
    *last = key;
    let t = style.palette();
    commands.entity(*pack_row).despawn_children().with_children(|p| {
        if res.is_empty() && pack.extractors == 0 {
            chip(p, TEXT_DIM.with_alpha(0.4), "Pack empty".into(), PANEL_BORDER);
        }
        for (r, n) in &res {
            chip(p, resource_color(*r), format!("{} {n}", r.name()), PANEL_BORDER);
        }
        if pack.extractors > 0 {
            chip(p, t.glow, format!("Extractor x{} - ready", pack.extractors), t.glow.with_alpha(0.7));
        }
    });
    commands.entity(*modules_row).despawn_children().with_children(|p| {
        for (g, n) in &mods {
            p.spawn((
                Node {
                    padding: UiRect::axes(px(5), px(1)),
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(px(3)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.3)),
                BorderColor::all(ACCENT.with_alpha(0.5)),
                Pickable::IGNORE,
            ))
            .with_child((label(format!("{g} x{n}"), 10.0, TEXT), Pickable::IGNORE));
        }
    });
}
