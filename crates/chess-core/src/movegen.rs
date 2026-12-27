use crate::attacks::{
    between, bishop_attacks, king_attacks, knight_attacks, line, pawn_attacks, rook_attacks,
};
use crate::position::Position;
use crate::types::{sq, Bitboard, CastlingRights, Color, Move, Piece, Square};

pub const MAX_MOVES: usize = 256;

#[derive(Clone, Debug)]
pub struct MoveList {
    moves: [Move; MAX_MOVES],
    len: usize,
}

impl Default for MoveList {
    fn default() -> Self {
        Self::new()
    }
}

impl MoveList {
    #[inline(always)]
    pub fn new() -> Self {
        Self {
            moves: [Move::NULL; MAX_MOVES],
            len: 0,
        }
    }

    #[inline(always)]
    pub fn push(&mut self, m: Move) {
        debug_assert!(self.len < MAX_MOVES);
        self.moves[self.len] = m;
        self.len += 1;
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline(always)]
    pub fn as_slice(&self) -> &[Move] {
        &self.moves[..self.len]
    }

    #[inline(always)]
    pub fn as_mut_slice(&mut self) -> &mut [Move] {
        &mut self.moves[..self.len]
    }
}

struct CheckPinInfo {
    king_sq: Square,
    checkers: Bitboard,
    pinned: Bitboard,
}

#[inline]
fn compute_check_pin(pos: &Position, us: Color) -> CheckPinInfo {
    let them = us.flip();
    let king_sq = pos.king_sq(us);
    let checkers = pos.attackers_to(king_sq, them, pos.all);

    let enemies = &pos.pieces[them.idx()];
    let pinners_mask = (rook_attacks(king_sq, Bitboard::EMPTY)
        & (enemies[Piece::Rook.idx()] | enemies[Piece::Queen.idx()]))
        | (bishop_attacks(king_sq, Bitboard::EMPTY)
            & (enemies[Piece::Bishop.idx()] | enemies[Piece::Queen.idx()]));

    let mut pinned = Bitboard::EMPTY;
    let mut pinners = pinners_mask;
    while let Some(pinner_sq) = pinners.next() {
        let btw = between(king_sq, pinner_sq) & pos.all;
        if btw.count() == 1 {
            pinned |= btw & pos.colors[us.idx()];
        }
    }

    CheckPinInfo {
        king_sq,
        checkers,
        pinned,
    }
}

#[inline]
fn is_ep_king_safe(pos: &Position, us: Color, king_sq: Square, from_sq: Square, to_sq: Square) -> bool {
    let them = us.flip();
    let cap_sq = match us {
        Color::White => Square::new(to_sq.0 - 8),
        Color::Black => Square::new(to_sq.0 + 8),
    };
    let new_occ = (pos.all ^ from_sq.bb() ^ cap_sq.bb()) | to_sq.bb();
    let enemies = &pos.pieces[them.idx()];
    (pawn_attacks(us, king_sq) & (enemies[Piece::Pawn.idx()] & !cap_sq.bb())).is_empty()
        && (knight_attacks(king_sq) & enemies[Piece::Knight.idx()]).is_empty()
        && (king_attacks(king_sq) & enemies[Piece::King.idx()]).is_empty()
        && (bishop_attacks(king_sq, new_occ)
            & (enemies[Piece::Bishop.idx()] | enemies[Piece::Queen.idx()]))
        .is_empty()
        && (rook_attacks(king_sq, new_occ)
            & (enemies[Piece::Rook.idx()] | enemies[Piece::Queen.idx()]))
        .is_empty()
}

#[inline]
fn push_promotions(list: &mut MoveList, from: Square, to: Square, is_capture: bool) {
    for p in Piece::PROMOTABLE {
        list.push(Move::new(from, to, Move::promo_flag(p, is_capture)));
    }
}

pub fn generate_legal(pos: &Position, list: &mut MoveList) {
    generate_inner::<false>(pos, list);
}

/// Generates legal captures & promotions, and when `in_check` is true generates ALL legal
/// check evasions (including quiet evasions!) for sound Quiescence Search.
pub fn generate_captures_and_evasions(pos: &Position, list: &mut MoveList) {
    generate_inner::<true>(pos, list);
}

fn generate_inner<const QUIESCE: bool>(pos: &Position, list: &mut MoveList) {
    let us = pos.side;
    let them = us.flip();
    let info = compute_check_pin(pos, us);
    let in_check = info.checkers.is_not_empty();
    let quiet_allowed = !QUIESCE || in_check;

    let our_occ = pos.colors[us.idx()];
    let their_occ = pos.colors[them.idx()];
    let occ_no_king = pos.all ^ info.king_sq.bb();

    // 1. King moves (always legal if destination not attacked with our king removed)
    let mut king_targets = king_attacks(info.king_sq) & !our_occ;
    if !quiet_allowed {
        king_targets &= their_occ;
    }
    while let Some(to) = king_targets.next() {
        if !pos.is_square_attacked_occ(to, them, occ_no_king) {
            let flags = if their_occ.contains(to) {
                Move::CAPTURE
            } else {
                Move::QUIET
            };
            list.push(Move::new(info.king_sq, to, flags));
        }
    }

    // Castling (only when not in check and quiet moves are allowed)
    if !in_check && quiet_allowed {
        match us {
            Color::White => {
                if pos.castling.has(CastlingRights::WK)
                    && (pos.all.0 & (sq::F1.bb().0 | sq::G1.bb().0)) == 0
                    && !pos.is_square_attacked(sq::F1, them)
                    && !pos.is_square_attacked(sq::G1, them)
                {
                    list.push(Move::new(sq::E1, sq::G1, Move::KING_CASTLE));
                }
                if pos.castling.has(CastlingRights::WQ)
                    && (pos.all.0 & (sq::B1.bb().0 | sq::C1.bb().0 | sq::D1.bb().0)) == 0
                    && !pos.is_square_attacked(sq::D1, them)
                    && !pos.is_square_attacked(sq::C1, them)
                {
                    list.push(Move::new(sq::E1, sq::C1, Move::QUEEN_CASTLE));
                }
            }
            Color::Black => {
                if pos.castling.has(CastlingRights::BK)
                    && (pos.all.0 & (sq::F8.bb().0 | sq::G8.bb().0)) == 0
                    && !pos.is_square_attacked(sq::F8, them)
                    && !pos.is_square_attacked(sq::G8, them)
                {
                    list.push(Move::new(sq::E8, sq::G8, Move::KING_CASTLE));
                }
                if pos.castling.has(CastlingRights::BQ)
                    && (pos.all.0 & (sq::B8.bb().0 | sq::C8.bb().0 | sq::D8.bb().0)) == 0
                    && !pos.is_square_attacked(sq::D8, them)
                    && !pos.is_square_attacked(sq::C8, them)
                {
                    list.push(Move::new(sq::E8, sq::C8, Move::QUEEN_CASTLE));
                }
            }
        }
    }

    // Double check: only king moves are legal
    if info.checkers.count() > 1 {
        return;
    }

    // Non-king target mask: if single check, must capture checker or block ray
    let target_mask = if in_check {
        let checker_sq = info.checkers.lsb();
        between(info.king_sq, checker_sq) | checker_sq.bb()
    } else {
        !our_occ
    };

    let mut piece_mask = target_mask & !our_occ;
    if !quiet_allowed {
        piece_mask &= their_occ;
    }

    // 2. Pawns
    let pawns = pos.pieces[us.idx()][Piece::Pawn.idx()];
    let empty = !pos.all;
    let promo_rank = Bitboard(if us == Color::White {
        Bitboard::RANK_8
    } else {
        Bitboard::RANK_1
    });

    // Single pushes, double pushes, promotions
    let mut p_bb = pawns;
    while let Some(from) = p_bb.next() {
        let pin_ray = if info.pinned.contains(from) {
            line(info.king_sq, from)
        } else {
            Bitboard::ALL
        };

        let one_step = match us {
            Color::White => Square::new(from.0 + 8),
            Color::Black => Square::new(from.0 - 8),
        };

        if empty.contains(one_step) {
            let is_promo = promo_rank.contains(one_step);
            if target_mask.contains(one_step) && pin_ray.contains(one_step) {
                if is_promo {
                    push_promotions(list, from, one_step, false);
                } else if quiet_allowed {
                    list.push(Move::new(from, one_step, Move::QUIET));
                }
            }
            if !is_promo && quiet_allowed {
                let start_rank = if us == Color::White { 1 } else { 6 };
                if from.rank() == start_rank {
                    let two_step = match us {
                        Color::White => Square::new(from.0 + 16),
                        Color::Black => Square::new(from.0 - 16),
                    };
                    if empty.contains(two_step)
                        && target_mask.contains(two_step)
                        && pin_ray.contains(two_step)
                    {
                        list.push(Move::new(from, two_step, Move::DOUBLE_PUSH));
                    }
                }
            }
        }

        // Pawn captures
        let mut caps = pawn_attacks(us, from) & their_occ & target_mask & pin_ray;
        while let Some(to) = caps.next() {
            if promo_rank.contains(to) {
                push_promotions(list, from, to, true);
            } else {
                list.push(Move::new(from, to, Move::CAPTURE));
            }
        }
    }

    // En passant
    if let Some(ep_sq) = pos.ep_square {
        let cap_sq = match us {
            Color::White => Square::new(ep_sq.0 - 8),
            Color::Black => Square::new(ep_sq.0 + 8),
        };
        // Legal when not in check, OR when EP captures the single checking pawn / blocks check
        if !in_check || info.checkers.contains(cap_sq) || target_mask.contains(ep_sq) {
            let mut ep_pawns = pawn_attacks(them, ep_sq) & pawns;
            while let Some(from) = ep_pawns.next() {
                if is_ep_king_safe(pos, us, info.king_sq, from, ep_sq) {
                    list.push(Move::new(from, ep_sq, Move::EN_PASSANT));
                }
            }
        }
    }

    // 3. Knights (pinned knight can never move)
    let mut knights = pos.pieces[us.idx()][Piece::Knight.idx()] & !info.pinned;
    while let Some(from) = knights.next() {
        let mut atks = knight_attacks(from) & piece_mask;
        while let Some(to) = atks.next() {
            let flags = if their_occ.contains(to) {
                Move::CAPTURE
            } else {
                Move::QUIET
            };
            list.push(Move::new(from, to, flags));
        }
    }

    // 4. Bishops
    let mut bishops = pos.pieces[us.idx()][Piece::Bishop.idx()];
    while let Some(from) = bishops.next() {
        let pin_ray = if info.pinned.contains(from) {
            line(info.king_sq, from)
        } else {
            Bitboard::ALL
        };
        let mut atks = bishop_attacks(from, pos.all) & piece_mask & pin_ray;
        while let Some(to) = atks.next() {
            let flags = if their_occ.contains(to) {
                Move::CAPTURE
            } else {
                Move::QUIET
            };
            list.push(Move::new(from, to, flags));
        }
    }

    // 5. Rooks
    let mut rooks = pos.pieces[us.idx()][Piece::Rook.idx()];
    while let Some(from) = rooks.next() {
        let pin_ray = if info.pinned.contains(from) {
            line(info.king_sq, from)
        } else {
            Bitboard::ALL
        };
        let mut atks = rook_attacks(from, pos.all) & piece_mask & pin_ray;
        while let Some(to) = atks.next() {
            let flags = if their_occ.contains(to) {
                Move::CAPTURE
            } else {
                Move::QUIET
            };
            list.push(Move::new(from, to, flags));
        }
    }

    // 6. Queens
    let mut queens = pos.pieces[us.idx()][Piece::Queen.idx()];
    while let Some(from) = queens.next() {
        let pin_ray = if info.pinned.contains(from) {
            line(info.king_sq, from)
        } else {
            Bitboard::ALL
        };
        let mut atks = (rook_attacks(from, pos.all) | bishop_attacks(from, pos.all))
            & piece_mask
            & pin_ray;
        while let Some(to) = atks.next() {
            let flags = if their_occ.contains(to) {
                Move::CAPTURE
            } else {
                Move::QUIET
            };
            list.push(Move::new(from, to, flags));
        }
    }
}
