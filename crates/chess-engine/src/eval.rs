use chess_core::attacks::{bishop_attacks, king_attacks, knight_attacks, pawn_attacks, rook_attacks};
use chess_core::{Bitboard, Color, Piece, Position, Square};

pub trait Evaluator: Send + Sync {
    /// Returns static evaluation in centipawns from the perspective of `pos.side`.
    fn evaluate(&self, pos: &Position) -> i32;
}

/// Tapered PeSTO-inspired Hand-Crafted Evaluation with mobility, pawn structure,
/// open rook files, bishop pair, and king safety.
pub struct HceEval;

// Piece-Square Tables indexed from White's perspective with rank 7 at top (index 0..8 = rank 8, 56..64 = rank 1).
#[inline(always)]
const fn pst_idx(sq: Square, color: Color) -> usize {
    let r = sq.rank() as usize;
    let f = sq.file() as usize;
    let table_r = match color {
        Color::White => 7 - r,
        Color::Black => r,
    };
    table_r * 8 + f
}

const MG_VAL: [i32; 6] = [82, 337, 365, 477, 1025, 0];
const EG_VAL: [i32; 6] = [94, 281, 297, 512, 936, 0];
const PHASE_WEIGHT: [i32; 6] = [0, 1, 1, 2, 4, 0];

#[rustfmt::skip]
const MG_PAWN: [i32; 64] = [
      0,   0,   0,   0,   0,   0,  0,   0,
     98, 134,  61,  95,  68, 126, 34, -11,
     -6,   7,  26,  31,  65,  56, 25, -20,
    -14,  13,   6,  21,  23,  12, 17, -23,
    -27,  -2,  -5,  12,  17,   6, 10, -25,
    -26,  -4,  -4, -10,   3,   3, 33, -12,
    -35,  -1, -20, -23, -15,  24, 38, -22,
      0,   0,   0,   0,   0,   0,  0,   0,
];

#[rustfmt::skip]
const EG_PAWN: [i32; 64] = [
      0,   0,   0,   0,   0,   0,   0,   0,
    178, 173, 158, 134, 147, 132, 165, 187,
     94, 100,  85,  67,  56,  53,  82,  84,
     32,  24,  13,   5,  -2,   4,  17,  17,
     13,   9,  -3,  -7,  -7,  -8,   3,  -1,
      4,   7,  -6,   1,   0,  -5,  -1,  -8,
     13,   8,   8,  10,  13,   0,   2,  -7,
      0,   0,   0,   0,   0,   0,   0,   0,
];

#[rustfmt::skip]
const MG_KNIGHT: [i32; 64] = [
    -167, -89, -34, -49,  61, -97, -15, -107,
     -73, -41,  72,  36,  23,  62,   7,  -17,
     -47,  60,  37,  65,  84, 129,  73,   44,
      -9,  17,  19,  53,  37,  69,  18,   22,
     -13,   4,  16,  13,  28,  19,  21,   -8,
     -23,  -9,  12,  10,  19,  17,  25,  -16,
     -29, -53, -12,  -3,  -1,  18, -14,  -19,
    -105, -21, -58, -33, -17, -28, -19,  -23,
];

#[rustfmt::skip]
const EG_KNIGHT: [i32; 64] = [
    -58, -38, -13, -28, -31, -27, -63, -99,
    -25,  -8, -25,  -2,  -9, -25, -24, -52,
    -24, -20,  10,   9,  -1,  -9, -19, -41,
    -17,   3,  22,  22,  22,  11,   8, -18,
    -18,  -6,  16,  25,  16,  17,   4, -18,
    -23,  -3,  -1,  15,  10,  -3, -20, -22,
    -42, -20, -10,  -5,  -2, -20, -23, -44,
    -29, -51, -23, -15, -22, -18, -50, -64,
];

#[rustfmt::skip]
const MG_BISHOP: [i32; 64] = [
    -29,   4, -82, -37, -25, -42,   7,  -8,
    -26,  16, -18, -13,  30,  59,  18, -47,
    -16,  37,  43,  40,  35,  50,  37,  -2,
     -4,   5,  19,  50,  37,  37,   7,  -2,
     -6,  13,  13,  26,  34,  12,  10,   4,
      0,  15,  15,  15,  14,  27,  18,  10,
      4,  15,  16,   0,   7,  21,  33,   1,
    -33,  -3, -14, -21, -13, -12, -39, -21,
];

#[rustfmt::skip]
const EG_BISHOP: [i32; 64] = [
    -14, -21, -11,  -8, -7,  -9, -17, -24,
     -8,  -4,   7, -12, -3, -13,  -4, -14,
      2,  -8,   0,  -1, -2,   6,   0,   4,
     -3,   9,  12,   9, 14,  10,   3,   2,
     -6,   3,  13,  19,  7,  10,  -3,  -9,
    -12,  -3,   8,  10, 13,   3,  -7, -15,
    -14, -18,  -7,  -1,  4,  -9, -15, -27,
    -23,  -9, -23,  -5, -9, -16,  -5, -17,
];

#[rustfmt::skip]
const MG_ROOK: [i32; 64] = [
     32,  42,  32,  51, 63,  9,  31,  43,
     27,  32,  58,  62, 80, 67,  26,  44,
     -5,  19,  26,  36, 17, 45,  61,  16,
    -24, -11,   7,  26, 24, 35,  -8, -20,
    -36, -26, -12,  -1,  9, -7,   6, -23,
    -45, -25, -16, -17,  3,  0,  -5, -33,
    -44, -16, -20,  -9, -1, 11,  -6, -71,
    -19, -13,   1,  17, 16,  7, -37, -26,
];

#[rustfmt::skip]
const EG_ROOK: [i32; 64] = [
    13, 10, 18, 15, 12,  12,   8,   5,
    11, 13, 13, 11, -3,   3,   8,   3,
     7,  7,  7,  5,  4,  -3,  -5,  -3,
     4,  3, 13,  1,  2,   1,  -1,   2,
     3,  5,  8,  4, -5,  -6,  -8, -11,
    -4,  0, -5, -1, -7, -12,  -8, -16,
    -6, -6,  0,  2, -9,  -9, -11,  -3,
    -9,  2,  3, -1, -5, -13,   4, -20,
];

#[rustfmt::skip]
const MG_QUEEN: [i32; 64] = [
    -28,   0,  29,  12,  59,  44,  43,  45,
    -24, -39,  -5,   1, -16,  57,  28,  54,
    -13, -17,   7,   8,  29,  56,  47,  57,
    -27, -27, -16, -16,  -1,  17,  -2,   1,
     -9, -26,  -9, -10,  -2,  -4,   3,  -3,
    -14,   2, -11,  -2,  -5,   2,  14,   5,
    -35,  -8,  11,   2,   8,  15,  -3,   1,
     -1, -18,  -9,  10, -15, -25, -31, -50,
];

#[rustfmt::skip]
const EG_QUEEN: [i32; 64] = [
     -9,  22,  22,  27,  27,  19,  10,  20,
    -17,  20,  32,  41,  58,  25,  30,   0,
    -20,   6,   9,  49,  47,  35,  19,   9,
      3,  22,  24,  45,  57,  40,  57,  36,
    -18,  28,  19,  47,  31,  34,  39,  23,
    -16, -27,  15,   6,   9,  17,  10,   5,
    -22, -23, -30, -16, -16, -23, -36, -32,
    -33, -28, -22, -43,  -5, -32, -20, -41,
];

#[rustfmt::skip]
const MG_KING: [i32; 64] = [
    -65,  23,  16, -15, -56, -34,   2,  13,
     29,  -1, -20,  -7,  -8,  -4, -38, -29,
     -9,  24,   2, -16, -20,   6,  22, -22,
    -17, -20, -12, -27, -30, -25, -14, -36,
    -49,  -1, -27, -39, -46, -44, -33, -51,
    -14, -14, -22, -46, -44, -30, -15, -27,
      1,   7,  -8, -64, -43, -16,   9,   8,
    -15,  36,  12, -54,   8, -28,  24,  14,
];

#[rustfmt::skip]
const EG_KING: [i32; 64] = [
    -74, -35, -18, -18, -11,  15,   4, -17,
    -12,  17,  14,  17,  17,  38,  23,  11,
     10,  17,  23,  15,  20,  45,  44,  13,
     -8,  22,  24,  27,  26,  33,  26,   3,
    -18,  -4,  21,  24,  27,  23,   9, -11,
    -19,  -3,  11,  21,  23,  16,   7,  -9,
    -27, -11,   4,  13,  14,   4,  -5, -17,
    -53, -33, -21, -11, -28, -14, -24, -43,
];

const MG_TABLES: [&[i32; 64]; 6] = [
    &MG_PAWN, &MG_KNIGHT, &MG_BISHOP, &MG_ROOK, &MG_QUEEN, &MG_KING,
];
const EG_TABLES: [&[i32; 64]; 6] = [
    &EG_PAWN, &EG_KNIGHT, &EG_BISHOP, &EG_ROOK, &EG_QUEEN, &EG_KING,
];

const FILE_MASKS: [u64; 8] = [
    Bitboard::FILE_A,
    Bitboard::FILE_A << 1,
    Bitboard::FILE_A << 2,
    Bitboard::FILE_A << 3,
    Bitboard::FILE_A << 4,
    Bitboard::FILE_A << 5,
    Bitboard::FILE_A << 6,
    Bitboard::FILE_H,
];

const ADJACENT_FILES: [u64; 8] = [
    FILE_MASKS[1],
    FILE_MASKS[0] | FILE_MASKS[2],
    FILE_MASKS[1] | FILE_MASKS[3],
    FILE_MASKS[2] | FILE_MASKS[4],
    FILE_MASKS[3] | FILE_MASKS[5],
    FILE_MASKS[4] | FILE_MASKS[6],
    FILE_MASKS[5] | FILE_MASKS[7],
    FILE_MASKS[6],
];

const PASSED_BONUS_EG: [i32; 8] = [0, 8, 16, 28, 48, 82, 130, 0];
const PASSED_BONUS_MG: [i32; 8] = [0, 2, 6, 12, 22, 42, 70, 0];

fn passed_span(color: Color, sq: Square) -> u64 {
    let f = sq.file() as usize;
    let r = sq.rank();
    let files = FILE_MASKS[f] | ADJACENT_FILES[f];
    let ranks_ahead = match color {
        Color::White => !0u64 << ((r + 1) * 8),
        Color::Black => {
            if r == 0 {
                0
            } else {
                (1u64 << (r * 8)) - 1
            }
        }
    };
    files & ranks_ahead
}

impl Evaluator for HceEval {
    fn evaluate(&self, pos: &Position) -> i32 {
        let mut mg = [0i32; 2];
        let mut eg = [0i32; 2];
        let mut phase = 0i32;

        for color in [Color::White, Color::Black] {
            let ci = color.idx();
            let them = color.flip();
            let our_pawns = pos.pieces[ci][Piece::Pawn.idx()];
            let their_pawns = pos.pieces[them.idx()][Piece::Pawn.idx()];
            let our_occ = pos.colors[ci];
            let pawn_atk_mask = if them == Color::White {
                ((their_pawns.0 & !Bitboard::FILE_A) << 7)
                    | ((their_pawns.0 & !Bitboard::FILE_H) << 9)
            } else {
                ((their_pawns.0 & !Bitboard::FILE_H) >> 7)
                    | ((their_pawns.0 & !Bitboard::FILE_A) >> 9)
            };
            let safe_mobility_mask = !our_occ & !Bitboard(pawn_atk_mask);

            let their_king_sq = pos.king_sq(them);
            let king_zone = king_attacks(their_king_sq) | their_king_sq.bb();
            let mut king_attack_units = 0i32;

            for piece in Piece::ALL {
                let pi = piece.idx();
                let mut bb = pos.pieces[ci][pi];
                while let Some(sq) = bb.next() {
                    let idx = pst_idx(sq, color);
                    mg[ci] += MG_VAL[pi] + MG_TABLES[pi][idx];
                    eg[ci] += EG_VAL[pi] + EG_TABLES[pi][idx];
                    phase += PHASE_WEIGHT[pi];

                    match piece {
                        Piece::Pawn => {
                            let f = sq.file() as usize;
                            // Doubled pawn penalty
                            if (our_pawns.0 & FILE_MASKS[f]).count_ones() > 1 {
                                mg[ci] -= 10;
                                eg[ci] -= 16;
                            }
                            // Isolated pawn penalty
                            if (our_pawns.0 & ADJACENT_FILES[f]) == 0 {
                                mg[ci] -= 12;
                                eg[ci] -= 14;
                            }
                            // Passed pawn bonus
                            let span = passed_span(color, sq);
                            if (their_pawns.0 & span) == 0 {
                                let adv = match color {
                                    Color::White => sq.rank() as usize,
                                    Color::Black => (7 - sq.rank()) as usize,
                                };
                                mg[ci] += PASSED_BONUS_MG[adv];
                                eg[ci] += PASSED_BONUS_EG[adv];
                            }
                        }
                        Piece::Knight => {
                            let atk = knight_attacks(sq);
                            let mob = (atk & safe_mobility_mask).count() as i32;
                            mg[ci] += (mob - 4) * 4;
                            eg[ci] += (mob - 4) * 4;
                            if (atk & king_zone).is_not_empty() {
                                king_attack_units += 2;
                            }
                        }
                        Piece::Bishop => {
                            let atk = bishop_attacks(sq, pos.all);
                            let mob = (atk & safe_mobility_mask).count() as i32;
                            mg[ci] += (mob - 6) * 4;
                            eg[ci] += (mob - 6) * 5;
                            if (atk & king_zone).is_not_empty() {
                                king_attack_units += 2;
                            }
                        }
                        Piece::Rook => {
                            let atk = rook_attacks(sq, pos.all);
                            let mob = (atk & safe_mobility_mask).count() as i32;
                            mg[ci] += (mob - 7) * 2;
                            eg[ci] += (mob - 7) * 4;
                            let f = sq.file() as usize;
                            if (our_pawns.0 & FILE_MASKS[f]) == 0 {
                                if (their_pawns.0 & FILE_MASKS[f]) == 0 {
                                    mg[ci] += 26;
                                    eg[ci] += 18;
                                } else {
                                    mg[ci] += 14;
                                    eg[ci] += 10;
                                }
                            }
                            let seventh = if color == Color::White { 6 } else { 1 };
                            if sq.rank() == seventh {
                                mg[ci] += 18;
                                eg[ci] += 24;
                            }
                            if (atk & king_zone).is_not_empty() {
                                king_attack_units += 3;
                            }
                        }
                        Piece::Queen => {
                            let atk = rook_attacks(sq, pos.all) | bishop_attacks(sq, pos.all);
                            let mob = (atk & safe_mobility_mask).count() as i32;
                            mg[ci] += mob - 14;
                            eg[ci] += (mob - 14) * 2;
                            if (atk & king_zone).is_not_empty() {
                                king_attack_units += 5;
                            }
                        }
                        Piece::King => {
                            // Pawn shield in middlegame
                            let shield_rank = match color {
                                Color::White if sq.rank() <= 2 => Some(sq.rank() + 1),
                                Color::Black if sq.rank() >= 5 => Some(sq.rank() - 1),
                                _ => None,
                            };
                            if let Some(sr) = shield_rank {
                                let f = sq.file() as usize;
                                let shield_files = FILE_MASKS[f] | ADJACENT_FILES[f];
                                let rank_mask = 0xFFu64 << (sr * 8);
                                let shield_cnt = (our_pawns.0 & shield_files & rank_mask).count_ones() as i32;
                                mg[ci] += shield_cnt * 12;
                            }
                        }
                    }
                }
            }

            // Bishop pair
            if pos.pieces[ci][Piece::Bishop.idx()].count() >= 2 {
                mg[ci] += 28;
                eg[ci] += 42;
            }

            // Non-linear king attack danger
            if king_attack_units >= 4 {
                mg[ci] += (king_attack_units * king_attack_units).min(180);
            }
            let _ = pawn_attacks;
        }

        let us = pos.side.idx();
        let them = pos.side.flip().idx();
        let mg_score = mg[us] - mg[them] + 12; // small tempo bonus
        let eg_score = eg[us] - eg[them] + 8;

        let clamped_phase = phase.clamp(0, 24);
        (mg_score * clamped_phase + eg_score * (24 - clamped_phase)) / 24
    }
}
