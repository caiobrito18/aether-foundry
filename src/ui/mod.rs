//! Live grid workbench (non-pausing) and telemetry HUD.

mod hud;
mod workbench;

use bevy::picking::hover::HoverMap;
use bevy::prelude::*;

pub(crate) use workbench::{
    Cell, FabButton, PaletteButton, Selection, deploy_extractor, fabricate,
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
            .add_plugins((workbench::WorkbenchPlugin, hud::HudPlugin));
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

pub const PANEL_BG: Color = Color::srgba(0.03, 0.035, 0.05, 0.9);
pub const PANEL_BORDER: Color = Color::srgba(0.45, 0.55, 0.65, 0.4);
pub const TEXT: Color = Color::srgb(0.88, 0.88, 0.84);
pub const TEXT_DIM: Color = Color::srgb(0.6, 0.64, 0.7);

pub fn font(size: f32) -> TextFont {
    TextFont {
        font_size: FontSize::Px(size),
        ..default()
    }
}

pub fn label(text: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (Text::new(text), font(size), TextColor(color))
}
