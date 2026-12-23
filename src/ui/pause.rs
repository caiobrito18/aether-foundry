//! Pause menu and player settings.
//!
//! Pausing stops virtual time (so `FixedUpdate`, physics, AI and animation
//! freeze) and gates every gameplay set (see `lib.rs`); the HUD and this menu
//! keep running. Open it with Esc (desktop), the Back button (Android) or the
//! on-screen pause button.
//!
//! Accessibility: every action is reachable by keyboard (Up/Down or W/S or
//! Tab to move, Enter/Space to choose, Left/Right to change a setting, Esc to
//! resume) as well as by mouse and touch; the focused button has a high-
//! contrast ring; buttons are large targets; each button carries an AccessKit
//! label for screen readers; and the settings include interface size and
//! screen-shake (reduce motion).

use bevy::a11y::AccessibilityNode;
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::workbench::Workbench;
use super::{ACCENT, BUTTON_BG, PANEL_BG, PANEL_BORDER, TEXT, TEXT_DIM, label};
use crate::GameSet;
use crate::fx::paint::pal;

#[derive(Resource, Default, Debug)]
pub struct Paused(pub bool);

pub fn not_paused(p: Res<Paused>) -> bool {
    !p.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchMode {
    /// On for phones, and on desktop once a touchscreen is used.
    Auto,
    On,
    Off,
}

#[derive(Resource, Debug)]
pub struct Settings {
    pub touch: TouchMode,
    /// Aim stick on the left, move stick on the right.
    pub left_handed: bool,
    /// Touch aim snaps to the nearest target near the stick direction.
    pub aim_assist: bool,
    /// Interface size multiplier on top of the automatic fit.
    pub ui_size: f32,
    /// Disable camera shake (reduce motion).
    pub reduce_motion: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            touch: TouchMode::Auto,
            left_handed: false,
            aim_assist: true,
            ui_size: if crate::MOBILE { 1.15 } else { 1.0 },
            reduce_motion: false,
        }
    }
}

const SIZES: [f32; 5] = [0.85, 1.0, 1.15, 1.3, 1.5];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Resume,
    Help,
    Touch,
    Layout,
    AimAssist,
    Size,
    Motion,
    Quit,
}

#[derive(Component)]
struct Overlay;
#[derive(Component)]
struct MenuButton(Action);
#[derive(Component)]
struct MenuText(Action);
#[derive(Component)]
struct HelpText;

/// Keyboard focus within the menu.
#[derive(Resource, Default)]
struct Focus(usize);

pub struct PausePlugin;

impl Plugin for PausePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Paused>()
            .init_resource::<Settings>()
            .init_resource::<Focus>()
            .add_systems(Startup, spawn_menu)
            .add_systems(
                Update,
                (pause_keys, apply_pause, menu_keys, refresh_menu, fit_ui_scale)
                    .chain()
                    .in_set(GameSet::Present),
            )
            .add_systems(PostUpdate, calm_camera.before(crate::fx::CameraFollow));
    }
}

fn actions() -> Vec<Action> {
    let mut v = vec![
        Action::Resume,
        Action::Help,
        Action::Touch,
        Action::Layout,
        Action::AimAssist,
        Action::Size,
        Action::Motion,
    ];
    if !crate::MOBILE {
        v.push(Action::Quit);
    }
    v
}

fn spawn_menu(mut commands: Commands) {
    commands
        .spawn((
            Overlay,
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            // Blocks clicks/taps to the world and workbench underneath.
            BackgroundColor(pal::INK.with_alpha(0.72)),
            GlobalZIndex(500),
        ))
        .with_children(|o| {
            o.spawn((
                Node {
                    width: px(460),
                    max_height: percent(94),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(8),
                    padding: UiRect::all(px(22)),
                    border: UiRect::all(px(2)),
                    border_radius: BorderRadius::all(px(10)),
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
                BackgroundColor(PANEL_BG),
                BorderColor::all(PANEL_BORDER),
                BoxShadow::new(Color::BLACK.with_alpha(0.6), px(0), px(6), px(0), px(20)),
                ScrollPosition::default(),
            ))
            .observe(drag_scroll)
            .with_children(|p| {
                p.spawn((label("PAUSED", 30.0, ACCENT), Pickable::IGNORE));
                p.spawn((label("The world is frozen. Esc / Back to resume.", 13.0, TEXT_DIM), Pickable::IGNORE));
                for a in actions() {
                    if a == Action::Touch {
                        p.spawn((label("SETTINGS", 12.0, TEXT_DIM), Node { margin: UiRect::top(px(8)), ..default() }, Pickable::IGNORE));
                    }
                    p.spawn((
                        MenuButton(a),
                        Node {
                            min_height: px(54),
                            padding: UiRect::axes(px(16), px(10)),
                            border: UiRect::all(px(2)),
                            border_radius: BorderRadius::all(px(7)),
                            align_items: AlignItems::Center,
                            ..default()
                        },
                        BackgroundColor(BUTTON_BG),
                        BorderColor::all(PANEL_BORDER),
                        AccessibilityNode::from(accesskit::Node::new(accesskit::Role::Button)),
                    ))
                    .observe(move |_: On<PointerOver>, mut focus: ResMut<Focus>| {
                        if let Some(i) = actions().iter().position(|x| *x == a) {
                            focus.0 = i;
                        }
                    })
                    .observe(
                        move |_: On<PointerClick>,
                              mut paused: ResMut<Paused>,
                              mut settings: ResMut<Settings>,
                              mut help: Single<&mut Node, With<HelpText>>,
                              mut exit: MessageWriter<AppExit>| {
                            activate(a, 1, &mut paused, &mut settings, &mut help, &mut exit);
                        },
                    )
                    .with_child((MenuText(a), label("", 18.0, TEXT), Pickable::IGNORE));
                    if a == Action::Help {
                        p.spawn((
                            HelpText,
                            label(HELP, 13.0, TEXT),
                            Node {
                                display: Display::None,
                                padding: UiRect::all(px(12)),
                                border_radius: BorderRadius::all(px(6)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.35)),
                            Pickable::IGNORE,
                        ));
                    }
                }
            });
        });
}

const HELP: &str = "KEYBOARD + MOUSE
  WASD move  |  mouse aim, hold LMB fire
  Tab/E workbench  |  Q next frame  |  F collect
  F1 iso/top-down  |  F2 tech style  |  Esc pause

TOUCH
  Left stick: move (appears where your thumb lands)
  Right stick: aim - push past the ring to fire
  Buttons: BUILD workbench, SWAP frame, GRAB hopper, VIEW camera
  Workbench: tap a module, tap a cell. ROTATE tool turns cells.
  Hold a button to read its tooltip.

MENU
  Up/Down or Tab move  |  Enter/Space choose
  Left/Right change a setting  |  Esc resume";

/// Run one menu action; `dir` is +1 / -1 for cycling settings.
fn activate(
    a: Action,
    dir: i32,
    paused: &mut Paused,
    s: &mut Settings,
    help: &mut Node,
    exit: &mut MessageWriter<AppExit>,
) {
    match a {
        Action::Resume => paused.0 = false,
        Action::Help => {
            help.display = if help.display == Display::None { Display::Flex } else { Display::None };
        }
        Action::Touch => {
            let order = [TouchMode::Auto, TouchMode::On, TouchMode::Off];
            let i = order.iter().position(|m| *m == s.touch).unwrap_or(0) as i32;
            s.touch = order[(i + dir).rem_euclid(3) as usize];
        }
        Action::Layout => s.left_handed = !s.left_handed,
        Action::AimAssist => s.aim_assist = !s.aim_assist,
        Action::Size => {
            let i = SIZES.iter().position(|v| (*v - s.ui_size).abs() < 0.01).unwrap_or(1) as i32;
            s.ui_size = SIZES[(i + dir).clamp(0, SIZES.len() as i32 - 1) as usize];
            if (i + dir) as usize >= SIZES.len() && dir > 0 {
                s.ui_size = SIZES[0]; // wrap when tapping past the largest
            }
        }
        Action::Motion => s.reduce_motion = !s.reduce_motion,
        Action::Quit => {
            exit.write(AppExit::Success);
        }
    }
}

fn label_for(a: Action, s: &Settings) -> String {
    let on = |b: bool| if b { "On" } else { "Off" };
    match a {
        Action::Resume => "Resume".into(),
        Action::Help => "Controls".into(),
        Action::Touch => format!(
            "Touch controls:  {}",
            match s.touch {
                TouchMode::Auto => "Auto",
                TouchMode::On => "On",
                TouchMode::Off => "Off",
            }
        ),
        Action::Layout => format!(
            "Stick layout:  {}",
            if s.left_handed { "Aim left / Move right" } else { "Move left / Aim right" }
        ),
        Action::AimAssist => format!("Aim assist (touch):  {}", on(s.aim_assist)),
        Action::Size => format!("Interface size:  {:.0}%", s.ui_size * 100.0),
        Action::Motion => format!("Screen shake:  {}", on(!s.reduce_motion)),
        Action::Quit => "Quit game".into(),
    }
}

/// Esc / Back: close the workbench first, otherwise toggle pause.
fn pause_keys(keys: Res<ButtonInput<KeyCode>>, mut paused: ResMut<Paused>, mut wb: ResMut<Workbench>) {
    if keys.just_pressed(KeyCode::Escape) || keys.just_pressed(KeyCode::BrowserBack) {
        if wb.open && !paused.0 {
            wb.open = false;
        } else {
            paused.0 = !paused.0;
        }
    }
}

fn apply_pause(
    paused: Res<Paused>,
    mut time: ResMut<Time<Virtual>>,
    mut overlay: Single<&mut Node, With<Overlay>>,
    mut focus: ResMut<Focus>,
) {
    if !paused.is_changed() {
        return;
    }
    if paused.0 {
        time.pause();
        focus.0 = 0;
        overlay.display = Display::Flex;
    } else {
        time.unpause();
        overlay.display = Display::None;
    }
}

fn menu_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut paused: ResMut<Paused>,
    mut settings: ResMut<Settings>,
    mut focus: ResMut<Focus>,
    mut help: Single<&mut Node, With<HelpText>>,
    mut exit: MessageWriter<AppExit>,
) {
    if !paused.0 || paused.is_changed() {
        return;
    }
    let list = actions();
    let n = list.len();
    let any = |ks: &[KeyCode]| ks.iter().any(|k| keys.just_pressed(*k));
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    if any(&[KeyCode::ArrowDown, KeyCode::KeyS]) || (keys.just_pressed(KeyCode::Tab) && !shift) {
        focus.0 = (focus.0 + 1) % n;
    }
    if any(&[KeyCode::ArrowUp, KeyCode::KeyW]) || (keys.just_pressed(KeyCode::Tab) && shift) {
        focus.0 = (focus.0 + n - 1) % n;
    }
    let a = list[focus.0.min(n - 1)];
    if any(&[KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Space, KeyCode::ArrowRight, KeyCode::KeyD]) {
        activate(a, 1, &mut paused, &mut settings, &mut help, &mut exit);
    } else if any(&[KeyCode::ArrowLeft, KeyCode::KeyA]) && a != Action::Resume && a != Action::Quit {
        activate(a, -1, &mut paused, &mut settings, &mut help, &mut exit);
    }
}

fn refresh_menu(
    paused: Res<Paused>,
    settings: Res<Settings>,
    focus: Res<Focus>,
    mut buttons: Query<(&MenuButton, &mut BackgroundColor, &mut BorderColor, &mut AccessibilityNode)>,
    mut texts: Query<(&MenuText, &mut Text)>,
) {
    if !paused.0 {
        return;
    }
    let list = actions();
    let focused = list.get(focus.0).copied();
    for (b, mut bg, mut border, mut a11y) in &mut buttons {
        let f = Some(b.0) == focused;
        bg.0 = if f { Color::srgb(0.2, 0.24, 0.3) } else { BUTTON_BG };
        *border = BorderColor::all(if f { pal::SPARK } else { PANEL_BORDER });
        let text = label_for(b.0, &settings);
        if a11y.label() != Some(text.as_str()) {
            a11y.set_label(text);
        }
    }
    for (t, mut text) in &mut texts {
        let want = label_for(t.0, &settings);
        if text.0 != want {
            text.0 = want;
        }
    }
}

/// Fit the UI to the window (designed at 1600x900 logical), times the
/// player's interface-size setting. Phones in landscape are ~400 px tall.
fn fit_ui_scale(
    settings: Res<Settings>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut scale: ResMut<UiScale>,
) {
    let fit = (window.width() / 1600.0).min(window.height() / 900.0).clamp(0.55, 1.25);
    let want = fit * settings.ui_size;
    if (scale.0 - want).abs() > 0.005 {
        scale.0 = want;
    }
}

/// Reduce motion: cancel camera shake before the camera reads it.
fn calm_camera(settings: Res<Settings>, mut shake: ResMut<crate::fx::Shake>) {
    if settings.reduce_motion && shake.0 != 0.0 {
        shake.0 = 0.0;
    }
}

/// Touch drag (or click-drag) scrolls a scrollable panel.
pub fn drag_scroll(ev: On<PointerDrag>, mut q: Query<(&mut ScrollPosition, &ComputedNode)>, scale: Res<UiScale>) {
    if let Ok((mut pos, node)) = q.get_mut(ev.event_target()) {
        let max = (node.content_size().y - node.size().y).max(0.0) * node.inverse_scale_factor();
        pos.0.y = (pos.0.y - ev.delta.y / scale.0.max(0.01)).clamp(0.0, max);
    }
}
