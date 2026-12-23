//! Streams procedural chunks around the player and every deployed machine.
//!
//! Plans come from the pure `core::worldgen::chunk_plan(seed, coord)`.
//! Spawning is budgeted per fixed tick (no hitch when crossing many chunks).
//! A chunk with an Automated Extractor is part of the active window, so it
//! never unloads. Enemies wander, so they're culled by where they *are*.

use std::collections::{BTreeSet, HashMap};

use aether_foundry::core::worldgen::{
    Biome, ChunkCoord, STREAM_RADIUS, active_chunks, biome_of, chunk_plan,
};
use bevy::prelude::*;

use super::enemy::{Enemy, spawn_enemy};
use super::player::Player;
use super::{spawn_boulder, spawn_node};
use crate::PX_PER_M;
use crate::combat::AutomatedExtractor;

/// Deterministic world seed.
#[derive(Resource, Debug, Clone, Copy)]
pub struct WorldSeed(pub u64);

impl Default for WorldSeed {
    fn default() -> Self {
        Self(0xAE7E_F0D2)
    }
}

/// Entities owned by each loaded chunk (static content only; enemies roam).
#[derive(Resource, Default, Debug)]
pub struct LoadedChunks {
    pub map: HashMap<ChunkCoord, Vec<Entity>>,
    pub desired: BTreeSet<ChunkCoord>,
}

/// Tags anything spawned by a chunk.
#[derive(Component, Debug, Clone, Copy)]
pub struct ChunkMember(pub ChunkCoord);

/// One per loaded chunk; the fx module decorates it with ground detail.
#[derive(Component, Debug, Clone, Copy)]
pub struct ChunkGround(pub ChunkCoord);

/// Chunks spawned per fixed tick.
const SPAWN_BUDGET: usize = 2;

pub struct ChunkPlugin;

impl Plugin for ChunkPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WorldSeed>()
            .init_resource::<LoadedChunks>()
            .add_systems(FixedUpdate, (stream_chunks, cull_roamers).chain());
    }
}

fn to_m(v: Vec2) -> (f32, f32) {
    (v.x / PX_PER_M, v.y / PX_PER_M)
}

fn from_m(p: (f32, f32)) -> Vec2 {
    Vec2::new(p.0, p.1)
}

fn stream_chunks(
    mut commands: Commands,
    seed: Res<WorldSeed>,
    mut loaded: ResMut<LoadedChunks>,
    player: Single<&Transform, With<Player>>,
    machines: Query<&Transform, With<AutomatedExtractor>>,
) {
    let anchors: Vec<(f32, f32)> = machines
        .iter()
        .map(|t| to_m(t.translation.truncate()))
        .collect();
    let desired = active_chunks(to_m(player.translation.truncate()), &anchors, STREAM_RADIUS);

    // Unload what fell out of the window.
    let stale: Vec<ChunkCoord> = loaded
        .map
        .keys()
        .copied()
        .filter(|c| !desired.contains(c))
        .collect();
    for c in stale {
        for e in loaded.map.remove(&c).unwrap_or_default() {
            commands.entity(e).try_despawn();
        }
    }

    // Load the nearest missing chunks first, a few per tick.
    let here = ChunkCoord::of(to_m(player.translation.truncate()));
    let mut missing: Vec<ChunkCoord> = desired
        .iter()
        .copied()
        .filter(|c| !loaded.map.contains_key(c))
        .collect();
    missing.sort_by_key(|c| c.chebyshev(here));
    for c in missing.into_iter().take(SPAWN_BUDGET) {
        let mut owned = vec![];
        let (x0, y0) = c.min_m();
        owned.push(
            commands
                .spawn((
                    ChunkGround(c),
                    ChunkMember(c),
                    Transform::from_xyz(x0 * PX_PER_M, y0 * PX_PER_M, -9.6),
                    Visibility::default(),
                ))
                .id(),
        );
        if biome_of(c) != Biome::Origin {
            let plan = chunk_plan(seed.0, c);
            for (kind, p) in plan.nodes {
                let e = spawn_node(&mut commands, kind, from_m(p));
                commands.entity(e).insert(ChunkMember(c));
                owned.push(e);
            }
            for (p, r) in plan.boulders {
                let e = spawn_boulder(&mut commands, from_m(p), r);
                commands.entity(e).insert(ChunkMember(c));
                owned.push(e);
            }
            for (kind, p) in plan.enemies {
                let e = spawn_enemy(&mut commands, kind, from_m(p) * PX_PER_M, None);
                commands.entity(e).insert(ChunkMember(c));
            }
        }
        loaded.map.insert(c, owned);
    }
    loaded.desired = desired;
}

/// Chunk-spawned enemies despawn once they stand outside the active window.
fn cull_roamers(
    mut commands: Commands,
    loaded: Res<LoadedChunks>,
    q: Query<(Entity, &Transform), (With<Enemy>, With<ChunkMember>)>,
) {
    for (e, tf) in &q {
        if !loaded
            .desired
            .contains(&ChunkCoord::of(to_m(tf.translation.truncate())))
        {
            commands.entity(e).try_despawn();
        }
    }
}
