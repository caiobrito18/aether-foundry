//! Touch controls: twin floating sticks and on-screen action buttons.
//!
//! * **Move stick** (left half; right half when left-handed): appears where
//!   the thumb lands; analog, screen-relative like WASD.
//! * **Aim stick** (other half): aims; pushing past the inner ring fires
//!   (twin-stick). Optional aim assist snaps to the nearest enemy or node near
//!   the stick direction.
//! * **Action buttons**: BUILD (workbench), SWAP (next frame), GRAB (collect
//!   hopper), VIEW (iso/top-down). They inject the same virtual key presses
//!   as the keyboard, so gameplay code has a single input path. The pause
//!   button is always visible (desktop too).
//!
//! Gameplay reads [`TouchIntent`]. Touches that start on a UI button never
//! become stick touches. With touch forced On (pause menu) on a desktop, the
//! mouse emulates a finger so the layout can be tested without a phone.

use bevy::input::touch::Touches;
use bevy::picking::Pickable;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::pause::{Paused, Settings, TouchMode};
use super::{PANEL_BG, PANEL_BORDER, TEXT, label};
use crate::GameSet;
use crate::fx::paint::pal;
use crate::view::ViewBasis;
use crate::world::ResourceNode;
use crate::world::enemy::Enemy;
use crate::world::player::Player;
use crate::{MOBILE, m};

/// What the touch controls want this frame (read by player and combat).
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct TouchIntent {
    /// Touch controls are in charge (mouse aim/fire is ignored).
    pub active: bool,
    /// Screen-relative move, y up, length 0..1.
    pub moving: Vec2,
    /// World-plane aim direction while the aim stick is held.
    pub aim_world: Option<Vec2>,
    pub fire: bool,
}

/// Stick travel radius (UI px, before `UiScale`).
const TRAVEL: f32 = 72.0;
const BASE: f32 = 170.0;
const KNOB: f32 = 74.0;
/// Deflection (0..1) that starts aiming / firing.
const AIM_DEAD: f32 = 0.2;
const FIRE_AT: f32 = 0.55;
const MOUSE_ID: u64 = u64::MAX;
/// Aim assist: max angle (rad) and range (m).
const ASSIST_CONE: f32 = 0.42;
const ASSIST_RANGE: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Move,
    Aim,
}

#[derive(Default, Clone, Copy, Debug)]
struct Stick {
    id: Option<u64>,
    /// Window logical px.
    origin: Vec2,
    pos: Vec2,
}

impl Stick {
    /// Deflection, screen y-up, length 0..1.
    fn value(&self) -> Vec2 {
        if self.id.is_none() {
            return Vec2::ZERO;
        }
        let d = (self.pos - self.origin) / TRAVEL;
        Vec2::new(d.x, -d.y).clamp_length_max(1.0)
    }
}

#[derive(Resource, Default)]
struct Sticks {
    mv: Stick,
    aim: Stick,
    /// A real touch has been seen (Auto mode turns on).
    seen_touch: bool,
}

#[derive(Component)]
struct StickBase(Side);
#[derive(Component)]
struct StickRing;
#[derive(Component)]
struct StickKnob(Side);
/// Shown only while touch controls are active.
#[derive(Component)]
pub struct TouchOnly;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum ActionButton {
    Pause,
    Build,
    Swap,
    Grab,
    View,
}

impl ActionButton {
    fn key(self) -> Option<KeyCode> {
        match self {
            ActionButton::Pause => None,
            ActionButton::Build => Some(KeyCode::Tab),
            ActionButton::Swap => Some(KeyCode::KeyQ),
            ActionButton::Grab => Some(KeyCode::KeyF),
            ActionButton::View => Some(KeyCode::F1),
        }
    }
    fn text(self) -> &'static str {
        match self {
            ActionButton::Pause => "II",
            ActionButton::Build => "BUILD",
            ActionButton::Swap => "SWAP",
            ActionButton::Grab => "GRAB",
            ActionButton::View => "VIEW",
        }
    }
    fn a11y(self) -> &'static str {
        match self {
            ActionButton::Pause => "Pause menu",
            ActionButton::Build => "Open workbench",
            ActionButton::Swap => "Next frame",
            ActionButton::Grab => "Collect extractor hopper",
            ActionButton::View => "Toggle camera view",
        }
    }
}

/// Virtual keys pressed by on-screen buttons, released at the end of frame.
#[derive(Resource, Default)]
struct Injected(Vec<KeyCode>);

pub struct TouchPlugin;

impl Plugin for TouchPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TouchIntent>()
            .init_resource::<Sticks>()
            .init_resource::<Injected>()
            .add_systems(Startup, spawn_controls)
            .add_systems(
                Update,
                read_sticks
                    .in_set(GameSet::Input)
                    .before(crate::combat::CombatInput),
            )
            .add_systems(Update, (idle_when_paused, layout_controls).chain().in_set(GameSet::Present))
            .add_systems(Last, release_injected);
    }
}

pub fn touch_active(settings: &Settings, seen_touch: bool) -> bool {
    match settings.touch {
        TouchMode::On => true,
        TouchMode::Off => false,
        TouchMode::Auto => MOBILE || seen_touch,
    }
}

fn spawn_controls(mut commands: Commands) {
    for side in [Side::Move, Side::Aim] {
        let tint = match side {
            Side::Move => pal::KINETIC,
            Side::Aim => pal::THERMAL,
        };
        commands
            .spawn((
                StickBase(side),
                TouchOnly,
                Node {
                    position_type: PositionType::Absolute,
                    width: px(BASE),
                    height: px(BASE),
                    border: UiRect::all(px(3)),
                    border_radius: BorderRadius::MAX,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(pal::INK.with_alpha(0.28)),
                BorderColor::all(tint.with_alpha(0.45)),
                Pickable::IGNORE,
            ))
            .with_children(|b| {
                if side == Side::Aim {
                    // Fire threshold ring.
                    b.spawn((
                        StickRing,
                        Node {
                            position_type: PositionType::Absolute,
                            width: px(TRAVEL * FIRE_AT * 2.0 + KNOB * 0.5),
                            height: px(TRAVEL * FIRE_AT * 2.0 + KNOB * 0.5),
                            border: UiRect::all(px(2)),
                            border_radius: BorderRadius::MAX,
                            ..default()
                        },
                        BorderColor::all(pal::CRIT.with_alpha(0.35)),
                        Pickable::IGNORE,
                    ));
                }
                b.spawn((
                    StickKnob(side),
                    Node {
                        position_type: PositionType::Absolute,
                        width: px(KNOB),
                        height: px(KNOB),
                        border: UiRect::all(px(3)),
                        border_radius: BorderRadius::MAX,
                        ..default()
                    },
                    BackgroundColor(tint.with_alpha(0.35)),
                    BorderColor::all(tint.with_alpha(0.8)),
                    Pickable::IGNORE,
                ))
                .with_child((
                    label(if side == Side::Move { "MOVE" } else { "AIM" }, 11.0, TEXT),
                    Node {
                        margin: UiRect::AUTO,
                        ..default()
                    },
                    Pickable::IGNORE,
                ));
            });
    }

    // Pause (always) top-right; action buttons in a column on the right.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: px(14),
                top: px(12),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                row_gap: px(12),
                ..default()
            },
            GlobalZIndex(50),
            Pickable::IGNORE,
        ))
        .with_children(|col| {
            for b in [ActionButton::Pause, ActionButton::Build, ActionButton::Swap, ActionButton::Grab, ActionButton::View] {
                let size = if b == ActionButton::Pause { 56.0 } else { 84.0 };
                let mut e = col.spawn((
                    b,
                    Node {
                        width: px(size),
                        height: px(size),
                        border: UiRect::all(px(2)),
                        border_radius: BorderRadius::MAX,
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    BackgroundColor(PANEL_BG.with_alpha(0.8)),
                    BorderColor::all(PANEL_BORDER),
                    bevy::a11y::AccessibilityNode::from({
                        let mut n = accesskit::Node::new(accesskit::Role::Button);
                        n.set_label(b.a11y());
                        n
                    }),
                ));
                if b != ActionButton::Pause {
                    e.insert(TouchOnly);
                }
                e.with_child((label(b.text(), if b == ActionButton::Pause { 18.0 } else { 14.0 }, TEXT), Pickable::IGNORE))
                    .observe(
                        move |_: On<PointerClick>,
                              mut paused: ResMut<Paused>,
                              mut keys: ResMut<ButtonInput<KeyCode>>,
                              mut injected: ResMut<Injected>| {
                            match b.key() {
                                None => paused.0 = !paused.0,
                                Some(k) => {
                                    keys.press(k);
                                    injected.0.push(k);
                                }
                            }
                        },
                    );
            }
        });
}

fn release_injected(mut keys: ResMut<ButtonInput<KeyCode>>, mut injected: ResMut<Injected>) {
    for k in injected.0.drain(..) {
        keys.release(k);
    }
}

/// Does `pointer` currently hover a (pickable) UI node?
fn over_ui(hover: &HoverMap, pointer: PointerId, nodes: &Query<(), With<Node>>) -> bool {
    hover
        .get(&pointer)
        .is_some_and(|hits| hits.keys().any(|e| nodes.contains(*e)))
}

fn read_sticks(
    touches: Res<Touches>,
    mouse: Res<ButtonInput<MouseButton>>,
    hover: Res<HoverMap>,
    nodes: Query<(), With<Node>>,
    settings: Res<Settings>,
    window: Single<&Window, With<PrimaryWindow>>,
    basis: Res<ViewBasis>,
    player: Single<&Transform, With<Player>>,
    enemies: Query<&Transform, (With<Enemy>, Without<Player>)>,
    resources: Query<(&Transform, &ResourceNode), Without<Player>>,
    mut sticks: ResMut<Sticks>,
    mut intent: ResMut<TouchIntent>,
) {
    if touches.iter().next().is_some() || touches.iter_just_pressed().next().is_some() {
        sticks.seen_touch = true;
    }
    let active = touch_active(&settings, sticks.seen_touch);
    intent.active = active;
    if !active {
        sticks.mv = Stick::default();
        sticks.aim = Stick::default();
        intent.moving = Vec2::ZERO;
        intent.aim_world = None;
        intent.fire = false;
        return;
    }
    let half = window.width() * 0.5;
    let side_of = |x: f32| {
        let left = x < half;
        if left != settings.left_handed { Side::Move } else { Side::Aim }
    };

    // New touches claim a free stick on their side, unless they start on UI.
    let mut presses: Vec<(u64, Vec2)> = touches
        .iter_just_pressed()
        .filter(|t| !over_ui(&hover, PointerId::Touch(t.id()), &nodes))
        .map(|t| (t.id(), t.position()))
        .collect();
    // Mouse stands in for a finger when touch is forced on a desktop.
    let emulate = !MOBILE && settings.touch == TouchMode::On;
    if emulate
        && mouse.just_pressed(MouseButton::Left)
        && let Some(c) = window.cursor_position()
        && !over_ui(&hover, PointerId::Mouse, &nodes)
    {
        presses.push((MOUSE_ID, c));
    }
    for (id, at) in presses {
        let stick = match side_of(at.x) {
            Side::Move => &mut sticks.mv,
            Side::Aim => &mut sticks.aim,
        };
        if stick.id.is_none() {
            *stick = Stick { id: Some(id), origin: at, pos: at };
        }
    }
    // Track and release.
    let s = &mut *sticks;
    for stick in [&mut s.mv, &mut s.aim] {
        let Some(id) = stick.id else { continue };
        if id == MOUSE_ID {
            match window.cursor_position() {
                Some(c) if mouse.pressed(MouseButton::Left) => stick.pos = c,
                _ => stick.id = None,
            }
        } else {
            match touches.get_pressed(id) {
                Some(t) => stick.pos = t.position(),
                None => stick.id = None,
            }
        }
    }

    intent.moving = sticks.mv.value();
    let aim = sticks.aim.value();
    intent.fire = aim.length() >= FIRE_AT;
    intent.aim_world = (aim.length() >= AIM_DEAD).then(|| {
        let dir = basis.screen_to_world(aim).normalize_or(Vec2::X);
        if !settings.aim_assist {
            return dir;
        }
        // Aim assist: the target nearest the stick direction within a cone.
        let from = player.translation.truncate();
        enemies
            .iter()
            .map(|t| (t.translation.truncate(), 0.0))
            .chain(
                resources
                    .iter()
                    .filter(|(_, n)| n.is_available())
                    .map(|(t, _)| (t.translation.truncate(), 0.08)),
            )
            .filter_map(|(p, bias)| {
                let d = p - from;
                let dist = d.length();
                if dist < 1.0 || dist > m(ASSIST_RANGE) {
                    return None;
                }
                let ang = d.angle_to(dir).abs();
                (ang < ASSIST_CONE).then_some((d / dist, ang + bias + dist / m(ASSIST_RANGE) * 0.15))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(dir, |(d, _)| d)
    });
}

/// Paused: drop held sticks so the player doesn't walk on resume.
fn idle_when_paused(paused: Res<Paused>, mut sticks: ResMut<Sticks>, mut intent: ResMut<TouchIntent>) {
    if paused.0 {
        sticks.mv.id = None;
        sticks.aim.id = None;
        intent.moving = Vec2::ZERO;
        intent.aim_world = None;
        intent.fire = false;
    }
}

fn layout_controls(
    intent: Res<TouchIntent>,
    sticks: Res<Sticks>,
    settings: Res<Settings>,
    scale: Res<UiScale>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut only: Query<&mut Node, (With<TouchOnly>, Without<StickBase>, Without<StickKnob>)>,
    mut bases: Query<(&StickBase, &mut Node, &mut BackgroundColor), Without<StickKnob>>,
    mut knobs: Query<(&StickKnob, &mut Node, &mut BackgroundColor), Without<StickBase>>,
    mut rings: Query<(&StickRing, &mut BorderColor)>,
) {
    let show = if intent.active { Display::Flex } else { Display::None };
    for mut n in &mut only {
        if n.display != show {
            n.display = show;
        }
    }
    let k = scale.0.max(0.01);
    let (w, h) = (window.width(), window.height());
    for (b, mut n, mut bg) in &mut bases {
        n.display = show;
        let stick = if b.0 == Side::Move { sticks.mv } else { sticks.aim };
        // Resting spot: lower corner of its half.
        let on_left = (b.0 == Side::Move) != settings.left_handed;
        let rest = Vec2::new(if on_left { w * 0.14 } else { w * 0.86 }, h - BASE * 0.75 * k);
        let at = if stick.id.is_some() { stick.origin } else { rest };
        n.left = px(at.x / k - BASE * 0.5);
        n.top = px(at.y / k - BASE * 0.5);
        bg.0 = pal::INK.with_alpha(if stick.id.is_some() { 0.38 } else { 0.18 });
    }
    for (kn, mut n, mut bg) in &mut knobs {
        let stick = if kn.0 == Side::Move { sticks.mv } else { sticks.aim };
        let v = stick.value() * TRAVEL;
        n.left = px(BASE * 0.5 - KNOB * 0.5 + v.x - 3.0);
        n.top = px(BASE * 0.5 - KNOB * 0.5 - v.y - 3.0);
        let firing = kn.0 == Side::Aim && intent.fire;
        let tint = match kn.0 {
            Side::Move => pal::KINETIC,
            Side::Aim if firing => pal::CRIT,
            Side::Aim => pal::THERMAL,
        };
        bg.0 = tint.with_alpha(if stick.id.is_some() { 0.6 } else { 0.25 });
    }
    for (_, mut border) in &mut rings {
        *border = BorderColor::all(pal::CRIT.with_alpha(if intent.fire { 0.85 } else { 0.35 }));
    }
}
