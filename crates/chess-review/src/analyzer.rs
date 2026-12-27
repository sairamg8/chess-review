use std::collections::BTreeMap;
use std::time::Instant;

use chess_core::{move_to_san, parse_uci_move, Color, GameStatus, Position};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::backend::{AnalysisBackend, BackendEval, BackendPvLine, PositionQuery};
use crate::caps::{
    compute_phase_breakdown, estimate_game_rating_anchored, move_accuracy_with_cp, side_accuracy,
};
use crate::classifier::{classify_move, ClassifyInput};
use crate::coach::build_coach_note;
use crate::eco::lookup_eco;
use crate::model::{
    GamePhase, GameReviewResult, MoveClass, PlyEval, PvLineDto, ReviewConfig, ReviewProgressEvent,
    SideSummary,
};
use crate::pgn::{parse_pgn, ParsedGame};
use crate::winprob::{
    effective_cp_white, side_expected_points, to_white_pov, win_prob_side_to_white,
    win_prob_white_to_mover,
};

#[derive(Clone)]
struct AnalyzedPosition {
    eval: BackendEval,
    played_eval: Option<BackendPvLine>,
}

fn pv_uci_to_san(fen: &str, pv_uci: &[String]) -> Vec<String> {
    let Ok(mut pos) = Position::from_fen(fen) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(pv_uci.len().min(8));
    for u in pv_uci.iter().take(8) {
        if let Ok(m) = parse_uci_move(&pos, u) {
            out.push(move_to_san(&pos, m));
            pos.make_move(m);
        } else {
            break;
        }
    }
    out
}

fn terminal_white_eval(pos: &Position) -> (Option<i32>, Option<i32>, f64) {
    match pos.game_status() {
        GameStatus::Checkmate(Color::White) => (None, Some(0), 1.0),
        GameStatus::Checkmate(Color::Black) => (None, Some(0), 0.0),
        GameStatus::Stalemate
        | GameStatus::DrawFiftyMove
        | GameStatus::DrawRepetition
        | GameStatus::DrawInsufficientMaterial => (Some(0), None, 0.5),
        GameStatus::Ongoing => (Some(0), None, 0.5),
    }
}

fn parse_increment_ms(time_control: Option<&str>) -> u64 {
    let Some(tc) = time_control else {
        return 0;
    };
    if let Some((_, inc)) = tc.split_once('+') {
        inc.trim().parse::<u64>().unwrap_or(0) * 1000
    } else {
        0
    }
}

fn parse_result_score(result: Option<&str>, side: Color) -> Option<f64> {
    match (result?, side) {
        ("1-0", Color::White) | ("0-1", Color::Black) => Some(1.0),
        ("0-1", Color::White) | ("1-0", Color::Black) => Some(0.0),
        ("1/2-1/2", _) => Some(0.5),
        _ => None,
    }
}

fn detect_phase(pos: &Position, ply: usize, is_book: bool) -> GamePhase {
    let total_npm = pos.non_pawn_material(Color::White) + pos.non_pawn_material(Color::Black);
    // Endgame: roughly <= 13 material points per side on average (2600 cp combined non-pawn)
    if total_npm <= 2600 {
        return GamePhase::Endgame;
    }
    if is_book || (ply < 16 && total_npm >= 4800) {
        return GamePhase::Opening;
    }
    GamePhase::Middlegame
}

fn summarize_side(
    plies: &[PlyEval],
    side: Color,
    self_elo: Option<u16>,
    opp_elo: Option<u16>,
    result: Option<&str>,
) -> SideSummary {
    let side_tag = side.into();
    let mine: Vec<&PlyEval> = plies.iter().filter(|p| p.side_to_move == side_tag).collect();
    let mut counts: BTreeMap<MoveClass, usize> = BTreeMap::new();
    for &p in &mine {
        *counts.entry(p.classification).or_insert(0) += 1;
    }

    let scored: Vec<&PlyEval> = mine
        .iter()
        .copied()
        .filter(|p| p.classification != MoveClass::Book && p.classification != MoveClass::Forced)
        .collect();

    let accuracy = side_accuracy(&mine);
    let acpl = if scored.is_empty() {
        0.0
    } else {
        scored.iter().map(|p| p.cp_loss.max(0) as f64).sum::<f64>() / (scored.len() as f64)
    };
    let res_score = parse_result_score(result, side);
    let est_rating =
        estimate_game_rating_anchored(accuracy, acpl, self_elo, opp_elo, res_score, scored.len());
    let phases = compute_phase_breakdown(&mine);

    let worst_ply = scored
        .iter()
        .max_by(|a, b| a.delta_w.total_cmp(&b.delta_w))
        .filter(|p| p.delta_w >= 0.05)
        .map(|p| p.ply);

    let best_ply = scored
        .iter()
        .min_by(|a, b| a.delta_w.total_cmp(&b.delta_w))
        .map(|p| p.ply);

    SideSummary {
        accuracy,
        est_rating,
        acpl,
        counts,
        phases,
        worst_ply,
        best_ply,
    }
}

pub async fn review_pgn(
    pgn_text: &str,
    config: &ReviewConfig,
    backend: &mut dyn AnalysisBackend,
    progress_tx: Option<mpsc::Sender<ReviewProgressEvent>>,
    cancel: CancellationToken,
) -> Result<GameReviewResult, String> {
    let start_all = Instant::now();
    let parsed: ParsedGame = parse_pgn(pgn_text)?;
    let n = parsed.plies.len();
    if n == 0 {
        return Err("Game has no moves to review".to_string());
    }

    backend.new_game().await?;

    let avg_elo = match (parsed.headers.white_elo, parsed.headers.black_elo) {
        (Some(w), Some(b)) => Some(((w as u32 + b as u32) / 2) as u16),
        (Some(w), None) => Some(w),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let all_uci: Vec<String> = parsed.plies.iter().map(|p| p.uci.clone()).collect();
    let inc_ms = parse_increment_ms(parsed.headers.time_control.as_deref());

    // Determine opening ECO & Book prefix using embedded 3,865-line Lichess ECO tree (with full prefix hashing)
    let mut opening_eco: Option<String> = parsed.headers.eco.clone();
    let mut opening_name: Option<String> = None;
    let mut is_book_ply = vec![false; n];
    let mut ply_opening_name: Vec<Option<String>> = vec![None; n];
    let mut in_book = parsed.starting_fen == Position::STARTPOS_FEN;

    for (i, p) in parsed.plies.iter().enumerate() {
        if in_book && i < 24 {
            if let Ok(pos_after) = Position::from_fen(&p.fen_after) {
                if let Some(entry) = lookup_eco(pos_after.zobrist) {
                    is_book_ply[i] = true;
                    opening_eco = Some(entry.eco.to_string());
                    opening_name = Some(entry.name.to_string());
                    ply_opening_name[i] = Some(entry.name.to_string());
                } else {
                    in_book = false;
                }
            } else {
                in_book = false;
            }
        }
    }

    // Identify forced moves & per-ply time spent from [%clk]
    let mut legal_counts = vec![0usize; n];
    let mut time_spent: Vec<Option<u64>> = vec![None; n];
    let mut last_clk: [Option<u64>; 2] = [None, None];
    for (i, p) in parsed.plies.iter().enumerate() {
        if let Ok(pos) = Position::from_fen(&p.fen_before) {
            legal_counts[i] = pos.generate_legal_moves().len();
        }
        let cidx = p.side_to_move.idx();
        if let Some(curr) = p.clock_ms {
            if let Some(prev) = last_clk[cidx] {
                time_spent[i] = Some(prev.saturating_add(inc_ms).saturating_sub(curr));
            }
            last_clk[cidx] = Some(curr);
        }
    }

    // Pass 1 (Optional Fast Sweep N -> 0) to warm TT and detect sharp swings
    let mut fast_wp_white = vec![0.5f64; n + 1];
    let mut critical_ply = vec![false; n];

    if config.two_pass && n >= 6 {
        let fast_nodes = (config.nodes_per_ply / 6).clamp(15_000, 60_000);
        let fast_depth = config.depth.map(|d| d.saturating_sub(5).max(11));
        for i in (0..n).rev() {
            if cancel.is_cancelled() {
                return Err("cancelled".to_string());
            }
            let p = &parsed.plies[i];
            if is_book_ply[i] || legal_counts[i] <= 1 {
                continue;
            }
            let q = PositionQuery {
                fen: &p.fen_before,
                starting_fen: Some(&parsed.starting_fen),
                moves_uci: &all_uci[..i],
                nodes: fast_nodes,
                depth: fast_depth,
                multipv: 1,
                searchmoves: &[],
            };
            let ev = backend.analyze_position(&q, &cancel).await?;
            if let Some(l0) = ev.lines.first() {
                let wp_s = side_expected_points(
                    l0.score_cp,
                    l0.mate_in,
                    l0.wdl,
                    avg_elo,
                    config.ep_model,
                );
                fast_wp_white[i] = win_prob_side_to_white(p.side_to_move, wp_s);
            }
            if let Some(ref tx) = progress_tx {
                let done = n - i;
                let pct = (done as f64 / n as f64) * 18.0; // Pass 1 = 0..18%
                let _ = tx.try_send(ReviewProgressEvent {
                    stage: "fast_scan".to_string(),
                    completed_plies: done,
                    total_plies: n,
                    percent: pct,
                    current_ply: i,
                    current_san: p.san.clone(),
                    eval_white_cp: None,
                    mate_white: None,
                    nps: ev.nps,
                    eta_ms: 0,
                });
            }
        }
        for i in 0..n {
            if (fast_wp_white[i + 1] - fast_wp_white[i]).abs() >= 0.08 {
                critical_ply[i] = true;
            }
        }
    }

    // Pass 2: Deep MultiPV Reverse-Order Analysis (N -> 0)
    let mut analyzed: Vec<Option<AnalyzedPosition>> = vec![None; n];
    let mut final_after_eval: Option<BackendEval> = None;

    let last_pos_after = Position::from_fen(&parsed.plies[n - 1].fen_after)?;
    if last_pos_after.game_status() == GameStatus::Ongoing {
        let q = PositionQuery {
            fen: &parsed.plies[n - 1].fen_after,
            starting_fen: Some(&parsed.starting_fen),
            moves_uci: &all_uci[..n],
            nodes: config.nodes_per_ply,
            depth: config.depth,
            multipv: 1,
            searchmoves: &[],
        };
        final_after_eval = Some(backend.analyze_position(&q, &cancel).await?);
    }

    let pass2_start = Instant::now();
    for step in 0..n {
        let i = n - 1 - step;
        if cancel.is_cancelled() {
            return Err("cancelled".to_string());
        }
        let p = &parsed.plies[i];

        let (budget, ply_depth) = if is_book_ply[i] || legal_counts[i] <= 1 {
            (
                (config.nodes_per_ply / 10).clamp(8_000, 30_000),
                config.depth.map(|d| d.min(14)),
            )
        } else if critical_ply[i] {
            (
                config.nodes_per_ply.saturating_mul(2),
                config.depth.map(|d| d.saturating_add(1).min(24)),
            )
        } else {
            (config.nodes_per_ply, config.depth)
        };

        let mpv = if legal_counts[i] <= 1 {
            1
        } else {
            config.multipv.max(2)
        };

        let q = PositionQuery {
            fen: &p.fen_before,
            starting_fen: Some(&parsed.starting_fen),
            moves_uci: &all_uci[..i],
            nodes: budget,
            depth: ply_depth,
            multipv: mpv,
            searchmoves: &[],
        };
        let ev = backend.analyze_position(&q, &cancel).await?;
        let completed_depth = ev.lines.first().map(|l| l.depth).or(ply_depth);

        // Eliminate horizon skew: if played move is NOT in MultiPV[0..k], score it at the exact same root & completed depth!
        let in_top_pvs = ev
            .lines
            .iter()
            .any(|l| l.pv_uci.first().map(|u| u == &p.uci).unwrap_or(false));

        let played_eval = if !in_top_pvs && legal_counts[i] > 1 && !is_book_ply[i] {
            let sm = vec![p.uci.clone()];
            let sm_q = PositionQuery {
                fen: &p.fen_before,
                starting_fen: Some(&parsed.starting_fen),
                moves_uci: &all_uci[..i],
                nodes: budget,
                depth: completed_depth,
                multipv: 1,
                searchmoves: &sm,
            };
            let sm_ev = backend.analyze_position(&sm_q, &cancel).await?;
            sm_ev.lines.into_iter().next()
        } else {
            None
        };

        let (ew_cp, mw) = ev
            .lines
            .first()
            .map(|l| to_white_pov(p.side_to_move, l.score_cp, l.mate_in))
            .unwrap_or((Some(0), None));

        analyzed[i] = Some(AnalyzedPosition {
            eval: ev.clone(),
            played_eval,
        });

        if let Some(ref tx) = progress_tx {
            let done = step + 1;
            let base = if config.two_pass && n >= 6 { 18.0 } else { 0.0 };
            let pct = base + (done as f64 / n as f64) * (100.0 - base);
            let elapsed = pass2_start.elapsed().as_millis() as u64;
            let eta_ms = if done > 0 {
                elapsed * ((n - done) as u64) / (done as u64)
            } else {
                0
            };
            let _ = tx.try_send(ReviewProgressEvent {
                stage: "deep_review".to_string(),
                completed_plies: done,
                total_plies: n,
                percent: pct.min(99.5),
                current_ply: i,
                current_san: p.san.clone(),
                eval_white_cp: ew_cp,
                mate_white: mw,
                nps: ev.nps,
                eta_ms,
            });
        }
    }

    // Assemble PlyEval records forward (0..N-1) with strict POV & Horizon invariants
    let mut ply_evals: Vec<PlyEval> = Vec::with_capacity(n);
    let mut key_moments: Vec<usize> = Vec::new();
    let mut prev_delta_w: Option<f64> = None;

    for i in 0..n {
        let p = &parsed.plies[i];
        let pos_before = Position::from_fen(&p.fen_before)?;
        let pos_after = Position::from_fen(&p.fen_after)?;
        let ap = analyzed[i].as_ref().expect("analyzed position present");

        let pv1 = ap.eval.lines.first();
        let pv2 = ap.eval.lines.get(1);

        let best_move_uci = pv1
            .and_then(|l| l.pv_uci.first().cloned())
            .unwrap_or_else(|| p.uci.clone());
        let best_move_san = parse_uci_move(&pos_before, &best_move_uci)
            .map(|m| move_to_san(&pos_before, m))
            .unwrap_or_else(|_| p.san.clone());

        let (wp_mover_best, mate_mover_best, cp_mover_best) = if let Some(l1) = pv1 {
            (
                side_expected_points(
                    l1.score_cp,
                    l1.mate_in,
                    l1.wdl,
                    avg_elo,
                    config.ep_model,
                ),
                l1.mate_in,
                l1.score_cp,
            )
        } else {
            (0.5, None, 0)
        };

        let delta_w_pv2 = pv2.map(|l2| {
            let wp2 = side_expected_points(
                l2.score_cp,
                l2.mate_in,
                l2.wdl,
                avg_elo,
                config.ep_model,
            );
            (wp_mover_best - wp2).max(0.0)
        });

        let is_pv1 = best_move_uci == p.uci;

        // Evaluate played move outcome cleanly (matching root horizon first!)
        let (
            eval_white_cp_after,
            mate_white_after,
            wp_white_after,
            wp_mover_played,
            mate_mover_played,
            cp_mover_played,
        ) = if pos_after.game_status() != GameStatus::Ongoing {
            let (ew, mw, wpw) = terminal_white_eval(&pos_after);
            let wpm = win_prob_white_to_mover(p.side_to_move, wpw);
            let m_mover = match pos_after.game_status() {
                GameStatus::Checkmate(w) if w == p.side_to_move => Some(0),
                GameStatus::Checkmate(_) => Some(-1),
                _ => None,
            };
            (ew, mw, wpw, wpm, m_mover, Some(effective_cp_white(ew, mw)))
        } else if is_pv1 {
            let (ew, mw, wpw) = if i + 1 < n {
                if let Some(next_ap) = analyzed[i + 1].as_ref() {
                    if let Some(nl1) = next_ap.eval.lines.first() {
                        let (ew, mw) = to_white_pov(
                            parsed.plies[i + 1].side_to_move,
                            nl1.score_cp,
                            nl1.mate_in,
                        );
                        let wps = side_expected_points(
                            nl1.score_cp,
                            nl1.mate_in,
                            nl1.wdl,
                            avg_elo,
                            config.ep_model,
                        );
                        let wpw = win_prob_side_to_white(parsed.plies[i + 1].side_to_move, wps);
                        (ew, mw, wpw)
                    } else {
                        (Some(0), None, 0.5)
                    }
                } else {
                    (Some(0), None, 0.5)
                }
            } else if let Some(ref fa) = final_after_eval {
                if let Some(nl1) = fa.lines.first() {
                    let (ew, mw) = to_white_pov(pos_after.side, nl1.score_cp, nl1.mate_in);
                    let wps = side_expected_points(
                        nl1.score_cp,
                        nl1.mate_in,
                        nl1.wdl,
                        avg_elo,
                        config.ep_model,
                    );
                    let wpw = win_prob_side_to_white(pos_after.side, wps);
                    (ew, mw, wpw)
                } else {
                    (Some(0), None, 0.5)
                }
            } else {
                (Some(0), None, 0.5)
            };
            (ew, mw, wpw, wp_mover_best, mate_mover_best, Some(cp_mover_best))
        } else if let Some(matched) = ap
            .eval
            .lines
            .iter()
            .find(|l| l.pv_uci.first().map(|u| u == &p.uci).unwrap_or(false))
            .or(ap.played_eval.as_ref())
        {
            let wpm = side_expected_points(
                matched.score_cp,
                matched.mate_in,
                matched.wdl,
                avg_elo,
                config.ep_model,
            );
            let wpw = win_prob_side_to_white(p.side_to_move, wpm);
            let (ew, mw) = to_white_pov(p.side_to_move, matched.score_cp, matched.mate_in);
            (ew, mw, wpw, wpm, matched.mate_in, Some(matched.score_cp))
        } else {
            let (ew, mw, wpw) = if i + 1 < n {
                if let Some(nl1) = analyzed[i + 1].as_ref().and_then(|a| a.eval.lines.first()) {
                    let (ew, mw) = to_white_pov(
                        parsed.plies[i + 1].side_to_move,
                        nl1.score_cp,
                        nl1.mate_in,
                    );
                    let wps = side_expected_points(
                        nl1.score_cp,
                        nl1.mate_in,
                        nl1.wdl,
                        avg_elo,
                        config.ep_model,
                    );
                    let wpw = win_prob_side_to_white(parsed.plies[i + 1].side_to_move, wps);
                    (ew, mw, wpw)
                } else {
                    (Some(0), None, 0.5)
                }
            } else {
                (Some(0), None, 0.5)
            };
            let wpm = win_prob_white_to_mover(p.side_to_move, wpw);
            (ew, mw, wpw, wpm, None, None)
        };

        let delta_w = if is_pv1 {
            0.0
        } else {
            (wp_mover_best - wp_mover_played).max(0.0)
        };

        let cp_loss = if is_pv1 {
            0
        } else {
            let best_eff = effective_cp_white(
                if mate_mover_best.is_some() { None } else { Some(cp_mover_best) },
                mate_mover_best,
            );
            let played_eff = match (cp_mover_played, mate_mover_played) {
                (Some(cp), m) => effective_cp_white(if m.is_some() { None } else { Some(cp) }, m),
                (None, m) => effective_cp_white(None, m),
            };
            (best_eff - played_eff).max(0)
        };

        let pv1_move = parse_uci_move(&pos_before, &best_move_uci).ok();
        let prev_move = if i > 0 { Some(parsed.plies[i - 1].mv) } else { None };
        let class = classify_move(&ClassifyInput {
            ply: i,
            pos_before: &pos_before,
            played_move: p.mv,
            prev_move,
            pv1_move,
            delta_w,
            delta_w_pv2,
            win_prob_mover_best: wp_mover_best,
            win_prob_mover_played: wp_mover_played,
            mate_mover_best,
            mate_mover_played,
            cp_mover_played,
            is_book: is_book_ply[i],
            legal_move_count: legal_counts[i],
            opp_prev_delta_w: prev_delta_w,
            avg_elo,
        });

        let acc = if class == MoveClass::Book || class == MoveClass::Forced {
            100.0
        } else {
            move_accuracy_with_cp(
                delta_w,
                cp_loss,
                wp_mover_best,
                is_pv1,
                class == MoveClass::Best,
            )
        };

        let phase = detect_phase(&pos_before, i, class == MoveClass::Book);
        let is_key_moment = matches!(
            class,
            MoveClass::Brilliant | MoveClass::Great | MoveClass::Miss | MoveClass::Blunder
        ) || delta_w >= 0.15;
        if is_key_moment {
            key_moments.push(i);
        }

        // Refutation / Follow-up PV for "Show Moves" interactive playback
        let refutation_pv_uci: Vec<String> = if i + 1 < n {
            analyzed[i + 1]
                .as_ref()
                .and_then(|a| a.eval.lines.first())
                .map(|l| l.pv_uci.iter().take(6).cloned().collect())
                .unwrap_or_default()
        } else if let Some(ref fa) = final_after_eval {
            fa.lines
                .first()
                .map(|l| l.pv_uci.iter().take(6).cloned().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let refutation_pv_san = pv_uci_to_san(&p.fen_after, &refutation_pv_uci);
        let refutation_uci = refutation_pv_uci.first().map(|s| s.as_str());
        let opp_blundered = prev_delta_w.map(|d| d >= 0.12).unwrap_or(false);

        let coach_note = build_coach_note(
            &pos_before,
            p.mv,
            &p.san,
            &best_move_uci,
            &best_move_san,
            refutation_uci,
            class,
            ply_opening_name[i].as_deref(),
            mate_mover_best,
            mate_mover_played,
            opp_blundered,
        );

        let top_lines: Vec<PvLineDto> = ap
            .eval
            .lines
            .iter()
            .map(|l| {
                let (ew, mw) = to_white_pov(p.side_to_move, l.score_cp, l.mate_in);
                let wps = side_expected_points(
                    l.score_cp,
                    l.mate_in,
                    l.wdl,
                    avg_elo,
                    config.ep_model,
                );
                let wpw = win_prob_side_to_white(p.side_to_move, wps);
                PvLineDto {
                    multipv: l.multipv,
                    depth: l.depth,
                    eval_white_cp: ew,
                    mate_white: mw,
                    win_prob_white: wpw,
                    pv_uci: l.pv_uci.clone(),
                    pv_san: pv_uci_to_san(&p.fen_before, &l.pv_uci),
                }
            })
            .collect();

        prev_delta_w = Some(delta_w);

        ply_evals.push(PlyEval {
            ply: i,
            move_number: p.move_number,
            side_to_move: p.side_to_move.into(),
            uci: p.uci.clone(),
            san: p.san.clone(),
            fen_before: p.fen_before.clone(),
            fen_after: p.fen_after.clone(),
            eval_white_cp: eval_white_cp_after,
            mate_white: mate_white_after,
            win_prob_white: wp_white_after,
            win_prob_mover_best: wp_mover_best,
            win_prob_mover_played: wp_mover_played,
            delta_w,
            cp_loss,
            accuracy: acc,
            classification: class,
            phase,
            is_key_moment,
            best_move_uci,
            best_move_san,
            top_lines,
            refutation_pv_uci,
            refutation_pv_san,
            clock_ms: p.clock_ms,
            time_spent_ms: time_spent[i],
            coach_note,
        });
    }

    let white = summarize_side(
        &ply_evals,
        Color::White,
        parsed.headers.white_elo,
        parsed.headers.black_elo,
        parsed.headers.result.as_deref(),
    );
    let black = summarize_side(
        &ply_evals,
        Color::Black,
        parsed.headers.black_elo,
        parsed.headers.white_elo,
        parsed.headers.result.as_deref(),
    );

    if let Some(ref tx) = progress_tx {
        let _ = tx.try_send(ReviewProgressEvent {
            stage: "complete".to_string(),
            completed_plies: n,
            total_plies: n,
            percent: 100.0,
            current_ply: n - 1,
            current_san: ply_evals.last().map(|p| p.san.clone()).unwrap_or_default(),
            eval_white_cp: ply_evals.last().and_then(|p| p.eval_white_cp),
            mate_white: ply_evals.last().and_then(|p| p.mate_white),
            nps: 0,
            eta_ms: 0,
        });
    }

    Ok(GameReviewResult {
        headers: parsed.headers,
        opening_eco,
        opening_name,
        starting_fen: parsed.starting_fen,
        plies: ply_evals,
        key_moments,
        white,
        black,
        engine_used: backend.name().to_string(),
        elapsed_ms: start_all.elapsed().as_millis() as u64,
    })
}
