use std::sync::LazyLock;

use crate::types::{Bitboard, Color, Square};

struct MagicEntry {
    mask: u64,
    magic: u64,
    shift: u8,
    offset: usize,
}

pub struct AttackTables {
    pub pawn_attacks: [[Bitboard; 64]; 2],
    pub knight_attacks: [Bitboard; 64],
    pub king_attacks: [Bitboard; 64],
    pub between: [[Bitboard; 64]; 64],
    pub line: [[Bitboard; 64]; 64],
    rook_magics: [MagicEntry; 64],
    bishop_magics: [MagicEntry; 64],
    rook_table: Vec<Bitboard>,
    bishop_table: Vec<Bitboard>,
}

static TABLES: LazyLock<AttackTables> = LazyLock::new(AttackTables::init);

struct SplitMix64(u64);
impl SplitMix64 {
    #[inline]
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[inline]
    fn sparse_magic(&mut self) -> u64 {
        self.next() & self.next() & self.next()
    }
}

fn rook_mask(sq: u8) -> u64 {
    let r = (sq >> 3) as i32;
    let f = (sq & 7) as i32;
    let mut mask = 0u64;
    for rr in (r + 1)..7 {
        mask |= 1u64 << ((rr * 8 + f) as u8);
    }
    for rr in (1..r).rev() {
        mask |= 1u64 << ((rr * 8 + f) as u8);
    }
    for ff in (f + 1)..7 {
        mask |= 1u64 << ((r * 8 + ff) as u8);
    }
    for ff in (1..f).rev() {
        mask |= 1u64 << ((r * 8 + ff) as u8);
    }
    mask
}

fn bishop_mask(sq: u8) -> u64 {
    let r = (sq >> 3) as i32;
    let f = (sq & 7) as i32;
    let mut mask = 0u64;
    for (dr, df) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
        let (mut cr, mut cf) = (r + dr, f + df);
        while cr > 0 && cr < 7 && cf > 0 && cf < 7 {
            mask |= 1u64 << ((cr * 8 + cf) as u8);
            cr += dr;
            cf += df;
        }
    }
    mask
}

fn sliding_on_the_fly(sq: u8, occ: u64, dirs: &[(i32, i32)]) -> Bitboard {
    let r = (sq >> 3) as i32;
    let f = (sq & 7) as i32;
    let mut atk = 0u64;
    for &(dr, df) in dirs {
        let (mut cr, mut cf) = (r + dr, f + df);
        while (0..8).contains(&cr) && (0..8).contains(&cf) {
            let bit = 1u64 << ((cr * 8 + cf) as u8);
            atk |= bit;
            if (occ & bit) != 0 {
                break;
            }
            cr += dr;
            cf += df;
        }
    }
    Bitboard(atk)
}

fn find_magic_for_sq(
    sq: u8,
    is_rook: bool,
    rng: &mut SplitMix64,
    table_out: &mut Vec<Bitboard>,
) -> MagicEntry {
    let mask = if is_rook { rook_mask(sq) } else { bishop_mask(sq) };
    let bits = mask.count_ones() as u8;
    let shift = 64 - bits;
    let size = 1usize << bits;
    let dirs: &[(i32, i32)] = if is_rook {
        &[(1, 0), (-1, 0), (0, 1), (0, -1)]
    } else {
        &[(1, 1), (1, -1), (-1, 1), (-1, -1)]
    };

    // Enumerate all subsets of `mask` via Carry-Rippler
    let mut occs = Vec::with_capacity(size);
    let mut atks = Vec::with_capacity(size);
    let mut subset = 0u64;
    loop {
        occs.push(subset);
        atks.push(sliding_on_the_fly(sq, subset, dirs));
        subset = subset.wrapping_sub(mask) & mask;
        if subset == 0 {
            break;
        }
    }

    let mut used = vec![Bitboard::EMPTY; size];
    let mut epoch_mark = vec![0u32; size];
    let mut epoch = 1u32;

    loop {
        let magic = rng.sparse_magic();
        if ((mask.wrapping_mul(magic)) & 0xFF00_0000_0000_0000).count_ones() < 6 {
            continue;
        }
        epoch = epoch.wrapping_add(1);
        if epoch == 0 {
            epoch_mark.fill(0);
            epoch = 1;
        }
        let mut ok = true;
        for i in 0..size {
            let idx = (occs[i].wrapping_mul(magic) >> shift) as usize;
            if epoch_mark[idx] != epoch {
                epoch_mark[idx] = epoch;
                used[idx] = atks[i];
            } else if used[idx] != atks[i] {
                ok = false;
                break;
            }
        }
        if ok {
            let offset = table_out.len();
            table_out.extend_from_slice(&used);
            return MagicEntry {
                mask,
                magic,
                shift,
                offset,
            };
        }
    }
}

impl AttackTables {
    fn init() -> Self {
        let mut pawn_attacks = [[Bitboard::EMPTY; 64]; 2];
        let mut knight_attacks = [Bitboard::EMPTY; 64];
        let mut king_attacks = [Bitboard::EMPTY; 64];
        let mut between = [[Bitboard::EMPTY; 64]; 64];
        let mut line = [[Bitboard::EMPTY; 64]; 64];

        for sq in 0u8..64 {
            let bb = 1u64 << sq;
            // White pawns attack +7 (up-left) and +9 (up-right)
            let wp = ((bb & !Bitboard::FILE_A) << 7) | ((bb & !Bitboard::FILE_H) << 9);
            let bp = ((bb & !Bitboard::FILE_H) >> 7) | ((bb & !Bitboard::FILE_A) >> 9);
            pawn_attacks[Color::White.idx()][sq as usize] = Bitboard(wp);
            pawn_attacks[Color::Black.idx()][sq as usize] = Bitboard(bp);

            let r = (sq >> 3) as i32;
            let f = (sq & 7) as i32;
            let mut kn = 0u64;
            for (dr, df) in [
                (-2, -1),
                (-2, 1),
                (-1, -2),
                (-1, 2),
                (1, -2),
                (1, 2),
                (2, -1),
                (2, 1),
            ] {
                let (nr, nf) = (r + dr, f + df);
                if (0..8).contains(&nr) && (0..8).contains(&nf) {
                    kn |= 1u64 << ((nr * 8 + nf) as u8);
                }
            }
            knight_attacks[sq as usize] = Bitboard(kn);

            let mut kg = 0u64;
            for dr in -1..=1 {
                for df in -1..=1 {
                    if dr == 0 && df == 0 {
                        continue;
                    }
                    let (nr, nf) = (r + dr, f + df);
                    if (0..8).contains(&nr) && (0..8).contains(&nf) {
                        kg |= 1u64 << ((nr * 8 + nf) as u8);
                    }
                }
            }
            king_attacks[sq as usize] = Bitboard(kg);
        }

        for a in 0u8..64 {
            let (ar, af) = ((a >> 3) as i32, (a & 7) as i32);
            for b in 0u8..64 {
                if a == b {
                    continue;
                }
                let (br, bf) = ((b >> 3) as i32, (b & 7) as i32);
                let dr = (br - ar).signum();
                let df = (bf - af).signum();
                let aligned = ar == br || af == bf || (br - ar).abs() == (bf - af).abs();
                if aligned {
                    let mut btw = 0u64;
                    let (mut cr, mut cf) = (ar + dr, af + df);
                    while (cr, cf) != (br, bf) {
                        btw |= 1u64 << ((cr * 8 + cf) as u8);
                        cr += dr;
                        cf += df;
                    }
                    between[a as usize][b as usize] = Bitboard(btw);

                    let mut ln = 0u64;
                    for step in [-1, 1] {
                        let (mut lr, mut lf) = (ar, af);
                        while (0..8).contains(&lr) && (0..8).contains(&lf) {
                            ln |= 1u64 << ((lr * 8 + lf) as u8);
                            lr += dr * step;
                            lf += df * step;
                        }
                    }
                    line[a as usize][b as usize] = Bitboard(ln);
                }
            }
        }

        let mut rng = SplitMix64(0x517C_C1B7_2722_0A95);
        let mut rook_table = Vec::with_capacity(102_400);
        let mut bishop_table = Vec::with_capacity(5_248);

        let rook_magics: [MagicEntry; 64] = std::array::from_fn(|sq| {
            find_magic_for_sq(sq as u8, true, &mut rng, &mut rook_table)
        });
        let bishop_magics: [MagicEntry; 64] = std::array::from_fn(|sq| {
            find_magic_for_sq(sq as u8, false, &mut rng, &mut bishop_table)
        });

        Self {
            pawn_attacks,
            knight_attacks,
            king_attacks,
            between,
            line,
            rook_magics,
            bishop_magics,
            rook_table,
            bishop_table,
        }
    }
}

#[inline(always)]
pub fn init_tables() {
    LazyLock::force(&TABLES);
}

#[inline(always)]
pub fn pawn_attacks(color: Color, sq: Square) -> Bitboard {
    TABLES.pawn_attacks[color.idx()][sq.idx()]
}

#[inline(always)]
pub fn knight_attacks(sq: Square) -> Bitboard {
    TABLES.knight_attacks[sq.idx()]
}

#[inline(always)]
pub fn king_attacks(sq: Square) -> Bitboard {
    TABLES.king_attacks[sq.idx()]
}

#[inline(always)]
pub fn rook_attacks(sq: Square, occ: Bitboard) -> Bitboard {
    let e = &TABLES.rook_magics[sq.idx()];
    let idx = (((occ.0 & e.mask).wrapping_mul(e.magic)) >> e.shift) as usize;
    TABLES.rook_table[e.offset + idx]
}

#[inline(always)]
pub fn bishop_attacks(sq: Square, occ: Bitboard) -> Bitboard {
    let e = &TABLES.bishop_magics[sq.idx()];
    let idx = (((occ.0 & e.mask).wrapping_mul(e.magic)) >> e.shift) as usize;
    TABLES.bishop_table[e.offset + idx]
}

#[inline(always)]
pub fn queen_attacks(sq: Square, occ: Bitboard) -> Bitboard {
    rook_attacks(sq, occ) | bishop_attacks(sq, occ)
}

#[inline(always)]
pub fn between(a: Square, b: Square) -> Bitboard {
    TABLES.between[a.idx()][b.idx()]
}

#[inline(always)]
pub fn line(a: Square, b: Square) -> Bitboard {
    TABLES.line[a.idx()][b.idx()]
}
