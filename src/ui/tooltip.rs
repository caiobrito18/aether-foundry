//! Hover tooltips for the workbench: what an item is, what it does to the
//! packet/gun, what it costs and how many you hold. One floating card follows
//! the cursor; it is click-through so it never blocks the workbench.

use aether_foundry::core::economy::RECIPES;
use aether_foundry::core::grid::ModuleKind;
use bevy::picking::Pickable;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::info::{self, ItemInfo, Section};
use super::workbench::Workbench;
use super::{PANEL_BG, TEXT, TEXT_DIM, label};
use crate::GameSet;
use crate::world::pickups::Pack;

/// What a hoverable workbench button describes.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub enum Tip {
    /// A fabrication recipe (index into `RECIPES`).
    Craft(usize),
    /// A palette module.
    Module(ModuleKind),
    /// The palette eraser.
    Erase,
    /// The palette rotate tool.
    Rotate,
}

/// Pins a tooltip at a screen position regardless of the pointer
/// (contact-sheet captures; the pointer can't be scripted there).
#[derive(Resource, Clone, Copy)]
pub struct ForceTip {
    pub tip: Tip,
    pub at: Vec2,
}

#[derive(Component)]
struct TipCard;
#[derive(Component)]
struct TipTitle;
#[derive(Component)]
struct TipRole;
#[derive(Component)]
struct TipBody;
#[derive(Component)]
struct TipStats;
#[derive(Component)]
struct TipCost;
#[derive(Component)]
struct TipFoot;

const WIDTH: f32 = 330.0;
const OFFSET: Vec2 = Vec2::new(18.0, 16.0);
const AFFORD: Color = Color::srgb(0.55, 0.9, 0.55);
const SHORT: Color = Color::srgb(1.0, 0.5, 0.42);

pub struct TooltipPlugin;

impl Plugin for TooltipPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_card)
            .add_systems(Update, update_card.in_set(GameSet::Present));
    }
}

fn spawn_card(mut commands: Commands) {
    commands
        .spawn((
            TipCard,
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                width: px(WIDTH),
                flex_direction: FlexDirection::Column,
                row_gap: px(5),
                padding: UiRect::axes(px(12), px(10)),
                border: UiRect::new(px(1), px(1), px(3), px(1)),
                border_radius: BorderRadius::all(px(6)),
                ..default()
            },
            BackgroundColor(PANEL_BG.with_alpha(0.97)),
            BorderColor::all(TEXT_DIM),
            BoxShadow::new(Color::BLACK.with_alpha(0.6), px(0), px(4), px(0), px(12)),
            GlobalZIndex(1000),
            Pickable::IGNORE,
        ))
        .with_children(|c| {
            c.spawn((TipTitle, label("", 15.0, TEXT), Pickable::IGNORE));
            c.spawn((TipRole, label("", 10.0, TEXT_DIM), Pickable::IGNORE));
            c.spawn((TipBody, label("", 12.0, TEXT), Pickable::IGNORE));
            c.spawn((
                TipStats,
                label("", 11.0, Color::srgb(0.78, 0.86, 0.9)),
                Node {
                    padding: UiRect::axes(px(8), px(6)),
                    border_radius: BorderRadius::all(px(4)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.3)),
                Pickable::IGNORE,
            ));
            c.spawn((TipCost, label("", 11.0, AFFORD), Pickable::IGNORE));
            c.spawn((TipFoot, label("", 10.0, TEXT_DIM), Pickable::IGNORE));
        });
}

fn erase_info() -> ItemInfo {
    ItemInfo {
        name: "Erase",
        short: "Erase",
        section: Section::Other,
        role: "TOOL",
        body: "Click a grid cell to pull its module out and return it to your pack.".into(),
        stats: vec!["Nothing is lost".into()],
        tip: "Rework a build freely: modules are never consumed by placing them.",
    }
}

fn rotate_info() -> ItemInfo {
    ItemInfo {
        name: "Rotate",
        short: "Rotate",
        section: Section::Other,
        role: "TOOL",
        body: "Tap a module to turn its arrow a quarter turn clockwise. Tap an empty cell to turn the facing new modules get.".into(),
        stats: vec!["Same as right-clicking a cell".into()],
        tip: "Arrows decide where packets go next: point them into modifiers and muzzles.",
    }
}

/// The hovered button's tip: the pointer usually sits on its label, so walk
/// up a few parents.
fn hovered_tip(hover: &HoverMap, tips: &Query<&Tip>, parents: &Query<&ChildOf>) -> Option<Tip> {
    for hits in hover.values() {
        for &e in hits.keys() {
            let mut cur = Some(e);
            for _ in 0..4 {
                let Some(c) = cur else { break };
                if let Ok(t) = tips.get(c) {
                    return Some(*t);
                }
                cur = parents.get(c).ok().map(ChildOf::parent);
            }
        }
    }
    None
}

fn update_card(
    hover: Res<HoverMap>,
    wb: Res<Workbench>,
    pack: Res<Pack>,
    tips: Query<&Tip>,
    parents: Query<&ChildOf>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut card: Single<(&mut Node, &mut BorderColor, &ComputedNode), With<TipCard>>,
    mut texts: ParamSet<(
        Single<(&mut Text, &mut TextColor), With<TipTitle>>,
        Single<(&mut Text, &mut TextColor), With<TipRole>>,
        Single<&mut Text, With<TipBody>>,
        Single<&mut Text, With<TipStats>>,
        Single<(&mut Text, &mut TextColor, &mut Node), (With<TipCost>, Without<TipCard>)>,
        Single<&mut Text, With<TipFoot>>,
    )>,
    forced: Option<Res<ForceTip>>,
    mut last: Local<String>,
) {
    let (tip, cursor) = match forced.as_deref() {
        Some(f) => (Some(f.tip), Some(f.at)),
        None if wb.open => (hovered_tip(&hover, &tips, &parents), window.cursor_position()),
        None => (None, None),
    };
    let (Some(tip), Some(cursor)) = (tip, cursor) else {
        if card.0.display != Display::None {
            card.0.display = Display::None;
            last.clear();
        }
        return;
    };

    // Content.
    let (info, cost) = match tip {
        Tip::Craft(i) => {
            let r = &RECIPES[i];
            (info::craftable(r.item), Some(r.cost))
        }
        Tip::Module(k) => (info::module(k), None),
        Tip::Erase => (erase_info(), None),
        Tip::Rotate => (rotate_info(), None),
    };
    let held = match tip {
        Tip::Module(k) => Some(pack.module_count(k)),
        Tip::Craft(i) => match RECIPES[i].item {
            aether_foundry::core::economy::Craftable::Module(k) => Some(pack.module_count(k)),
            _ => None,
        },
        Tip::Erase | Tip::Rotate => None,
    };
    let (cost_line, affordable) = match cost {
        Some(cost) => {
            let parts: Vec<String> = cost
                .iter()
                .map(|&(r, n)| format!("{n} {} ({} held)", r.name(), pack.stock.count(r)))
                .collect();
            (format!("COST  {}", parts.join("  +  ")), pack.stock.can_afford(cost))
        }
        None => (String::new(), true),
    };
    let held_line = held.map_or(String::new(), |n| format!("In pack: x{n}"));
    let foot = match tip {
        Tip::Craft(_) => "Click to fabricate.",
        Tip::Module(_) => "Select, then click a grid cell to place.  Right-click a cell to rotate it.",
        Tip::Erase => "Select, then click a filled cell.",
        Tip::Rotate => "Select, then tap cells to turn them.",
    };
    let key = format!("{tip:?}|{cost_line}|{held_line}");

    // Write only when the content changes (avoids relayout every frame).
    if *last != key {
        *last = key;
        let col = info.section.color();
        *card.1 = BorderColor {
            top: col,
            ..BorderColor::all(col.with_alpha(0.45))
        };
        {
            let mut t = texts.p0();
            t.0.0 = info.name.into();
            t.1.0 = col.mix(&TEXT, 0.35);
        }
        {
            let mut t = texts.p1();
            t.0.0 = format!("{}  /  {}", info.section.title(), info.role);
            t.1.0 = col;
        }
        texts.p2().0 = info.body.clone();
        let mut stats = info.stats.join("\n");
        stats.push_str(&format!("\n\n{}", info.tip));
        texts.p3().0 = stats;
        {
            let mut t = texts.p4();
            let line = [cost_line.as_str(), held_line.as_str()]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join("\n");
            t.2.display = if line.is_empty() { Display::None } else { Display::Flex };
            t.0.0 = line;
            t.1.0 = if affordable { AFFORD } else { SHORT };
        }
        texts.p5().0 = foot.into();
    }

    // Follow the cursor; flip to the left/up when it would leave the window.
    let size = card.2.size() * card.2.inverse_scale_factor();
    let (w, h) = (window.width(), window.height());
    let mut at = cursor + OFFSET;
    if at.x + size.x > w - 6.0 {
        at.x = cursor.x - size.x - OFFSET.x;
    }
    if at.y + size.y > h - 6.0 {
        at.y = (h - size.y - 6.0).max(6.0);
    }
    card.0.left = px(at.x.max(6.0));
    card.0.top = px(at.y);
    card.0.display = Display::Flex;
}
