# Chess.com-Style Engine & Game Review — Hardened POC Blueprint (V2)

> [!IMPORTANT]
> Architecture mode: **Hybrid UCI (`Stockfish` + `Custom Rust Engine`) + Custom Game Review Analyzer & React UI**

---

## 1. Custom Engine vs. Stockfish vs. Hybrid (Key Architectural Decision)

| Approach | Strength | Game Review Fidelity | Role in This Project |
|---|---|---|---|
| **Custom Rust Engine Only** | ~1800–2200 Elo (HCE) / ~2600+ (Texel + small NNUE) | Can miss 5–6 ply quiet refutations; centipawn scale drifts from Lichess/Chess.com `0.00368208` curve unless Texel-tuned | Playable bots (`UCI_Elo`), learning/customization, zero-dependency fallback |
| **Stockfish Only** | ~3600+ Elo (NNUE) | True Chess.com-grade accuracy; matches Lichess/Chess.com Win% calibration | Ground-truth Game Review evaluation (`MultiPV >= 3`) |
| **Hybrid (Recommended)** | **Both** (~3600 Elo review + custom engine) | **Best of both worlds:** Stockfish powers Chess.com-level Game Review while our custom Rust engine + analyzer handles bots, classification, CAPS, Coach, Glicko-2, and UI | **Unified `AnalysisBackend` trait** supporting both in-process Rust engine & external Stockfish UCI seamlessly |

**Note on "Stockfish + custom changes":** Stockfish is a pure search/eval engine — Chess.com's Game Review intelligence sits **on top** of Stockfish (`MultiPV >= 3`, `UCI_ShowWDL`, `searchmoves` on non-PV played moves, two-pass `N -> 0` TT warming, Expected Points, Move Classification, volatility-weighted CAPS%, Coach motif detection, and Performance Rating).
- **Native Stockfish (`g++ 13.3.0`) over `stockfish.wasm`:** Native Stockfish gives full AVX2/BMI2 speed, multi-threading (`Threads`), full NNUE net accuracy, and clean GPLv3 subprocess isolation over UCI pipes.
- **`UCI_ShowWDL` Expected Points:** When running Stockfish (`UCI_ShowWDL = true`), compute `ExpectedPoints = (W + 0.5 * D) / 1000.0` directly from Stockfish's `wdl` output — capturing endgame/opposite-bishop drawishness far more accurately than a flat `W(cp)` curve (falling back to the `W(cp)` sigmoid for our custom engine).
- **Custom Human-Like Bot Wrapper:** Sample `MultiPV 5–10` lines with a rating-calibrated **Boltzmann softmax temperature** in Rust to simulate natural human play down to 400 Elo (tracked with Glicko-2).

---

## 2. Hardened System Architecture

```mermaid
flowchart LR
    UI["React + TS UI"] -->|"POST /api/reviews"| API["Axum Server + SSE + CancellationToken"]
    API -->|"pgn-reader + clk + ECO Zobrist"| PGN["Game Normalizer"]
    PGN -->|"2-Pass Reverse-Order (N -> 0)"| Pool["AnalysisBackend Trait"]
    Pool -->|"In-Process"| Custom["Custom Rust Engine (chess-engine)"]
    Pool -->|"UCI Child / Stockfish"| SF["Stockfish UCI (MultiPV >= 3 + searchmoves)"]
    Pool -->|"PlyEval (White & Mover POV)"| Review["Win% + Classifier + Floored CAPS + Coach"]
    Review -->|"SSE Progress & Drop-Guard"| UI
```

---

## 3. Critical Bugs & Edge Cases Prevented (From Principal Audit)

### A. Bitboard & Chess Rules (`chess-core`)
1. **Horizontal En Passant Pin:** Remove *both* `from_sq` and `captured_pawn_sq` from occupancy before testing rank rook/queen pins on the king (`8/8/8/K2pP2r/8/8/8/7k w - d6 0 1`). Also allow EP capture as a valid check evasion when the double pawn push itself delivered check.
2. **Castling Rights & Zobrist EP Correctness:**
   - Clear castling rights using `CASTLING_MASK[from] & CASTLING_MASK[to]` (clears `WK` if `...Bxh1` captures an unmoved rook).
   - For `O-O-O`, `b1`/`b8` must be *empty* (can be attacked); only king start, transit (`d1`/`d8`), and target (`c1`/`c8`) cannot be attacked.
   - Hash `ep_square` into the Zobrist key **only when a legal EP capture exists** (prevents false TT/3-fold repetition misses).
3. **50-Move vs. Checkmate Precedence:** Always check `legal_moves.is_empty()` **before** `halfmove_clock >= 100` (delivering checkmate on move 50 wins).
4. **Dead Positions Only:** Restrict auto-draw insufficient material to FIDE dead positions (`K vs K`, `K+N vs K`, `K+B vs K`, `K+B vs K+B` same-color bishops). Support all underpromotions (`N`, `B`, `R`, `Q`).
5. **Repetition History & QS Check Evasions:** Null-move clears/restores `ep_square`; repetition scan stops at `max(last_irreversible_ply, last_null_move_ply)`. Inside Quiescence Search, when `in_check`, generate **all legal check evasions (including quiet moves)** and **do not stand-pat**.

### B. Search, TT & `MultiPV` (`chess-engine`)
1. **TT Mate-Distance Normalization:** Store `score_to_tt(score, ply)` and restore `score_from_tt(score, ply)` so mate distances never drift across depths. Skip TT mate cutoffs when `halfmove_clock >= 90`.
2. **4 `MultiPV >= 3` Safeguards:**
   - Disable narrow aspiration windows (or track per-PV bounds) when `MultiPV > 1`.
   - Never return immediate TT cutoffs at `ply == 0` when `MultiPV > 1` or `searchmoves` is active.
   - Commit depth `D`'s `MultiPV` list **atomically** only after all `k` PVs finish depth `D` (prevents partial-iteration rank inversion on stop).
   - Implement `searchmoves` so played moves outside `MultiPV[0..3]` are evaluated at matching root budget.
3. **NMP, LMR, Killers & Abort Safety:**
   - Disable NMP in Pawn-only endgames (`non_pawn_material == 0`), in check, after null-move, or when `static_eval < beta`; verify at `depth >= 12`.
   - LMR must re-search full-window `(alpha, beta)` on fail-high; never reduce checks/promotions/captures/killers.
   - Killers store **quiet** beta-cutoffs only.
   - Disable QS delta pruning when pawns sit on the 7th rank or in low-material endgames.
   - **Never** write into TT or overwrite `root_best_move` once `stop` is triggered. Never cache path-dependent repetition `0` scores as exact TT bounds.

### C. Win%, Move Classification, CAPS & Glicko-2 (`chess-review`)
1. **Strict POV Separation:** UCI scores are side-to-move POV. Separate `eval_white_cp` / `win_prob_white` (for Eval Graph) from `win_prob_mover_best` / `win_prob_mover_played` (negating `pos_{i+1}` when used).
2. **Eliminate Horizon Skew & `PV1` Self-Contradiction:**
   - **Hard invariant:** If `played_move == pv1_move`, force `delta_w = 0.0`.
   - If `played_move` is in `MultiPV[1..k]`, read `win_prob_mover_played` directly from ply `i`'s `MultiPV` result (same root, same horizon).
   - Otherwise, run `searchmoves <played_move>` at ply `i` with matching node budget.
3. **Smooth Mate-to-CP Mapping:** Avoid hard clamping `cp` at `±1000` (which creates a `0.0246` cliff next to `mate = 1.0`). Use `±4000` (`W(4000) ≈ 0.9999996`) and map `mate ±m` smoothly (`1.0 - 0.002 * min(m, 25)`), plus explicit mate-miss overrides. Handle terminal ply `N` (`mate 0` / stalemate) explicitly.
4. **Classification Priority Order:** `Book` -> `Forced` -> `Brilliant` -> `Great` -> `Miss` -> `{Best, Excellent, Good, Inaccuracy, Mistake, Blunder}`:
   - `Book`: Zobrist-keyed ECO lookup, guarded by `delta_w <= 0.08`, latched `false` permanently once exited.
   - `Forced`: 1 legal move (precedes `Brilliant`/`Great`).
   - `Brilliant (!!)`: `legal_moves > 1`, `delta_w <= 0.02`, `win_prob_mover_played >= 0.45` (not dead lost!), `win_prob_mover_best < 0.85`, genuine non-pawn piece sacrifice (`SEE < -100` or newly hanging friendly piece `>= 250 cp`), and materially better than non-sacrificing alternatives.
   - `Great (!)`: `delta_w <= 0.01`, `delta_w_pv2 >= 0.12`, and `win_prob_mover_played >= 0.35`.
   - `Miss (✗)` vs `Blunder (??)`: Guard `i > 0`. When opponent just blundered/mistook (`opp_delta_w >= 0.10`) and mover misses (`delta_w >= 0.10`), tag **`Miss`** if mover stays `>= 0.35`, or **`Blunder`** if dropping below `0.35` with `delta_w > 0.20`.
5. **CAPS Harmonic Mean Zero-Division Fix:** Floor `accuracy_i` at `>= 1.0` inside the harmonic mean (so a `0.0` blunder doesn't produce `Infinity`/`NaN`), clamp sliding volatility window `w = clamp(plies / 10, 2, 8)`, and return `100.0` for all-Book/0-move segments.
6. **Glicko-2 vs. Performance Elo:** Use Glicko-2 (with Illinois root-finding for `sigma'`, `max_iters = 100`, `RD` clamped `[30, 350]`) for persistent Play-vs-Engine ratings, and an accuracy/opponent-bounded Performance Elo for uploaded PGNs (clamped on short miniatures).

### D. PGN & Backend Concurrency
- Use `pgn-reader` for nested variations `(...)`, `{[%clk ...]}`, NAGs (`$1`), and `[SetUp "1"]` Black-to-move FENs (always read `pos.side_to_move()`, never `ply % 2`).
- Use **1 persistent multi-threaded engine** per Game Review walking `N -> 0` (no `ucinewgame` between plies!) so TT warming actually works, paired with **fixed node budgets** (`go nodes ...`) for deterministic progress-bar ETA and an `axum` `CancellationToken` drop-guard to kill searches immediately on SSE disconnect.

---

## 4. Workspace Structure & Hardened Data Contract

```text
chess-review/
├── Cargo.toml
├── crates/
│   ├── chess-core/       # Bitboards, Magics, Position, Legal-EP Zobrist, SEE, Perft, SAN/FEN
│   ├── chess-engine/     # Evaluator trait (Texel HCE + NNUE-ready), PVS, TT, QS, MultiPV, chess-uci
│   ├── chess-review/     # pgn-reader, Zobrist ECO, Two-pass AnalysisBackend, Classifier, CAPS, Coach, Glicko-2
│   └── review-server/    # Axum HTTP + SSE + CancellationToken + SQLite/JSON game store
└── web/                  # React + TypeScript + Vite (Board + SVG arrows + EvalBar + EvalGraph + Progress)
```

```rust
pub struct PlyEval {
    pub ply: usize,
    pub side_to_move: Color,         // Never inferred from ply % 2
    pub eval_white_cp: Option<i32>,  // Strictly White-POV for Eval Graph
    pub mate_white: Option<i32>,     // +M = White mates, -M = Black mates
    pub win_prob_white: f64,         // [0.0, 1.0] White-POV
    pub win_prob_mover_best: f64,    // Mover-POV at ply i
    pub win_prob_mover_played: f64,  // Mover-POV (delta_w = 0 forced if played == PV1)
    pub delta_w: f64,                // max(0.0, win_prob_mover_best - win_prob_mover_played)
    pub accuracy: f64,               // [0.0, 100.0] (floored >= 1.0 in harmonic mean)
    pub classification: MoveClass,   // Book|Forced|Brilliant|Great|Best|Excellent|Good|Inaccuracy|Mistake|Blunder|Miss
    pub top_lines: Vec<PvLine>,      // Complete-depth MultiPV >= 3
    pub clock_ms: Option<u64>,
    pub coach_note: CoachNote,
}
```

---

## 5. 4-Phase Build & Verification Gates (Stockfish-First + Custom Engine Plug-In)
1. **Phase 1 (`chess-core` + Native Stockfish Setup):** Custom Bitboards + Magics + Movegen + `SEE` + compile/wire native Stockfish UCI (`MultiPV`, `UCI_ShowWDL`, `searchmoves`) -> **Gate:** Exact `perft` suite (horizontal EP pin, rook-capture castling) + 10k-game differential fuzzer vs `shakmaty` (`0` mismatches) + Stockfish `UCI_ShowWDL`/`MultiPV` smoke test.
2. **Phase 2 (`chess-review` + `review-server` + `web` — Immediate ~3600-Elo Game Review):** `pgn-reader` + `[%clk]` + ECO Zobrist + Two-pass `N -> 0` analyzer + Classifier + floored CAPS + Coach + Glicko-2 + `axum` SSE (`CancellationToken`) + React UI -> **Gate:** Golden-game suite (`!!`/`!`/`✗`, Black-start FEN, nested variations, non-NaN CAPS), SSE abort leak test (`0` orphan tasks), E2E PGN upload -> live progress bar -> interactive Game Review.
3. **Phase 3 (`chess-engine` — Custom Rust Search Engine):** Alpha-Beta/PVS + TT + QS + NMP + LMR + CheckExt + RFP + `MultiPV` + `searchmoves` + Texel-tuned HCE (NNUE-ready `Evaluator` trait) + `chess-uci` binary -> **Gate:** Mate-in-1..4 suite, `MultiPV` atomic-depth/abort tests, UCI compliance, >= 2000 Elo gauntlet.
4. **Phase 4 (Hybrid Toggle & Bot Arena):** Plug `LocalEngineBackend` alongside `ProcessUciBackend` in UI (`Stockfish 17 NNUE` vs `Custom Rust Engine` selector, side-by-side classification comparison, Boltzmann `MultiPV` human-like bots + Glicko-2 progression).
