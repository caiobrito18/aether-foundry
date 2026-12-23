//! The 15-minute loop, beat by beat, against the real rules.
//!
//! Each test plays one milestone with core types only (no engine), so if a
//! balance change ever breaks the loop, `cargo test --lib` says which beat.

use super::economy::{
    Craftable, NodeKind, RECIPES, Resource::*, Stockpile, automation, destruction_yield, golem,
    recipe,
};
use super::force::{HitOutcome, MaterialResistance};
use super::frame::{AfterFire, FireDecision, FrameKind, FrameState, blast};
use super::grid::{ChassisGrid, CompiledTool, ModuleKind, MuzzleKind, evaluate_grid};
use super::rigs;

/// Fire `tool` at `target` until destroyed; returns (hits, worst outcome seen).
fn break_node(tool: &CompiledTool, mult: f32, target: &mut MaterialResistance) -> (u32, bool) {
    let mut hits = 0;
    let mut overkilled = false;
    let shot = tool.peak_shot().expect("rig has output").force * mult;
    while !target.is_destroyed() {
        let r = target.apply_hit(&shot);
        assert_ne!(
            r.outcome,
            HitOutcome::Deflected,
            "rig should not deflect here"
        );
        overkilled |= r.outcome == HitOutcome::OverkillSlag;
        hits += 1;
        assert!(hits < 100, "never breaks");
    }
    (hits, overkilled)
}

fn craft(pack: &mut Stockpile, item: Craftable) {
    let r = recipe(item).unwrap_or_else(|| panic!("no recipe for {item:?}"));
    assert!(
        pack.pay(r.cost),
        "cannot afford {:?} with {:?}",
        item,
        pack.0
    );
}

#[test]
fn step1_bare_handed_bootstrap() {
    let mut pack = Stockpile::default();
    let mut branches = 0;
    while pack.count(Wood) < 10 {
        let mut branch = NodeKind::LooseBranch.material();
        let mut punches = 0;
        while !branch.is_destroyed() {
            let r = branch.apply_hit(&super::economy::BARE_HANDS);
            assert_eq!(r.outcome, HitOutcome::PureYield, "2 force vs 1 hardness");
            punches += 1;
        }
        assert_eq!(punches, 2);
        let (res, n) = destruction_yield(NodeKind::LooseBranch.yield_spec(), false);
        pack.add(res, n);
        branches += 1;
    }
    assert_eq!(branches, 5);
    for item in [
        Craftable::Frame(FrameKind::Regulated),
        Craftable::Module(ModuleKind::PowerCore),
        Craftable::Module(ModuleKind::ThermalValve),
        Craftable::Module(ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder)),
    ] {
        craft(&mut pack, item);
    }
    assert_eq!(pack.count(Wood), 0);
}

#[test]
fn step2_yield_vs_overkill() {
    let welder = evaluate_grid(&rigs::welder());
    assert_eq!(welder.shots[0].force.thermal, 50.0);
    let mut frame = FrameState::new(FrameKind::Regulated);
    assert_eq!(
        frame.pull_trigger(&welder),
        FireDecision::Fire {
            force_mult: 1.0,
            after: AfterFire::Clean
        }
    );

    let mut tree = NodeKind::TimberTree.material();
    let (hits, overkilled) = break_node(&welder, 1.0, &mut tree);
    assert_eq!((hits, overkilled), (2, false));
    assert_eq!(
        destruction_yield(NodeKind::TimberTree.yield_spec(), overkilled),
        (Wood, 10)
    );

    let oc = evaluate_grid(&rigs::overkill());
    assert_eq!(oc.shots[0].force.total(), 135.0);
    let mut tree = NodeKind::TimberTree.material();
    let (_, overkilled) = break_node(&oc, 1.0, &mut tree);
    assert!(overkilled);
    assert_eq!(
        destruction_yield(NodeKind::TimberTree.yield_spec(), overkilled),
        (Charcoal, 1)
    );
    // The overclocked shot still fires from a regulated frame, then locks it out.
    let mut frame = FrameState::new(FrameKind::Regulated);
    assert_eq!(
        frame.pull_trigger(&oc),
        FireDecision::Fire {
            force_mult: 1.0,
            after: AfterFire::Lockout
        }
    );
}

#[test]
fn step3_field_rewiring_beats_iron_and_golem_armor() {
    // Weak shots deflect: a bare Core -> Welder is 50 force.
    let weak = evaluate_grid(
        &ChassisGrid::new(FrameKind::Regulated)
            .with(0, 0, ModuleKind::PowerCore, super::grid::CardinalDir::East)
            .with(
                1,
                0,
                ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder),
                super::grid::CardinalDir::East,
            ),
    );
    let weak_shot = weak.shots[0].force;
    assert_eq!(
        NodeKind::IronVein.material().classify(&weak_shot),
        HitOutcome::Deflected
    );
    assert_eq!(golem::MATERIAL.classify(&weak_shot), HitOutcome::Deflected);
    let mut iron = NodeKind::IronVein.material();
    assert_eq!(iron.apply_hit(&weak_shot).damage, 0.0);

    // Rewired: Core -> Kinetic Amp -> Thermal Valve -> Welder.
    let breaker = evaluate_grid(&rigs::breaker());
    assert_eq!(breaker.shots[0].force.total(), 125.0);
    assert_eq!(breaker.net_chassis_damage, 0.0, "no lockout while mining");
    assert_eq!(
        golem::MATERIAL.classify(&breaker.shots[0].force),
        HitOutcome::PureYield
    );

    let mut pack = Stockpile::default();
    while pack.count(Iron) < 15 {
        let mut vein = NodeKind::IronVein.material();
        let (hits, overkilled) = break_node(&breaker, 1.0, &mut vein);
        assert_eq!((hits, overkilled), (2, false));
        let (res, n) = destruction_yield(NodeKind::IronVein.yield_spec(), overkilled);
        pack.add(res, n);
    }
    craft(&mut pack, Craftable::Frame(FrameKind::Volatile));
}

#[test]
fn step4_deliberate_detonation_one_shots_a_golem_and_is_survivable() {
    let grid = rigs::convergence_bomb();
    let bomb = evaluate_grid(&grid);
    assert_eq!(bomb.convergences.len(), 1);
    assert_eq!(bomb.shots.len(), 1);
    assert!(
        bomb.net_chassis_damage > 60.0,
        "spec: net_chassis_damage > 60"
    );

    let mut frame = FrameState::new(FrameKind::Volatile);
    let FireDecision::Fire {
        force_mult,
        after: AfterFire::Detonate { blast: b },
    } = frame.pull_trigger(&bomb)
    else {
        panic!("volatile frame should detonate");
    };
    let mut g = golem::MATERIAL;
    let report = g.apply_hit(&(bomb.shots[0].force * force_mult));
    assert!(
        report.destroyed,
        "one-shot: {} force vs 400 HP",
        bomb.shots[0].force.total()
    );

    // The wielder survives the backblast from full health.
    assert!(blast::wielder_damage(b) < super::economy::PLAYER_MAX_HP);
    // Every installed module is recoverable as a pickup.
    assert_eq!(grid.modules().count(), 9);
}

#[test]
fn step5_extractor_harvests_pure_iron_and_draws_a_raid() {
    let circuit = evaluate_grid(&rigs::extractor_circuit());
    let force = circuit.shots[0].force.total();
    assert!((65.0..=200.0).contains(&force), "{force}");
    assert_eq!(circuit.net_chassis_damage, 0.0);

    // Same frame rules as a handheld: the extractor's regulated frame never locks.
    let mut frame = FrameState::new(FrameKind::Regulated);
    let mut vein = NodeKind::IronVein.material();
    let mut resonance = 0.0;
    let mut t = 0.0;
    let mut iron = 0;
    let mut raid_at = None;
    while raid_at.is_none() && t < 600.0 {
        t += automation::EXTRACTOR_INTERVAL;
        resonance = (resonance
            - automation::RESONANCE_DECAY_PER_SEC * automation::EXTRACTOR_INTERVAL)
            .max(0.0);
        let FireDecision::Fire { force_mult, after } = frame.pull_trigger(&circuit) else {
            panic!()
        };
        assert_eq!(after, AfterFire::Clean);
        let r = vein.apply_hit(&(circuit.shots[0].force * force_mult));
        assert_eq!(r.outcome, HitOutcome::PureYield);
        if r.destroyed {
            iron += destruction_yield(NodeKind::IronVein.yield_spec(), false).1;
            vein.restore();
        }
        resonance += automation::resonance_for_pull(circuit.shot_pressure());
        if resonance >= automation::RAID_THRESHOLD {
            raid_at = Some(t);
        }
    }
    let raid_at = raid_at.expect("resonance must eventually draw a raid");
    assert!(raid_at <= 60.0, "raid arrives within a minute: {raid_at}s");
    assert!(iron >= 5, "harvested pure iron before the raid: {iron}");
}

#[test]
fn whole_loop_economy_is_reachable() {
    // Everything the loop needs can be bought with wood + iron, both renewable.
    let needed = [
        Craftable::Frame(FrameKind::Regulated),
        Craftable::Frame(FrameKind::Volatile),
        Craftable::AutomatedExtractor,
    ];
    for item in needed {
        let r = recipe(item).unwrap();
        assert!(
            r.cost.iter().all(|(res, _)| matches!(res, Wood | Iron)),
            "{item:?}"
        );
    }
    // Every resource any recipe asks for drops from some node (nothing is unobtainable).
    let obtainable = [
        NodeKind::LooseBranch,
        NodeKind::TimberTree,
        NodeKind::IronVein,
        NodeKind::AetherCrystal,
    ]
    .iter()
    .flat_map(|k| [k.yield_spec().pure, k.yield_spec().slag])
    .collect::<Vec<_>>();
    assert!(
        RECIPES
            .iter()
            .all(|r| r.cost.iter().all(|(res, _)| obtainable.contains(res)))
    );
}
