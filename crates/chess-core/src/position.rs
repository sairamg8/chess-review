use crate::attacks::{
    bishop_attacks, king_attacks, knight_attacks, pawn_attacks, rook_attacks,
};
use crate::movegen::MoveList;
use crate::types::{sq, Bitboard, CastlingRights, Color, Move, Piece, Square};
use crate::zobrist;

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub enum GameStatus {
    Ongoing,
    Checkmate(Color), // Winner
    Stalemate,
    DrawFiftyMove,
    DrawRepetition,
    DrawInsufficientMaterial,
}

#[derive(Copy, Clone, Debug)]
pub struct UndoInfo {
    pub captured: Option<Piece>,
    pub castling: CastlingRights,
    pub ep_square: Option<Square>,
    pub ep_hashed: bool,
    pub halfmove_clock: u16,
    pub zobrist: u64,
    pub irreversible_ply: usize,
}

#[derive(Copy, Clone, Debug)]
pub struct NullUndo {
    pub ep_square: Option<Square>,
    pub ep_hashed: bool,
    pub halfmove_clock: u16,
    pub zobrist: u64,
    pub irreversible_ply: usize,
}

#[derive(Clone, Debug)]
pub struct Position {
    pub pieces: [[Bitboard; 6]; 2],
    pub colors: [Bitboard; 2],
    pub all: Bitboard,
    pub mailbox: [Option<(Color, Piece)>; 64],
    pub side: Color,
    pub castling: CastlingRights,
    pub ep_square: Option<Square>,
    pub ep_hashed: bool,
    pub halfmove_clock: u16,
    pub fullmove_number: u16,
    pub zobrist: u64,
    pub history: Vec<u64>,
    pub irreversible_ply: usize,
}

impl Position {
    pub const STARTPOS_FEN: &'static str =
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    pub fn empty() -> Self {
        Self {
            pieces: [[Bitboard::EMPTY; 6]; 2],
            colors: [Bitboard::EMPTY; 2],
            all: Bitboard::EMPTY,
            mailbox: [None; 64],
            side: Color::White,
            castling: CastlingRights(0),
            ep_square: None,
            ep_hashed: false,
            halfmove_clock: 0,
            fullmove_number: 1,
            zobrist: 0,
            history: Vec::with_capacity(256),
            irreversible_ply: 0,
        }
    }

    pub fn startpos() -> Self {
        Self::from_fen(Self::STARTPOS_FEN).expect("valid startpos fen")
    }

    #[inline(always)]
    pub fn king_sq(&self, color: Color) -> Square {
        self.pieces[color.idx()][Piece::King.idx()].lsb()
    }

    #[inline(always)]
    pub fn piece_at(&self, sq: Square) -> Option<(Color, Piece)> {
        self.mailbox[sq.idx()]
    }

    #[inline(always)]
    pub fn non_pawn_material(&self, color: Color) -> i32 {
        let p = &self.pieces[color.idx()];
        (p[Piece::Knight.idx()].count() as i32) * 320
            + (p[Piece::Bishop.idx()].count() as i32) * 330
            + (p[Piece::Rook.idx()].count() as i32) * 500
            + (p[Piece::Queen.idx()].count() as i32) * 900
    }

    #[inline(always)]
    pub fn has_pawn_on_7th(&self, color: Color) -> bool {
        let rank7 = match color {
            Color::White => Bitboard(Bitboard::RANK_7),
            Color::Black => Bitboard(Bitboard::RANK_2),
        };
        (self.pieces[color.idx()][Piece::Pawn.idx()] & rank7).is_not_empty()
    }

    #[inline(always)]
    pub fn is_square_attacked(&self, sq: Square, by: Color) -> bool {
        self.is_square_attacked_occ(sq, by, self.all)
    }

    #[inline(always)]
    pub fn is_square_attacked_occ(&self, sq: Square, by: Color, occ: Bitboard) -> bool {
        let them = &self.pieces[by.idx()];
        // Pawn attacks: attackers from `by` to `sq` sit on `pawn_attacks(by.flip(), sq)`
        if (pawn_attacks(by.flip(), sq) & them[Piece::Pawn.idx()]).is_not_empty() {
            return true;
        }
        if (knight_attacks(sq) & them[Piece::Knight.idx()]).is_not_empty() {
            return true;
        }
        if (king_attacks(sq) & them[Piece::King.idx()]).is_not_empty() {
            return true;
        }
        let diag = them[Piece::Bishop.idx()] | them[Piece::Queen.idx()];
        if (bishop_attacks(sq, occ) & diag).is_not_empty() {
            return true;
        }
        let ortho = them[Piece::Rook.idx()] | them[Piece::Queen.idx()];
        if (rook_attacks(sq, occ) & ortho).is_not_empty() {
            return true;
        }
        false
    }

    #[inline(always)]
    pub fn attackers_to(&self, sq: Square, by: Color, occ: Bitboard) -> Bitboard {
        let them = &self.pieces[by.idx()];
        (pawn_attacks(by.flip(), sq) & them[Piece::Pawn.idx()])
            | (knight_attacks(sq) & them[Piece::Knight.idx()])
            | (king_attacks(sq) & them[Piece::King.idx()])
            | (bishop_attacks(sq, occ) & (them[Piece::Bishop.idx()] | them[Piece::Queen.idx()]))
            | (rook_attacks(sq, occ) & (them[Piece::Rook.idx()] | them[Piece::Queen.idx()]))
    }

    #[inline(always)]
    pub fn is_in_check(&self) -> bool {
        self.is_square_attacked(self.king_sq(self.side), self.side.flip())
    }

    /// Checks whether a legal en passant capture exists in the current position.
    /// Used so Zobrist hashing only includes EP file when EP is actually legal (FIDE Art. 9.2).
    pub fn has_legal_ep(&self) -> bool {
        let Some(ep_sq) = self.ep_square else {
            return false;
        };
        let us = self.side;
        let them = us.flip();
        let cap_sq = match us {
            Color::White => Square::new(ep_sq.0 - 8),
            Color::Black => Square::new(ep_sq.0 + 8),
        };
        // Sanity check: captured enemy pawn must be present at cap_sq and ep_sq must be empty
        if self.mailbox[cap_sq.idx()] != Some((them, Piece::Pawn)) || self.mailbox[ep_sq.idx()].is_some() {
            return false;
        }
        let mut candidates = pawn_attacks(them, ep_sq) & self.pieces[us.idx()][Piece::Pawn.idx()];
        if candidates.is_empty() {
            return false;
        }
        let king_sq = self.king_sq(us);
        let cap_bb = cap_sq.bb();
        let to_bb = ep_sq.bb();
        let enemies = &self.pieces[them.idx()];
        let diag = enemies[Piece::Bishop.idx()] | enemies[Piece::Queen.idx()];
        let ortho = enemies[Piece::Rook.idx()] | enemies[Piece::Queen.idx()];

        while let Some(from_sq) = candidates.next() {
            let new_occ = (self.all ^ from_sq.bb() ^ cap_bb) | to_bb;
            // Note: captured pawn is removed; check if any non-captured enemy attacks king
            let king_safe = (pawn_attacks(us, king_sq) & (enemies[Piece::Pawn.idx()] & !cap_bb))
                .is_empty()
                && (knight_attacks(king_sq) & enemies[Piece::Knight.idx()]).is_empty()
                && (king_attacks(king_sq) & enemies[Piece::King.idx()]).is_empty()
                && (bishop_attacks(king_sq, new_occ) & diag).is_empty()
                && (rook_attacks(king_sq, new_occ) & ortho).is_empty();
            if king_safe {
                return true;
            }
        }
        false
    }

    #[inline(always)]
    fn put_piece(&mut self, color: Color, piece: Piece, sq: Square) {
        let bb = sq.bb();
        self.pieces[color.idx()][piece.idx()] |= bb;
        self.colors[color.idx()] |= bb;
        self.all |= bb;
        self.mailbox[sq.idx()] = Some((color, piece));
        self.zobrist ^= zobrist::piece_key(color, piece, sq);
    }

    #[inline(always)]
    fn remove_piece(&mut self, color: Color, piece: Piece, sq: Square) {
        let bb = sq.bb();
        self.pieces[color.idx()][piece.idx()] ^= bb;
        self.colors[color.idx()] ^= bb;
        self.all ^= bb;
        self.mailbox[sq.idx()] = None;
        self.zobrist ^= zobrist::piece_key(color, piece, sq);
    }

    #[inline(always)]
    fn move_piece(&mut self, color: Color, piece: Piece, from: Square, to: Square) {
        let from_to = from.bb() | to.bb();
        self.pieces[color.idx()][piece.idx()] ^= from_to;
        self.colors[color.idx()] ^= from_to;
        self.all ^= from_to;
        self.mailbox[from.idx()] = None;
        self.mailbox[to.idx()] = Some((color, piece));
        self.zobrist ^= zobrist::piece_key(color, piece, from) ^ zobrist::piece_key(color, piece, to);
    }

    pub fn compute_zobrist(&self) -> (u64, bool) {
        let mut h = 0u64;
        for c in [Color::White, Color::Black] {
            for p in Piece::ALL {
                let mut bb = self.pieces[c.idx()][p.idx()];
                while let Some(sq) = bb.next() {
                    h ^= zobrist::piece_key(c, p, sq);
                }
            }
        }
        h ^= zobrist::castling_key(self.castling);
        if self.side == Color::Black {
            h ^= zobrist::side_key();
        }
        let ep_hashed = self.has_legal_ep();
        if ep_hashed {
            if let Some(ep) = self.ep_square {
                h ^= zobrist::ep_key(ep);
            }
        }
        (h, ep_hashed)
    }

    pub fn make_move(&mut self, m: Move) -> UndoInfo {
        let us = self.side;
        let them = us.flip();
        let from = m.from_sq();
        let to = m.to_sq();
        let flags = m.flags();

        let prev_castling = self.castling;
        let prev_ep = self.ep_square;
        let prev_ep_hashed = self.ep_hashed;
        let prev_hm = self.halfmove_clock;
        let prev_zobrist = self.zobrist;
        let prev_irrev = self.irreversible_ply;

        self.history.push(prev_zobrist);

        let (_, moving_piece) = self.mailbox[from.idx()].expect("moving piece must exist");
        let mut captured: Option<Piece> = None;

        // Clear old EP hash
        if self.ep_hashed {
            if let Some(ep) = self.ep_square {
                self.zobrist ^= zobrist::ep_key(ep);
            }
            self.ep_hashed = false;
        }
        self.ep_square = None;

        // Handle capture
        if flags == Move::EN_PASSANT {
            let cap_sq = match us {
                Color::White => Square::new(to.0 - 8),
                Color::Black => Square::new(to.0 + 8),
            };
            self.remove_piece(them, Piece::Pawn, cap_sq);
            captured = Some(Piece::Pawn);
        } else if m.is_capture() {
            let (_, cap_piece) = self.mailbox[to.idx()].expect("captured piece must exist");
            self.remove_piece(them, cap_piece, to);
            captured = Some(cap_piece);
        }

        // Move or promote piece
        if let Some(promo) = m.promotion() {
            self.remove_piece(us, Piece::Pawn, from);
            self.put_piece(us, promo, to);
        } else {
            self.move_piece(us, moving_piece, from, to);
        }

        // Castling rook move
        if flags == Move::KING_CASTLE {
            let (rf, rt) = if us == Color::White { (sq::H1, sq::F1) } else { (sq::H8, sq::F8) };
            self.move_piece(us, Piece::Rook, rf, rt);
        } else if flags == Move::QUEEN_CASTLE {
            let (rf, rt) = if us == Color::White { (sq::A1, sq::D1) } else { (sq::A8, sq::D8) };
            self.move_piece(us, Piece::Rook, rf, rt);
        }

        // Update castling rights (handles king move, rook move, and rook capture!)
        self.castling.0 &= CastlingRights::MASK[from.idx()] & CastlingRights::MASK[to.idx()];
        if self.castling != prev_castling {
            self.zobrist ^= zobrist::castling_key(prev_castling) ^ zobrist::castling_key(self.castling);
        }

        // Halfmove clock & irreversible ply tracking
        if moving_piece == Piece::Pawn || captured.is_some() {
            self.halfmove_clock = 0;
            self.irreversible_ply = self.history.len();
        } else {
            self.halfmove_clock += 1;
            if self.castling != prev_castling {
                self.irreversible_ply = self.history.len();
            }
        }

        // Double push EP square
        if flags == Move::DOUBLE_PUSH {
            let ep = match us {
                Color::White => Square::new(from.0 + 8),
                Color::Black => Square::new(from.0 - 8),
            };
            self.ep_square = Some(ep);
        }

        if us == Color::Black {
            self.fullmove_number += 1;
        }
        self.side = them;
        self.zobrist ^= zobrist::side_key();

        // Only hash EP square if a legal EP capture exists for the new side to move
        if let Some(ep) = self.ep_square {
            if self.has_legal_ep() {
                self.zobrist ^= zobrist::ep_key(ep);
                self.ep_hashed = true;
            }
        }

        UndoInfo {
            captured,
            castling: prev_castling,
            ep_square: prev_ep,
            ep_hashed: prev_ep_hashed,
            halfmove_clock: prev_hm,
            zobrist: prev_zobrist,
            irreversible_ply: prev_irrev,
        }
    }

    pub fn unmake_move(&mut self, m: Move, undo: &UndoInfo) {
        self.history.pop();
        self.side = self.side.flip();
        let us = self.side;
        let them = us.flip();
        if us == Color::Black {
            self.fullmove_number -= 1;
        }

        let from = m.from_sq();
        let to = m.to_sq();
        let flags = m.flags();

        // Undo castling rook
        if flags == Move::KING_CASTLE {
            let (rf, rt) = if us == Color::White { (sq::H1, sq::F1) } else { (sq::H8, sq::F8) };
            self.move_piece(us, Piece::Rook, rt, rf);
        } else if flags == Move::QUEEN_CASTLE {
            let (rf, rt) = if us == Color::White { (sq::A1, sq::D1) } else { (sq::A8, sq::D8) };
            self.move_piece(us, Piece::Rook, rt, rf);
        }

        // Undo moving/promoted piece
        if let Some(promo) = m.promotion() {
            self.remove_piece(us, promo, to);
            self.put_piece(us, Piece::Pawn, from);
        } else {
            let (_, moved_piece) = self.mailbox[to.idx()].expect("piece at destination");
            self.move_piece(us, moved_piece, to, from);
        }

        // Restore captured piece
        if flags == Move::EN_PASSANT {
            let cap_sq = match us {
                Color::White => Square::new(to.0 - 8),
                Color::Black => Square::new(to.0 + 8),
            };
            self.put_piece(them, Piece::Pawn, cap_sq);
        } else if let Some(cap) = undo.captured {
            self.put_piece(them, cap, to);
        }

        self.castling = undo.castling;
        self.ep_square = undo.ep_square;
        self.ep_hashed = undo.ep_hashed;
        self.halfmove_clock = undo.halfmove_clock;
        self.zobrist = undo.zobrist;
        self.irreversible_ply = undo.irreversible_ply;
    }

    pub fn make_null_move(&mut self) -> NullUndo {
        let prev = NullUndo {
            ep_square: self.ep_square,
            ep_hashed: self.ep_hashed,
            halfmove_clock: self.halfmove_clock,
            zobrist: self.zobrist,
            irreversible_ply: self.irreversible_ply,
        };
        self.history.push(self.zobrist);
        self.irreversible_ply = self.history.len();

        if self.ep_hashed {
            if let Some(ep) = self.ep_square {
                self.zobrist ^= zobrist::ep_key(ep);
            }
            self.ep_hashed = false;
        }
        self.ep_square = None;
        self.halfmove_clock += 1;
        self.side = self.side.flip();
        self.zobrist ^= zobrist::side_key();
        prev
    }

    pub fn unmake_null_move(&mut self, undo: &NullUndo) {
        self.history.pop();
        self.side = self.side.flip();
        self.ep_square = undo.ep_square;
        self.ep_hashed = undo.ep_hashed;
        self.halfmove_clock = undo.halfmove_clock;
        self.zobrist = undo.zobrist;
        self.irreversible_ply = undo.irreversible_ply;
    }

    /// Returns true if the current position has occurred at least `threshold` times previously
    /// (use `threshold = 1` in search for 2-fold repetition, `2` in game status for 3-fold).
    pub fn is_repetition(&self, prior_count_threshold: usize) -> bool {
        if self.halfmove_clock < 4 || self.history.len() <= self.irreversible_ply {
            return false;
        }
        let mut count = 0usize;
        let len = self.history.len();
        let mut i = len as isize - 2;
        let stop = self.irreversible_ply as isize;
        while i >= stop {
            if self.history[i as usize] == self.zobrist {
                count += 1;
                if count >= prior_count_threshold {
                    return true;
                }
            }
            i -= 2;
        }
        false
    }

    /// Strict FIDE dead-position insufficient material check:
    /// K vs K, K+N vs K, K+B vs K, K+B vs K+B (all bishops on same square color).
    pub fn is_insufficient_material(&self) -> bool {
        let wp = &self.pieces[Color::White.idx()];
        let bp = &self.pieces[Color::Black.idx()];

        if (wp[Piece::Pawn.idx()]
            | bp[Piece::Pawn.idx()]
            | wp[Piece::Rook.idx()]
            | bp[Piece::Rook.idx()]
            | wp[Piece::Queen.idx()]
            | bp[Piece::Queen.idx()])
        .is_not_empty()
        {
            return false;
        }

        let wn = wp[Piece::Knight.idx()].count();
        let wb = wp[Piece::Bishop.idx()].count();
        let bn = bp[Piece::Knight.idx()].count();
        let bb = bp[Piece::Bishop.idx()].count();
        let total_minors = wn + wb + bn + bb;

        if total_minors <= 1 {
            return true;
        }

        // K+B vs K+B (or even multiple same-color bishops with 0 knights)
        if wn == 0 && bn == 0 {
            let all_bishops = wp[Piece::Bishop.idx()] | bp[Piece::Bishop.idx()];
            const DARK_SQUARES: u64 = 0xAA55_AA55_AA55_AA55;
            let on_dark = (all_bishops.0 & DARK_SQUARES) != 0;
            let on_light = (all_bishops.0 & !DARK_SQUARES) != 0;
            return !(on_dark && on_light);
        }

        false
    }

    pub fn generate_legal_moves(&self) -> MoveList {
        let mut list = MoveList::new();
        crate::movegen::generate_legal(self, &mut list);
        list
    }

    pub fn game_status(&self) -> GameStatus {
        let moves = self.generate_legal_moves();
        if moves.is_empty() {
            if self.is_in_check() {
                return GameStatus::Checkmate(self.side.flip());
            }
            return GameStatus::Stalemate;
        }
        if self.halfmove_clock >= 100 {
            return GameStatus::DrawFiftyMove;
        }
        if self.is_repetition(2) {
            return GameStatus::DrawRepetition;
        }
        if self.is_insufficient_material() {
            return GameStatus::DrawInsufficientMaterial;
        }
        GameStatus::Ongoing
    }

    pub fn from_fen(fen: &str) -> Result<Self, String> {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        if parts.len() < 4 {
            return Err(format!("FEN needs at least 4 fields: {fen}"));
        }

        let mut pos = Self::empty();
        let ranks: Vec<&str> = parts[0].split('/').collect();
        if ranks.len() != 8 {
            return Err(format!("FEN board must have 8 ranks: {fen}"));
        }

        for (r_idx, rank_str) in ranks.iter().enumerate() {
            let rank = (7 - r_idx) as u8;
            let mut file = 0u8;
            for ch in rank_str.chars() {
                if let Some(d) = ch.to_digit(10) {
                    file += d as u8;
                } else if let Some((c, p)) = Piece::from_char(ch) {
                    if file >= 8 {
                        return Err(format!("FEN rank overflow: {rank_str}"));
                    }
                    let sq = Square::from_rf(rank, file);
                    pos.put_piece(c, p, sq);
                    file += 1;
                } else {
                    return Err(format!("Invalid FEN piece char: {ch}"));
                }
            }
            if file != 8 {
                return Err(format!("FEN rank width != 8: {rank_str}"));
            }
        }

        if pos.pieces[0][Piece::King.idx()].count() != 1
            || pos.pieces[1][Piece::King.idx()].count() != 1
        {
            return Err("FEN must contain exactly one king per side".to_string());
        }

        pos.side = match parts[1] {
            "w" => Color::White,
            "b" => Color::Black,
            other => return Err(format!("Invalid side in FEN: {other}")),
        };

        let mut cr = 0u8;
        if parts[2] != "-" {
            for ch in parts[2].chars() {
                match ch {
                    'K' => cr |= CastlingRights::WK,
                    'Q' => cr |= CastlingRights::WQ,
                    'k' => cr |= CastlingRights::BK,
                    'q' => cr |= CastlingRights::BQ,
                    _ => return Err(format!("Invalid castling char in FEN: {ch}")),
                }
            }
        }
        pos.castling = CastlingRights(cr);

        if parts[3] != "-" {
            pos.ep_square = Some(
                Square::from_algebraic(parts[3])
                    .ok_or_else(|| format!("Invalid EP square in FEN: {}", parts[3]))?,
            );
        }

        pos.halfmove_clock = if parts.len() > 4 {
            parts[4].parse().unwrap_or(0)
        } else {
            0
        };
        pos.fullmove_number = if parts.len() > 5 {
            parts[5].parse().unwrap_or(1).max(1)
        } else {
            1
        };

        let (z, ep_hashed) = pos.compute_zobrist();
        pos.zobrist = z;
        pos.ep_hashed = ep_hashed;
        Ok(pos)
    }

    pub fn to_fen(&self) -> String {
        let mut s = String::with_capacity(80);
        for rank in (0u8..8).rev() {
            let mut empty = 0u8;
            for file in 0u8..8 {
                let sq = Square::from_rf(rank, file);
                if let Some((c, p)) = self.mailbox[sq.idx()] {
                    if empty > 0 {
                        s.push((b'0' + empty) as char);
                        empty = 0;
                    }
                    let ch = if c == Color::White {
                        p.to_char_upper()
                    } else {
                        p.to_char_lower()
                    };
                    s.push(ch);
                } else {
                    empty += 1;
                }
            }
            if empty > 0 {
                s.push((b'0' + empty) as char);
            }
            if rank > 0 {
                s.push('/');
            }
        }
        s.push(' ');
        s.push(if self.side == Color::White { 'w' } else { 'b' });
        s.push(' ');
        if self.castling.0 == 0 {
            s.push('-');
        } else {
            if self.castling.has(CastlingRights::WK) {
                s.push('K');
            }
            if self.castling.has(CastlingRights::WQ) {
                s.push('Q');
            }
            if self.castling.has(CastlingRights::BK) {
                s.push('k');
            }
            if self.castling.has(CastlingRights::BQ) {
                s.push('q');
            }
        }
        s.push(' ');
        if let Some(ep) = self.ep_square {
            s.push_str(&ep.to_string());
        } else {
            s.push('-');
        }
        s.push_str(&format!(" {} {}", self.halfmove_clock, self.fullmove_number));
        s
    }
}
