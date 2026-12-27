use chess_core::Color;

use crate::model::ExpectedPointsModel;

pub const CP_SIGMOID_K: f64 = 0.00368208;
pub const CP_CLAMP: f64 = 4000.0;

/// Elo-aware logistic slope mirroring Chess.com's rating-conditioned Expected Points:
/// calibrated so 600-Elo midboard tactical slips stay sharp while still flattening slightly
/// compared to master play (`600 -> 0.00338`, `1500 -> 0.00370`, `2600 -> 0.00410`).
#[inline]
pub fn elo_sigmoid_k(avg_elo: Option<u16>) -> f64 {
    match avg_elo {
        Some(elo) => {
            let e = (elo as f64).clamp(600.0, 2600.0);
            0.00338 + (e - 600.0) * (0.00072 / 2000.0)
        }
        None => CP_SIGMOID_K,
    }
}

#[inline]
pub fn cp_to_win_prob(cp: i32) -> f64 {
    let clamped = (cp as f64).clamp(-CP_CLAMP, CP_CLAMP);
    1.0 / (1.0 + (-CP_SIGMOID_K * clamped).exp())
}

#[inline]
pub fn cp_to_expected_points(cp: i32, avg_elo: Option<u16>) -> f64 {
    let k = elo_sigmoid_k(avg_elo);
    let clamped = (cp as f64).clamp(-CP_CLAMP, CP_CLAMP);
    1.0 / (1.0 + (-k * clamped).exp())
}

/// Maps forced mate `±m` to a smooth bounded pseudo-CP `(±(2200 - min(|m|, 25) * 40))`
/// so mate transitions near `+1000..+1500 cp` do not create discontinuous EP cliffs.
#[inline]
pub fn mate_pseudo_cp(mate_in: i32) -> i32 {
    if mate_in > 0 {
        2200 - mate_in.min(25) * 40
    } else if mate_in < 0 {
        -2200 + (-mate_in).min(25) * 40
    } else {
        0
    }
}

#[inline]
pub fn mate_to_expected_points(mate_in: i32, avg_elo: Option<u16>) -> f64 {
    if mate_in == 0 {
        return 0.5;
    }
    cp_to_expected_points(mate_pseudo_cp(mate_in), avg_elo)
}

#[inline]
pub fn mate_to_win_prob(mate_in: i32) -> f64 {
    mate_to_expected_points(mate_in, None)
}

#[inline]
pub fn wdl_to_win_prob(win: u32, draw: u32, loss: u32) -> f64 {
    let total = (win + draw + loss).max(1) as f64;
    (win as f64 + 0.5 * (draw as f64)) / total
}

/// Computes side-to-move Expected Points `[0.0, 1.0]` using the selected calibration model.
pub fn side_expected_points(
    cp: i32,
    mate_in: Option<i32>,
    wdl: Option<(u32, u32, u32)>,
    avg_elo: Option<u16>,
    model: ExpectedPointsModel,
) -> f64 {
    if let Some(m) = mate_in {
        return mate_to_expected_points(m, avg_elo);
    }
    match model {
        ExpectedPointsModel::ChessComHuman => cp_to_expected_points(cp, avg_elo),
        ExpectedPointsModel::StockfishWdl => {
            if let Some((w, d, l)) = wdl {
                wdl_to_win_prob(w, d, l)
            } else {
                cp_to_win_prob(cp)
            }
        }
    }
}

/// Backwards-compatible helper defaulting to Chess.com human Expected Points.
pub fn side_win_prob(cp: i32, mate_in: Option<i32>, wdl: Option<(u32, u32, u32)>) -> f64 {
    side_expected_points(cp, mate_in, wdl, None, ExpectedPointsModel::ChessComHuman)
}

/// Converts a side-to-move score `(cp, mate_in)` into strictly White-POV `(eval_white_cp, mate_white)`.
pub fn to_white_pov(side: Color, cp: i32, mate_in: Option<i32>) -> (Option<i32>, Option<i32>) {
    let sign = if side == Color::White { 1 } else { -1 };
    match mate_in {
        Some(m) => (None, Some(m * sign)),
        None => (Some(cp * sign), None),
    }
}

#[inline]
pub fn win_prob_side_to_white(side: Color, wp_side: f64) -> f64 {
    match side {
        Color::White => wp_side,
        Color::Black => 1.0 - wp_side,
    }
}

#[inline]
pub fn win_prob_white_to_mover(mover: Color, wp_white: f64) -> f64 {
    match mover {
        Color::White => wp_white,
        Color::Black => 1.0 - wp_white,
    }
}

/// Smooth pseudo-centipawn equivalent used only for bounded ACPL summary reporting.
#[inline]
pub fn effective_cp_white(eval_white_cp: Option<i32>, mate_white: Option<i32>) -> i32 {
    if let Some(m) = mate_white {
        if m > 0 {
            1800 - m.min(25) * 25
        } else if m < 0 {
            -1800 + (-m).min(25) * 25
        } else {
            0
        }
    } else {
        eval_white_cp.unwrap_or(0).clamp(-1500, 1500)
    }
}
