use std::collections::HashMap;
use std::sync::LazyLock;

use chess_core::{parse_san_move, Position};

#[derive(Clone, Debug)]
pub struct EcoEntry {
    pub eco: &'static str,
    pub name: &'static str,
}

const TSV_FILES: &[&str] = &[
    include_str!("../data/openings/a.tsv"),
    include_str!("../data/openings/b.tsv"),
    include_str!("../data/openings/c.tsv"),
    include_str!("../data/openings/d.tsv"),
    include_str!("../data/openings/e.tsv"),
];

/// Embedded Lichess CC0 ECO Opening Database (~3,865 named lines) indexed by Zobrist hash.
/// Indexes both exact terminal lines AND every intermediate prefix position so deep mainlines
/// stay continuously recognized as Book moves without prematurely dropping out of theory.
static ECO_TABLE: LazyLock<HashMap<u64, EcoEntry>> = LazyLock::new(|| {
    let mut exact_map: HashMap<u64, EcoEntry> = HashMap::with_capacity(16_384);
    let mut prefix_map: HashMap<u64, EcoEntry> = HashMap::with_capacity(16_384);

    for &tsv in TSV_FILES {
        for line in tsv.lines().skip(1) {
            let mut cols = line.split('\t');
            let Some(eco) = cols.next() else { continue };
            let Some(name) = cols.next() else { continue };
            let Some(pgn_moves) = cols.next() else { continue };

            let mut pos = Position::startpos();
            let mut ok = true;
            let mut visited: Vec<u64> = Vec::with_capacity(16);

            for tok in pgn_moves.split_whitespace() {
                if tok.ends_with('.') || tok.chars().all(|c| c.is_ascii_digit() || c == '.') {
                    continue;
                }
                match parse_san_move(&pos, tok) {
                    Ok(m) => {
                        pos.make_move(m);
                        visited.push(pos.zobrist);
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }

            if ok && !visited.is_empty() {
                let entry = EcoEntry { eco, name };
                let last_hash = *visited.last().unwrap();
                exact_map.insert(last_hash, entry.clone());
                for &h in &visited[..visited.len() - 1] {
                    prefix_map.entry(h).or_insert_with(|| entry.clone());
                }
            }
        }
    }

    // Merge: exact terminal matches always take precedence over inherited prefixes
    for (h, e) in exact_map {
        prefix_map.insert(h, e);
    }
    prefix_map
});

pub fn lookup_eco(zobrist: u64) -> Option<&'static EcoEntry> {
    ECO_TABLE.get(&zobrist)
}

pub fn eco_position_count() -> usize {
    ECO_TABLE.len()
}
