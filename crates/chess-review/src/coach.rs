use chess_core::attacks::{bishop_attacks, king_attacks, knight_attacks, pawn_attacks, rook_attacks};
use chess_core::{move_to_san, parse_uci_move, see, Bitboard, Color, Move, Piece, Position};

use crate::model::{CoachNote, MoveClass};

fn piece_name(p: Piece) -> &'static str {
    match p {
        Piece::Pawn => "pawn",
        Piece::Knight => "knight",
        Piece::Bishop => "bishop",
        Piece::Rook => "rook",
        Piece::Queen => "queen",
        Piece::King => "king",
    }
}

fn attacks_from(pos: &Position, m: Move, piece: Piece, mover: Color) -> Bitboard {
    let to = m.to_sq();
    match piece {
        Piece::Pawn => pawn_attacks(mover, to),
        Piece::Knight => knight_attacks(to),
        Piece::Bishop => bishop_attacks(to, pos.all),
        Piece::Rook => rook_attacks(to, pos.all),
        Piece::Queen => rook_attacks(to, pos.all) | bishop_attacks(to, pos.all),
        Piece::King => king_attacks(to),
    }
}

/// Checks if `reply` forks 2+ valuable or undefended enemy pieces.
fn detects_fork(pos_before_reply: &Position, reply: Move) -> bool {
    let Some((mover, piece)) = pos_before_reply.piece_at(reply.from_sq()) else {
        return false;
    };
    let mut next = pos_before_reply.clone();
    next.make_move(reply);
    let atks = attacks_from(&next, reply, piece, mover);
    let enemy = mover.flip();
    let mut high_value_targets = 0;
    let mut bb = atks & next.colors[enemy.idx()];
    while let Some(sq) = bb.next() {
        if let Some((_, tp)) = next.piece_at(sq) {
            // Target is either higher-value than attacker, King, or undefended by enemy
            let is_undefended = !next.is_square_attacked(sq, enemy);
            if tp != Piece::Pawn && (tp.value_cp() > piece.value_cp() || tp == Piece::King || is_undefended) {
                high_value_targets += 1;
            }
        }
    }
    high_value_targets >= 2
}

/// Checks if a sliding `reply` creates a pin against the enemy King or Queen.
fn detects_pin(pos_before_reply: &Position, reply: Move) -> bool {
    let Some((mover, piece)) = pos_before_reply.piece_at(reply.from_sq()) else {
        return false;
    };
    if !matches!(piece, Piece::Bishop | Piece::Rook | Piece::Queen) {
        return false;
    }
    let mut next = pos_before_reply.clone();
    next.make_move(reply);
    let to = reply.to_sq();
    let enemy = mover.flip();
    let direct_atks = attacks_from(&next, reply, piece, mover) & next.colors[enemy.idx()];

    let mut targets = direct_atks;
    while let Some(front_sq) = targets.next() {
        let Some((_, front_p)) = next.piece_at(front_sq) else {
            continue;
        };
        if front_p == Piece::King || front_p == Piece::Pawn {
            continue;
        }
        // Remove the front piece from occupancy to inspect x-ray behind it
        let xray_occ = Bitboard(next.all.0 & !(1u64 << front_sq.idx()));
        let xray_atks = match piece {
            Piece::Bishop => bishop_attacks(to, xray_occ),
            Piece::Rook => rook_attacks(to, xray_occ),
            Piece::Queen => rook_attacks(to, xray_occ) | bishop_attacks(to, xray_occ),
            _ => Bitboard::EMPTY,
        };
        let behind = Bitboard(xray_atks.0 & !direct_atks.0) & next.colors[enemy.idx()];
        let high_behind = behind & (next.pieces[enemy.idx()][Piece::King.idx()] | next.pieces[enemy.idx()][Piece::Queen.idx()]);
        if high_behind.is_not_empty() {
            return true;
        }
    }
    false
}

pub fn build_coach_note(
    pos_before: &Position,
    played_move: Move,
    played_san: &str,
    best_move_uci: &str,
    best_move_san: &str,
    refutation_uci: Option<&str>,
    class: MoveClass,
    opening_name: Option<&str>,
    mate_mover_best: Option<i32>,
    mate_mover_played: Option<i32>,
    opp_blundered: bool,
) -> CoachNote {
    let mut tags = Vec::new();
    let moved_piece = pos_before
        .piece_at(played_move.from_sq())
        .map(|(_, p)| p)
        .unwrap_or(Piece::Pawn);

    match class {
        MoveClass::Book => {
            let name = opening_name.unwrap_or("Standard Opening Theory");
            tags.push("opening".to_string());
            return CoachNote {
                headline: format!("{played_san} is a book move"),
                detail: format!("Follows established theory in the {name}."),
                tags,
            };
        }
        MoveClass::Forced => {
            tags.push("forced".to_string());
            return CoachNote {
                headline: format!("{played_san} is forced"),
                detail: "Only legal move in the position.".to_string(),
                tags,
            };
        }
        MoveClass::Brilliant => {
            tags.push("sacrifice".to_string());
            tags.push("brilliant".to_string());
            return CoachNote {
                headline: format!("{played_san} is Brilliant!!"),
                detail: format!(
                    "A bold {} sacrifice that maintains the initiative and stands up to deep calculation.",
                    piece_name(moved_piece)
                ),
                tags,
            };
        }
        MoveClass::Great => {
            tags.push("only-move".to_string());
            if opp_blundered {
                tags.push("punishes-blunder".to_string());
                return CoachNote {
                    headline: format!("{played_san} is a Great move!"),
                    detail: "Found the sole critical reply that punishes your opponent's mistake."
                        .to_string(),
                    tags,
                };
            }
            return CoachNote {
                headline: format!("{played_san} is a Great move!"),
                detail: "The only move that preserves a winning edge or saves a difficult position."
                    .to_string(),
                tags,
            };
        }
        MoveClass::Best => {
            if played_move.is_castle() {
                tags.push("king-safety".to_string());
                return CoachNote {
                    headline: format!("{played_san} is the best move"),
                    detail: "Safeguards the king and activates the rook — matches the engine's top choice.".to_string(),
                    tags,
                };
            }
            return CoachNote {
                headline: format!("{played_san} is the best move"),
                detail: "Matches the engine's #1 recommendation.".to_string(),
                tags,
            };
        }
        MoveClass::Excellent => {
            return CoachNote {
                headline: format!("{played_san} is an excellent move"),
                detail: format!("Practically equal to the top engine choice {best_move_san}."),
                tags,
            };
        }
        MoveClass::Good => {
            return CoachNote {
                headline: format!("{played_san} is a good move"),
                detail: format!("Solid choice, though {best_move_san} kept a slightly stronger edge."),
                tags,
            };
        }
        _ => {}
    }

    // For Inaccuracy / Mistake / Blunder / Miss: inspect concrete tactical causes
    if let Some(m) = mate_mover_played {
        if m < 0 {
            tags.push("allows-mate".to_string());
            let ref_txt = refutation_uci
                .and_then(|u| {
                    let mut p = pos_before.clone();
                    p.make_move(played_move);
                    parse_uci_move(&p, u).ok().map(|rm| move_to_san(&p, rm))
                })
                .map(|s| format!(" after {s}"))
                .unwrap_or_default();
            return CoachNote {
                headline: format!("{played_san} allows forced checkmate"),
                detail: format!(
                    "Walks into mate in {}{} — {best_move_san} was required to stay alive.",
                    -m, ref_txt
                ),
                tags,
            };
        }
    }

    if let Some(m) = mate_mover_best {
        if m > 0 {
            tags.push("missed-mate".to_string());
            return CoachNote {
                headline: format!("{played_san} missed a forced checkmate"),
                detail: format!("{best_move_san} initiated a forced mate in {m}."),
                tags,
            };
        }
    }

    let mut pos_after = pos_before.clone();
    pos_after.make_move(played_move);

    if let Some(ref_u) = refutation_uci {
        if let Ok(opp_m) = parse_uci_move(&pos_after, ref_u) {
            let opp_san = move_to_san(&pos_after, opp_m);
            if opp_m.is_capture() {
                if let Some((_, target_p)) = pos_after.piece_at(opp_m.to_sq()) {
                    if see(&pos_after, opp_m) >= 250 {
                        tags.push("hangs-piece".to_string());
                        return CoachNote {
                            headline: format!(
                                "{played_san} hangs a {}",
                                piece_name(target_p)
                            ),
                            detail: format!(
                                "Allows {opp_san}, winning material cleanly. {best_move_san} kept everything defended."
                            ),
                            tags,
                        };
                    }
                }
            }
            if detects_fork(&pos_after, opp_m) {
                tags.push("allows-fork".to_string());
                return CoachNote {
                    headline: format!("{played_san} allows a tactical fork"),
                    detail: format!(
                        "Opponent can reply with {opp_san}, attacking multiple pieces at once. {best_move_san} prevented it."
                    ),
                    tags,
                };
            }
            if detects_pin(&pos_after, opp_m) {
                tags.push("allows-pin".to_string());
                return CoachNote {
                    headline: format!("{played_san} walks into a pin"),
                    detail: format!(
                        "Opponent's {opp_san} pins a key piece to a higher-value target. {best_move_san} was safer."
                    ),
                    tags,
                };
            }
        }
    }

    // Check if best_move_uci itself won material or delivered a fork
    if let Ok(best_m) = parse_uci_move(pos_before, best_move_uci) {
        if best_m.is_capture() && see(pos_before, best_m) >= 250 {
            tags.push("missed-win".to_string());
            return CoachNote {
                headline: format!("{played_san} missed winning material"),
                detail: format!("{best_move_san} won significant material directly."),
                tags,
            };
        }
        if detects_fork(pos_before, best_m) {
            tags.push("missed-fork".to_string());
            return CoachNote {
                headline: format!("{played_san} missed a strong fork"),
                detail: format!("{best_move_san} would have forked multiple enemy pieces."),
                tags,
            };
        }
    }

    let label = match class {
        MoveClass::Miss => "missed a critical chance",
        MoveClass::Inaccuracy => "is an inaccuracy",
        MoveClass::Mistake => "is a mistake",
        _ => "is a blunder",
    };

    CoachNote {
        headline: format!("{played_san} {label}"),
        detail: format!("Best move was {best_move_san}. Click 'Show Moves' to inspect the continuation."),
        tags,
    }
}
