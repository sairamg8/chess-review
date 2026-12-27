use std::fmt;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, BitXor, BitXorAssign, Not, Shl, Shr};

#[derive(Copy, Clone, Eq, PartialEq, Debug, Hash)]
#[repr(u8)]
pub enum Color {
    White = 0,
    Black = 1,
}

impl Color {
    #[inline(always)]
    pub const fn flip(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }

    #[inline(always)]
    pub const fn idx(self) -> usize {
        self as usize
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Debug, Hash)]
#[repr(u8)]
pub enum Piece {
    Pawn = 0,
    Knight = 1,
    Bishop = 2,
    Rook = 3,
    Queen = 4,
    King = 5,
}

impl Piece {
    pub const ALL: [Piece; 6] = [
        Piece::Pawn,
        Piece::Knight,
        Piece::Bishop,
        Piece::Rook,
        Piece::Queen,
        Piece::King,
    ];

    pub const PROMOTABLE: [Piece; 4] = [Piece::Queen, Piece::Rook, Piece::Bishop, Piece::Knight];

    #[inline(always)]
    pub const fn idx(self) -> usize {
        self as usize
    }

    #[inline(always)]
    pub const fn from_idx(i: usize) -> Piece {
        match i {
            0 => Piece::Pawn,
            1 => Piece::Knight,
            2 => Piece::Bishop,
            3 => Piece::Rook,
            4 => Piece::Queen,
            _ => Piece::King,
        }
    }

    #[inline(always)]
    pub const fn value_cp(self) -> i32 {
        match self {
            Piece::Pawn => 100,
            Piece::Knight => 320,
            Piece::Bishop => 330,
            Piece::Rook => 500,
            Piece::Queen => 900,
            Piece::King => 20_000,
        }
    }

    #[inline(always)]
    pub const fn to_char_upper(self) -> char {
        match self {
            Piece::Pawn => 'P',
            Piece::Knight => 'N',
            Piece::Bishop => 'B',
            Piece::Rook => 'R',
            Piece::Queen => 'Q',
            Piece::King => 'K',
        }
    }

    #[inline(always)]
    pub const fn to_char_lower(self) -> char {
        match self {
            Piece::Pawn => 'p',
            Piece::Knight => 'n',
            Piece::Bishop => 'b',
            Piece::Rook => 'r',
            Piece::Queen => 'q',
            Piece::King => 'k',
        }
    }

    #[inline(always)]
    pub const fn from_char(c: char) -> Option<(Color, Piece)> {
        match c {
            'P' => Some((Color::White, Piece::Pawn)),
            'N' => Some((Color::White, Piece::Knight)),
            'B' => Some((Color::White, Piece::Bishop)),
            'R' => Some((Color::White, Piece::Rook)),
            'Q' => Some((Color::White, Piece::Queen)),
            'K' => Some((Color::White, Piece::King)),
            'p' => Some((Color::Black, Piece::Pawn)),
            'n' => Some((Color::Black, Piece::Knight)),
            'b' => Some((Color::Black, Piece::Bishop)),
            'r' => Some((Color::Black, Piece::Rook)),
            'q' => Some((Color::Black, Piece::Queen)),
            'k' => Some((Color::Black, Piece::King)),
            _ => None,
        }
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Debug, Hash, Ord, PartialOrd)]
pub struct Square(pub u8);

impl Square {
    #[inline(always)]
    pub const fn new(idx: u8) -> Self {
        Self(idx)
    }

    #[inline(always)]
    pub const fn from_rf(rank: u8, file: u8) -> Self {
        Self((rank << 3) | file)
    }

    #[inline(always)]
    pub const fn idx(self) -> usize {
        self.0 as usize
    }

    #[inline(always)]
    pub const fn file(self) -> u8 {
        self.0 & 7
    }

    #[inline(always)]
    pub const fn rank(self) -> u8 {
        self.0 >> 3
    }

    #[inline(always)]
    pub const fn bb(self) -> Bitboard {
        Bitboard(1u64 << self.0)
    }

    #[inline(always)]
    pub const fn is_light(self) -> bool {
        ((self.rank() + self.file()) & 1) == 1
    }

    pub fn from_algebraic(s: &str) -> Option<Self> {
        let b = s.as_bytes();
        if b.len() != 2 {
            return None;
        }
        let file = b[0].checked_sub(b'a')?;
        let rank = b[1].checked_sub(b'1')?;
        if file < 8 && rank < 8 {
            Some(Self::from_rf(rank, file))
        } else {
            None
        }
    }

    pub fn to_algebraic(self) -> [u8; 2] {
        [b'a' + self.file(), b'1' + self.rank()]
    }
}

impl fmt::Display for Square {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = self.to_algebraic();
        write!(f, "{}{}", bytes[0] as char, bytes[1] as char)
    }
}

pub mod sq {
    use super::Square;
    pub const A1: Square = Square(0);
    pub const B1: Square = Square(1);
    pub const C1: Square = Square(2);
    pub const D1: Square = Square(3);
    pub const E1: Square = Square(4);
    pub const F1: Square = Square(5);
    pub const G1: Square = Square(6);
    pub const H1: Square = Square(7);
    pub const A8: Square = Square(56);
    pub const B8: Square = Square(57);
    pub const C8: Square = Square(58);
    pub const D8: Square = Square(59);
    pub const E8: Square = Square(60);
    pub const F8: Square = Square(61);
    pub const G8: Square = Square(62);
    pub const H8: Square = Square(63);
}

#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub struct Bitboard(pub u64);

impl Bitboard {
    pub const EMPTY: Bitboard = Bitboard(0);
    pub const ALL: Bitboard = Bitboard(!0u64);
    pub const FILE_A: u64 = 0x0101_0101_0101_0101;
    pub const FILE_H: u64 = 0x8080_8080_8080_8080;
    pub const RANK_1: u64 = 0x0000_0000_0000_00FF;
    pub const RANK_2: u64 = 0x0000_0000_0000_FF00;
    pub const RANK_4: u64 = 0x0000_0000_FF00_0000;
    pub const RANK_5: u64 = 0x0000_00FF_0000_0000;
    pub const RANK_7: u64 = 0x00FF_0000_0000_0000;
    pub const RANK_8: u64 = 0xFF00_0000_0000_0000;

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline(always)]
    pub const fn is_not_empty(self) -> bool {
        self.0 != 0
    }

    #[inline(always)]
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    #[inline(always)]
    pub const fn contains(self, sq: Square) -> bool {
        (self.0 & (1u64 << sq.0)) != 0
    }

    #[inline(always)]
    pub fn set(&mut self, sq: Square) {
        self.0 |= 1u64 << sq.0;
    }

    #[inline(always)]
    pub fn clear(&mut self, sq: Square) {
        self.0 &= !(1u64 << sq.0);
    }

    #[inline(always)]
    pub const fn lsb(self) -> Square {
        Square(self.0.trailing_zeros() as u8)
    }

    #[inline(always)]
    pub fn pop_lsb(&mut self) -> Square {
        let sq = self.lsb();
        self.0 &= self.0 - 1;
        sq
    }
}

impl Iterator for Bitboard {
    type Item = Square;
    #[inline(always)]
    fn next(&mut self) -> Option<Square> {
        if self.0 == 0 {
            None
        } else {
            Some(self.pop_lsb())
        }
    }
}

impl BitAnd for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}
impl BitAndAssign for Bitboard {
    #[inline(always)]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}
impl BitOr for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}
impl BitOrAssign for Bitboard {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}
impl BitXor for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn bitxor(self, rhs: Self) -> Self {
        Self(self.0 ^ rhs.0)
    }
}
impl BitXorAssign for Bitboard {
    #[inline(always)]
    fn bitxor_assign(&mut self, rhs: Self) {
        self.0 ^= rhs.0;
    }
}
impl Not for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn not(self) -> Self {
        Self(!self.0)
    }
}
impl Shl<u8> for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn shl(self, rhs: u8) -> Self {
        Self(self.0 << rhs)
    }
}
impl Shr<u8> for Bitboard {
    type Output = Self;
    #[inline(always)]
    fn shr(self, rhs: u8) -> Self {
        Self(self.0 >> rhs)
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Debug, Default)]
pub struct CastlingRights(pub u8);

impl CastlingRights {
    pub const NONE: u8 = 0;
    pub const WK: u8 = 1;
    pub const WQ: u8 = 2;
    pub const BK: u8 = 4;
    pub const BQ: u8 = 8;
    pub const ALL: u8 = 15;

    pub const MASK: [u8; 64] = {
        let mut m = [Self::ALL; 64];
        m[0] = Self::ALL & !Self::WQ; // a1
        m[4] = Self::ALL & !(Self::WK | Self::WQ); // e1
        m[7] = Self::ALL & !Self::WK; // h1
        m[56] = Self::ALL & !Self::BQ; // a8
        m[60] = Self::ALL & !(Self::BK | Self::BQ); // e8
        m[63] = Self::ALL & !Self::BK; // h8
        m
    };

    #[inline(always)]
    pub const fn has(self, flag: u8) -> bool {
        (self.0 & flag) != 0
    }
}

/// Compact 32-bit move:
/// bits 0..6:   from square (0..63)
/// bits 6..12:  to square (0..63)
/// bits 12..16: flags (bit 2 = capture, bit 3 = promotion)
#[derive(Copy, Clone, Eq, PartialEq, Debug, Hash, Default)]
pub struct Move(pub u32);

impl Move {
    pub const NULL: Move = Move(0);

    pub const QUIET: u32 = 0;
    pub const DOUBLE_PUSH: u32 = 1;
    pub const KING_CASTLE: u32 = 2;
    pub const QUEEN_CASTLE: u32 = 3;
    pub const CAPTURE: u32 = 4;
    pub const EN_PASSANT: u32 = 5;
    pub const PROMO_N: u32 = 8;
    pub const PROMO_B: u32 = 9;
    pub const PROMO_R: u32 = 10;
    pub const PROMO_Q: u32 = 11;
    pub const CAP_PROMO_N: u32 = 12;
    pub const CAP_PROMO_B: u32 = 13;
    pub const CAP_PROMO_R: u32 = 14;
    pub const CAP_PROMO_Q: u32 = 15;

    #[inline(always)]
    pub const fn new(from: Square, to: Square, flags: u32) -> Self {
        Self((from.0 as u32) | ((to.0 as u32) << 6) | (flags << 12))
    }

    #[inline(always)]
    pub const fn promo_flag(piece: Piece, is_capture: bool) -> u32 {
        let base = match piece {
            Piece::Knight => 8,
            Piece::Bishop => 9,
            Piece::Rook => 10,
            _ => 11,
        };
        if is_capture {
            base | 4
        } else {
            base
        }
    }

    #[inline(always)]
    pub const fn from_sq(self) -> Square {
        Square((self.0 & 0x3F) as u8)
    }

    #[inline(always)]
    pub const fn to_sq(self) -> Square {
        Square(((self.0 >> 6) & 0x3F) as u8)
    }

    #[inline(always)]
    pub const fn flags(self) -> u32 {
        (self.0 >> 12) & 0xF
    }

    #[inline(always)]
    pub const fn is_null(self) -> bool {
        self.0 == 0
    }

    #[inline(always)]
    pub const fn is_capture(self) -> bool {
        (self.flags() & 4) != 0
    }

    #[inline(always)]
    pub const fn is_promotion(self) -> bool {
        (self.flags() & 8) != 0
    }

    #[inline(always)]
    pub const fn is_en_passant(self) -> bool {
        self.flags() == Self::EN_PASSANT
    }

    #[inline(always)]
    pub const fn is_double_push(self) -> bool {
        self.flags() == Self::DOUBLE_PUSH
    }

    #[inline(always)]
    pub const fn is_castle(self) -> bool {
        let f = self.flags();
        f == Self::KING_CASTLE || f == Self::QUEEN_CASTLE
    }

    #[inline(always)]
    pub const fn promotion(self) -> Option<Piece> {
        if self.is_promotion() {
            Some(Piece::from_idx(((self.flags() & 3) + 1) as usize))
        } else {
            None
        }
    }

    pub fn to_uci(self) -> String {
        if self.is_null() {
            return "0000".to_string();
        }
        let mut s = format!("{}{}", self.from_sq(), self.to_sq());
        if let Some(p) = self.promotion() {
            s.push(p.to_char_lower());
        }
        s
    }
}

impl fmt::Display for Move {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_uci())
    }
}
