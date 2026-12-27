use crate::position::Position;
use crate::types::{Move, Piece, Square};

pub fn parse_uci_move(pos: &Position, uci: &str) -> Result<Move, String> {
    let s = uci.trim();
    if s.len() < 4 || s.len() > 5 {
        return Err(format!("Invalid UCI move length: {s}"));
    }
    let from = Square::from_algebraic(&s[0..2]).ok_or_else(|| format!("Invalid from square: {s}"))?;
    let to = Square::from_algebraic(&s[2..4]).ok_or_else(|| format!("Invalid to square: {s}"))?;
    let promo = if s.len() == 5 {
        match s.as_bytes()[4] {
            b'n' | b'N' => Some(Piece::Knight),
            b'b' | b'B' => Some(Piece::Bishop),
            b'r' | b'R' => Some(Piece::Rook),
            b'q' | b'Q' => Some(Piece::Queen),
            other => return Err(format!("Invalid promotion char: {}", other as char)),
        }
    } else {
        None
    };

    let legal = pos.generate_legal_moves();
    for &m in legal.as_slice() {
        if m.from_sq() == from && m.to_sq() == to && m.promotion() == promo {
            return Ok(m);
        }
    }
    Err(format!("Illegal UCI move {s} in FEN {}", pos.to_fen()))
}

pub fn move_to_san(pos: &Position, m: Move) -> String {
    let legal = pos.generate_legal_moves();
    let mut san = String::with_capacity(8);

    if m.flags() == Move::KING_CASTLE {
        san.push_str("O-O");
    } else if m.flags() == Move::QUEEN_CASTLE {
        san.push_str("O-O-O");
    } else {
        let from = m.from_sq();
        let to = m.to_sq();
        let (_, piece) = pos.piece_at(from).expect("piece at from");

        if piece == Piece::Pawn {
            if m.is_capture() {
                san.push((b'a' + from.file()) as char);
                san.push('x');
            }
            san.push_str(&to.to_string());
            if let Some(promo) = m.promotion() {
                san.push('=');
                san.push(promo.to_char_upper());
            }
        } else {
            san.push(piece.to_char_upper());

            // Disambiguation among legal moves with same piece type & destination
            let mut same_file = false;
            let mut same_rank = false;
            let mut ambiguous = false;
            for &other in legal.as_slice() {
                if other == m || other.to_sq() != to {
                    continue;
                }
                if let Some((_, op)) = pos.piece_at(other.from_sq()) {
                    if op == piece {
                        ambiguous = true;
                        if other.from_sq().file() == from.file() {
                            same_file = true;
                        }
                        if other.from_sq().rank() == from.rank() {
                            same_rank = true;
                        }
                    }
                }
            }
            if ambiguous {
                if !same_file {
                    san.push((b'a' + from.file()) as char);
                } else if !same_rank {
                    san.push((b'1' + from.rank()) as char);
                } else {
                    san.push_str(&from.to_string());
                }
            }

            if m.is_capture() {
                san.push('x');
            }
            san.push_str(&to.to_string());
        }
    }

    let mut next = pos.clone();
    next.make_move(m);
    if next.is_in_check() {
        if next.generate_legal_moves().is_empty() {
            san.push('#');
        } else {
            san.push('+');
        }
    }
    san
}

pub fn parse_san_move(pos: &Position, san: &str) -> Result<Move, String> {
    let cleaned = san
        .trim()
        .trim_end_matches(|c| matches!(c, '+' | '#' | '!' | '?'));

    let legal = pos.generate_legal_moves();

    // Normalize castling (`0-0` -> `O-O`)
    let norm_castle = cleaned.replace('0', "O");
    if norm_castle == "O-O" {
        return legal
            .as_slice()
            .iter()
            .copied()
            .find(|m| m.flags() == Move::KING_CASTLE)
            .ok_or_else(|| format!("Illegal O-O: {san}"));
    }
    if norm_castle == "O-O-O" {
        return legal
            .as_slice()
            .iter()
            .copied()
            .find(|m| m.flags() == Move::QUEEN_CASTLE)
            .ok_or_else(|| format!("Illegal O-O-O: {san}"));
    }

    // Fast exact match by generating SAN for legal moves (handles every disambiguation/capture edge case cleanly)
    let stripped_target = cleaned.replace('x', "");
    for &m in legal.as_slice() {
        let m_san = move_to_san(pos, m);
        let m_clean = m_san.trim_end_matches(|c| matches!(c, '+' | '#'));
        if m_clean == cleaned {
            return Ok(m);
        }
        // Tolerate missing/extra 'x' or missing '=' in promotion like `e8Q`
        let m_relaxed = m_clean.replace(['x', '='], "");
        if m_relaxed == stripped_target.replace('=', "") {
            return Ok(m);
        }
    }

    Err(format!("Illegal or unparseable SAN `{san}` in FEN {}", pos.to_fen()))
}
