use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chess_core::{parse_uci_move, Position};
use chess_engine::{Engine, SearchLimits};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug)]
pub struct BackendPvLine {
    pub multipv: usize,
    pub depth: u8,
    pub score_cp: i32,
    pub mate_in: Option<i32>,
    pub wdl: Option<(u32, u32, u32)>,
    pub pv_uci: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct BackendEval {
    pub lines: Vec<BackendPvLine>,
    pub nodes: u64,
    pub nps: u64,
}

#[derive(Clone, Debug)]
pub struct PositionQuery<'a> {
    pub fen: &'a str,
    pub starting_fen: Option<&'a str>,
    pub moves_uci: &'a [String],
    pub nodes: u64,
    pub depth: Option<u8>,
    pub multipv: usize,
    pub searchmoves: &'a [String],
}

impl<'a> PositionQuery<'a> {
    pub fn from_fen(fen: &'a str, nodes: u64, depth: Option<u8>, multipv: usize) -> Self {
        Self {
            fen,
            starting_fen: None,
            moves_uci: &[],
            nodes,
            depth,
            multipv,
            searchmoves: &[],
        }
    }
}

#[async_trait]
pub trait AnalysisBackend: Send {
    fn name(&self) -> &str;
    async fn new_game(&mut self) -> Result<(), String>;
    async fn analyze_position(
        &mut self,
        query: &PositionQuery<'_>,
        cancel: &CancellationToken,
    ) -> Result<BackendEval, String>;
}

fn build_position_from_query(query: &PositionQuery<'_>) -> Result<Position, String> {
    if let Some(start_fen) = query.starting_fen {
        if !query.moves_uci.is_empty() {
            let mut pos = Position::from_fen(start_fen)?;
            for u in query.moves_uci {
                let m = parse_uci_move(&pos, u)?;
                pos.make_move(m);
            }
            return Ok(pos);
        }
    }
    Position::from_fen(query.fen)
}

/// In-process wrapper over our custom Rust `chess-engine` (zero IPC overhead).
pub struct LocalEngineBackend {
    engine: Arc<Mutex<Engine>>,
    name: String,
}

impl LocalEngineBackend {
    pub fn new(hash_mb: usize) -> Self {
        Self {
            engine: Arc::new(Mutex::new(Engine::new(hash_mb))),
            name: "Custom Rust Bitboard Engine (HCE)".to_string(),
        }
    }
}

#[async_trait]
impl AnalysisBackend for LocalEngineBackend {
    fn name(&self) -> &str {
        &self.name
    }

    async fn new_game(&mut self) -> Result<(), String> {
        let eng = Arc::clone(&self.engine);
        tokio::task::spawn_blocking(move || {
            if let Ok(mut guard) = eng.lock() {
                guard.clear();
            }
        })
        .await
        .map_err(|e| e.to_string())
    }

    async fn analyze_position(
        &mut self,
        query: &PositionQuery<'_>,
        cancel: &CancellationToken,
    ) -> Result<BackendEval, String> {
        if cancel.is_cancelled() {
            return Err("cancelled".to_string());
        }

        let mut pos = build_position_from_query(query)?;
        let mut parsed_sm = Vec::with_capacity(query.searchmoves.len());
        for sm in query.searchmoves {
            parsed_sm.push(parse_uci_move(&pos, sm)?);
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_watcher = Arc::clone(&stop);
        let cancel_clone = cancel.clone();
        let watcher = tokio::spawn(async move {
            cancel_clone.cancelled().await;
            stop_watcher.store(true, Ordering::Relaxed);
        });

        let eng = Arc::clone(&self.engine);
        let limits = SearchLimits {
            depth: Some(query.depth.unwrap_or(28)),
            nodes: Some(query.nodes.max(1_000)),
            movetime_ms: None,
            multipv: query.multipv.max(1),
            searchmoves: parsed_sm,
        };

        let res = tokio::task::spawn_blocking(move || {
            let mut guard = eng.lock().map_err(|_| "engine mutex poisoned".to_string())?;
            Ok::<_, String>(guard.search(&mut pos, &limits, &stop, |_, _, _| {}))
        })
        .await
        .map_err(|e| e.to_string())??;

        watcher.abort();

        if cancel.is_cancelled() {
            return Err("cancelled".to_string());
        }

        let nps = if res.elapsed_ms > 0 {
            res.nodes * 1000 / res.elapsed_ms
        } else {
            res.nodes * 1000
        };

        let lines = res
            .lines
            .into_iter()
            .map(|l| BackendPvLine {
                multipv: l.multipv,
                depth: l.depth,
                score_cp: l.score_cp,
                mate_in: l.mate_in,
                wdl: None,
                pv_uci: l.pv.into_iter().map(|m| m.to_uci()).collect(),
            })
            .collect();

        Ok(BackendEval {
            lines,
            nodes: res.nodes,
            nps,
        })
    }
}

/// External UCI child-process backend (for Native Stockfish NNUE).
pub struct ProcessUciBackend {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    engine_name: String,
    has_wdl: bool,
    has_syzygy: bool,
    last_multipv: usize,
}

impl ProcessUciBackend {
    pub async fn spawn(binary_path: &str, threads: usize, hash_mb: usize) -> Result<Self, String> {
        let mut cmd = Command::new(binary_path);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn UCI binary `{binary_path}`: {e}"))?;

        let stdin = child.stdin.take().ok_or("missing stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("missing stdout")?);
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                    line.clear();
                }
            });
        }

        let mut backend = Self {
            _child: child,
            stdin,
            stdout,
            engine_name: "Stockfish UCI".to_string(),
            has_wdl: false,
            has_syzygy: false,
            last_multipv: 1,
        };

        backend.send_line("uci").await?;
        let mut line = String::new();
        loop {
            line.clear();
            let n = backend
                .stdout
                .read_line(&mut line)
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("UCI engine exited during handshake".to_string());
            }
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("id name ") {
                backend.engine_name = rest.trim().to_string();
            } else if trimmed.contains("name UCI_ShowWDL") {
                backend.has_wdl = true;
            } else if trimmed.contains("name SyzygyPath") {
                backend.has_syzygy = true;
            } else if trimmed == "uciok" {
                break;
            }
        }

        backend
            .send_line(&format!("setoption name Threads value {}", threads.max(1)))
            .await?;
        backend
            .send_line(&format!("setoption name Hash value {}", hash_mb.max(16)))
            .await?;
        if backend.has_wdl {
            backend
                .send_line("setoption name UCI_ShowWDL value true")
                .await?;
        }
        if backend.has_syzygy {
            if let Ok(tb_path) = std::env::var("CHESS_SYZYGY_PATH") {
                if !tb_path.trim().is_empty() && std::path::Path::new(tb_path.trim()).exists() {
                    backend
                        .send_line(&format!("setoption name SyzygyPath value {}", tb_path.trim()))
                        .await?;
                }
            }
        }
        backend.wait_ready().await?;
        Ok(backend)
    }

    async fn send_line(&mut self, cmd: &str) -> Result<(), String> {
        self.stdin
            .write_all(format!("{cmd}\n").as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        self.stdin.flush().await.map_err(|e| e.to_string())
    }

    async fn wait_ready(&mut self) -> Result<(), String> {
        self.send_line("isready").await?;
        let mut line = String::new();
        loop {
            line.clear();
            let n = self
                .stdout
                .read_line(&mut line)
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("UCI engine closed before readyok".to_string());
            }
            if line.trim() == "readyok" {
                return Ok(());
            }
        }
    }
}

fn parse_uci_info_line(line: &str) -> Option<(BackendPvLine, u64, u64)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.first().copied() != Some("info") {
        return None;
    }
    if tokens.contains(&"upperbound") || tokens.contains(&"lowerbound") {
        return None;
    }
    let pv_idx = tokens.iter().position(|&t| t == "pv")?;
    if pv_idx + 1 >= tokens.len() {
        return None;
    }

    let mut depth: u8 = 0;
    let mut multipv: usize = 1;
    let mut score_cp: i32 = 0;
    let mut mate_in: Option<i32> = None;
    let mut wdl: Option<(u32, u32, u32)> = None;
    let mut nodes: u64 = 0;
    let mut nps: u64 = 0;

    let mut i = 1;
    while i < pv_idx {
        match tokens[i] {
            "depth" if i + 1 < pv_idx => {
                depth = tokens[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "multipv" if i + 1 < pv_idx => {
                multipv = tokens[i + 1].parse().unwrap_or(1);
                i += 2;
            }
            "nodes" if i + 1 < pv_idx => {
                nodes = tokens[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "nps" if i + 1 < pv_idx => {
                nps = tokens[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "score" if i + 2 < pv_idx => {
                match tokens[i + 1] {
                    "cp" => {
                        score_cp = tokens[i + 2].parse().unwrap_or(0);
                        mate_in = None;
                    }
                    "mate" => {
                        let m = tokens[i + 2].parse().unwrap_or(0);
                        mate_in = Some(m);
                        score_cp = if m >= 0 { 30_000 - m } else { -30_000 - m };
                    }
                    _ => {}
                }
                i += 3;
            }
            "wdl" if i + 3 < pv_idx => {
                if let (Ok(w), Ok(d), Ok(l)) = (
                    tokens[i + 1].parse::<u32>(),
                    tokens[i + 2].parse::<u32>(),
                    tokens[i + 3].parse::<u32>(),
                ) {
                    wdl = Some((w, d, l));
                }
                i += 4;
            }
            _ => {
                i += 1;
            }
        }
    }

    if depth == 0 {
        return None;
    }

    let pv_uci = tokens[pv_idx + 1..].iter().map(|s| s.to_string()).collect();
    Some((
        BackendPvLine {
            multipv,
            depth,
            score_cp,
            mate_in,
            wdl,
            pv_uci,
        },
        nodes,
        nps,
    ))
}

#[async_trait]
impl AnalysisBackend for ProcessUciBackend {
    fn name(&self) -> &str {
        &self.engine_name
    }

    async fn new_game(&mut self) -> Result<(), String> {
        self.send_line("ucinewgame").await?;
        self.wait_ready().await
    }

    async fn analyze_position(
        &mut self,
        query: &PositionQuery<'_>,
        cancel: &CancellationToken,
    ) -> Result<BackendEval, String> {
        if cancel.is_cancelled() {
            return Err("cancelled".to_string());
        }

        let mpv = query.multipv.max(1);
        if mpv != self.last_multipv {
            self.send_line(&format!("setoption name MultiPV value {mpv}"))
                .await?;
            self.last_multipv = mpv;
        }

        // Preserve full move history when available so Stockfish detects 3-fold repetitions accurately
        let pos_cmd = if let Some(start_fen) = query.starting_fen {
            if query.moves_uci.is_empty() {
                if start_fen == Position::STARTPOS_FEN {
                    "position startpos".to_string()
                } else {
                    format!("position fen {start_fen}")
                }
            } else if start_fen == Position::STARTPOS_FEN {
                format!("position startpos moves {}", query.moves_uci.join(" "))
            } else {
                format!("position fen {start_fen} moves {}", query.moves_uci.join(" "))
            }
        } else {
            format!("position fen {}", query.fen)
        };
        self.send_line(&pos_cmd).await?;

        let mut go_cmd = if let Some(d) = query.depth {
            format!("go depth {} nodes {}", d.max(1), query.nodes.max(1_000))
        } else {
            format!("go nodes {}", query.nodes.max(1_000))
        };
        if !query.searchmoves.is_empty() {
            go_cmd.push_str(" searchmoves ");
            go_cmd.push_str(&query.searchmoves.join(" "));
        }
        self.send_line(&go_cmd).await?;

        let mut committed: Vec<BackendPvLine> = Vec::new();
        let mut current_depth: u8 = 0;
        let mut depth_buf: Vec<BackendPvLine> = Vec::new();
        let mut last_nodes: u64 = 0;
        let mut last_nps: u64 = 0;
        let mut line = String::new();

        loop {
            line.clear();
            let read_res = tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = self.send_line("stop").await;
                    let mut drain = String::new();
                    while let Ok(n) = self.stdout.read_line(&mut drain).await {
                        if n == 0 || drain.trim().starts_with("bestmove") {
                            break;
                        }
                        drain.clear();
                    }
                    return Err("cancelled".to_string());
                }
                res = self.stdout.read_line(&mut line) => res,
            };

            let n = read_res.map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("UCI engine exited unexpectedly".to_string());
            }

            let trimmed = line.trim();
            if trimmed.starts_with("bestmove") {
                if !depth_buf.is_empty()
                    && (committed.is_empty()
                        || depth_buf.len() >= mpv
                        || depth_buf.len() >= committed.len())
                {
                    depth_buf.sort_by_key(|l| l.multipv);
                    committed = depth_buf;
                }
                break;
            }
            if let Some((pv_line, nd, nps)) = parse_uci_info_line(trimmed) {
                last_nodes = last_nodes.max(nd);
                last_nps = nps.max(last_nps);

                if pv_line.depth != current_depth {
                    if !depth_buf.is_empty()
                        && (committed.is_empty()
                            || depth_buf.len() >= mpv
                            || depth_buf.len() >= committed.len())
                    {
                        depth_buf.sort_by_key(|l| l.multipv);
                        committed = std::mem::take(&mut depth_buf);
                    } else {
                        depth_buf.clear();
                    }
                    current_depth = pv_line.depth;
                }
                if let Some(existing) = depth_buf.iter_mut().find(|x| x.multipv == pv_line.multipv) {
                    *existing = pv_line;
                } else {
                    depth_buf.push(pv_line);
                }
            }
        }

        Ok(BackendEval {
            lines: committed,
            nodes: last_nodes,
            nps: last_nps,
        })
    }
}
