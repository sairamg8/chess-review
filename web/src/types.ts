export type MoveClass =
  | 'Book'
  | 'Forced'
  | 'Brilliant'
  | 'Great'
  | 'Best'
  | 'Excellent'
  | 'Good'
  | 'Inaccuracy'
  | 'Mistake'
  | 'Blunder'
  | 'Miss';

export type SideColor = 'white' | 'black';
export type GamePhase = 'opening' | 'middlegame' | 'endgame';
export type EngineKind = 'stockfish' | 'custom_rust';
export type ExpectedPointsModel = 'chess_com_human' | 'stockfish_wdl';
export type DepthPreset = 'fast' | 'standard' | 'deep';

export interface PvLineDto {
  multipv: number;
  depth: number;
  eval_white_cp: number | null;
  mate_white: number | null;
  win_prob_white: number;
  pv_uci: string[];
  pv_san: string[];
}

export interface CoachNote {
  headline: string;
  detail: string;
  tags: string[];
}

export interface PlyEval {
  ply: number;
  move_number: number;
  side_to_move: SideColor;
  uci: string;
  san: string;
  fen_before: string;
  fen_after: string;
  eval_white_cp: number | null;
  mate_white: number | null;
  win_prob_white: number;
  win_prob_mover_best: number;
  win_prob_mover_played: number;
  delta_w: number;
  cp_loss: number;
  accuracy: number;
  classification: MoveClass;
  phase: GamePhase;
  is_key_moment: boolean;
  best_move_uci: string;
  best_move_san: string;
  top_lines: PvLineDto[];
  refutation_pv_uci: string[];
  refutation_pv_san: string[];
  clock_ms: number | null;
  time_spent_ms: number | null;
  coach_note: CoachNote;
}

export interface PgnHeaders {
  event: string | null;
  white: string | null;
  black: string | null;
  white_elo: number | null;
  black_elo: number | null;
  result: string | null;
  date: string | null;
  eco: string | null;
  time_control: string | null;
}

export interface PhaseStats {
  accuracy: number | null;
  moves: number;
  grade: string;
}

export interface PhaseBreakdown {
  opening: PhaseStats;
  middlegame: PhaseStats;
  endgame: PhaseStats;
}

export interface SideSummary {
  accuracy: number;
  est_rating: number;
  acpl: number;
  counts: Partial<Record<MoveClass, number>>;
  phases: PhaseBreakdown;
  worst_ply: number | null;
  best_ply: number | null;
}

export interface GameReviewResult {
  headers: PgnHeaders;
  opening_eco: string | null;
  opening_name: string | null;
  starting_fen: string;
  plies: PlyEval[];
  key_moments: number[];
  white: SideSummary;
  black: SideSummary;
  engine_used: string;
  elapsed_ms: number;
}

export interface ReviewProgressEvent {
  stage: string;
  completed_plies: number;
  total_plies: number;
  percent: number;
  current_ply: number;
  current_san: string;
  eval_white_cp: number | null;
  mate_white: number | null;
  nps: number;
  eta_ms: number;
}

export interface EnginesResp {
  stockfish_available: boolean;
  stockfish_path: string | null;
  custom_rust_available: boolean;
}

export interface AnalyzePosResp {
  fen: string;
  engine_used: string;
  lines: PvLineDto[];
  nodes: number;
  nps: number;
}

export interface Glicko2Rating {
  rating: number;
  rd: number;
  volatility: number;
}

export interface SavedGameRecord {
  id: string;
  timestamp: string;
  bot_elo: number;
  score: number;
  rating_before: number;
  rating_after: number;
  pgn: string;
}

export interface PlayerProfile {
  rating: Glicko2Rating;
  games_played: number;
  wins: number;
  draws: number;
  losses: number;
  history: SavedGameRecord[];
}

export interface BotMoveResp {
  uci: string;
  san: string;
  fen_after: string;
  eval_white_cp: number | null;
  mate_white: number | null;
  status: string;
}

export interface ChessComGameItem {
  url: string;
  pgn: string;
  end_time: number;
  time_class: string;
  white: { username: string; rating: number; result: string };
  black: { username: string; rating: number; result: string };
}

export const CLASS_META: Record<
  MoveClass,
  { symbol: string; label: string; color: string; bg: string }
> = {
  Brilliant: { symbol: '!!', label: 'Brilliant', color: '#26c2a3', bg: 'rgba(38,194,163,0.16)' },
  Great: { symbol: '!', label: 'Great', color: '#5c8bb0', bg: 'rgba(92,139,176,0.16)' },
  Best: { symbol: '★', label: 'Best', color: '#96bc4b', bg: 'rgba(150,188,75,0.16)' },
  Excellent: { symbol: '✓', label: 'Excellent', color: '#81b64c', bg: 'rgba(129,182,76,0.14)' },
  Good: { symbol: '✓', label: 'Good', color: '#95af8a', bg: 'rgba(149,175,138,0.14)' },
  Book: { symbol: '📖', label: 'Book', color: '#c4a484', bg: 'rgba(196,164,132,0.16)' },
  Forced: { symbol: '→', label: 'Forced', color: '#9ca3af', bg: 'rgba(156,163,175,0.14)' },
  Inaccuracy: { symbol: '?!', label: 'Inaccuracy', color: '#f0c15c', bg: 'rgba(240,193,92,0.16)' },
  Mistake: { symbol: '?', label: 'Mistake', color: '#e6912c', bg: 'rgba(230,145,44,0.16)' },
  Miss: { symbol: '✕', label: 'Miss', color: '#ff7769', bg: 'rgba(255,119,105,0.16)' },
  Blunder: { symbol: '??', label: 'Blunder', color: '#ca3431', bg: 'rgba(202,52,49,0.20)' },
};

export const SUMMARY_CLASSES: MoveClass[] = [
  'Brilliant',
  'Great',
  'Best',
  'Excellent',
  'Good',
  'Book',
  'Inaccuracy',
  'Mistake',
  'Miss',
  'Blunder',
];
