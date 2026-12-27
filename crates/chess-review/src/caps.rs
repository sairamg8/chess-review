use crate::model::{GamePhase, MoveClass, PhaseBreakdown, PhaseStats, PlyEval};

/// Chess.com CAPS2-aligned per-move accuracy `[0.0, 100.0]`:
/// Exponential decay on Expected Points loss `delta_w` calibrated to Chess.com CAPS2.
#[inline]
pub fn move_accuracy(delta_w: f64) -> f64 {
    move_accuracy_with_cp(delta_w, 0, 0.5, true, true)
}

#[inline]
pub fn move_accuracy_with_cp(
    delta_w: f64,
    cp_loss: i32,
    wp_mover_best: f64,
    is_pv1: bool,
    is_best_class: bool,
) -> f64 {
    // Only apply the non-PV1 baseline inaccuracy when the move was NOT classified as Best
    // (so equal-length mates and exact ties classified as Best consistently score 100.0%).
    let eff_dw = if delta_w <= 1e-6 && !is_pv1 && !is_best_class {
        0.008
    } else {
        delta_w.max(0.0)
    };

    if eff_dw <= 1e-6 {
        return 100.0;
    }

    let base = (100.0 * (-13.0 * eff_dw).exp()).clamp(0.0, 100.0);

    // Won-game bounce adjustment: dropping >= 150 bounded cp in an already winning position
    let bounded_cp_loss = cp_loss.clamp(0, 1500);
    let won_penalty = if wp_mover_best >= 0.90 && bounded_cp_loss >= 150 {
        (((bounded_cp_loss - 100) as f64) * 0.018).min(15.0)
    } else {
        0.0
    };

    (base - won_penalty).clamp(0.0, 100.0)
}

/// Computes Chess.com CAPS2-aligned game accuracy `[0.0, 100.0]` for one side's plies.
/// Excludes Book & Forced moves from denominator, then aggregates via a generalized
/// square-root Power Mean (`p = 0.50`, floor `>= 2.0`), matching Chess.com CAPS2 parity.
pub fn side_accuracy(side_plies: &[&PlyEval]) -> f64 {
    let scored: Vec<&PlyEval> = side_plies
        .iter()
        .copied()
        .filter(|p| p.classification != MoveClass::Book && p.classification != MoveClass::Forced)
        .collect();

    if scored.is_empty() {
        return 100.0;
    }

    let n = scored.len() as f64;
    let p_exp: f64 = 0.50;
    let power_sum: f64 = scored
        .iter()
        .map(|p| p.accuracy.clamp(2.0, 100.0).powf(p_exp))
        .sum();

    (power_sum / n).powf(1.0 / p_exp).clamp(0.0, 100.0)
}

fn phase_grade(acc: Option<f64>) -> String {
    let Some(a) = acc else {
        return "N/A".to_string();
    };
    if a >= 90.0 {
        "Brilliant".to_string()
    } else if a >= 82.0 {
        "Great".to_string()
    } else if a >= 72.0 {
        "Good".to_string()
    } else if a >= 60.0 {
        "Okay".to_string()
    } else {
        "Needs Work".to_string()
    }
}

pub fn compute_phase_breakdown(side_plies: &[&PlyEval]) -> PhaseBreakdown {
    let stats_for = |target: GamePhase| {
        let subset: Vec<&PlyEval> = side_plies
            .iter()
            .copied()
            .filter(|p| p.phase == target)
            .collect();
        let moves = subset.len();
        let accuracy = if moves == 0 {
            None
        } else {
            Some(side_accuracy(&subset))
        };
        PhaseStats {
            accuracy,
            moves,
            grade: phase_grade(accuracy),
        }
    };

    PhaseBreakdown {
        opening: stats_for(GamePhase::Opening),
        middlegame: stats_for(GamePhase::Middlegame),
        endgame: stats_for(GamePhase::Endgame),
    }
}

/// Estimates Chess.com-style Game Rating (in multiples of 50) anchored
/// to PGN ratings (`self_elo`, `opp_elo`) + CAPS2 accuracy delta + softened result bonus.
pub fn estimate_game_rating_anchored(
    accuracy: f64,
    acpl: f64,
    self_elo: Option<u16>,
    opp_elo: Option<u16>,
    result_score: Option<f64>,
    non_book_moves: usize,
) -> u16 {
    let anchor = match (self_elo, opp_elo) {
        (Some(s), Some(o)) => Some(((s as f64) + (o as f64)) * 0.5),
        (Some(s), None) => Some(s as f64),
        (None, Some(o)) => Some(o as f64),
        (None, None) => None,
    };

    if non_book_moves == 0 {
        let base = anchor.unwrap_or(1500.0);
        return ((base / 50.0).round() * 50.0).clamp(100.0, 3200.0) as u16;
    }

    // Pure CAPS2-to-Elo curve
    let acc_est = if accuracy >= 90.0 {
        2050.0 + (accuracy - 90.0) * 85.0
    } else if accuracy >= 75.0 {
        1250.0 + (accuracy - 75.0) * (800.0 / 15.0)
    } else if accuracy >= 50.0 {
        550.0 + (accuracy - 50.0) * (700.0 / 25.0)
    } else {
        (350.0 + accuracy * 4.0).max(200.0)
    };
    let bounded_acpl = acpl.clamp(0.0, 200.0);
    let acpl_est = (2800.0 - 13.5 * bounded_acpl).clamp(300.0, 2900.0);
    let pure_perf = 0.78 * acc_est + 0.22 * acpl_est;

    let mut raw = if let Some(anchor_elo) = anchor {
        // Expected CAPS2 accuracy for an average player at `anchor_elo`
        let expected_acc = (54.0 + 0.015 * anchor_elo).clamp(58.0, 94.0);
        let delta_acc = accuracy - expected_acc;
        let res_bonus = match result_score {
            Some(s) if s >= 0.99 => 55.0,
            Some(s) if s <= 0.01 => -45.0,
            _ => 0.0,
        };
        let shift = 820.0 * ((delta_acc * 26.0 + res_bonus) / 820.0).tanh();
        let anchored_est = anchor_elo + shift;
        0.52 * anchored_est + 0.48 * pure_perf
    } else {
        pure_perf
    };

    // Prevent short miniatures (< 10 non-book moves) from printing extreme ratings
    if non_book_moves < 10 {
        let base = anchor.unwrap_or(1200.0);
        let cap = anchor.map(|e| e + 300.0).unwrap_or(1900.0);
        let weight = (non_book_moves as f64) / 10.0;
        raw = (base * (1.0 - weight) + raw * weight).min(cap);
    }

    let rounded_50 = (raw / 50.0).round() * 50.0;
    rounded_50.clamp(100.0, 3200.0) as u16
}

pub fn estimate_game_rating(
    accuracy: f64,
    acpl: f64,
    opp_elo: Option<u16>,
    non_book_moves: usize,
) -> u16 {
    estimate_game_rating_anchored(accuracy, acpl, None, opp_elo, None, non_book_moves)
}
