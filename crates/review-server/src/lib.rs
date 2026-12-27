use std::collections::HashMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chess_core::{move_to_san, parse_uci_move, GameStatus, Position};
use chess_review::winprob::{side_expected_points, to_white_pov, win_prob_side_to_white};
use chess_review::{
    review_pgn, update_glicko2, AnalysisBackend, EngineKind, ExpectedPointsModel, GameReviewResult,
    Glicko2Rating, LocalEngineBackend, MatchOutcome, PositionQuery, ProcessUciBackend, PvLineDto,
    ReviewConfig, ReviewProgressEvent,
};
use futures_util::stream::Stream;
use rand::Rng;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, RwLock};
use tokio_util::sync::CancellationToken;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedGameRecord {
    pub id: String,
    pub timestamp: String,
    pub bot_elo: u16,
    pub score: f64,
    pub rating_before: f64,
    pub rating_after: f64,
    pub pgn: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlayerProfile {
    pub rating: Glicko2Rating,
    pub games_played: usize,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    pub history: Vec<SavedGameRecord>,
}

impl Default for PlayerProfile {
    fn default() -> Self {
        Self {
            rating: Glicko2Rating::default(),
            games_played: 0,
            wins: 0,
            draws: 0,
            losses: 0,
            history: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum ReviewMessage {
    Progress(ReviewProgressEvent),
    Complete(GameReviewResult),
    Error(String),
}

pub struct ReviewJob {
    pub cancel: CancellationToken,
    pub completed: Arc<AtomicBool>,
    pub tx: broadcast::Sender<ReviewMessage>,
    pub cached_result: Arc<RwLock<Option<Result<GameReviewResult, String>>>>,
}

#[derive(Clone)]
pub struct AppState {
    pub jobs: Arc<RwLock<HashMap<String, Arc<ReviewJob>>>>,
    pub stockfish_path: Option<String>,
    pub data_dir: PathBuf,
    pub ui_dist_dir: Option<PathBuf>,
    pub profile: Arc<Mutex<PlayerProfile>>,
}

impl AppState {
    pub fn new(stockfish_path: Option<String>, data_dir: PathBuf, ui_dist_dir: Option<PathBuf>) -> Self {
        let _ = std::fs::create_dir_all(&data_dir);
        let profile_path = data_dir.join("profile.json");
        let profile = std::fs::read_to_string(&profile_path)
            .ok()
            .and_then(|s| serde_json::from_str::<PlayerProfile>(&s).ok())
            .unwrap_or_default();

        Self {
            jobs: Arc::new(RwLock::new(HashMap::new())),
            stockfish_path,
            data_dir,
            ui_dist_dir,
            profile: Arc::new(Mutex::new(profile)),
        }
    }

    fn save_profile(&self, prof: &PlayerProfile) {
        let _ = std::fs::create_dir_all(&self.data_dir);
        let path = self.data_dir.join("profile.json");
        if let Ok(json) = serde_json::to_string_pretty(prof) {
            let _ = std::fs::write(path, json);
        }
    }
}

pub fn detect_stockfish_binary(project_root: &Path) -> Option<String> {
    if let Ok(env_path) = std::env::var("CHESS_STOCKFISH_PATH") {
        if Path::new(&env_path).exists() {
            return Some(env_path);
        }
    }
    let bundled = project_root.join("engines").join("stockfish-bin");
    if bundled.exists() {
        return Some(bundled.to_string_lossy().to_string());
    }
    None
}

#[derive(Deserialize)]
pub struct StartReviewReq {
    pub pgn: String,
    pub engine: Option<EngineKind>,
    /// Optional preset: "fast" (D16), "standard" (D18 Chess.com parity), "deep" (D20)
    pub preset: Option<String>,
    pub depth: Option<u8>,
    pub nodes_per_ply: Option<u64>,
    pub multipv: Option<usize>,
    pub two_pass: Option<bool>,
    pub ep_model: Option<ExpectedPointsModel>,
}

#[derive(Serialize)]
pub struct StartReviewResp {
    pub job_id: String,
    pub engine_mode: EngineKind,
}

#[derive(Serialize)]
pub struct EnginesResp {
    pub stockfish_available: bool,
    pub stockfish_path: Option<String>,
    pub custom_rust_available: bool,
}

async fn get_health() -> &'static str {
    "ok"
}

async fn get_engines(State(state): State<AppState>) -> Json<EnginesResp> {
    let sf_ok = state
        .stockfish_path
        .as_ref()
        .map(|p| Path::new(p).exists())
        .unwrap_or(false);
    Json(EnginesResp {
        stockfish_available: sf_ok,
        stockfish_path: if sf_ok { state.stockfish_path.clone() } else { None },
        custom_rust_available: true,
    })
}

async fn start_review(
    State(state): State<AppState>,
    Json(req): Json<StartReviewReq>,
) -> Result<Json<StartReviewResp>, (StatusCode, String)> {
    if req.pgn.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "PGN cannot be empty".to_string()));
    }

    let sf_exists = state
        .stockfish_path
        .as_ref()
        .map(|p| Path::new(p).exists())
        .unwrap_or(false);

    let engine_kind = match req.engine.unwrap_or(EngineKind::Stockfish) {
        EngineKind::Stockfish if sf_exists => EngineKind::Stockfish,
        _ => EngineKind::CustomRust,
    };

    let (preset_depth, preset_nodes) = match req.preset.as_deref() {
        Some("fast") => (Some(16), 300_000u64),
        Some("deep") => (Some(20), 2_200_000u64),
        Some("standard") => (Some(18), 1_200_000u64),
        _ => {
            if engine_kind == EngineKind::Stockfish && req.nodes_per_ply.is_none() {
                (Some(18), 1_200_000u64)
            } else {
                (None, 100_000u64)
            }
        }
    };

    let depth = req.depth.or(preset_depth).map(|d| d.clamp(8, 26));
    let nodes_per_ply = req
        .nodes_per_ply
        .unwrap_or(preset_nodes)
        .clamp(5_000, 3_000_000);

    let cfg = ReviewConfig {
        engine: engine_kind,
        nodes_per_ply,
        depth,
        multipv: req.multipv.unwrap_or(3).clamp(2, 5),
        two_pass: req.two_pass.unwrap_or(true),
        ep_model: req.ep_model.unwrap_or_default(),
    };

    let job_id = Uuid::new_v4().to_string();
    let cancel = CancellationToken::new();
    let completed = Arc::new(AtomicBool::new(false));
    let (tx, _) = broadcast::channel::<ReviewMessage>(256);
    let cached_result = Arc::new(RwLock::new(None));

    let job = Arc::new(ReviewJob {
        cancel: cancel.clone(),
        completed: Arc::clone(&completed),
        tx: tx.clone(),
        cached_result: Arc::clone(&cached_result),
    });

    state.jobs.write().await.insert(job_id.clone(), Arc::clone(&job));

    let sf_path = state.stockfish_path.clone();
    let pgn = req.pgn;

    tokio::spawn(async move {
        let (prog_tx, mut prog_rx) = tokio::sync::mpsc::channel::<ReviewProgressEvent>(64);
        let tx_fwd = tx.clone();
        let fwd_task = tokio::spawn(async move {
            while let Some(ev) = prog_rx.recv().await {
                let _ = tx_fwd.send(ReviewMessage::Progress(ev));
            }
        });

        let mut backend: Box<dyn AnalysisBackend> = match engine_kind {
            EngineKind::Stockfish => {
                let path = sf_path.as_deref().unwrap_or("stockfish");
                let threads = std::thread::available_parallelism()
                    .map(|n| (n.get() / 2).max(1))
                    .unwrap_or(2);
                match ProcessUciBackend::spawn(path, threads, 256).await {
                    Ok(b) => Box::new(b),
                    Err(_) => Box::new(LocalEngineBackend::new(64)),
                }
            }
            EngineKind::CustomRust => Box::new(LocalEngineBackend::new(64)),
        };

        let res = review_pgn(&pgn, &cfg, backend.as_mut(), Some(prog_tx), cancel.clone()).await;
        let _ = fwd_task.await;

        completed.store(true, Ordering::SeqCst);
        *cached_result.write().await = Some(res.clone());

        match res {
            Ok(review) => {
                let _ = tx.send(ReviewMessage::Complete(review));
            }
            Err(err) => {
                let _ = tx.send(ReviewMessage::Error(err));
            }
        }
    });

    Ok(Json(StartReviewResp {
        job_id,
        engine_mode: engine_kind,
    }))
}

struct SseDropGuard {
    cancel: CancellationToken,
    completed: Arc<AtomicBool>,
}

impl Drop for SseDropGuard {
    fn drop(&mut self) {
        if !self.completed.load(Ordering::SeqCst) {
            self.cancel.cancel();
        }
    }
}

async fn stream_review_events(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let job = state
        .jobs
        .read()
        .await
        .get(&id)
        .cloned()
        .ok_or(StatusCode::NOT_FOUND)?;

    let rx = job.tx.subscribe();
    let cached = job.cached_result.read().await.clone();
    let guard = SseDropGuard {
        cancel: job.cancel.clone(),
        completed: Arc::clone(&job.completed),
    };

    let stream = async_stream_events(rx, cached, guard);
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(10))))
}

fn async_stream_events(
    rx: broadcast::Receiver<ReviewMessage>,
    cached: Option<Result<GameReviewResult, String>>,
    guard: SseDropGuard,
) -> impl Stream<Item = Result<Event, Infallible>> {
    futures_util::stream::unfold(
        (Some(guard), cached, Some(rx), false),
        |(guard_opt, mut cached_opt, mut rx_opt, done)| async move {
            if done {
                return None;
            }
            if let Some(res) = cached_opt.take() {
                let ev = match res {
                    Ok(r) => Event::default()
                        .event("complete")
                        .data(serde_json::to_string(&r).unwrap_or_default()),
                    Err(e) => Event::default()
                        .event("error")
                        .data(serde_json::json!({ "message": e }).to_string()),
                };
                return Some((Ok(ev), (guard_opt, None, None, true)));
            }

            let rx = rx_opt.as_mut()?;
            loop {
                match rx.recv().await {
                    Ok(ReviewMessage::Progress(p)) => {
                        let ev = Event::default()
                            .event("progress")
                            .data(serde_json::to_string(&p).unwrap_or_default());
                        return Some((Ok(ev), (guard_opt, None, rx_opt, false)));
                    }
                    Ok(ReviewMessage::Complete(r)) => {
                        let ev = Event::default()
                            .event("complete")
                            .data(serde_json::to_string(&r).unwrap_or_default());
                        return Some((Ok(ev), (guard_opt, None, rx_opt, true)));
                    }
                    Ok(ReviewMessage::Error(e)) => {
                        let ev = Event::default()
                            .event("error")
                            .data(serde_json::json!({ "message": e }).to_string());
                        return Some((Ok(ev), (guard_opt, None, rx_opt, true)));
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        },
    )
}

async fn cancel_review(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    if let Some(job) = state.jobs.read().await.get(&id) {
        job.cancel.cancel();
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

#[derive(Deserialize)]
pub struct AnalyzePosReq {
    pub fen: String,
    pub multipv: Option<usize>,
    pub depth: Option<u8>,
    pub nodes: Option<u64>,
    pub engine: Option<EngineKind>,
    /// When true, computes the opponent's immediate threat (null-move search if not in check).
    pub threat: Option<bool>,
}

#[derive(Serialize)]
pub struct AnalyzePosResp {
    pub fen: String,
    pub engine_used: String,
    pub lines: Vec<PvLineDto>,
    pub nodes: u64,
    pub nps: u64,
}

fn pv_to_san(fen: &str, pv_uci: &[String]) -> Vec<String> {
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

async fn analyze_position_endpoint(
    State(state): State<AppState>,
    Json(req): Json<AnalyzePosReq>,
) -> Result<Json<AnalyzePosResp>, (StatusCode, String)> {
    let mut pos = Position::from_fen(&req.fen).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    if pos.game_status() != GameStatus::Ongoing {
        return Ok(Json(AnalyzePosResp {
            fen: req.fen,
            engine_used: "terminal".to_string(),
            lines: Vec::new(),
            nodes: 0,
            nps: 0,
        }));
    }

    if req.threat.unwrap_or(false) {
        if pos.is_in_check() {
            return Ok(Json(AnalyzePosResp {
                fen: req.fen,
                engine_used: "in_check".to_string(),
                lines: Vec::new(),
                nodes: 0,
                nps: 0,
            }));
        }
        pos.make_null_move();
    }

    let query_fen = pos.to_fen();
    let side = pos.side;
    let multipv = req.multipv.unwrap_or(3).clamp(1, 5);
    let depth = req.depth.map(|d| d.clamp(6, 22)).or(Some(16));
    let nodes = req.nodes.unwrap_or(300_000).clamp(5_000, 1_500_000);

    let sf_exists = state
        .stockfish_path
        .as_ref()
        .map(|p| Path::new(p).exists())
        .unwrap_or(false);
    let use_sf = matches!(req.engine.unwrap_or(EngineKind::Stockfish), EngineKind::Stockfish) && sf_exists;

    let cancel = CancellationToken::new();
    let q = PositionQuery::from_fen(&query_fen, nodes, depth, multipv);

    let (engine_used, eval) = if use_sf {
        let path = state.stockfish_path.as_deref().unwrap_or("stockfish");
        let threads = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).max(1))
            .unwrap_or(2);
        let mut backend = ProcessUciBackend::spawn(path, threads, 128)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        let name = backend.name().to_string();
        let ev = backend
            .analyze_position(&q, &cancel)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        (name, ev)
    } else {
        let mut backend = LocalEngineBackend::new(32);
        let name = backend.name().to_string();
        let ev = backend
            .analyze_position(&q, &cancel)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        (name, ev)
    };

    let lines = eval
        .lines
        .into_iter()
        .map(|l| {
            let (ew, mw) = to_white_pov(side, l.score_cp, l.mate_in);
            let wps = side_expected_points(
                l.score_cp,
                l.mate_in,
                l.wdl,
                None,
                ExpectedPointsModel::ChessComHuman,
            );
            let wpw = win_prob_side_to_white(side, wps);
            let pv_san = pv_to_san(&query_fen, &l.pv_uci);
            PvLineDto {
                multipv: l.multipv,
                depth: l.depth,
                eval_white_cp: ew,
                mate_white: mw,
                win_prob_white: wpw,
                pv_uci: l.pv_uci,
                pv_san,
            }
        })
        .collect();

    Ok(Json(AnalyzePosResp {
        fen: query_fen,
        engine_used,
        lines,
        nodes: eval.nodes,
        nps: eval.nps,
    }))
}

async fn get_profile(State(state): State<AppState>) -> Json<PlayerProfile> {
    let prof = state.profile.lock().expect("profile lock").clone();
    Json(prof)
}

#[derive(Deserialize)]
pub struct BotMoveReq {
    pub fen: String,
    pub bot_elo: u16,
    pub engine: Option<EngineKind>,
}

#[derive(Serialize)]
pub struct BotMoveResp {
    pub uci: String,
    pub san: String,
    pub fen_after: String,
    pub eval_white_cp: Option<i32>,
    pub mate_white: Option<i32>,
    pub status: String,
}

async fn play_bot_move(
    State(state): State<AppState>,
    Json(req): Json<BotMoveReq>,
) -> Result<Json<BotMoveResp>, (StatusCode, String)> {
    let mut pos = Position::from_fen(&req.fen).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    if pos.game_status() != GameStatus::Ongoing {
        return Err((StatusCode::BAD_REQUEST, "Game is already over".to_string()));
    }

    let sf_exists = state
        .stockfish_path
        .as_ref()
        .map(|p| Path::new(p).exists())
        .unwrap_or(false);

    let use_sf = matches!(req.engine, Some(EngineKind::Stockfish)) && sf_exists;
    let bot_elo = req.bot_elo.clamp(400, 2600);
    let nodes = match bot_elo {
        0..=800 => 6_000,
        801..=1400 => 18_000,
        1401..=2000 => 45_000,
        _ => 100_000,
    };

    let cancel = CancellationToken::new();
    let q = PositionQuery::from_fen(&req.fen, nodes, None, 6);
    let eval = if use_sf {
        let path = state.stockfish_path.as_deref().unwrap_or("stockfish");
        let mut backend = ProcessUciBackend::spawn(path, 2, 64)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        backend
            .analyze_position(&q, &cancel)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
    } else {
        let mut backend = LocalEngineBackend::new(32);
        backend
            .analyze_position(&q, &cancel)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
    };

    if eval.lines.is_empty() {
        return Err((StatusCode::INTERNAL_SERVER_ERROR, "No legal engine lines".to_string()));
    }

    let temp: f64 = if bot_elo >= 2200 {
        5.0
    } else {
        let t = (2200.0 - bot_elo as f64) / 8.0;
        t.max(12.0)
    };

    let best_cp = eval.lines[0].score_cp as f64;
    let weights: Vec<f64> = eval
        .lines
        .iter()
        .map(|l| (((l.score_cp as f64) - best_cp) / temp).max(-30.0).exp())
        .collect();
    let total_w: f64 = weights.iter().sum();

    let chosen_idx = if bot_elo >= 2200 || total_w <= 0.0 {
        0
    } else {
        let mut r = rand::thread_rng().gen_range(0.0..total_w);
        let mut pick = 0;
        for (idx, w) in weights.iter().enumerate() {
            r -= *w;
            if r <= 0.0 {
                pick = idx;
                break;
            }
        }
        pick
    };

    let chosen_line = &eval.lines[chosen_idx];
    let chosen_uci = chosen_line
        .pv_uci
        .first()
        .ok_or((StatusCode::INTERNAL_SERVER_ERROR, "Empty PV".to_string()))?;

    let mv = parse_uci_move(&pos, chosen_uci).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let san = move_to_san(&pos, mv);
    let mover = pos.side;
    pos.make_move(mv);

    let (ew_cp, mw) = to_white_pov(mover, chosen_line.score_cp, chosen_line.mate_in);
    let status = match pos.game_status() {
        GameStatus::Ongoing => "ongoing",
        GameStatus::Checkmate(chess_core::Color::White) => "checkmate_white",
        GameStatus::Checkmate(chess_core::Color::Black) => "checkmate_black",
        GameStatus::Stalemate => "stalemate",
        GameStatus::DrawFiftyMove => "draw_fifty_move",
        GameStatus::DrawRepetition => "draw_repetition",
        GameStatus::DrawInsufficientMaterial => "draw_insufficient_material",
    };

    Ok(Json(BotMoveResp {
        uci: mv.to_uci(),
        san,
        fen_after: pos.to_fen(),
        eval_white_cp: ew_cp,
        mate_white: mw,
        status: status.to_string(),
    }))
}

#[derive(Deserialize)]
pub struct FinishGameReq {
    pub bot_elo: u16,
    pub score: f64,
    pub pgn: String,
}

async fn finish_game(
    State(state): State<AppState>,
    Json(req): Json<FinishGameReq>,
) -> Json<PlayerProfile> {
    let mut prof = state.profile.lock().expect("profile lock");
    let before = prof.rating.rating;
    let opp = Glicko2Rating {
        rating: req.bot_elo as f64,
        rd: 60.0,
        volatility: 0.06,
    };
    let updated = update_glicko2(
        prof.rating,
        &[MatchOutcome {
            opponent: opp,
            score: req.score.clamp(0.0, 1.0),
        }],
    );
    prof.rating = updated;
    prof.games_played += 1;
    if req.score >= 0.99 {
        prof.wins += 1;
    } else if req.score <= 0.01 {
        prof.losses += 1;
    } else {
        prof.draws += 1;
    }

    let ts = format!(
        "{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    );
    prof.history.insert(
        0,
        SavedGameRecord {
            id: Uuid::new_v4().to_string(),
            timestamp: ts,
            bot_elo: req.bot_elo,
            score: req.score,
            rating_before: before,
            rating_after: updated.rating,
            pgn: req.pgn,
        },
    );
    if prof.history.len() > 50 {
        prof.history.truncate(50);
    }
    let snapshot = prof.clone();
    drop(prof);
    state.save_profile(&snapshot);
    Json(snapshot)
}

pub fn build_router(state: AppState) -> Router {
    let mut router = Router::new()
        .route("/api/health", get(get_health))
        .route("/api/engines", get(get_engines))
        .route("/api/reviews", post(start_review))
        .route("/api/reviews/{id}/events", get(stream_review_events))
        .route("/api/reviews/{id}", delete(cancel_review))
        .route("/api/analyze-position", post(analyze_position_endpoint))
        .route("/api/profile", get(get_profile))
        .route("/api/play/bot-move", post(play_bot_move))
        .route("/api/play/finish", post(finish_game))
        .layer(CorsLayer::permissive())
        .with_state(state.clone());

    if let Some(dist_dir) = state.ui_dist_dir {
        if dist_dir.exists() {
            let index_html = dist_dir.join("index.html");
            router = router.fallback_service(
                ServeDir::new(dist_dir).not_found_service(ServeFile::new(index_html)),
            );
        }
    }

    router
}
