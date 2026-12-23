//! Player-facing descriptions of every craftable and module: which fabricator
//! section it belongs to, what it does, and how it changes the gun.
//!
//! Numbers are read from the core constants, so tooltips stay true when the
//! balance changes. (Read-only use of `core`; nothing here affects rules.)

use aether_foundry::core::economy::{Craftable, automation};
use aether_foundry::core::frame::{FrameKind, LOCKOUT_SECS, VOLATILE_BOOST, VOLATILE_BOOST_BELOW};
use aether_foundry::core::grid::*;
use bevy::prelude::Color;

use crate::combat::{ARC_WELDER_RANGE_M, LAUNCHER_LIFE, LAUNCHER_SPEED_M};
use crate::fx::paint::pal;

/// Fabricator sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Frames: the gun body and its grid.
    Chassis,
    /// Grid modules that create, route, shape or deliver the energy packet.
    Modifiers,
    /// Muzzles: where the packet leaves the gun.
    Outputs,
    /// Machines and everything else.
    Other,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Chassis => "CHASSIS",
            Section::Modifiers => "MODIFIERS",
            Section::Outputs => "OUTPUTS",
            Section::Other => "OTHER",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Section::Chassis => "the gun body + grid",
            Section::Modifiers => "shape the packet",
            Section::Outputs => "how it fires",
            Section::Other => "machines",
        }
    }

    pub fn color(self) -> Color {
        match self {
            Section::Chassis => pal::BRASS,
            Section::Modifiers => pal::AETHER,
            Section::Outputs => pal::THERMAL,
            Section::Other => Color::srgb(0.55, 0.85, 0.5),
        }
    }
}

/// Everything a tooltip shows about one item.
pub struct ItemInfo {
    pub name: &'static str,
    /// Tile label (short).
    pub short: &'static str,
    pub section: Section,
    /// Role within the section, e.g. "SOURCE", "FORCE", "DELIVERY".
    pub role: &'static str,
    /// What it does, in plain words.
    pub body: String,
    /// Exact effect on the packet / gun, one per line.
    pub stats: Vec<String>,
    /// How to use it well.
    pub tip: &'static str,
}

pub fn section_of(item: Craftable) -> Section {
    match item {
        Craftable::Frame(_) => Section::Chassis,
        Craftable::Module(ModuleKind::MuzzleEmitter(_)) => Section::Outputs,
        Craftable::Module(_) => Section::Modifiers,
        Craftable::AutomatedExtractor => Section::Other,
    }
}

fn pressure(mult: f32, add: f32) -> String {
    match (mult == 1.0, add == 0.0) {
        (true, false) => format!("Pressure +{add:.0}"),
        (false, true) => format!("Pressure x{mult}"),
        _ => format!("Pressure x{mult} then +{add:.0}"),
    }
}

pub fn craftable(item: Craftable) -> ItemInfo {
    match item {
        Craftable::Frame(kind) => frame(kind),
        Craftable::Module(kind) => module(kind),
        Craftable::AutomatedExtractor => ItemInfo {
            name: "Automated Extractor",
            short: "Extractor",
            section: Section::Other,
            role: "MACHINE",
            body: format!(
                "A mining machine you deploy on an Iron Vein. It has its own frame and grid, and pulls its own \
                 trigger every {:.0} s, storing what it breaks in a hopper.",
                automation::EXTRACTOR_INTERVAL
            ),
            stats: vec![
                "Comes with an empty Regulated frame".into(),
                "Collect the hopper with [F]".into(),
                format!("Running machines build Aether Resonance: raids at {:.0}", automation::RAID_THRESHOLD),
            ],
            tip: "Wire it with your own modules (Tab at the machine). Iron wants 65-200 force: too little does nothing, too much vaporizes into slag.",
        },
    }
}

fn frame(kind: FrameKind) -> ItemInfo {
    let s = kind.spec();
    let common = vec![
        format!("Grid {}x{}  |  {:.0} HP", s.width, s.height, s.max_hp),
        format!("Dissipates {:.0} pressure per shot", s.dissipation),
    ];
    match kind {
        FrameKind::Regulated => ItemInfo {
            name: s.name,
            short: "Regulated 3x3",
            section: Section::Chassis,
            role: "SAFE FRAME",
            body: "The body of a gun: modules go in its grid. A Regulated frame never hurts itself; when a shot's \
                   pressure exceeds what it can dissipate, it locks out instead."
                .into(),
            stats: [common, vec![format!("Overload: {LOCKOUT_SECS} s lockout, no damage")]].concat(),
            tip: "Keep NET CHASSIS DMG at 0 and it fires forever. Start here.",
        },
        FrameKind::Volatile => ItemInfo {
            name: s.name,
            short: "Volatile 4x4",
            section: Section::Chassis,
            role: "RISKY FRAME",
            body: "A bigger grid with almost no cooling. Excess pressure damages the frame every shot, and it hits \
                   harder as it breaks down."
                .into(),
            stats: [
                common,
                vec![
                    "Overload: takes the excess as damage".into(),
                    format!(
                        "Below {:.0}% HP: force x{VOLATILE_BOOST}",
                        VOLATILE_BOOST_BELOW * 100.0
                    ),
                    "At 0 HP: detonates, scattering its modules".into(),
                ],
            ]
            .concat(),
            tip: "Room for big builds. A deliberate detonation can one-shot a Golem - stand back.",
        },
    }
}

pub fn module(kind: ModuleKind) -> ItemInfo {
    let f = CORE_FORCE;
    let routed = "Then exits toward its arrow";
    match kind {
        ModuleKind::PowerCore => ItemInfo {
            name: kind.name(),
            short: kind.name(),
            section: Section::Modifiers,
            role: "SOURCE",
            body: "Every shot starts here: emits one energy packet in the direction of its arrow. No core, no shot."
                .into(),
            stats: vec![
                format!(
                    "Packet: THM {:.0}  KIN {:.0}  SEV {:.0}  CON {:.0}",
                    f.thermal, f.kinetic, f.severing, f.concussive
                ),
                format!("Starting pressure {CORE_PRESSURE:.0}"),
                "Packets that hit an empty cell or wall bleed (damage)".into(),
            ],
            tip: "Packets entering the same cell in the same direction merge into one stronger packet.",
        },
        ModuleKind::Conduit => ItemInfo {
            name: kind.name(),
            short: kind.name(),
            section: Section::Modifiers,
            role: "ROUTING",
            body: "A pipe: turns the packet to face its arrow so you can route around the grid.".into(),
            stats: vec![pressure(1.0, CONDUIT_PRESSURE), "Force unchanged".into()],
            tip: "Cheap. Use it to steer packets into modifiers and muzzles.",
        },
        ModuleKind::TSplitter => ItemInfo {
            name: kind.name(),
            short: kind.name(),
            section: Section::Modifiers,
            role: "ROUTING",
            body: "Splits the packet into two branches, to its left and right of travel.".into(),
            stats: vec![
                format!("Each branch: {:.0}% force", SPLIT_FORCE * 100.0),
                pressure(SPLIT_PRESSURE_MULT, SPLIT_PRESSURE_ADD),
            ],
            tip: "Feed each branch to a muzzle for twin shots, or merge them back later for more total force.",
        },
        ModuleKind::ThermalValve => ItemInfo {
            name: kind.name(),
            short: kind.name(),
            section: Section::Modifiers,
            role: "FORCE",
            body: "Superheats the packet: adds Thermal force.".into(),
            stats: vec![format!("THM +{THERMAL_VALVE_ADD:.0}"), pressure(1.3, 5.0), routed.into()],
            tip: "Core + Thermal Valve + Arc Welder is the classic first gun.",
        },
        ModuleKind::KineticAmp => ItemInfo {
            name: kind.name(),
            short: kind.name(),
            section: Section::Modifiers,
            role: "FORCE",
            body: "Accelerates the packet: adds Kinetic force.".into(),
            stats: vec![format!("KIN +{KINETIC_AMP_ADD:.0}"), pressure(1.35, 6.0), routed.into()],
            tip: "Stack it with a Thermal Valve on the same path to raise total force past tougher thresholds.",
        },
        ModuleKind::ChemOverclocker => ItemInfo {
            name: kind.name(),
            short: "Overclocker",
            section: Section::Modifiers,
            role: "MULTIPLIER",
            body: "Doubles everything the packet carries - and its pressure even more.".into(),
            stats: vec![
                format!("All force x{OVERCLOCK_FORCE}"),
                pressure(OVERCLOCK_PRESSURE, 0.0),
                routed.into(),
            ],
            tip: "Place it after your force modifiers. Follow it with a Regulator Valve or expect lockouts.",
        },
        ModuleKind::RegulatorValve => ItemInfo {
            name: kind.name(),
            short: "Regulator",
            section: Section::Modifiers,
            role: "LIMITER",
            body: "Tames the packet: caps every force channel and vents pressure.".into(),
            stats: vec![
                format!("Each channel capped at {REGULATOR_CLAMP:.0}"),
                format!("Pressure -{REGULATOR_RELIEF:.0} (min {REGULATOR_MIN_PRESSURE:.0})"),
                routed.into(),
            ],
            tip: "Stops overkill: keeps shots under a node's vaporize ceiling so you get resources, not slag.",
        },
        ModuleKind::BlastCharge => ItemInfo {
            name: kind.name(),
            short: kind.name(),
            section: Section::Modifiers,
            role: "DELIVERY",
            body: "Shots explode on impact, damaging everything nearby.".into(),
            stats: vec![
                format!("Blast radius +{BLAST_RADIUS_ADD_M} m"),
                format!("Edge damage {:.0}%", BLAST_FALLOFF * 100.0),
                pressure(1.0, BLAST_PRESSURE),
            ],
            tip: "Fells clustered trees and breaks mite packs. Stacks with more charges.",
        },
        ModuleKind::ChainCoil => ItemInfo {
            name: kind.name(),
            short: kind.name(),
            section: Section::Modifiers,
            role: "DELIVERY",
            body: "Each hit arcs on to the nearest other target.".into(),
            stats: vec![
                format!("+1 chain jump (range {CHAIN_RANGE_M:.0} m)"),
                pressure(1.0, CHAIN_PRESSURE),
            ],
            tip: "Built for swarms. Needs Aether Crystal from the Slate Badlands.",
        },
        ModuleKind::RicochetPlate => ItemInfo {
            name: kind.name(),
            short: "Ricochet",
            section: Section::Modifiers,
            role: "DELIVERY",
            body: "Shots bounce off terrain and deflecting armour instead of stopping.".into(),
            stats: vec![format!("+{RICOCHET_ADD} bounces"), pressure(1.0, RICOCHET_PRESSURE)],
            tip: "Bank shots around boulders and off armour that would otherwise deflect them.",
        },
        ModuleKind::FragmentHead => ItemInfo {
            name: kind.name(),
            short: "Fragment",
            section: Section::Modifiers,
            role: "DELIVERY",
            body: "Shots burst into smaller fragments on impact.".into(),
            stats: vec![
                format!("+{FRAGMENT_ADD} fragments, {:.0} deg spread", FRAGMENT_SPREAD_RAD.to_degrees()),
                pressure(1.0, FRAGMENT_PRESSURE),
            ],
            tip: "Fragments spray past the target into whatever is nearby. Needs Aether Crystal.",
        },
        ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder) => ItemInfo {
            name: kind.name(),
            short: kind.name(),
            section: Section::Outputs,
            role: "MUZZLE",
            body: "Fires the packet that reaches it as an instant short-range beam (hitscan).".into(),
            stats: vec![
                format!("Range {ARC_WELDER_RANGE_M} m, hits instantly"),
                "Fires whatever force and delivery arrive".into(),
                "Each muzzle reached = one shot per trigger".into(),
            ],
            tip: "A gun needs at least one muzzle. Great for harvesting up close.",
        },
        ModuleKind::MuzzleEmitter(MuzzleKind::KineticLauncher) => ItemInfo {
            name: kind.name(),
            short: "Launcher",
            section: Section::Outputs,
            role: "MUZZLE",
            body: "Fires the packet as a physical projectile that flies across the field.".into(),
            stats: vec![
                format!("Range ~{:.0} m ({LAUNCHER_SPEED_M:.0} m/s)", LAUNCHER_SPEED_M * LAUNCHER_LIFE),
                "Fires whatever force and delivery arrive".into(),
                "Each muzzle reached = one shot per trigger".into(),
            ],
            tip: "Your long-range option: pairs with Blast, Ricochet and Fragment.",
        },
    }
}
