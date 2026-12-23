//! Live grid workbench, HUD, touch controls, pause menu and settings.

mod hud;
mod info;
pub(crate) mod pause;
pub(crate) mod touch;
pub(crate) mod tooltip;
mod workbench;

use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

pub use pause::not_paused;
pub(crate) use workbench::{
    Cell, FabButton, PaletteButton, Selection, Workbench, deploy_extractor, fabricate,
};

use crate::GameSet;

/// True while any pointer hovers a pickable UI node. World firing reads this,
/// so clicks on the workbench never shoot.
#[derive(Resource, Default, Debug)]
pub struct PointerOverUi(pub bool);

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PointerOverUi>()
            .add_systems(
                Update,
                track_pointer_over_ui
                    .in_set(GameSet::Input)
                    .before(crate::combat::CombatInput),
            )
            .add_plugins((
                workbench::WorkbenchPlugin,
                hud::HudPlugin,
                tooltip::TooltipPlugin,
                pause::PausePlugin,
                touch::TouchPlugin,
            ));
    }
}

fn track_pointer_over_ui(
    hover: Res<HoverMap>,
    nodes: Query<(), With<Node>>,
    mut over: ResMut<PointerOverUi>,
) {
    let hovering = hover
        .values()
        .any(|hits| hits.keys().any(|e| nodes.contains(*e)));
    if over.0 != hovering {
        over.0 = hovering;
    }
}

// ---- Shared styling ---------------------------------------------------------
// Slate-ink panels with brass trim (art spec: worn brass, slate iron).

pub const PANEL_BG: Color = Color::srgba(0.07, 0.086, 0.11, 0.92);
pub const PANEL_BORDER: Color = Color::srgba(0.77, 0.6, 0.27, 0.45);
pub const ACCENT: Color = Color::srgb(0.85, 0.7, 0.4);
pub const BUTTON_BG: Color = Color::srgb(0.13, 0.155, 0.19);
pub const BUTTON_GO: Color = Color::srgb(0.14, 0.2, 0.15);
pub const TEXT: Color = Color::srgb(0.9, 0.88, 0.82);
pub const TEXT_DIM: Color = Color::srgb(0.6, 0.63, 0.66);

/// Base node for a bordered, rounded panel.
pub fn panel() -> Node {
    Node {
        border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(7)),
        ..default()
    }
}

pub fn font(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

pub fn label(text: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (Text::new(text), font(size), TextColor(color))
}
