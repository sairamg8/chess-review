use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Serialize, Deserialize)]
pub enum MoveClass {
    Book,
    Forced,
    Brilliant,
    Great,
    Best,
    Excellent,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
    Miss,
}

#[derive(Copy, Clone, Eq, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SideColor {
    White,
    Black,
}

impl From<chess_core::Color> for SideColor {
    fn from(c: chess_core::Color) -> Self {
        match c {
            chess_core::Color::White => SideColor::White,
            chess_core::Color::Black => SideColor::Black,
        }
    }
}

#[derive(Copy, Clone, Eq, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GamePhase {
    Opening,
    Middlegame,
    Endgame,
}

#[derive(Copy, Clone, Eq, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpectedPointsModel {
    /// Elo-calibrated human logistic Expected Points (closest to Chess.com CAPS2).
    ChessComHuman,
    /// Native Stockfish UCI_ShowWDL Expected Points (3600-Elo engine model).
    StockfishWdl,
}

impl Default for ExpectedPointsModel {
    fn default() -> Self {
        ExpectedPointsModel::ChessComHuman
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PvLineDto {
    pub multipv: usize,
    pub depth: u8,
    pub eval_white_cp: Option<i32>,
    pub mate_white: Option<i32>,
    pub win_prob_white: f64,
    pub pv_uci: Vec<String>,
    pub pv_san: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoachNote {
    pub headline: String,
    pub detail: String,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlyEval {
    pub ply: usize,
    pub move_number: u16,
    pub side_to_move: SideColor,
    pub uci: String,
    pub san: String,
    pub fen_before: String,
    pub fen_after: String,
    pub eval_white_cp: Option<i32>,
    pub mate_white: Option<i32>,
    pub win_prob_white: f64,
    pub win_prob_mover_best: f64,
    pub win_prob_mover_played: f64,
    pub delta_w: f64,
    pub cp_loss: i32,
    pub accuracy: f64,
    pub classification: MoveClass,
    pub phase: GamePhase,
    pub is_key_moment: bool,
    pub best_move_uci: String,
    pub best_move_san: String,
    pub top_lines: Vec<PvLineDto>,
    pub refutation_pv_uci: Vec<String>,
    pub refutation_pv_san: Vec<String>,
    pub clock_ms: Option<u64>,
    pub time_spent_ms: Option<u64>,
    pub coach_note: CoachNote,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PgnHeaders {
    pub event: Option<String>,
    pub white: Option<String>,
    pub black: Option<String>,
    pub white_elo: Option<u16>,
    pub black_elo: Option<u16>,
    pub result: Option<String>,
    pub date: Option<String>,
    pub eco: Option<String>,
    pub time_control: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseStats {
    pub accuracy: Option<f64>,
    pub moves: usize,
    pub grade: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseBreakdown {
    pub opening: PhaseStats,
    pub middlegame: PhaseStats,
    pub endgame: PhaseStats,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SideSummary {
    pub accuracy: f64,
    pub est_rating: u16,
    pub acpl: f64,
    pub counts: BTreeMap<MoveClass, usize>,
    pub phases: PhaseBreakdown,
    pub worst_ply: Option<usize>,
    pub best_ply: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameReviewResult {
    pub headers: PgnHeaders,
    pub opening_eco: Option<String>,
    pub opening_name: Option<String>,
    pub starting_fen: String,
    pub plies: Vec<PlyEval>,
    pub key_moments: Vec<usize>,
    pub white: SideSummary,
    pub black: SideSummary,
    pub engine_used: String,
    pub elapsed_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewProgressEvent {
    pub stage: String,
    pub completed_plies: usize,
    pub total_plies: usize,
    pub percent: f64,
    pub current_ply: usize,
    pub current_san: String,
    pub eval_white_cp: Option<i32>,
    pub mate_white: Option<i32>,
    pub nps: u64,
    pub eta_ms: u64,
}

#[derive(Copy, Clone, Eq, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Stockfish,
    CustomRust,
}

impl Default for EngineKind {
    fn default() -> Self {
        EngineKind::Stockfish
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewConfig {
    pub engine: EngineKind,
    pub nodes_per_ply: u64,
    #[serde(default)]
    pub depth: Option<u8>,
    pub multipv: usize,
    pub two_pass: bool,
    #[serde(default)]
    pub ep_model: ExpectedPointsModel,
}

impl Default for ReviewConfig {
    fn default() -> Self {
        Self {
            engine: EngineKind::Stockfish,
            nodes_per_ply: 800_000,
            depth: Some(18),
            multipv: 3,
            two_pass: true,
            ep_model: ExpectedPointsModel::ChessComHuman,
        }
    }
}
