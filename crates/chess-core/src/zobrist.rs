use std::sync::LazyLock;

use crate::types::{CastlingRights, Color, Piece, Square};

pub struct ZobristKeys {
    pub pieces: [[[u64; 64]; 6]; 2],
    pub castling: [u64; 16],
    pub ep_file: [u64; 8],
    pub side: u64,
}

static ZOBRIST: LazyLock<ZobristKeys> = LazyLock::new(|| {
    let mut seed: u64 = 0x9A8B_7C6D_5E4F_3A21;
    let mut next = || -> u64 {
        seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    let mut pieces = [[[0u64; 64]; 6]; 2];
    for c in 0..2 {
        for p in 0..6 {
            for sq in 0..64 {
                pieces[c][p][sq] = next();
            }
        }
    }
    let mut castling = [0u64; 16];
    for c in &mut castling {
        *c = next();
    }
    let mut ep_file = [0u64; 8];
    for e in &mut ep_file {
        *e = next();
    }
    let side = next();

    ZobristKeys {
        pieces,
        castling,
        ep_file,
        side,
    }
});

#[inline(always)]
pub fn keys() -> &'static ZobristKeys {
    &ZOBRIST
}

#[inline(always)]
pub fn piece_key(color: Color, piece: Piece, sq: Square) -> u64 {
    ZOBRIST.pieces[color.idx()][piece.idx()][sq.idx()]
}

#[inline(always)]
pub fn castling_key(rights: CastlingRights) -> u64 {
    ZOBRIST.castling[(rights.0 & 0xF) as usize]
}

#[inline(always)]
pub fn ep_key(sq: Square) -> u64 {
    ZOBRIST.ep_file[sq.file() as usize]
}

#[inline(always)]
pub fn side_key() -> u64 {
    ZOBRIST.side
}
