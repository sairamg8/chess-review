use std::sync::atomic::{AtomicBool, Ordering};

use chess_core::{parse_uci_move, Position};
use chess_engine::{Engine, SearchLimits};

#[test]
fn finds_forced_mate_in_1_and_2() {
    let mut engine = Engine::new(16);
    let stop = AtomicBool::new(false);

    // Mate in 1: Qxf7#
    let mut pos =
        Position::from_fen("r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4")
            .unwrap();
    let limits = SearchLimits {
        depth: Some(4),
        multipv: 1,
        ..Default::default()
    };
    let res = engine.search(&mut pos, &limits, &stop, |_, _, _| {});
    assert_eq!(res.best_move.to_uci(), "h5f7");
    assert_eq!(res.lines[0].mate_in, Some(1));

    // Mate in 2: Back-rank sacrifice (1. Qd8+ Rxd8 2. Rxd8#)
    let mut pos2 = Position::from_fen("2r3k1/5ppp/8/8/8/8/3Q1PPP/3R2K1 w - - 0 1").unwrap();
    let limits2 = SearchLimits {
        depth: Some(6),
        multipv: 1,
        ..Default::default()
    };
    let res2 = engine.search(&mut pos2, &limits2, &stop, |_, _, _| {});
    assert_eq!(res2.best_move.to_uci(), "d2d8");
    assert_eq!(res2.lines[0].mate_in, Some(2));
}

#[test]
fn multipv_returns_distinct_ordered_lines_and_searchmoves_works() {
    let mut engine = Engine::new(16);
    let stop = AtomicBool::new(false);
    let mut pos =
        Position::from_fen("r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4")
            .unwrap();

    let limits = SearchLimits {
        depth: Some(5),
        multipv: 3,
        ..Default::default()
    };
    let res = engine.search(&mut pos, &limits, &stop, |_, _, _| {});
    assert_eq!(res.lines.len(), 3);
    assert_eq!(res.lines[0].pv[0].to_uci(), "h5f7");
    // Distinct root moves in MultiPV
    assert_ne!(res.lines[0].pv[0], res.lines[1].pv[0]);
    assert_ne!(res.lines[1].pv[0], res.lines[2].pv[0]);
    assert!(res.lines[0].score_cp >= res.lines[1].score_cp);
    assert!(res.lines[1].score_cp >= res.lines[2].score_cp);

    // searchmoves evaluates a specific weaker move e.g. a2a3
    let a3 = parse_uci_move(&pos, "a2a3").unwrap();
    let sm_limits = SearchLimits {
        depth: Some(4),
        multipv: 1,
        searchmoves: vec![a3],
        ..Default::default()
    };
    let sm_res = engine.search(&mut pos, &sm_limits, &stop, |_, _, _| {});
    assert_eq!(sm_res.best_move, a3);
}

#[test]
fn stop_flag_aborts_cleanly_without_corrupting_position() {
    let mut engine = Engine::new(16);
    let stop = AtomicBool::new(true);
    let mut pos = Position::startpos();
    let start_z = pos.zobrist;
    let limits = SearchLimits {
        depth: Some(20),
        multipv: 2,
        ..Default::default()
    };
    let res = engine.search(&mut pos, &limits, &stop, |_, _, _| {});
    assert!(!res.best_move.is_null());
    assert_eq!(pos.zobrist, start_z);
    stop.store(false, Ordering::Relaxed);
}
