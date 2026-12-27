use chess_core::Move;

pub const INF: i32 = 32_000;
pub const MATE_SCORE: i32 = 31_000;
pub const MATE_BOUND: i32 = 30_000;

#[derive(Copy, Clone, Eq, PartialEq, Debug)]
#[repr(u8)]
pub enum Bound {
    None = 0,
    Exact = 1,
    Lower = 2,
    Upper = 3,
}

#[derive(Copy, Clone, Default)]
pub struct TtEntry {
    pub key16: u16,
    pub best_move: u32,
    pub score: i16,
    pub eval: i16,
    pub depth: u8,
    pub flags: u8, // bits 0..2: Bound, bits 2..8: age
}

pub struct TranspositionTable {
    entries: Vec<TtEntry>,
    mask: usize,
    pub age: u8,
}

impl TranspositionTable {
    pub fn new(mb: usize) -> Self {
        let bytes = mb.max(1) * 1024 * 1024;
        let entry_size = std::mem::size_of::<TtEntry>();
        let count = (bytes / entry_size).next_power_of_two() >> 1;
        let count = count.max(1024);
        Self {
            entries: vec![TtEntry::default(); count],
            mask: count - 1,
            age: 0,
        }
    }

    pub fn clear(&mut self) {
        self.entries.fill(TtEntry::default());
        self.age = 0;
    }

    pub fn new_search(&mut self) {
        self.age = (self.age + 1) & 0x3F;
    }

    #[inline(always)]
    pub fn score_to_tt(score: i32, ply: i32) -> i32 {
        if score > MATE_BOUND {
            score + ply
        } else if score < -MATE_BOUND {
            score - ply
        } else {
            score
        }
    }

    #[inline(always)]
    pub fn score_from_tt(score: i32, ply: i32) -> i32 {
        if score > MATE_BOUND {
            score - ply
        } else if score < -MATE_BOUND {
            score + ply
        } else {
            score
        }
    }

    #[inline]
    pub fn probe(&self, key: u64, ply: i32) -> Option<(Option<Move>, i32, i32, u8, Bound)> {
        let idx = (key as usize) & self.mask;
        let e = self.entries[idx];
        let key16 = (key >> 48) as u16;
        if e.key16 != key16 || (e.flags & 0x3) == 0 {
            return None;
        }
        let bound = match e.flags & 0x3 {
            1 => Bound::Exact,
            2 => Bound::Lower,
            3 => Bound::Upper,
            _ => Bound::None,
        };
        let mv = if e.best_move == 0 {
            None
        } else {
            Some(Move(e.best_move))
        };
        Some((
            mv,
            Self::score_from_tt(e.score as i32, ply),
            e.eval as i32,
            e.depth,
            bound,
        ))
    }

    #[inline]
    pub fn store(
        &mut self,
        key: u64,
        best_move: Move,
        score: i32,
        eval: i32,
        depth: u8,
        bound: Bound,
        ply: i32,
    ) {
        let idx = (key as usize) & self.mask;
        let key16 = (key >> 48) as u16;
        let existing = &mut self.entries[idx];

        let existing_age = (existing.flags >> 2) & 0x3F;
        let replace = existing.key16 != key16
            || existing_age != self.age
            || depth >= existing.depth
            || bound == Bound::Exact;

        if !replace {
            return;
        }

        let stored_move = if !best_move.is_null() {
            best_move.0
        } else if existing.key16 == key16 {
            existing.best_move
        } else {
            0
        };

        *existing = TtEntry {
            key16,
            best_move: stored_move,
            score: Self::score_to_tt(score, ply).clamp(-32_000, 32_000) as i16,
            eval: eval.clamp(-32_000, 32_000) as i16,
            depth,
            flags: ((self.age & 0x3F) << 2) | (bound as u8),
        };
    }

    pub fn hashfull_permille(&self) -> usize {
        let sample = self.entries.len().min(1000);
        let used = self.entries[..sample]
            .iter()
            .filter(|e| (e.flags & 0x3) != 0 && ((e.flags >> 2) & 0x3F) == self.age)
            .count();
        used * 1000 / sample.max(1)
    }
}
