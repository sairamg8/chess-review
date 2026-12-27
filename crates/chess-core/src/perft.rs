use crate::movegen::MoveList;
use crate::position::Position;

pub fn perft(pos: &mut Position, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let mut list = MoveList::new();
    crate::movegen::generate_legal(pos, &mut list);
    if depth == 1 {
        return list.len() as u64;
    }
    let mut nodes = 0u64;
    for &m in list.as_slice() {
        let undo = pos.make_move(m);
        nodes += perft(pos, depth - 1);
        pos.unmake_move(m, &undo);
    }
    nodes
}

pub fn divide(pos: &mut Position, depth: u32) -> Vec<(String, u64)> {
    let mut list = MoveList::new();
    crate::movegen::generate_legal(pos, &mut list);
    let mut out = Vec::with_capacity(list.len());
    for &m in list.as_slice() {
        let undo = pos.make_move(m);
        let n = if depth <= 1 { 1 } else { perft(pos, depth - 1) };
        pos.unmake_move(m, &undo);
        out.push((m.to_uci(), n));
    }
    out
}
