//! Isometric 2.5D presentation (F1 toggles the classic top-down view).
//!
//! The simulation stays flat 2D: physics, AI, beams and rules never see this.
//! The camera is rotated 45° and squashed vertically by half, which turns the
//! ground plane into an isometric diamond. Everything that should *stand up*
//! (trees, golems, the player) lives under a [`VisualRoot`] that is counter-
//! transformed every frame, so it renders upright and unsquashed, i.e. a
//! billboard. Shadows and ground decals stay on the plane. Billboards are depth-sorted by screen
//! height, and tree canopies fade when the player walks behind them.
//!
//! Art is authored in "billboard space": x right, y up, the foot at the origin.

use bevy::prelude::*;

use crate::world::MainCamera;
use crate::world::player::Player;
use crate::{GameSet, m};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Iso,
    TopDown,
}

impl ViewMode {
    /// (camera rotation, vertical screen squash, orthographic zoom)
    fn target(self) -> (f32, f32, f32) {
        match self {
            // Iso squashes the ground to half height, so it zooms in further to
            // keep characters the same on-screen size.
            ViewMode::Iso => (std::f32::consts::FRAC_PI_4, 0.5, 0.42),
            ViewMode::TopDown => (0.0, 1.0, 0.62),
        }
    }
}

/// The current world <-> screen mapping (animated when toggling).
#[derive(Resource, Debug, Clone, Copy)]
pub struct ViewBasis {
    pub mode: ViewMode,
    /// Camera rotation around Z.
    pub angle: f32,
    /// Screen-space vertical scale of the ground plane (0.5 = isometric).
    pub squash: f32,
    /// Orthographic projection scale (smaller = closer).
    pub zoom: f32,
}

impl Default for ViewBasis {
    fn default() -> Self {
        let (angle, squash, zoom) = ViewMode::Iso.target();
        Self {
            mode: ViewMode::Iso,
            angle,
            squash,
            zoom,
        }
    }
}

impl ViewBasis {
    /// World-plane position -> screen-aligned position (up to camera translation/zoom).
    pub fn world_to_screen(&self, w: Vec2) -> Vec2 {
        let r = Vec2::from_angle(-self.angle).rotate(w);
        Vec2::new(r.x, r.y * self.squash)
    }

    /// Screen-aligned vector -> the world-plane vector that displays as it.
    pub fn screen_to_world(&self, s: Vec2) -> Vec2 {
        Vec2::from_angle(self.angle).rotate(Vec2::new(s.x, s.y / self.squash))
    }

    /// World vector that shows on screen as one unit straight up.
    pub fn up(&self) -> Vec2 {
        self.screen_to_world(Vec2::Y)
    }

    /// Rotation/scale that cancels the camera, making an entity render upright.
    pub fn billboard(&self) -> (Quat, Vec3) {
        (
            Quat::from_rotation_z(self.angle),
            Vec3::new(1.0, 1.0 / self.squash, 1.0),
        )
    }
}

/// Upright visuals of an entity (child of the logic entity).
#[derive(Component)]
pub struct VisualRoot;

/// Brief squash-and-stretch on hit (seconds left).
#[derive(Component)]
pub struct Pulse(pub f32);

/// A shape that fades when the player stands behind its owner.
#[derive(Component)]
pub struct Occluder {
    pub owner: Entity,
    pub alpha: f32,
}

/// Billboards are sorted into this z band by screen height.
const DEPTH_BASE: f32 = 5.0;
const DEPTH_PER_PX: f32 = 0.002;

pub struct ViewPlugin;

impl Plugin for ViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ViewBasis>()
            .add_systems(Update, (toggle, pulses).in_set(GameSet::Present))
            .add_systems(
                PostUpdate,
                (animate_basis, apply_camera, billboards, occlusion)
                    .chain()
                    .after(crate::fx::CameraFollow)
                    .before(TransformSystems::Propagate),
            );
    }
}

fn toggle(keys: Res<ButtonInput<KeyCode>>, mut basis: ResMut<ViewBasis>) {
    if keys.just_pressed(KeyCode::F1) {
        basis.mode = match basis.mode {
            ViewMode::Iso => ViewMode::TopDown,
            ViewMode::TopDown => ViewMode::Iso,
        };
    }
}

fn animate_basis(time: Res<Time>, mut basis: ResMut<ViewBasis>) {
    let (angle, squash, zoom) = basis.mode.target();
    let k = 1.0 - (-10.0 * time.delta_secs()).exp();
    if (basis.angle - angle).abs() > 1e-4
        || (basis.squash - squash).abs() > 1e-4
        || (basis.zoom - zoom).abs() > 1e-4
    {
        basis.angle += (angle - basis.angle) * k;
        basis.squash += (squash - basis.squash) * k;
        basis.zoom += (zoom - basis.zoom) * k;
    }
}

fn apply_camera(
    basis: Res<ViewBasis>,
    mut cam: Single<(&mut Transform, &mut Projection), With<MainCamera>>,
) {
    let (ref mut tf, ref mut projection) = *cam;
    // The view matrix is the inverse of this: world rotates by -angle, then y squashes.
    tf.rotation = Quat::from_rotation_z(basis.angle);
    tf.scale = Vec3::new(1.0, 1.0 / basis.squash, 1.0);
    if let Projection::Orthographic(ortho) = &mut **projection
        && (ortho.scale - basis.zoom).abs() > 1e-5
    {
        ortho.scale = basis.zoom;
    }
}

fn pulses(mut commands: Commands, time: Res<Time>, mut q: Query<(Entity, &mut Pulse)>) {
    for (e, mut p) in &mut q {
        p.0 -= time.delta_secs();
        if p.0 <= 0.0 {
            commands.entity(e).remove::<Pulse>();
        }
    }
}

/// Counter-rotate/scale every visual root (cancelling its parent's own
/// rotation too) and sort it by screen height: lower on screen = in front.
fn billboards(
    basis: Res<ViewBasis>,
    parents: Query<(&Transform, Option<&Pulse>), Without<VisualRoot>>,
    mut roots: Query<(&ChildOf, &mut Transform), With<VisualRoot>>,
) {
    let (rot, scale) = basis.billboard();
    for (child_of, mut tf) in &mut roots {
        let Ok((ptf, pulse)) = parents.get(child_of.parent()) else {
            continue;
        };
        let pop = pulse.map_or(1.0, |p| 1.0 + 0.18 * (p.0 / 0.12).max(0.0));
        tf.rotation = ptf.rotation.inverse() * rot;
        tf.scale = scale * pop;
        let screen_y = basis.world_to_screen(ptf.translation.truncate()).y;
        let z = (DEPTH_BASE - screen_y * DEPTH_PER_PX).clamp(1.5, 9.5);
        tf.translation.z = z - ptf.translation.z;
    }
}

/// Fade tree canopies that hide the player.
fn occlusion(
    time: Res<Time>,
    basis: Res<ViewBasis>,
    player: Single<&Transform, With<Player>>,
    owners: Query<&Transform, Without<Player>>,
    q: Query<(&Occluder, &MeshMaterial2d<ColorMaterial>)>,
    mut mats: ResMut<Assets<ColorMaterial>>,
) {
    let p = basis.world_to_screen(player.translation.truncate());
    let k = 1.0 - (-12.0 * time.delta_secs()).exp();
    for (occ, mat) in &q {
        let Ok(otf) = owners.get(occ.owner) else {
            continue;
        };
        let o = basis.world_to_screen(otf.translation.truncate());
        // Owner's foot is lower on screen (in front) and the player is within its canopy.
        let behind = p.y > o.y && p.y - o.y < m(3.6) && (p.x - o.x).abs() < m(1.9);
        let target = if behind { occ.alpha * 0.3 } else { occ.alpha };
        if let Some(mut mat) = mats.get_mut(&mat.0) {
            let a = mat.color.alpha();
            if (a - target).abs() > 0.005 {
                mat.color.set_alpha(a + (target - a) * k);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_maps_axes_to_diamond() {
        let b = ViewBasis::default();
        // World +X goes to screen right-and-down, world +Y to right-and-up.
        let x = b.world_to_screen(Vec2::X);
        let y = b.world_to_screen(Vec2::Y);
        assert!(x.x > 0.0 && x.y < 0.0, "{x}");
        assert!(y.x > 0.0 && y.y > 0.0, "{y}");
        // Vertical squash halves screen height.
        assert!((x.y.abs() - x.x * 0.5).abs() < 1e-5);
    }

    #[test]
    fn screen_and_world_round_trip() {
        let b = ViewBasis::default();
        for s in [Vec2::X, Vec2::Y, Vec2::new(-3.0, 2.0)] {
            assert!((b.world_to_screen(b.screen_to_world(s)) - s).length() < 1e-4);
        }
        // "Up" on screen is exactly one screen unit tall.
        assert!((b.world_to_screen(b.up()) - Vec2::Y).length() < 1e-5);
    }

    #[test]
    fn top_down_is_identity() {
        let b = ViewBasis {
            mode: ViewMode::TopDown,
            angle: 0.0,
            squash: 1.0,
            zoom: 0.62,
        };
        assert_eq!(
            b.world_to_screen(Vec2::new(3.0, -2.0)),
            Vec2::new(3.0, -2.0)
        );
        assert_eq!(b.up(), Vec2::Y);
    }
}
