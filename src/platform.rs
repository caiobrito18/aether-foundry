//! OS integration: window/taskbar icon on Windows.

use bevy::prelude::*;

pub struct PlatformPlugin;

impl Plugin for PlatformPlugin {
    fn build(&self, _app: &mut App) {
        #[cfg(target_os = "windows")]
        _app.add_systems(Update, windows::set_window_icon);
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use bevy::ecs::system::NonSendMarker;
    use bevy::prelude::*;
    use bevy::window::PrimaryWindow;
    use bevy::winit::WINIT_WINDOWS;
    use winit::platform::windows::IconExtWindows;
    use winit::window::Icon;

    /// Resource ordinal the icon is embedded under (see build.rs).
    const ICON_RESOURCE: u16 = 1;

    /// The winit window appears a frame or two after startup, so retry until it
    /// exists. `NonSendMarker` pins this system to the main thread, which winit
    /// requires for window calls.
    pub fn set_window_icon(
        mut done: Local<bool>,
        primary: Query<Entity, With<PrimaryWindow>>,
        _main_thread: NonSendMarker,
    ) {
        if *done {
            return;
        }
        let Ok(entity) = primary.single() else { return };
        WINIT_WINDOWS.with_borrow(|windows| {
            let Some(window) = windows.get_window(entity) else {
                return;
            };
            match Icon::from_resource(ICON_RESOURCE, None) {
                Ok(icon) => window.set_window_icon(Some(icon)),
                // Dev builds without rc.exe have no embedded icon; that's fine.
                Err(e) => debug!("no embedded window icon: {e}"),
            }
            *done = true;
        });
    }
}
