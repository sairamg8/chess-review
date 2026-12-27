use chess_core::{see, Color, Move, Piece, Position};

use crate::model::MoveClass;

pub struct ClassifyInput<'a> {
    pub ply: usize,
    pub pos_before: &'a Position,
    pub played_move: Move,
    pub prev_move: Option<Move>,
    pub pv1_move: Option<Move>,
    pub delta_w: f64,
    pub delta_w_pv2: Option<f64>,
    pub win_prob_mover_best: f64,
    pub win_prob_mover_played: f64,
    pub mate_mover_best: Option<i32>,
    pub mate_mover_played: Option<i32>,
    pub cp_mover_played: Option<i32>,
    pub is_book: bool,
    pub legal_move_count: usize,
    pub opp_prev_delta_w: Option<f64>,
    pub avg_elo: Option<u16>,
}

/// Estimates highest SEE gain an opponent can win by capturing one of `mover`'s non-pawn pieces
/// in `pos_opp_to_move` (where `pos_opp_to_move.side == mover.flip()`).
fn hanging_friendly_piece_value(pos_opp_to_move: &Position, mover: Color) -> i32 {
    debug_assert_ne!(pos_opp_to_move.side, mover);
    let legal = pos_opp_to_move.generate_legal_moves();
    let mut max_hang = 0i32;
    for &opp_m in legal.as_slice() {
        if !opp_m.is_capture() {
            continue;
        }
        if let Some((c, p)) = pos_opp_to_move.piece_at(opp_m.to_sq()) {
            if c == mover && p != Piece::Pawn && p != Piece::King {
                let gain = see(pos_opp_to_move, opp_m);
                if gain >= 250 {
                    max_hang = max_hang.max(gain);
                }
            }
        }
    }
    max_hang
}

/// Properly measures pieces already hanging *before* `played_move` by flipping turn via null move.
fn hanging_before_move(pos_before: &Position, mover: Color) -> i32 {
    if pos_before.is_in_check() {
        return 0;
    }
    let mut null_pos = pos_before.clone();
    null_pos.make_null_move();
    hanging_friendly_piece_value(&null_pos, mover)
}

fn is_genuine_sacrifice(pos_before: &Position, played_move: Move) -> bool {
    if played_move.promotion().is_some() {
        return false;
    }

    let mover = pos_before.side;
    let moving_piece = pos_before
        .piece_at(played_move.from_sq())
        .map(|(_, p)| p)
        .unwrap_or(Piece::Pawn);

    // Capturing moves MUST lose net material by SEE to qualify as a sacrifice.
    let move_see = see(pos_before, played_move);
    if played_move.is_capture() {
        return moving_piece != Piece::Pawn && move_see <= -150;
    }

    // Quiet/positional sacrifice leaving a NEW piece hanging on the board
    let before_hang = hanging_before_move(pos_before, mover);
    let mut pos_after = pos_before.clone();
    pos_after.make_move(played_move);
    let after_hang = hanging_friendly_piece_value(&pos_after, mover);
    after_hang - before_hang >= 250
}

#[inline]
fn is_simple_recapture(played_move: Move, prev_move: Option<Move>) -> bool {
    let Some(prev) = prev_move else {
        return false;
    };
    prev.is_capture() && played_move.is_capture() && played_move.to_sq() == prev.to_sq()
}

/// Hardened Chess.com Classification V2 Priority Order:
/// Book -> Forced -> Mate-Blunder -> Brilliant -> Great -> Miss -> Best/Excellent/Good/Inaccuracy/Mistake/Blunder.
pub fn classify_move(input: &ClassifyInput<'_>) -> MoveClass {
    if input.is_book && input.delta_w <= 0.08 {
        return MoveClass::Book;
    }

    if input.legal_move_count <= 1 {
        return MoveClass::Forced;
    }

    let is_pv1 = input.pv1_move == Some(input.played_move);
    let recapture = is_simple_recapture(input.played_move, input.prev_move);
    let opp_blundered = input.opp_prev_delta_w.map(|d| d >= 0.10).unwrap_or(false);

    // Explicit mate-transition override: missing a forced <= 5-move mate into < +500 cp
    let missed_short_mate = matches!(input.mate_mover_best, Some(m) if m > 0 && m <= 5)
        && input.mate_mover_played.is_none()
        && input.cp_mover_played.unwrap_or(0) < 500;

    // Explicit blunder override: walking into opponent forced mate from non-lost position
    let walked_into_mate = input.mate_mover_best.map(|m| m > 0).unwrap_or(true)
        && input.win_prob_mover_best >= 0.35
        && matches!(input.mate_mover_played, Some(m) if m < 0);

    if walked_into_mate {
        return MoveClass::Blunder;
    }

    // Brilliant (!!): Sound, non-trivial piece sacrifice (including short forcing mate sacrifices)
    let (bril_max_dw, bril_max_pre_wp, bril_min_pv2_gap) = match input.avg_elo {
        Some(e) if e < 1200 => (0.015, 0.86, 0.03),
        Some(e) if e >= 2000 => (0.005, 0.80, 0.06),
        _ => (0.010, 0.84, 0.04),
    };
    let bril_pv2_ok = input
        .delta_w_pv2
        .map(|g| g >= bril_min_pv2_gap)
        .unwrap_or(false);
    let is_forcing_mate_sac = matches!(input.mate_mover_best, Some(m) if m > 0 && m <= 3)
        && input.delta_w_pv2.map(|g| g >= 0.15).unwrap_or(false);

    if !recapture
        && (is_pv1 || input.delta_w <= bril_max_dw)
        && input.win_prob_mover_played >= 0.45
        && (input.win_prob_mover_best < bril_max_pre_wp || is_forcing_mate_sac)
        && bril_pv2_ok
        && is_genuine_sacrifice(input.pos_before, input.played_move)
    {
        return MoveClass::Brilliant;
    }

    // Great (!): Only good/winning/saving move (never trivial same-square recaptures or M1 checkmates in won games)
    let trivial_m1_win = input.mate_mover_best == Some(1) && input.win_prob_mover_best >= 0.90;
    let great_gap_ok = input
        .delta_w_pv2
        .map(|d2| {
            (d2 >= 0.115 && (input.win_prob_mover_best - d2) < 0.72)
                || (opp_blundered && d2 >= 0.095 && input.win_prob_mover_played >= 0.65)
        })
        .unwrap_or(false);

    if !recapture
        && !trivial_m1_win
        && (is_pv1 || input.delta_w <= 0.005)
        && input.win_prob_mover_played >= 0.35
        && great_gap_ok
    {
        return MoveClass::Great;
    }

    // Miss (✗): Opponent blundered (or forced short mate existed) and player failed to capitalize
    if input.ply > 0 {
        let failed_punish = opp_blundered
            && input.win_prob_mover_best >= 0.59
            && input.delta_w >= 0.10
            && input.win_prob_mover_played <= 0.58;
        if failed_punish || missed_short_mate {
            if input.win_prob_mover_played >= 0.35 {
                return MoveClass::Miss;
            } else if input.delta_w > 0.20 {
                return MoveClass::Blunder;
            }
        }
    }

    // Standard Chess.com Expected Points Loss (ΔEP) thresholds
    let same_mate =
        input.mate_mover_best.is_some() && input.mate_mover_best == input.mate_mover_played;
    let is_exact_tie = input.delta_w <= 0.0003 && input.mate_mover_best.is_none();

    if is_pv1 || same_mate || is_exact_tie {
        return MoveClass::Best;
    }

    // Materially delayed forced mates (M<=8 delayed by >= 4 moves, or M<=10 dropped to non-mate)
    let delayed_short_mate = match (input.mate_mover_best, input.mate_mover_played) {
        (Some(mb), Some(mp)) if mb > 0 && mb <= 8 && mp - mb >= 4 => true,
        (Some(mb), None) if mb > 0 && mb <= 10 => true,
        _ => false,
    };

    if input.delta_w <= 0.02 && !delayed_short_mate {
        MoveClass::Excellent
    } else if input.delta_w <= 0.055 {
        MoveClass::Good
    } else if input.delta_w <= 0.105 {
        MoveClass::Inaccuracy
    } else if input.delta_w <= 0.20 {
        MoveClass::Mistake
    } else if input.win_prob_mover_best >= 0.80 && input.win_prob_mover_played >= 0.48 {
        // Throwing a winning position back only to equal/playable is graded as Mistake, not Blunder
        MoveClass::Mistake
    } else {
        MoveClass::Blunder
    }
}
