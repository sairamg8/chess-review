use crate::attacks::{bishop_attacks, king_attacks, knight_attacks, pawn_attacks, rook_attacks};
use crate::position::Position;
use crate::types::{Bitboard, Color, Move, Piece, Square};

/// Standard SEE piece values (centipawns).
#[inline(always)]
pub const fn see_value(p: Piece) -> i32 {
    match p {
        Piece::Pawn => 100,
        Piece::Knight => 300,
        Piece::Bishop => 310,
        Piece::Rook => 500,
        Piece::Queen => 900,
        Piece::King => 20_000,
    }
}

fn all_attackers_to(pos: &Position, sq: Square, occ: Bitboard) -> Bitboard {
    let wp = pos.pieces[Color::White.idx()][Piece::Pawn.idx()];
    let bp = pos.pieces[Color::Black.idx()][Piece::Pawn.idx()];
    let knights = pos.pieces[0][Piece::Knight.idx()] | pos.pieces[1][Piece::Knight.idx()];
    let kings = pos.pieces[0][Piece::King.idx()] | pos.pieces[1][Piece::King.idx()];
    let diags = pos.pieces[0][Piece::Bishop.idx()]
        | pos.pieces[1][Piece::Bishop.idx()]
        | pos.pieces[0][Piece::Queen.idx()]
        | pos.pieces[1][Piece::Queen.idx()];
    let orthos = pos.pieces[0][Piece::Rook.idx()]
        | pos.pieces[1][Piece::Rook.idx()]
        | pos.pieces[0][Piece::Queen.idx()]
        | pos.pieces[1][Piece::Queen.idx()];

    (pawn_attacks(Color::Black, sq) & wp)
        | (pawn_attacks(Color::White, sq) & bp)
        | (knight_attacks(sq) & knights)
        | (king_attacks(sq) & kings)
        | (bishop_attacks(sq, occ) & diags)
        | (rook_attacks(sq, occ) & orthos)
}

fn least_valuable_attacker(
    pos: &Position,
    attackers: Bitboard,
    side: Color,
) -> Option<(Piece, Square)> {
    let side_bb = pos.colors[side.idx()];
    for p in Piece::ALL {
        let bb = attackers & pos.pieces[side.idx()][p.idx()] & side_bb;
        if bb.is_not_empty() {
            return Some((p, bb.lsb()));
        }
    }
    None
}

/// Static Exchange Evaluation: net material gain (centipawns) for the mover
/// if `m` is played and both sides capture greedily on `m.to_sq()`.
pub fn see(pos: &Position, m: Move) -> i32 {
    let from = m.from_sq();
    let to = m.to_sq();
    let Some((us, moving_piece)) = pos.piece_at(from) else {
        return 0;
    };

    let mut gain = [0i32; 32];
    let mut depth = 0usize;

    let captured_val = if m.is_en_passant() {
        see_value(Piece::Pawn)
    } else if let Some((_, cap)) = pos.piece_at(to) {
        see_value(cap)
    } else {
        0
    };

    let promo_piece = m.promotion();
    let promo_delta = promo_piece.map(|p| see_value(p) - see_value(Piece::Pawn)).unwrap_or(0);
    let mut piece_on_to = promo_piece.unwrap_or(moving_piece);

    gain[0] = captured_val + promo_delta;

    let mut occ = pos.all ^ from.bb();
    if m.is_en_passant() {
        let cap_sq = match us {
            Color::White => Square::new(to.0 - 8),
            Color::Black => Square::new(to.0 + 8),
        };
        occ ^= cap_sq.bb();
    }
    occ |= to.bb();

    let diag_sliders = pos.pieces[0][Piece::Bishop.idx()]
        | pos.pieces[1][Piece::Bishop.idx()]
        | pos.pieces[0][Piece::Queen.idx()]
        | pos.pieces[1][Piece::Queen.idx()];
    let ortho_sliders = pos.pieces[0][Piece::Rook.idx()]
        | pos.pieces[1][Piece::Rook.idx()]
        | pos.pieces[0][Piece::Queen.idx()]
        | pos.pieces[1][Piece::Queen.idx()];

    let mut attackers = all_attackers_to(pos, to, occ) & occ;
    let mut side = us.flip();

    loop {
        let Some((atk_piece, atk_sq)) = least_valuable_attacker(pos, attackers, side) else {
            break;
        };
        depth += 1;
        if depth >= 31 {
            break;
        }
        gain[depth] = see_value(piece_on_to) - gain[depth - 1];

        // Pruning if standing pat is already strictly better for both sides
        if (-gain[depth - 1]).max(gain[depth]) < 0 {
            break;
        }

        piece_on_to = atk_piece;
        occ ^= atk_sq.bb();

        // Reveal x-ray diagonal/orthogonal sliders behind atk_sq
        if matches!(atk_piece, Piece::Pawn | Piece::Bishop | Piece::Queen) {
            attackers |= bishop_attacks(to, occ) & diag_sliders;
        }
        if matches!(atk_piece, Piece::Rook | Piece::Queen) {
            attackers |= rook_attacks(to, occ) & ortho_sliders;
        }
        attackers &= occ;
        side = side.flip();
    }

    while depth > 0 {
        depth -= 1;
        gain[depth] = -((-gain[depth]).max(gain[depth + 1]));
    }

    gain[0]
}

#[inline(always)]
pub fn see_ge(pos: &Position, m: Move, threshold: i32) -> bool {
    see(pos, m) >= threshold
}
