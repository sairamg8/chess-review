use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use chess_core::{
    generate_captures_and_evasions, generate_legal, see_ge, see_value, Move, Piece, Position,
};

use crate::eval::{Evaluator, HceEval};
use crate::tt::{Bound, TranspositionTable, INF, MATE_BOUND, MATE_SCORE};

pub const MAX_PLY: usize = 96;

#[derive(Clone, Debug)]
pub struct SearchLimits {
    pub depth: Option<u8>,
    pub nodes: Option<u64>,
    pub movetime_ms: Option<u64>,
    pub multipv: usize,
    pub searchmoves: Vec<Move>,
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self {
            depth: Some(12),
            nodes: None,
            movetime_ms: None,
            multipv: 1,
            searchmoves: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PvLine {
    pub multipv: usize,
    pub depth: u8,
    pub score_cp: i32,
    pub mate_in: Option<i32>,
    pub pv: Vec<Move>,
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub best_move: Move,
    pub lines: Vec<PvLine>,
    pub nodes: u64,
    pub elapsed_ms: u64,
}

pub fn score_to_mate(score: i32) -> (i32, Option<i32>) {
    if score > MATE_BOUND {
        let plies = (MATE_SCORE - score).max(1);
        let moves = (plies + 1) / 2;
        (score, Some(moves))
    } else if score < -MATE_BOUND {
        let plies = (MATE_SCORE + score).max(1);
        let moves = -((plies + 1) / 2);
        (score, Some(moves))
    } else {
        (score, None)
    }
}

pub struct Engine {
    pub tt: TranspositionTable,
    eval: Box<dyn Evaluator>,
    killers: [[Move; 2]; MAX_PLY],
    history: [[[i32; 64]; 64]; 2],
    pv_table: [[Move; MAX_PLY]; MAX_PLY],
    pv_len: [usize; MAX_PLY],
    nodes: u64,
    aborted: bool,
    start_time: Instant,
    max_nodes: Option<u64>,
    max_time_ms: Option<u64>,
}

impl Engine {
    pub fn new(hash_mb: usize) -> Self {
        Self {
            tt: TranspositionTable::new(hash_mb),
            eval: Box::new(HceEval),
            killers: [[Move::NULL; 2]; MAX_PLY],
            history: [[[0; 64]; 64]; 2],
            pv_table: [[Move::NULL; MAX_PLY]; MAX_PLY],
            pv_len: [0; MAX_PLY],
            nodes: 0,
            aborted: false,
            start_time: Instant::now(),
            max_nodes: None,
            max_time_ms: None,
        }
    }

    pub fn clear(&mut self) {
        self.tt.clear();
        self.killers = [[Move::NULL; 2]; MAX_PLY];
        self.history = [[[0; 64]; 64]; 2];
    }

    pub fn resize_hash(&mut self, mb: usize) {
        self.tt = TranspositionTable::new(mb);
    }

    #[inline(always)]
    fn check_limits(&mut self, stop: &AtomicBool) -> bool {
        if (self.nodes & 1023) == 0 {
            if stop.load(Ordering::Relaxed) {
                self.aborted = true;
                return true;
            }
            if let Some(max_n) = self.max_nodes {
                if self.nodes >= max_n {
                    self.aborted = true;
                    return true;
                }
            }
            if let Some(max_t) = self.max_time_ms {
                if self.start_time.elapsed().as_millis() as u64 >= max_t {
                    self.aborted = true;
                    return true;
                }
            }
        }
        false
    }

    pub fn search<F>(
        &mut self,
        pos: &mut Position,
        limits: &SearchLimits,
        stop: &AtomicBool,
        mut on_depth: F,
    ) -> SearchResult
    where
        F: FnMut(&[PvLine], u64, u64),
    {
        self.tt.new_search();
        self.nodes = 0;
        self.aborted = false;
        self.start_time = Instant::now();
        self.max_nodes = limits.nodes;
        self.max_time_ms = limits.movetime_ms;

        // Age history softly between searches
        for side in &mut self.history {
            for row in side {
                for v in row {
                    *v /= 2;
                }
            }
        }

        let mut root_moves = Vec::new();
        let legal = pos.generate_legal_moves();
        if limits.searchmoves.is_empty() {
            root_moves.extend_from_slice(legal.as_slice());
        } else {
            for &m in legal.as_slice() {
                if limits.searchmoves.contains(&m) {
                    root_moves.push(m);
                }
            }
        }

        if root_moves.is_empty() {
            return SearchResult {
                best_move: Move::NULL,
                lines: Vec::new(),
                nodes: 0,
                elapsed_ms: 0,
            };
        }

        let multipv = limits.multipv.max(1).min(root_moves.len());
        let max_depth = limits.depth.unwrap_or(64).min((MAX_PLY - 4) as u8).max(1);

        let mut committed_lines: Vec<PvLine> = vec![PvLine {
            multipv: 1,
            depth: 0,
            score_cp: 0,
            mate_in: None,
            pv: vec![root_moves[0]],
        }];
        let mut prev_score = 0i32;

        for depth in 1..=max_depth {
            if self.aborted || stop.load(Ordering::Relaxed) {
                break;
            }
            if let Some(max_n) = self.max_nodes {
                if depth > 1 && self.nodes >= max_n {
                    break;
                }
            }

            if multipv == 1 {
                let (alpha, beta) = if depth >= 5 && prev_score.abs() < MATE_BOUND {
                    (prev_score - 35, prev_score + 35)
                } else {
                    (-INF, INF)
                };

                let mut a = alpha;
                let mut b = beta;
                let mut delta = 35;

                let mut best_line: Option<PvLine> = None;
                loop {
                    let score = self.search_root_single(pos, depth, a, b, &root_moves, stop);
                    if self.aborted {
                        break;
                    }
                    if score <= a && a > -INF {
                        b = (a + b) / 2;
                        a = (score - delta).max(-INF);
                        delta = (delta * 2).min(INF);
                    } else if score >= b && b < INF {
                        b = (score + delta).min(INF);
                        delta = (delta * 2).min(INF);
                    } else {
                        let (cp, mate) = score_to_mate(score);
                        let pv = self.collect_root_pv();
                        prev_score = score;
                        best_line = Some(PvLine {
                            multipv: 1,
                            depth,
                            score_cp: cp,
                            mate_in: mate,
                            pv,
                        });
                        break;
                    }
                }

                if self.aborted {
                    break;
                }
                if let Some(line) = best_line {
                    if let Some(&first) = line.pv.first() {
                        // Put best move first for next iteration
                        if let Some(idx) = root_moves.iter().position(|&m| m == first) {
                            root_moves.swap(0, idx);
                        }
                    }
                    committed_lines = vec![line];
                    on_depth(&committed_lines, self.nodes, self.start_time.elapsed().as_millis() as u64);
                }
            } else {
                // MultiPV > 1: full window [-INF, INF], atomic commit only after all k PVs complete depth `depth`
                let mut excluded: Vec<Move> = Vec::with_capacity(multipv);
                let mut depth_lines: Vec<PvLine> = Vec::with_capacity(multipv);
                let mut depth_complete = true;

                for pv_idx in 0..multipv {
                    let candidates: Vec<Move> = root_moves
                        .iter()
                        .copied()
                        .filter(|m| !excluded.contains(m))
                        .collect();
                    if candidates.is_empty() {
                        break;
                    }
                    let score = self.search_root_single(pos, depth, -INF, INF, &candidates, stop);
                    if self.aborted {
                        depth_complete = false;
                        break;
                    }
                    let pv = self.collect_root_pv();
                    let best_m = pv.first().copied().unwrap_or(candidates[0]);
                    excluded.push(best_m);
                    let (cp, mate) = score_to_mate(score);
                    depth_lines.push(PvLine {
                        multipv: pv_idx + 1,
                        depth,
                        score_cp: cp,
                        mate_in: mate,
                        pv,
                    });
                }

                if !depth_complete {
                    break;
                }

                depth_lines.sort_by(|a, b| b.score_cp.cmp(&a.score_cp));
                for (i, line) in depth_lines.iter_mut().enumerate() {
                    line.multipv = i + 1;
                }
                // Re-order root_moves so top MultiPV moves sit at front
                for (i, line) in depth_lines.iter().enumerate() {
                    if let Some(&m) = line.pv.first() {
                        if let Some(pos_idx) = root_moves.iter().position(|&rm| rm == m) {
                            root_moves.swap(i, pos_idx);
                        }
                    }
                }
                committed_lines = depth_lines;
                on_depth(&committed_lines, self.nodes, self.start_time.elapsed().as_millis() as u64);
            }
        }

        let best_move = committed_lines
            .first()
            .and_then(|l| l.pv.first().copied())
            .unwrap_or(root_moves[0]);

        SearchResult {
            best_move,
            lines: committed_lines,
            nodes: self.nodes,
            elapsed_ms: self.start_time.elapsed().as_millis() as u64,
        }
    }

    fn collect_root_pv(&self) -> Vec<Move> {
        let len = self.pv_len[0].min(MAX_PLY);
        self.pv_table[0][..len].to_vec()
    }

    fn search_root_single(
        &mut self,
        pos: &mut Position,
        depth: u8,
        mut alpha: i32,
        beta: i32,
        candidates: &[Move],
        stop: &AtomicBool,
    ) -> i32 {
        self.pv_len[0] = 0;
        let mut best_score = -INF;
        let mut best_move = candidates[0];

        // Order candidates: TT move (if in candidates) first, then existing order
        let tt_move = self.tt.probe(pos.zobrist, 0).and_then(|t| t.0);
        let mut ordered = candidates.to_vec();
        if let Some(tm) = tt_move {
            if let Some(idx) = ordered.iter().position(|&m| m == tm) {
                ordered.swap(0, idx);
            }
        }

        for (idx, &m) in ordered.iter().enumerate() {
            let undo = pos.make_move(m);
            let score = if idx == 0 {
                -self.negamax(pos, depth as i32 - 1, -beta, -alpha, 1, true, true, stop)
            } else {
                let mut s = -self.negamax(pos, depth as i32 - 1, -alpha - 1, -alpha, 1, false, true, stop);
                if !self.aborted && s > alpha && s < beta {
                    s = -self.negamax(pos, depth as i32 - 1, -beta, -alpha, 1, true, true, stop);
                }
                s
            };
            pos.unmake_move(m, &undo);

            if self.aborted {
                return 0;
            }

            if score > best_score {
                best_score = score;
                best_move = m;
                if score > alpha {
                    alpha = score;
                    self.update_pv(0, m);
                }
            }
            if alpha >= beta {
                break;
            }
        }

        // Only store root TT when searching full candidate list (MultiPV == 1)
        if candidates.len() > 1 && !self.aborted {
            let bound = if best_score >= beta {
                Bound::Lower
            } else {
                Bound::Exact
            };
            self.tt.store(pos.zobrist, best_move, best_score, best_score, depth, bound, 0);
        }

        best_score
    }

    #[inline(always)]
    fn update_pv(&mut self, ply: usize, m: Move) {
        self.pv_table[ply][0] = m;
        let child_len = if ply + 1 < MAX_PLY {
            self.pv_len[ply + 1].min(MAX_PLY - 1)
        } else {
            0
        };
        for i in 0..child_len {
            self.pv_table[ply][1 + i] = self.pv_table[ply + 1][i];
        }
        self.pv_len[ply] = 1 + child_len;
    }

    #[allow(clippy::too_many_arguments)]
    fn negamax(
        &mut self,
        pos: &mut Position,
        mut depth: i32,
        mut alpha: i32,
        mut beta: i32,
        ply: i32,
        is_pv: bool,
        allow_null: bool,
        stop: &AtomicBool,
    ) -> i32 {
        let ply_u = ply as usize;
        if ply_u >= MAX_PLY - 1 {
            return self.eval.evaluate(pos);
        }
        self.pv_len[ply_u] = 0;

        self.nodes += 1;
        if self.check_limits(stop) {
            return 0;
        }

        // Draw checks at ply > 0 (NEVER cache repetition-induced 0 in TT)
        if pos.halfmove_clock >= 100 || pos.is_repetition(1) || pos.is_insufficient_material() {
            return 0;
        }

        // Mate distance pruning
        alpha = alpha.max(-MATE_SCORE + ply);
        beta = beta.min(MATE_SCORE - ply - 1);
        if alpha >= beta {
            return alpha;
        }

        let in_check = pos.is_in_check();
        if in_check {
            depth += 1;
        }

        if depth <= 0 {
            return self.quiesce(pos, alpha, beta, ply, stop);
        }

        let orig_alpha = alpha;
        let mut tt_move = Move::NULL;

        if let Some((tm, tt_score, _tt_eval, tt_depth, bound)) = self.tt.probe(pos.zobrist, ply) {
            if let Some(m) = tm {
                tt_move = m;
            }
            let skip_mate_cutoff = pos.halfmove_clock >= 90 && tt_score.abs() > MATE_BOUND;
            if !is_pv && tt_depth as i32 >= depth && !skip_mate_cutoff {
                match bound {
                    Bound::Exact => return tt_score,
                    Bound::Lower if tt_score >= beta => return tt_score,
                    Bound::Upper if tt_score <= alpha => return tt_score,
                    _ => {}
                }
            }
        }

        let static_eval = if in_check {
            -INF
        } else {
            self.eval.evaluate(pos)
        };

        // Reverse Futility Pruning
        if !is_pv && !in_check && depth <= 6 && static_eval - 110 * depth >= beta && static_eval < MATE_BOUND {
            return static_eval;
        }

        // Null-Move Pruning (guarded against zugzwang in K+P endgames)
        if !is_pv
            && !in_check
            && allow_null
            && depth >= 3
            && static_eval >= beta
            && pos.non_pawn_material(pos.side) > 0
        {
            let r = 3 + (depth / 6);
            let n_undo = pos.make_null_move();
            let null_score = -self.negamax(
                pos,
                (depth - 1 - r).max(0),
                -beta,
                -beta + 1,
                ply + 1,
                false,
                false,
                stop,
            );
            pos.unmake_null_move(&n_undo);

            if self.aborted {
                return 0;
            }
            if null_score >= beta {
                if depth >= 12 {
                    let verify = self.negamax(
                        pos,
                        depth - r - 1,
                        beta - 1,
                        beta,
                        ply,
                        false,
                        false,
                        stop,
                    );
                    if self.aborted {
                        return 0;
                    }
                    if verify >= beta {
                        return beta;
                    }
                } else {
                    return if null_score > MATE_BOUND { beta } else { null_score };
                }
            }
        }

        let mut list = chess_core::MoveList::new();
        generate_legal(pos, &mut list);
        if list.is_empty() {
            return if in_check { -MATE_SCORE + ply } else { 0 };
        }

        let scored = self.score_moves(pos, list.as_slice(), tt_move, ply_u);
        let mut best_score = -INF;
        let mut best_move = Move::NULL;

        for (idx, &(m, _sc)) in scored.iter().enumerate() {
            let is_quiet = !m.is_capture() && !m.is_promotion();
            let is_killer =
                m == self.killers[ply_u][0] || m == self.killers[ply_u][1];

            let undo = pos.make_move(m);
            let gives_check = pos.is_in_check();

            let mut score;
            if idx == 0 {
                score = -self.negamax(pos, depth - 1, -beta, -alpha, ply + 1, is_pv, true, stop);
            } else {
                // Late Move Reductions (LMR)
                let do_lmr = depth >= 3
                    && idx >= 3
                    && !in_check
                    && !gives_check
                    && is_quiet
                    && !is_killer;

                let mut search_depth = depth - 1;
                if do_lmr {
                    let r = (1 + (depth / 6) + (idx as i32 / 8)).min(depth - 2);
                    search_depth = depth - 1 - r;
                }

                score = -self.negamax(
                    pos,
                    search_depth,
                    -alpha - 1,
                    -alpha,
                    ply + 1,
                    false,
                    true,
                    stop,
                );

                // Re-search at full depth on LMR fail-high
                if !self.aborted && do_lmr && score > alpha {
                    score = -self.negamax(
                        pos,
                        depth - 1,
                        -alpha - 1,
                        -alpha,
                        ply + 1,
                        false,
                        true,
                        stop,
                    );
                }

                // PVS full-window re-search
                if !self.aborted && is_pv && score > alpha && score < beta {
                    score = -self.negamax(
                        pos,
                        depth - 1,
                        -beta,
                        -alpha,
                        ply + 1,
                        true,
                        true,
                        stop,
                    );
                }
            }

            pos.unmake_move(m, &undo);

            if self.aborted {
                return 0;
            }

            if score > best_score {
                best_score = score;
                best_move = m;
                if score > alpha {
                    alpha = score;
                    self.update_pv(ply_u, m);

                    if alpha >= beta {
                        if is_quiet {
                            if self.killers[ply_u][0] != m {
                                self.killers[ply_u][1] = self.killers[ply_u][0];
                                self.killers[ply_u][0] = m;
                            }
                            let h = &mut self.history[pos.side.idx()][m.from_sq().idx()][m.to_sq().idx()];
                            *h = (*h + depth * depth).min(16_384);
                        }
                        break;
                    }
                }
            }
        }

        if !self.aborted {
            let bound = if best_score >= beta {
                Bound::Lower
            } else if best_score <= orig_alpha {
                Bound::Upper
            } else {
                Bound::Exact
            };
            self.tt
                .store(pos.zobrist, best_move, best_score, static_eval, depth as u8, bound, ply);
        }

        best_score
    }

    fn quiesce(
        &mut self,
        pos: &mut Position,
        mut alpha: i32,
        beta: i32,
        ply: i32,
        stop: &AtomicBool,
    ) -> i32 {
        self.nodes += 1;
        if self.check_limits(stop) {
            return 0;
        }
        if ply as usize >= MAX_PLY - 1 {
            return self.eval.evaluate(pos);
        }

        let in_check = pos.is_in_check();
        let mut stand_pat = -INF;

        // CRITICAL: Never stand-pat when in check!
        if !in_check {
            stand_pat = self.eval.evaluate(pos);
            if stand_pat >= beta {
                return beta;
            }
            if stand_pat > alpha {
                alpha = stand_pat;
            }
        }

        let mut list = chess_core::MoveList::new();
        generate_captures_and_evasions(pos, &mut list);
        if list.is_empty() {
            return if in_check { -MATE_SCORE + ply } else { alpha };
        }

        let scored = self.score_moves(pos, list.as_slice(), Move::NULL, ply as usize);
        let allow_delta = !in_check
            && !pos.has_pawn_on_7th(pos.side)
            && pos.non_pawn_material(pos.side) > 1500;

        for &(m, _) in &scored {
            if !in_check {
                // Delta pruning (disabled on 7th-rank pawn pushes & low-material endgames)
                if allow_delta && !m.is_promotion() {
                    let cap_val = if m.is_en_passant() {
                        see_value(Piece::Pawn)
                    } else {
                        pos.piece_at(m.to_sq())
                            .map(|(_, p)| see_value(p))
                            .unwrap_or(0)
                    };
                    if stand_pat + cap_val + 200 < alpha {
                        continue;
                    }
                }
                // Skip losing captures in QS
                if m.is_capture() && !m.is_promotion() && !see_ge(pos, m, 0) {
                    continue;
                }
            }

            let undo = pos.make_move(m);
            let score = -self.quiesce(pos, -beta, -alpha, ply + 1, stop);
            pos.unmake_move(m, &undo);

            if self.aborted {
                return 0;
            }
            if score >= beta {
                return beta;
            }
            if score > alpha {
                alpha = score;
            }
        }

        alpha
    }

    fn score_moves(&self, pos: &Position, moves: &[Move], tt_move: Move, ply: usize) -> Vec<(Move, i32)> {
        let mut out: Vec<(Move, i32)> = moves
            .iter()
            .map(|&m| {
                let s = if m == tt_move {
                    2_000_000
                } else if m.is_capture() {
                    let victim = if m.is_en_passant() {
                        see_value(Piece::Pawn)
                    } else {
                        pos.piece_at(m.to_sq())
                            .map(|(_, p)| see_value(p))
                            .unwrap_or(0)
                    };
                    let attacker = pos
                        .piece_at(m.from_sq())
                        .map(|(_, p)| see_value(p))
                        .unwrap_or(100);
                    let mvv_lva = victim * 16 - attacker;
                    if see_ge(pos, m, 0) {
                        1_000_000 + mvv_lva
                    } else {
                        -100_000 + mvv_lva
                    }
                } else if m.is_promotion() {
                    900_000 + m.promotion().map(see_value).unwrap_or(0)
                } else if m == self.killers[ply][0] {
                    800_000
                } else if m == self.killers[ply][1] {
                    700_000
                } else {
                    self.history[pos.side.idx()][m.from_sq().idx()][m.to_sq().idx()]
                };
                (m, s)
            })
            .collect();
        out.sort_unstable_by(|a, b| b.1.cmp(&a.1));
        out
    }
}
