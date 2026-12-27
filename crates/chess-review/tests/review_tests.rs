use chess_core::{parse_san_move, parse_uci_move, Position};
use chess_review::caps::{estimate_game_rating, move_accuracy, side_accuracy};
use chess_review::classifier::{classify_move, ClassifyInput};
use chess_review::eco::{eco_position_count, lookup_eco};
use chess_review::glicko2::{update_glicko2, Glicko2Rating, MatchOutcome};
use chess_review::{
    parse_pgn, review_pgn, EngineKind, ExpectedPointsModel, GamePhase, LocalEngineBackend,
    MoveClass, ReviewConfig, SideColor,
};
use tokio_util::sync::CancellationToken;

#[test]
fn parses_chesscom_pgn_with_clocks_nags_and_nested_variations() {
    let pgn = r#"
[Event "Live Chess"]
[Site "Chess.com"]
[White "PlayerA"]
[Black "PlayerB"]
[Result "1-0"]
[WhiteElo "1450"]
[BlackElo "1480"]
[TimeControl "600"]

1. e4 {[%clk 0:09:59.8]} 1... e5 {[%clk 0:09:58.2]}
(1... c5 2. Nf3 (2. c3 d5) 2... d6)
2. Nf3 $1 {[%clk 0:09:55.0]} 2... Nc6?! {[%clk 0:09:51.4]} 3. Bc4 {[%clk 0:09:50.1]} 1-0
"#;
    let parsed = parse_pgn(pgn).unwrap();
    assert_eq!(parsed.plies.len(), 5);
    assert_eq!(parsed.plies[0].san, "e4");
    assert_eq!(parsed.plies[0].clock_ms, Some(599_800));
    assert_eq!(parsed.plies[1].san, "e5");
    assert_eq!(parsed.plies[1].clock_ms, Some(598_200));
    assert_eq!(parsed.plies[2].san, "Nf3");
    assert_eq!(parsed.plies[3].san, "Nc6");
    assert_eq!(parsed.headers.white_elo, Some(1450));
}

#[test]
fn parses_black_start_fen_pgn_with_correct_side_to_move() {
    let pgn = r#"
[SetUp "1"]
[FEN "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"]

1... c5 2. Nf3 d6 *
"#;
    let parsed = parse_pgn(pgn).unwrap();
    assert_eq!(parsed.plies.len(), 3);
    assert_eq!(parsed.plies[0].side_to_move, chess_core::Color::Black);
    assert_eq!(parsed.plies[1].side_to_move, chess_core::Color::White);
    assert_eq!(parsed.plies[2].side_to_move, chess_core::Color::Black);
}

#[test]
fn embedded_lichess_eco_indexes_full_prefixes_and_deep_mainlines() {
    assert!(eco_position_count() > 5000);
    // Walk Sicilian Najdorf 1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6 — EVERY prefix must hit!
    let moves = ["e4", "c5", "Nf3", "d6", "d4", "cxd4", "Nxd4", "Nf6", "Nc3", "a6"];
    let mut pos = Position::startpos();
    for san in moves {
        let m = parse_san_move(&pos, san).unwrap();
        pos.make_move(m);
        assert!(
            lookup_eco(pos.zobrist).is_some(),
            "ECO prefix missing after {san}"
        );
    }
    let final_entry = lookup_eco(pos.zobrist).unwrap();
    assert!(final_entry.eco.starts_with("B9"), "got {}", final_entry.eco);
    assert!(
        final_entry.name.contains("Najdorf"),
        "got {}",
        final_entry.name
    );
}

#[test]
fn caps_does_not_nan_or_divide_by_zero_on_catastrophic_blunder() {
    use chess_review::{CoachNote, PlyEval};
    let make_ply = |ply: usize, acc: f64, wp: f64, class: MoveClass| PlyEval {
        ply,
        move_number: (ply / 2 + 1) as u16,
        side_to_move: SideColor::White,
        uci: "e2e4".into(),
        san: "e4".into(),
        fen_before: Position::STARTPOS_FEN.into(),
        fen_after: Position::STARTPOS_FEN.into(),
        eval_white_cp: Some(0),
        mate_white: None,
        win_prob_white: wp,
        win_prob_mover_best: 0.5,
        win_prob_mover_played: wp,
        delta_w: 0.0,
        cp_loss: 0,
        accuracy: acc,
        classification: class,
        phase: GamePhase::Middlegame,
        is_key_moment: false,
        best_move_uci: "e2e4".into(),
        best_move_san: "e4".into(),
        top_lines: vec![],
        refutation_pv_uci: vec![],
        refutation_pv_san: vec![],
        clock_ms: None,
        time_spent_ms: None,
        coach_note: CoachNote {
            headline: String::new(),
            detail: String::new(),
            tags: vec![],
        },
    };

    let p0 = make_ply(0, 100.0, 0.52, MoveClass::Best);
    let p1 = make_ply(2, 0.0, 0.01, MoveClass::Blunder); // 0.0 accuracy!
    let p2 = make_ply(4, 98.0, 0.01, MoveClass::Best);
    let acc = side_accuracy(&[&p0, &p1, &p2]);
    assert!(acc.is_finite() && acc > 0.0 && acc < 100.0);

    // All-book or all-forced returns 100.0
    let pb = make_ply(0, 100.0, 0.52, MoveClass::Book);
    let pf = make_ply(2, 100.0, 0.52, MoveClass::Forced);
    assert_eq!(side_accuracy(&[&pb, &pf]), 100.0);

    // Move accuracy boundary
    assert_eq!(move_accuracy(0.0), 100.0);
    assert!(move_accuracy(0.95) < 0.05);

    // Miniature cap
    let est = estimate_game_rating(100.0, 0.0, Some(1200), 3);
    assert!(est <= 1500);
}

#[test]
fn classification_disambiguates_forced_brilliant_great_miss_and_blunder() {
    // 1. Forced must precede Brilliant/Great
    let pos = Position::startpos();
    let e4 = parse_uci_move(&pos, "e2e4").unwrap();
    let forced = classify_move(&ClassifyInput {
        ply: 4,
        pos_before: &pos,
        played_move: e4,
        prev_move: None,
        pv1_move: Some(e4),
        delta_w: 0.0,
        delta_w_pv2: Some(0.40),
        win_prob_mover_best: 0.55,
        win_prob_mover_played: 0.55,
        mate_mover_best: None,
        mate_mover_played: None,
        cp_mover_played: Some(20),
        is_book: false,
        legal_move_count: 1,
        opp_prev_delta_w: None,
        avg_elo: Some(1500),
    });
    assert_eq!(forced, MoveClass::Forced);

    // 2. Brilliant sacrifice when sound
    let sac_pos =
        Position::from_fen("r1bqk2r/pppp1ppp/2n2n2/2b1p3/2B1P3/2NP1N2/PPP2PPP/R1BQK2R w KQkq - 0 5")
            .unwrap();
    let bxf7 = parse_uci_move(&sac_pos, "c4f7").unwrap();
    let bril = classify_move(&ClassifyInput {
        ply: 8,
        pos_before: &sac_pos,
        played_move: bxf7,
        prev_move: None,
        pv1_move: Some(bxf7),
        delta_w: 0.0,
        delta_w_pv2: Some(0.05),
        win_prob_mover_best: 0.72,
        win_prob_mover_played: 0.72,
        mate_mover_best: None,
        mate_mover_played: None,
        cp_mover_played: Some(150),
        is_book: false,
        legal_move_count: 30,
        opp_prev_delta_w: None,
        avg_elo: Some(1500),
    });
    assert_eq!(bril, MoveClass::Brilliant);

    // 3. Brilliant must NOT fire when dead lost (wp_played = 0.08)
    let not_bril = classify_move(&ClassifyInput {
        ply: 8,
        pos_before: &sac_pos,
        played_move: bxf7,
        prev_move: None,
        pv1_move: Some(bxf7),
        delta_w: 0.0,
        delta_w_pv2: Some(0.02),
        win_prob_mover_best: 0.08,
        win_prob_mover_played: 0.08,
        mate_mover_best: None,
        mate_mover_played: None,
        cp_mover_played: Some(-600),
        is_book: false,
        legal_move_count: 30,
        opp_prev_delta_w: None,
        avg_elo: Some(1500),
    });
    assert_eq!(not_bril, MoveClass::Best);

    // 4. Miss vs Blunder disambiguation
    let miss = classify_move(&ClassifyInput {
        ply: 10,
        pos_before: &pos,
        played_move: e4,
        prev_move: None,
        pv1_move: None,
        delta_w: 0.16,
        delta_w_pv2: None,
        win_prob_mover_best: 0.72,
        win_prob_mover_played: 0.56,
        mate_mover_best: None,
        mate_mover_played: None,
        cp_mover_played: Some(30),
        is_book: false,
        legal_move_count: 20,
        opp_prev_delta_w: Some(0.18),
        avg_elo: Some(1500),
    });
    assert_eq!(miss, MoveClass::Miss);
}

#[test]
fn glicko2_updates_sensibly_and_stays_bounded() {
    let p = Glicko2Rating::default();
    let opp = Glicko2Rating {
        rating: 1400.0,
        rd: 60.0,
        volatility: 0.06,
    };
    let won = update_glicko2(p, &[MatchOutcome { opponent: opp, score: 1.0 }]);
    assert!(won.rating > p.rating);
    assert!(won.rd < p.rd && won.rd >= 30.0);
}

#[tokio::test]
async fn full_end_to_end_review_scholars_mate_blunder_with_custom_engine() {
    let pgn = r#"
[Event "Test Review"]
[White "Alice"]
[Black "Bob"]
[WhiteElo "1100"]
[BlackElo "1100"]
[Result "1-0"]

1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0
"#;
    let mut backend = LocalEngineBackend::new(16);
    let cfg = ReviewConfig {
        engine: EngineKind::CustomRust,
        nodes_per_ply: 8_000,
        depth: None,
        multipv: 3,
        two_pass: false,
        ep_model: ExpectedPointsModel::ChessComHuman,
    };
    let cancel = CancellationToken::new();
    let res = review_pgn(pgn, &cfg, &mut backend, None, cancel)
        .await
        .unwrap();

    assert_eq!(res.plies.len(), 7);
    assert_eq!(res.plies[5].san, "Nf6");
    assert_eq!(res.plies[5].classification, MoveClass::Blunder);
    assert_eq!(res.plies[6].san, "Qxf7#");
    assert_eq!(res.plies[6].delta_w, 0.0);
    assert_eq!(res.plies[6].mate_white, Some(0));
    assert_eq!(res.plies[6].win_prob_white, 1.0);
    assert!(res.white.accuracy > res.black.accuracy);
    assert!(!res.key_moments.is_empty());
}

#[test]
fn parity_regression_invariants_for_miss_mistake_mate_and_best_accuracy() {
    use chess_review::caps::move_accuracy_with_cp;
    use chess_review::winprob::{cp_to_expected_points, mate_to_expected_points};

    let pos = Position::startpos();
    let e4 = parse_uci_move(&pos, "e2e4").unwrap();
    let d4 = parse_uci_move(&pos, "d2d4").unwrap();

    // 1. Winning -> equal (wp_best=0.88 -> wp_played=0.52) is Mistake, NOT Blunder
    let win_to_eq = classify_move(&ClassifyInput {
        ply: 43,
        pos_before: &pos,
        played_move: e4,
        prev_move: None,
        pv1_move: Some(d4),
        delta_w: 0.36,
        delta_w_pv2: Some(0.05),
        win_prob_mover_best: 0.88,
        win_prob_mover_played: 0.52,
        mate_mover_best: None,
        mate_mover_played: None,
        cp_mover_played: Some(30),
        is_book: false,
        legal_move_count: 20,
        opp_prev_delta_w: None,
        avg_elo: Some(700),
    });
    assert_eq!(win_to_eq, MoveClass::Mistake);

    // 2. Equal-length mate classifies as Best and scores 100.0%
    let equal_mate = classify_move(&ClassifyInput {
        ply: 100,
        pos_before: &pos,
        played_move: e4,
        prev_move: None,
        pv1_move: Some(d4),
        delta_w: 0.0,
        delta_w_pv2: Some(0.0),
        win_prob_mover_best: 0.99,
        win_prob_mover_played: 0.99,
        mate_mover_best: Some(4),
        mate_mover_played: Some(4),
        cp_mover_played: None,
        is_book: false,
        legal_move_count: 15,
        opp_prev_delta_w: None,
        avg_elo: Some(700),
    });
    assert_eq!(equal_mate, MoveClass::Best);
    assert_eq!(move_accuracy_with_cp(0.0, 0, 0.99, false, true), 100.0);

    // 3. Smooth mate vs +1200 cp has no cliff > 0.015
    let ep_cp1200 = cp_to_expected_points(1200, Some(700));
    let ep_m25 = mate_to_expected_points(25, Some(700));
    assert!((ep_m25 - ep_cp1200).abs() < 0.015);
}
