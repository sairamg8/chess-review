use chess_core::{
    move_to_san, parse_san_move, parse_uci_move, perft, see, Color, GameStatus, Piece, Position,
};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use shakmaty::san::SanPlus;
use shakmaty::{Chess, EnPassantMode, Position as ShakPosition};

#[test]
fn perft_standard_suite() {
    let cases: &[(&str, u32, u64)] = &[
        // 1. Startpos
        (Position::STARTPOS_FEN, 1, 20),
        (Position::STARTPOS_FEN, 2, 400),
        (Position::STARTPOS_FEN, 3, 8_902),
        (Position::STARTPOS_FEN, 4, 197_281),
        (Position::STARTPOS_FEN, 5, 4_865_609),
        // 2. Kiwipete
        (
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            1,
            48,
        ),
        (
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            2,
            2_039,
        ),
        (
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            3,
            97_862,
        ),
        (
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            4,
            4_085_603,
        ),
        // 3. Position 3 (EP pin & promotions)
        ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 1, 14),
        ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 2, 191),
        ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 3, 2_812),
        ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 4, 43_238),
        ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 5, 674_624),
        // 4. Position 4 (Castling & promotions)
        (
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            1,
            6,
        ),
        (
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            2,
            264,
        ),
        (
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            3,
            9_467,
        ),
        (
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            4,
            422_333,
        ),
        // 5. Position 5 (Edwards)
        (
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            1,
            44,
        ),
        (
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            2,
            1_486,
        ),
        (
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            3,
            62_379,
        ),
        (
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            4,
            2_103_487,
        ),
        // 6. Position 6
        (
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            1,
            46,
        ),
        (
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            2,
            2_079,
        ),
        (
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
            3,
            89_890,
        ),
    ];

    for &(fen, depth, expected) in cases {
        let mut pos = Position::from_fen(fen).unwrap();
        let start_z = pos.zobrist;
        let got = perft(&mut pos, depth);
        assert_eq!(got, expected, "Perft failed for FEN `{fen}` depth {depth}");
        assert_eq!(
            pos.zobrist, start_z,
            "Zobrist mismatch after unmake on FEN `{fen}`"
        );
    }
}

#[test]
fn critical_chess_rule_edge_cases() {
    // 1. Horizontal EP pin: exd6 would expose Ka5 to Rh5
    let ep_pin = Position::from_fen("8/8/8/K2pP2r/8/8/8/7k w - d6 0 1").unwrap();
    let moves: Vec<String> = ep_pin
        .generate_legal_moves()
        .as_slice()
        .iter()
        .map(|m| m.to_uci())
        .collect();
    assert!(!moves.contains(&"e5d6".to_string()), "Horizontal EP pin leaked!");

    // 2. EP capture resolving check from double pawn push
    let ep_evasion = Position::from_fen("8/8/8/3pP3/5K2/8/8/7k w - d6 0 1").unwrap();
    let moves: Vec<String> = ep_evasion
        .generate_legal_moves()
        .as_slice()
        .iter()
        .map(|m| m.to_uci())
        .collect();
    assert!(moves.contains(&"e5d6".to_string()), "EP check evasion missing!");

    // 3. Rook capture clears castling right & Zobrist matches fresh FEN
    let mut pos = Position::from_fen("r3k2r/8/8/8/8/8/6b1/R3K2R b KQkq - 0 1").unwrap();
    let m = parse_uci_move(&pos, "g2h1").unwrap();
    pos.make_move(m);
    let fresh = Position::from_fen(&pos.to_fen()).unwrap();
    assert_eq!(pos.zobrist, fresh.zobrist, "Zobrist mismatch after rook capture");
    assert_eq!(pos.castling.0 & 1, 0, "WK castling right should be cleared");

    // 4. Legal-EP-only Zobrist: 1. e4 gives same hash as FEN with ep `-` when no Black pawn can take
    let mut p1 = Position::startpos();
    let e4 = parse_uci_move(&p1, "e2e4").unwrap();
    p1.make_move(e4);
    let p2 = Position::from_fen("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1").unwrap();
    assert_eq!(p1.zobrist, p2.zobrist, "Pseudo-EP incorrectly hashed into Zobrist");

    // 5. Checkmate takes precedence over 50-move rule at halfmove_clock == 100
    let mate_on_50 = Position::from_fen("6rk/6pp/6PQ/8/8/8/8/6K1 w - - 99 70").unwrap();
    let mut pos50 = mate_on_50;
    let qxh7 = parse_uci_move(&pos50, "h6h7").unwrap();
    pos50.make_move(qxh7);
    assert_eq!(pos50.game_status(), GameStatus::Checkmate(Color::White));

    // 6. K+N+N vs K is NOT automatic insufficient material (helpmate exists)
    let knn = Position::from_fen("8/8/8/8/8/4K3/5NN1/7k w - - 0 1").unwrap();
    assert!(!knn.is_insufficient_material());

    // 7. K+B vs K+B opposite colors is NOT insufficient material; same colors IS
    let kb_opp = Position::from_fen("8/8/8/8/8/2B1K3/4b3/7k w - - 0 1").unwrap();
    let kb_same = Position::from_fen("8/8/8/8/8/2B1K3/3b4/7k w - - 0 1").unwrap();
    assert!(!kb_opp.is_insufficient_material());
    assert!(kb_same.is_insufficient_material());
}

#[test]
fn see_sanity_checks() {
    // Winning capture PxN
    let p1 = Position::from_fen("4k3/8/8/3n4/4P3/8/8/4K3 w - - 0 1").unwrap();
    let m1 = parse_uci_move(&p1, "e4d5").unwrap();
    assert_eq!(see(&p1, m1), 300);

    // Losing sacrifice Qxd5 when defended by pawn on c6
    let p2 = Position::from_fen("4k3/8/2p5/3n4/8/8/3Q4/4K3 w - - 0 1").unwrap();
    let m2 = parse_uci_move(&p2, "d2d5").unwrap();
    assert_eq!(see(&p2, m2), 300 - 900);

    // X-ray rook battery
    let p3 = Position::from_fen("4k3/3r4/8/3n4/8/3R4/3R4/4K3 w - - 0 1").unwrap();
    let m3 = parse_uci_move(&p3, "d3d5").unwrap();
    assert_eq!(see(&p3, m3), 300); // RxN (300), RxR (-500), RxR (+500) -> 300
}

#[test]
fn differential_fuzz_vs_shakmaty_10000_games() {
    let mut rng = StdRng::seed_from_u64(0xCAFE_BABE_1234_5678);
    let seed_fens = [
        Position::STARTPOS_FEN,
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
        "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
    ];

    let mut total_plies = 0usize;
    for game_idx in 0..10_000 {
        let start_fen = seed_fens[game_idx % seed_fens.len()];
        let mut ours = Position::from_fen(start_fen).unwrap();
        let mut ref_pos: Chess = start_fen
            .parse::<shakmaty::fen::Fen>()
            .unwrap()
            .into_position(shakmaty::CastlingMode::Standard)
            .unwrap();

        let max_plies = if game_idx < 1000 { 60 } else { 20 };
        for _ in 0..max_plies {
            // Compare legal move sets
            let our_moves = ours.generate_legal_moves();
            let mut our_ucis: Vec<String> =
                our_moves.as_slice().iter().map(|m| m.to_uci()).collect();
            our_ucis.sort();

            let ref_moves = ref_pos.legal_moves();
            let mut ref_ucis: Vec<String> = ref_moves
                .iter()
                .map(|m| m.to_uci(shakmaty::CastlingMode::Standard).to_string())
                .collect();
            ref_ucis.sort();

            assert_eq!(
                our_ucis,
                ref_ucis,
                "Legal move mismatch at game {game_idx}, FEN {}",
                ours.to_fen()
            );
            assert_eq!(ours.is_in_check(), ref_pos.is_check());
            assert_eq!(ours.is_insufficient_material(), ref_pos.is_insufficient_material());

            // Verify incremental Zobrist matches full recompute
            let (recomputed, ep_h) = ours.compute_zobrist();
            assert_eq!(ours.zobrist, recomputed);
            assert_eq!(ours.ep_hashed, ep_h);

            // Check FEN & SAN round-trip periodically
            if total_plies % 17 == 0 && !our_moves.is_empty() {
                let idx = rng.gen_range(0..our_moves.len());
                let m = our_moves.as_slice()[idx];
                let san = move_to_san(&ours, m);
                let parsed = parse_san_move(&ours, &san).unwrap();
                assert_eq!(parsed, m, "SAN round-trip failed for {san}");

                let ref_m = ref_moves
                    .iter()
                    .find(|rm| rm.to_uci(shakmaty::CastlingMode::Standard).to_string() == m.to_uci())
                    .unwrap();
                let ref_san = SanPlus::from_move(ref_pos.clone(), ref_m).to_string();
                assert_eq!(san, ref_san, "SAN formatting mismatch vs shakmaty");
            }

            if our_moves.is_empty() {
                assert_eq!(
                    matches!(ours.game_status(), GameStatus::Checkmate(_)),
                    ref_pos.is_checkmate()
                );
                assert_eq!(
                    ours.game_status() == GameStatus::Stalemate,
                    ref_pos.is_stalemate()
                );
                break;
            }

            let pick = rng.gen_range(0..our_moves.len());
            let chosen = our_moves.as_slice()[pick];
            let ref_chosen = ref_moves
                .iter()
                .find(|rm| rm.to_uci(shakmaty::CastlingMode::Standard).to_string() == chosen.to_uci())
                .unwrap()
                .clone();

            ours.make_move(chosen);
            ref_pos = ref_pos.play(&ref_chosen).unwrap();
            total_plies += 1;
        }
    }
    assert!(total_plies > 150_000);
    let _ = EnPassantMode::Legal;
    let _ = Piece::Pawn;
}
