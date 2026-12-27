use std::io::{self, BufRead, Write};
use std::sync::atomic::AtomicBool;

use chess_core::{parse_uci_move, Move, Position};

use crate::search::{Engine, SearchLimits};

pub fn run_uci_loop() {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut engine = Engine::new(64);
    let mut pos = Position::startpos();
    let mut multipv: usize = 1;
    let stop = AtomicBool::new(false);

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        match tokens[0] {
            "uci" => {
                writeln!(stdout, "id name RustChessEngine 0.1").ok();
                writeln!(stdout, "id author ChessReview").ok();
                writeln!(stdout, "option name Hash type spin default 64 min 1 max 2048").ok();
                writeln!(stdout, "option name MultiPV type spin default 1 min 1 max 10").ok();
                writeln!(stdout, "option name Threads type spin default 1 min 1 max 1").ok();
                writeln!(stdout, "uciok").ok();
                stdout.flush().ok();
            }
            "isready" => {
                writeln!(stdout, "readyok").ok();
                stdout.flush().ok();
            }
            "ucinewgame" => {
                engine.clear();
            }
            "setoption" => {
                if let (Some(n_idx), Some(v_idx)) = (
                    tokens.iter().position(|&t| t == "name"),
                    tokens.iter().position(|&t| t == "value"),
                ) {
                    let name = tokens[n_idx + 1..v_idx].join(" ").to_lowercase();
                    let val = tokens.get(v_idx + 1).copied().unwrap_or("");
                    match name.as_str() {
                        "hash" => {
                            if let Ok(mb) = val.parse::<usize>() {
                                engine.resize_hash(mb);
                            }
                        }
                        "multipv" => {
                            if let Ok(k) = val.parse::<usize>() {
                                multipv = k.clamp(1, 10);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "position" => {
                let mut idx = 1;
                if tokens.get(idx) == Some(&"startpos") {
                    pos = Position::startpos();
                    idx += 1;
                } else if tokens.get(idx) == Some(&"fen") {
                    idx += 1;
                    let moves_idx = tokens[idx..]
                        .iter()
                        .position(|&t| t == "moves")
                        .map(|p| idx + p)
                        .unwrap_or(tokens.len());
                    let fen = tokens[idx..moves_idx].join(" ");
                    if let Ok(p) = Position::from_fen(&fen) {
                        pos = p;
                    }
                    idx = moves_idx;
                }
                if tokens.get(idx) == Some(&"moves") {
                    for &mv_str in &tokens[idx + 1..] {
                        if let Ok(m) = parse_uci_move(&pos, mv_str) {
                            pos.make_move(m);
                        }
                    }
                }
            }
            "go" => {
                let mut limits = SearchLimits {
                    depth: None,
                    nodes: None,
                    movetime_ms: None,
                    multipv,
                    searchmoves: Vec::new(),
                };
                let mut i = 1;
                let mut in_searchmoves = false;
                while i < tokens.len() {
                    match tokens[i] {
                        "depth" => {
                            in_searchmoves = false;
                            if let Some(d) = tokens.get(i + 1).and_then(|s| s.parse().ok()) {
                                limits.depth = Some(d);
                                i += 1;
                            }
                        }
                        "nodes" => {
                            in_searchmoves = false;
                            if let Some(n) = tokens.get(i + 1).and_then(|s| s.parse().ok()) {
                                limits.nodes = Some(n);
                                i += 1;
                            }
                        }
                        "movetime" => {
                            in_searchmoves = false;
                            if let Some(ms) = tokens.get(i + 1).and_then(|s| s.parse().ok()) {
                                limits.movetime_ms = Some(ms);
                                i += 1;
                            }
                        }
                        "searchmoves" => {
                            in_searchmoves = true;
                        }
                        other if in_searchmoves => {
                            if let Ok(m) = parse_uci_move(&pos, other) {
                                limits.searchmoves.push(m);
                            }
                        }
                        _ => {
                            in_searchmoves = false;
                        }
                    }
                    i += 1;
                }
                if limits.depth.is_none() && limits.nodes.is_none() && limits.movetime_ms.is_none() {
                    limits.depth = Some(10);
                }

                stop.store(false, std::sync::atomic::Ordering::Relaxed);
                let res = engine.search(&mut pos, &limits, &stop, |lines, nodes, ms| {
                    let nps = if ms > 0 { nodes * 1000 / ms } else { nodes * 1000 };
                    for line in lines {
                        let score_str = if let Some(m) = line.mate_in {
                            format!("mate {m}")
                        } else {
                            format!("cp {}", line.score_cp)
                        };
                        let pv_str: Vec<String> = line.pv.iter().map(|m| m.to_uci()).collect();
                        writeln!(
                            stdout,
                            "info depth {} multipv {} score {} nodes {} nps {} time {} pv {}",
                            line.depth,
                            line.multipv,
                            score_str,
                            nodes,
                            nps,
                            ms,
                            pv_str.join(" ")
                        )
                        .ok();
                    }
                    stdout.flush().ok();
                });

                let bm = if res.best_move == Move::NULL {
                    "(none)".to_string()
                } else {
                    res.best_move.to_uci()
                };
                writeln!(stdout, "bestmove {bm}").ok();
                stdout.flush().ok();
            }
            "quit" => break,
            _ => {}
        }
    }
}
