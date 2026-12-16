//! Heads-up display, crafting menu, and world-space gizmo telemetry.

use aether_core::frame::FrameArchetype;
use aether_core::grid::Trigger;
use bevy::prelude::*;

use crate::GameSet;
use crate::combat::Health;
use crate::editor::EditorState;
use crate::enemy::{RAID_THRESHOLD, Resonance};
use crate::items::{CRUDE_PIPE_COST, Crafting, Inventory, RECIPES, Raw};
use crate::player::{Loadout, Player};

#[derive(Component)]
struct HudText;

#[derive(Component)]
struct CraftText;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_hud)
            .add_systems(Update, (update_hud, update_craft_menu, gizmo_overlay).in_set(GameSet::Present));
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Bar {
    Hp,
    Hull,
    Pressure,
    Resonance,
}

#[derive(Component)]
struct BarFill(Bar);

#[derive(Component)]
struct BarValue(Bar);

/// Shared look for HUD panels: dark glass, thin steel border, rounded.
pub fn panel_style() -> (BackgroundColor, BorderColor) {
    (BackgroundColor(Color::srgba(0.02, 0.03, 0.04, 0.82)), BorderColor::all(Color::srgba(0.45, 0.55, 0.65, 0.35)))
}

pub fn panel_node(left: Option<f32>, right: Option<f32>, top: Option<f32>, bottom: Option<f32>) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: left.map_or(Val::Auto, px),
        right: right.map_or(Val::Auto, px),
        top: top.map_or(Val::Auto, px),
        bottom: bottom.map_or(Val::Auto, px),
        flex_direction: FlexDirection::Column,
        padding: UiRect::axes(px(10), px(8)),
        row_gap: px(4),
        border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(6)),
        ..default()
    }
}

fn spawn_hud(mut commands: Commands) {
    let font = |size: f32| TextFont { font_size: FontSize::Px(size), ..default() };
    commands
        .spawn((panel_node(Some(10.0), None, Some(10.0), None), panel_style()))
        .with_children(|p| {
            for (bar, label) in [(Bar::Hp, "HP"), (Bar::Hull, "HULL"), (Bar::Pressure, "PRESSURE"), (Bar::Resonance, "RESONANCE")] {
                p.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: px(8), ..default() })
                    .with_children(|row| {
                        row.spawn((Text::new(label), font(11.0), TextColor(Color::srgb(0.6, 0.65, 0.7)), Node { width: px(74), ..default() }));
                        row.spawn((
                            Node { width: px(190), height: px(9), border_radius: BorderRadius::all(px(3)), overflow: Overflow::clip(), ..default() },
                            BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.08)),
                        ))
                        .with_children(|b| {
                            b.spawn((BarFill(bar), Node { width: percent(0), height: percent(100), ..default() }, BackgroundColor(Color::WHITE)));
                        });
                        row.spawn((BarValue(bar), Text::new(""), font(11.0), TextColor(Color::srgb(0.85, 0.85, 0.8))));
                    });
            }
            p.spawn((HudText, Text::new(""), font(13.0), TextColor(Color::srgb(0.88, 0.88, 0.84)), Node { margin: UiRect::top(px(4)), ..default() }));
        });
    commands
        .spawn((panel_node(Some(10.0), None, None, Some(10.0)), panel_style(), crate::gfx::AutoHide))
        .with_children(|p| {
            p.spawn((CraftText, Text::new(""), font(13.0), TextColor(Color::srgb(0.9, 0.85, 0.7))));
        });
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_srgba(), b.to_srgba());
    let t = t.clamp(0.0, 1.0);
    Color::srgb(a.red + (b.red - a.red) * t, a.green + (b.green - a.green) * t, a.blue + (b.blue - a.blue) * t)
}

#[allow(clippy::type_complexity)]
fn update_hud(
    loadout: Res<Loadout>,
    inv: Res<Inventory>,
    resonance: Res<Resonance>,
    player: Single<&Player>,
    mut text: Single<&mut Text, (With<HudText>, Without<BarValue>)>,
    mut fills: Query<(&BarFill, &mut Node, &mut BackgroundColor)>,
    mut values: Query<(&BarValue, &mut Text), Without<HudText>>,
) {
    let p = *player;
    let c = loadout.active();
    let (hull, hull_max, pres, cap, locked) = match c {
        Some(c) => {
            let cap = if c.spec.archetype == FrameArchetype::Regulated { c.spec.pressure_cap } else { c.hp };
            (c.hp, c.spec.max_hp, c.pressure, cap, c.lockout > 0.0)
        }
        None => (0.0, 1.0, 0.0, 1.0, false),
    };
    for (BarFill(bar), mut node, mut bg) in &mut fills {
        let (v, max, color) = match bar {
            Bar::Hp => (p.hp, p.max_hp, lerp_color(Color::srgb(0.9, 0.2, 0.2), Color::srgb(0.35, 0.85, 0.4), p.hp / p.max_hp)),
            Bar::Hull => (hull, hull_max, Color::srgb(0.55, 0.65, 0.8)),
            Bar::Pressure => {
                let t = if cap > 0.0 { pres / cap } else { 0.0 };
                let col = if locked {
                    Color::srgb(0.7, 0.85, 1.0)
                } else {
                    lerp_color(Color::srgb(0.3, 0.6, 1.0), Color::srgb(1.0, 0.35, 0.1), t)
                };
                (pres, cap, col)
            }
            Bar::Resonance => (resonance.0, RAID_THRESHOLD, Color::srgb(0.9, 0.3, 0.75)),
        };
        node.width = percent(if max > 0.0 { (v / max).clamp(0.0, 1.0) * 100.0 } else { 0.0 });
        bg.0 = color;
    }
    for (BarValue(bar), mut t) in &mut values {
        t.0 = match bar {
            Bar::Hp => format!("{:.0}/{:.0}", p.hp, p.max_hp),
            Bar::Hull if c.is_none() => "-".into(),
            Bar::Hull => format!("{hull:.0}/{hull_max:.0}"),
            Bar::Pressure if c.is_none() => "-".into(),
            Bar::Pressure if locked => "LOCKOUT".into(),
            Bar::Pressure => format!("{pres:.0}/{cap:.0}"),
            Bar::Resonance => format!("{:.0}/{RAID_THRESHOLD:.0}", resonance.0),
        };
    }

    let mut s = String::new();
    if p.trauma.stacks > 0 {
        s += &format!(
            "TRAUMA x{}  (-{:.0}% speed, +/-{:.0} deg aim) - treat at the med-bay\n",
            p.trauma.stacks,
            (1.0 - p.trauma.move_speed_mult()) * 100.0,
            p.trauma.aim_jitter_deg()
        );
    }
    match c {
        Some(c) => {
            let suf = |t| c.shots_until_failure(t).map_or("inf".to_string(), |n| n.to_string());
            s += &format!(
                "IN HAND: {}\n  Shots until failure  LMB {}  RMB {}{}\n",
                c.spec.name,
                suf(Trigger::Primary),
                suf(Trigger::Secondary),
                if c.spec.archetype == FrameArchetype::Unthrottled { format!("   dmg x{:.2}", c.damage_mult()) } else { String::new() },
            );
        }
        None => s += "IN HAND: bare hands (2 Kinetic)\n  Press C to craft a Crude Scrap Pipe\n",
    }
    s += "Frames (Q/E): ";
    for (i, c) in loadout.frames.iter().enumerate() {
        let mark = if i == loadout.active { ">" } else { " " };
        s += &format!("{mark}{} ", c.spec.name.split_whitespace().next().unwrap_or("?"));
    }
    s += "\n\n";
    for r in Raw::ALL {
        let n = inv.count(r);
        if n > 0 {
            s += &format!("{} {n}  ", r.name());
        }
    }
    let parts: u32 = inv.parts.values().sum();
    let syn: u32 = inv.synthetic.values().sum();
    s += &format!("\nLoose parts: {parts}   synthetic: {syn}\n\nWASD move | LMB/RMB fire | Tab grid | B build | C crude pipe");
    text.0 = s;
}

fn update_craft_menu(
    crafting: Res<Crafting>,
    inv: Res<Inventory>,
    editor: Res<EditorState>,
    mut text: Single<&mut Text, With<CraftText>>,
) {
    if !crafting.near_bench || editor.open {
        let pipe = if inv.can_afford(CRUDE_PIPE_COST) { "  [C] Crude Scrap Pipe ready" } else { "" };
        text.0 = pipe.to_string();
        return;
    }
    let mut s = String::from("WORKBENCH  (Up/Down select, Enter craft)\n");
    let start = crafting.selected.saturating_sub(5).min(RECIPES.len().saturating_sub(11));
    for (i, r) in RECIPES.iter().enumerate().skip(start).take(11) {
        let cost: Vec<String> = r.cost.iter().map(|(res, n)| format!("{n} {}", res.name())).collect();
        let ok = if inv.can_afford(r.cost) { " " } else { "x" };
        let sel = if i == crafting.selected { ">" } else { " " };
        s += &format!("{sel}{ok} {:<28} {}\n", r.name(), cost.join(", "));
    }
    text.0 = s;
}

fn gizmo_overlay(
    mut gizmos: Gizmos,
    loadout: Res<Loadout>,
    player: Single<(&Player, &Transform)>,
    damaged: Query<(&Health, &Transform), Without<Player>>,
) {
    let (p, tf) = *player;
    let pos = tf.translation.truncate();
    // Aim line, tinted by pressure load.
    let heat = loadout
        .active()
        .map(|c| {
            let cap = if c.spec.pressure_cap.is_finite() { c.spec.pressure_cap } else { c.hp.max(1.0) };
            (c.pressure / cap).clamp(0.0, 1.0)
        })
        .unwrap_or(0.0);
    let color = Color::srgb(0.5 + 0.5 * heat, 0.9 - 0.7 * heat, 0.5 - 0.4 * heat);
    gizmos.line_2d(pos + p.aim * 20.0, pos + p.aim * 60.0, color);
    gizmos.circle_2d(p.cursor_world, 6.0, Color::srgba(1.0, 1.0, 1.0, 0.5));

    // Health bars on damaged things.
    for (h, htf) in &damaged {
        if h.hp < h.max_hp && h.hp > 0.0 {
            let c = htf.translation.truncate() + Vec2::new(-16.0, 28.0);
            let f = h.hp / h.max_hp;
            gizmos.line_2d(c, c + Vec2::X * 32.0, Color::srgba(0.2, 0.2, 0.2, 0.8));
            gizmos.line_2d(c, c + Vec2::X * 32.0 * f, Color::srgb(1.0 - f, f, 0.2));
        }
    }
}
