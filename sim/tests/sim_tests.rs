use oxidation_sim::*;

fn test_content() -> Content {
    Content::from_ron(
        include_str!("../../data/towers.ron"),
        include_str!("../../data/enemies.ron"),
        include_str!("../../data/waves.ron"),
    )
    .expect("content")
}

fn sim(seed: u64) -> Sim {
    Sim::new(test_content(), seed)
}

fn corrosion_at(sim: &Sim, tile: IVec2) -> f32 {
    sim.grid().corrosion[sim.grid().idx(tile)]
}

fn corrosion_sum(sim: &Sim) -> f32 {
    sim.grid().corrosion.iter().sum()
}

fn core_ring(sim: &Sim) -> [IVec2; 4] {
    let c = sim.grid().core_tile;
    [
        IVec2::new(c.x + 1, c.y),
        IVec2::new(c.x - 1, c.y),
        IVec2::new(c.x, c.y + 1),
        IVec2::new(c.x, c.y - 1),
    ]
}

#[test]
fn same_seed_same_ops_is_deterministic() {
    let mut a = sim(1234);
    let mut b = sim(1234);
    a.start_wave();
    b.start_wave();
    for _ in 0..300 {
        a.tick();
        b.tick();
    }
    assert_eq!(a.enemies().pos, b.enemies().pos);
    assert_eq!(a.enemies().hp, b.enemies().hp);
    assert_eq!(corrosion_sum(&a), corrosion_sum(&b));
}

#[test]
fn flow_field_reaches_every_spawn_tile() {
    let s = sim(7);
    assert_eq!(s.grid().flow[s.grid().idx(s.grid().core_tile)], IVec2::ZERO);
    assert!(!s.grid().spawn_tiles.is_empty());
    for &tile in &s.grid().spawn_tiles {
        assert_ne!(
            s.grid().flow(tile),
            IVec2::ZERO,
            "spawn tile {tile:?} cannot reach the core"
        );
    }
}

#[test]
fn can_place_rejects_a_full_core_block() {
    let mut s = None;
    for seed in 1..100 {
        let candidate = sim(seed);
        if core_ring(&candidate)
            .iter()
            .all(|t| candidate.grid().terrain[candidate.grid().idx(*t)] == Terrain::Floor)
        {
            s = Some(candidate);
            break;
        }
    }
    let mut s = s.expect("seed with an open core ring");

    let ring = core_ring(&s);
    for &tile in &ring[..3] {
        assert_eq!(s.can_place(StructureKind::Wall, tile), Ok(()));
        assert_eq!(s.place(StructureKind::Wall, tile), Ok(()));
    }
    assert_eq!(
        s.can_place(StructureKind::Wall, ring[3]),
        Err(PlaceError::WouldBlockPath)
    );
    assert_eq!(
        s.place(StructureKind::Wall, ring[3]),
        Err(PlaceError::WouldBlockPath)
    );
}

#[test]
fn corrosion_spread_increases_a_neighbor_of_a_rusted_tile() {
    let mut s = sim(11);
    let mut found = None;
    'outer: for y in 0..s.grid().height {
        for x in 0..s.grid().width {
            let tile = IVec2::new(x, y);
            if corrosion_at(&s, tile) < 0.4 {
                continue;
            }
            for n in s.grid().neighbors4(tile) {
                if corrosion_at(&s, n) < 0.2 {
                    found = Some(n);
                    break 'outer;
                }
            }
        }
    }
    let neighbor = found.expect("rusted tile next to a clean tile");
    let before = corrosion_at(&s, neighbor);
    s.tick();
    assert!(
        corrosion_at(&s, neighbor) > before,
        "corrosion did not diffuse into the neighbor"
    );
}

#[test]
fn scrubber_reduces_corrosion() {
    let mut s = sim(13);
    let mut tile = None;
    'outer: for y in 0..s.grid().height {
        for x in 0..s.grid().width {
            let t = IVec2::new(x, y);
            if corrosion_at(&s, t) > 0.4 && s.can_place(StructureKind::Scrubber, t).is_ok() {
                tile = Some(t);
                break 'outer;
            }
        }
    }
    let tile = tile.expect("placeable scrubber tile in a rust patch");
    let before = corrosion_at(&s, tile);
    assert_eq!(s.place(StructureKind::Scrubber, tile), Ok(()));
    for _ in 0..90 {
        s.tick();
    }
    assert!(
        corrosion_at(&s, tile) < before,
        "scrubber did not clean its tile"
    );
}

#[test]
fn wave_start_then_clear_returns_to_build_with_bonus() {
    let mut s = sim(17);
    let before = s.scrap();
    s.start_wave();
    assert_eq!(s.phase(), Phase::Combat);
    assert_eq!(s.wave(), 1);

    let mut ticks = 0;
    while s.phase() != Phase::Build && ticks < 2500 {
        s.tick();
        ticks += 1;
    }
    assert_eq!(s.phase(), Phase::Build, "wave never cleared");
    assert_eq!(s.enemies_remaining(), 0);
    assert!(
        s.scrap() >= before + 30,
        "clear bonus missing: {} -> {}",
        before,
        s.scrap()
    );
}

#[test]
fn turret_kills_an_enemy() {
    let mut s = sim(19);
    let c = s.grid().core_tile;
    let candidates = [
        IVec2::new(c.x + 1, c.y),
        IVec2::new(c.x - 1, c.y),
        IVec2::new(c.x, c.y + 1),
        IVec2::new(c.x, c.y - 1),
        IVec2::new(c.x + 2, c.y),
        IVec2::new(c.x - 2, c.y),
        IVec2::new(c.x, c.y + 2),
        IVec2::new(c.x, c.y - 2),
    ];
    let tile = candidates
        .iter()
        .copied()
        .find(|&t| s.can_place(StructureKind::Turret, t).is_ok())
        .expect("placeable turret near core");
    assert_eq!(s.place(StructureKind::Turret, tile), Ok(()));
    s.start_wave();

    let mut killed = false;
    for _ in 0..1500 {
        s.tick();
        killed |= s
            .take_events()
            .iter()
            .any(|e| matches!(e, SimEvent::EnemyDied { .. }));
        if killed {
            break;
        }
    }
    assert!(killed, "turret never killed an enemy");
}

#[test]
fn core_hit_enters_lost_and_tick_becomes_noop() {
    let mut content = test_content();
    content.core_hp = 5.0;
    let mut s = Sim::new(content, 23);
    s.start_wave();
    for _ in 0..2000 {
        s.tick();
        if s.phase() == Phase::Lost {
            break;
        }
    }
    assert_eq!(s.phase(), Phase::Lost, "core never fell");
    let tick = s.tick_count();
    let enemies = s.enemies().pos.clone();
    s.tick();
    assert_eq!(s.tick_count(), tick);
    assert_eq!(s.enemies().pos, enemies);
}

#[test]
fn extractor_repair_and_demolish_lifecycle() {
    let mut s = sim(29);
    let c = s.grid().core_tile;
    let candidates = [
        IVec2::new(c.x + 1, c.y),
        IVec2::new(c.x - 1, c.y),
        IVec2::new(c.x, c.y + 1),
        IVec2::new(c.x, c.y - 1),
        IVec2::new(c.x + 2, c.y),
        IVec2::new(c.x - 2, c.y),
        IVec2::new(c.x, c.y + 2),
        IVec2::new(c.x, c.y - 2),
    ];
    let extractor_tile = candidates
        .iter()
        .copied()
        .find(|&t| s.can_place(StructureKind::Extractor, t).is_ok())
        .expect("placeable extractor");
    assert_eq!(s.place(StructureKind::Extractor, extractor_tile), Ok(()));
    let after_cost = s.scrap();
    for _ in 0..30 {
        s.tick();
    }
    assert!(s.scrap() > after_cost, "extractor produced no scrap");

    let mut rust_tile = None;
    'outer: for y in 0..s.grid().height {
        for x in 0..s.grid().width {
            let t = IVec2::new(x, y);
            if corrosion_at(&s, t) > 0.4 && s.can_place(StructureKind::Scrubber, t).is_ok() {
                rust_tile = Some(t);
                break 'outer;
            }
        }
    }
    let rust_tile = rust_tile.expect("placeable rusted tile");
    assert_eq!(s.place(StructureKind::Scrubber, rust_tile), Ok(()));
    for _ in 0..20 {
        s.tick();
    }
    assert!(
        s.grid().structure(rust_tile).unwrap().hp < s.grid().structure(rust_tile).unwrap().max_hp,
        "rusted structure never took damage"
    );
    assert!(s.repair(rust_tile));
    assert_eq!(
        s.grid().structure(rust_tile).unwrap().hp,
        s.grid().structure(rust_tile).unwrap().max_hp
    );
    assert!(s.demolish(rust_tile).unwrap() > 0);
    assert_eq!(s.demolish(s.grid().core_tile), None);
}

#[test]
fn past_the_last_wave_repeats_it_scaled() {
    let mut content = test_content();
    let first = content.waves[0].clone();
    content.waves = vec![first];
    content.wave_count_growth = 2.0;
    content.wave_hp_growth = 2.0;
    let mut s = Sim::new(content, 31);

    s.start_wave();
    assert_eq!(s.enemies_remaining(), 8);
    let mut ticks = 0;
    while s.phase() != Phase::Build && ticks < 2000 {
        s.tick();
        ticks += 1;
    }
    assert_eq!(s.phase(), Phase::Build, "first wave never cleared");

    s.start_wave();
    assert_eq!(s.wave(), 2);
    assert_eq!(s.enemies_remaining(), 16, "count growth was not applied");
    s.tick();
    assert!(
        s.enemies().hp.iter().any(|&hp| hp > 12.0),
        "hp growth was not applied"
    );
}

#[test]
fn save_restore_roundtrip_continues_identically() {
    let mut a = sim(77);
    a.start_wave();
    for _ in 0..200 {
        a.tick();
    }

    let data = a.save();
    let mut b = Sim::restore(test_content(), &data).expect("restore");

    for _ in 0..200 {
        a.tick();
        b.tick();
    }

    assert_eq!(a.wave(), b.wave());
    assert_eq!(a.scrap(), b.scrap());
    assert_eq!(a.phase(), b.phase());
    assert_eq!(a.enemies().len(), b.enemies().len());
    assert_eq!(a.enemies().pos, b.enemies().pos);
    assert_eq!(
        a.grid().corrosion.iter().sum::<f32>(),
        b.grid().corrosion.iter().sum::<f32>()
    );
    assert_eq!(a.core_hp(), b.core_hp());
}

#[test]
fn restore_rejects_garbage() {
    assert!(Sim::restore(test_content(), "not a save").is_err());
    assert!(Sim::restore(test_content(), "").is_err());
}

fn enemy_mut(content: &mut Content, kind: EnemyKind) -> &mut EnemyDef {
    content
        .enemies
        .iter_mut()
        .find(|e| e.kind == kind)
        .expect("enemy def")
}

#[test]
fn attacker_fortress_is_connected_and_nontrivial() {
    let mut s = Sim::new_attacker(test_content(), 7);
    assert_eq!(s.side(), Side::Attacker);
    assert_eq!(s.phase(), Phase::Build);
    assert_eq!(s.wave(), 0);
    assert_eq!(s.cp(), 60, "attacker should start with a CP war chest");
    assert!(!s.grid().spawn_tiles.is_empty());
    for &tile in &s.grid().spawn_tiles {
        assert_ne!(
            s.grid().flow(tile),
            IVec2::ZERO,
            "attacker spawn tile {tile:?} cannot reach the core"
        );
    }
    let walls = s
        .grid()
        .structures
        .iter()
        .flatten()
        .filter(|st| st.kind == StructureKind::Wall)
        .count();
    let turrets = s
        .grid()
        .structures
        .iter()
        .flatten()
        .filter(|st| st.kind == StructureKind::Turret)
        .count();
    assert!(walls >= 20, "fortress has too few walls: {walls}");
    assert!(turrets >= 6, "fortress has too few turrets: {turrets}");

    s.start_wave();
    assert_eq!(s.wave(), 0, "start_wave must be a no-op in attacker mode");
    assert_eq!(s.phase(), Phase::Build);
}

#[test]
fn attacker_spawn_squad_spends_cp_and_spawns_squad() {
    let mut s = Sim::new_attacker(test_content(), 11);
    let spawn_tile = s.grid().spawn_tiles[0];
    let mut ticks = 0;
    while s.cp() < 30 && ticks < 1000 {
        s.tick();
        ticks += 1;
    }
    assert!(s.can_spawn(EnemyKind::Mite));
    let cp_before = s.cp();
    assert!(s.spawn_squad(EnemyKind::Mite, spawn_tile));
    assert_eq!(s.enemies().len(), 8);
    assert_eq!(s.enemies_remaining(), 8);
    assert!(s.enemies().kind.iter().all(|&k| k == EnemyKind::Mite));
    assert_eq!(s.cp(), cp_before - 30);
    let spawned = s
        .take_events()
        .iter()
        .filter(|e| matches!(e, SimEvent::EnemySpawned { .. }))
        .count();
    assert_eq!(spawned, 8);

    let core_tile = s.grid().core_tile;
    assert!(!s.spawn_squad(EnemyKind::Mite, core_tile));
    assert!(!s.can_spawn(EnemyKind::Sludge));
    assert!(!s.spawn_squad(EnemyKind::Sludge, spawn_tile));
}

#[test]
fn attacker_mode_rejects_defender_build_actions() {
    let mut s = Sim::new_attacker(test_content(), 13);
    let c = s.grid().core_tile;
    let turret_tile = s
        .grid()
        .structures
        .iter()
        .enumerate()
        .find_map(|(idx, st)| {
            (st.as_ref()?.kind == StructureKind::Turret)
                .then(|| tile_of_idx_for_test(s.grid(), idx))
        })
        .expect("fortress turret");

    assert_eq!(
        s.can_place(StructureKind::Wall, IVec2::new(c.x + 1, c.y)),
        Err(PlaceError::NotPlaceable)
    );
    assert_eq!(
        s.place(StructureKind::Wall, IVec2::new(c.x + 1, c.y)),
        Err(PlaceError::NotPlaceable)
    );
    assert_eq!(s.demolish(turret_tile), None);
    assert!(!s.repair(turret_tile));
}

fn tile_of_idx_for_test(grid: &Grid, idx: usize) -> IVec2 {
    IVec2::new(idx as i32 % grid.width, idx as i32 / grid.width)
}

#[test]
fn attacker_core_destroyed_enters_won() {
    let mut content = test_content();
    content.core_hp = 10.0;
    for structure in &mut content.structures {
        structure.damage = 0.0;
    }
    let mite = enemy_mut(&mut content, EnemyKind::Mite);
    mite.spawn_cost = 0;
    mite.squad_count = 8;
    mite.speed = 20.0;
    mite.hp = 1_000.0;
    mite.core_damage = 20.0;

    let mut s = Sim::new_attacker(content, 17);
    let spawn_tile = s.grid().spawn_tiles[0];
    assert!(s.spawn_squad(EnemyKind::Mite, spawn_tile));
    for _ in 0..500 {
        s.tick();
        if s.phase() == Phase::Won {
            break;
        }
    }
    assert_eq!(s.phase(), Phase::Won, "attacker never destroyed the core");
    let tick = s.tick_count();
    s.tick();
    assert_eq!(s.tick_count(), tick, "Won tick must be a no-op");
}

#[test]
fn attacker_save_restore_roundtrip_continues_identically() {
    let mut content = test_content();
    let mite = enemy_mut(&mut content, EnemyKind::Mite);
    mite.spawn_cost = 0;
    mite.squad_count = 6;
    let restore_content = content.clone();

    let mut a = Sim::new_attacker(content, 91);
    let spawn_tile = a.grid().spawn_tiles[0];
    assert!(a.spawn_squad(EnemyKind::Mite, spawn_tile));
    for _ in 0..120 {
        a.tick();
    }

    let data = a.save();
    let mut b = Sim::restore(restore_content, &data).expect("restore attacker save");
    assert_eq!(b.side(), Side::Attacker);
    for _ in 0..300 {
        a.tick();
        b.tick();
    }

    assert_eq!(a.side(), b.side());
    assert_eq!(a.cp(), b.cp());
    assert_eq!(a.phase(), b.phase());
    assert_eq!(a.enemies().len(), b.enemies().len());
    assert_eq!(a.enemies().pos, b.enemies().pos);
    assert_eq!(a.enemies().hp, b.enemies().hp);
    assert_eq!(
        a.grid().corrosion.iter().sum::<f32>(),
        b.grid().corrosion.iter().sum::<f32>()
    );
    assert_eq!(a.core_hp(), b.core_hp());
}

#[test]
fn attacker_fortress_respawns_destroyed_blueprints() {
    let mut content = test_content();
    content.corrosion_dps = 300.0;
    let bloom = enemy_mut(&mut content, EnemyKind::Bloom);
    bloom.spawn_cost = 0;
    bloom.squad_count = 1;
    bloom.hp = 10_000.0;
    bloom.speed = 0.0;
    bloom.plant_radius = 40.0;

    let mut s = Sim::new_attacker(content, 101);
    let spawn_tile = s.grid().spawn_tiles[0];
    assert!(s.spawn_squad(EnemyKind::Bloom, spawn_tile));

    let mut destroyed = None;
    for _ in 0..400 {
        s.tick();
        for event in s.take_events() {
            if let SimEvent::StructureDestroyed { tile, .. } = event {
                destroyed = Some(tile);
            }
        }
        if destroyed.is_some() {
            break;
        }
    }
    let tile = destroyed.expect("fortress structure was never destroyed");
    assert!(s.grid().structure(tile).is_none());

    let mut respawned = false;
    for _ in 0..600 {
        s.tick();
        if s.grid().structure(tile).is_some() {
            respawned = true;
            break;
        }
    }
    assert!(respawned, "destroyed blueprint never respawned");
}

/// Balance benchmark: a scripted "casual player" strategy.
/// Builds a turret cross around the core, spends leftover scrap on walls,
/// repairs damaged structures between waves, buys a turret when rich.
/// Prints the wave it dies on — a casual build should clear ~4-5.
#[test]
fn balance_reference_build() {
    for seed in [1, 2, 3] {
        let mut s = sim(seed);
        let c = s.grid().core_tile;
        let turret_offsets = [
            IVec2::new(4, 0),
            IVec2::new(-4, 0),
            IVec2::new(0, 4),
            IVec2::new(0, -4),
            IVec2::new(4, 4),
            IVec2::new(-4, -4),
        ];
        let mut turrets_placed = 0;
        for &o in &turret_offsets {
            let t = IVec2::new(c.x + o.x, c.y + o.y);
            if s.place(StructureKind::Turret, t).is_ok() {
                turrets_placed += 1;
            }
            if turrets_placed == 2 {
                break;
            }
        }
        // Sprinkle a few walls in the 2-ring.
        for dy in -2..=2 {
            for dx in -2..=2 {
                if s.scrap() < 40 {
                    continue;
                }
                let t = IVec2::new(c.x + dx, c.y + dy);
                if s.can_place(StructureKind::Wall, t).is_ok() && (dx.abs() == 2 || dy.abs() == 2) {
                    let _ = s.place(StructureKind::Wall, t);
                }
            }
        }

        let mut last_cleared = 0;
        for wave in 1..=10 {
            s.start_wave();
            let mut ticks = 0;
            while s.phase() == Phase::Combat && ticks < 3000 {
                s.tick();
                ticks += 1;
            }
            if s.phase() != Phase::Build {
                break;
            }
            last_cleared = wave;
            // Casual upkeep: repair everything damaged, buy a turret if rich.
            for y in 0..s.grid().height {
                for x in 0..s.grid().width {
                    let t = IVec2::new(x, y);
                    if s.grid().structure(t).is_some() {
                        s.repair(t);
                    }
                }
            }
            if s.scrap() >= 120 {
                for &o in &turret_offsets {
                    let t = IVec2::new(c.x + o.x, c.y + o.y);
                    if s.place(StructureKind::Turret, t).is_ok() {
                        break;
                    }
                }
            }
        }
        eprintln!("seed {seed}: cleared {last_cleared} waves, turrets={turrets_placed}");
        assert!(
            last_cleared >= 5,
            "casual build died on wave {} — too punishing",
            last_cleared + 1
        );
    }
}

#[test]
fn upgrade_levels_stats_and_caps() {
    let mut content = test_content();
    content.starting_scrap = 10_000;
    let mut s = Sim::new(content, 5);
    let c = s.grid().core_tile;
    let t = IVec2::new(c.x + 3, c.y);
    s.place(StructureKind::Turret, t).expect("place");

    let before = s.scrap();
    assert_eq!(s.upgrade_cost(t), Some(60));
    assert!(s.upgrade(t));
    assert_eq!(s.scrap(), before - 60);
    let st = s.grid().structure(t).unwrap();
    assert_eq!(st.level, 2);
    assert!(st.max_hp > 120.0, "upgrade should raise integrity");

    assert_eq!(s.upgrade_cost(t), Some(120));
    assert!(s.upgrade(t));
    assert_eq!(s.grid().structure(t).unwrap().level, 3);
    assert_eq!(s.upgrade_cost(t), None, "capped at MAX_LEVEL");
    assert!(!s.upgrade(t));
}

#[test]
fn upgrade_rejects_core_and_empty() {
    let mut s = sim(5);
    let c = s.grid().core_tile;
    assert_eq!(s.upgrade_cost(c), None);
    assert!(!s.upgrade(c));
    let empty = IVec2::new(c.x + 3, c.y + 3);
    assert!(!s.upgrade(empty));
}

#[test]
fn electrolysis_shot_chains_to_nearby_enemies() {
    let mut s = sim(42);
    // Put an Electrolyzer a couple tiles in from the corner so its range
    // covers a cluster of border spawn tiles.
    let tile = IVec2::new(3, 3);
    assert!(s.place(StructureKind::Electrolysis, tile).is_ok());
    // A big swarm on random spawn tiles — plenty land within chain range
    // of each other near the corner.
    s.debug_spawn(EnemyKind::Mite, 300);

    let mut links = 0;
    let mut primaries = 0;
    for _ in 0..600 {
        s.tick();
        for ev in s.take_events() {
            if let SimEvent::ShotFired { from, .. } = ev {
                // Links arc from the previous enemy's position; primaries
                // originate at the tower tile center.
                if from == tile.center() {
                    primaries += 1;
                } else {
                    links += 1;
                }
            }
        }
    }
    assert!(primaries > 0, "tower never fired");
    assert!(links > 0, "no chained arcs observed");
}
