# Chess Review

[![CI](https://github.com/sairamg8/chess-review/actions/workflows/ci.yml/badge.svg)](https://github.com/sairamg8/chess-review/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust&logoColor=white)
![React 18](https://img.shields.io/badge/React-18-61dafb?logo=react&logoColor=white)
![TypeScript](https://img.shields.io/badge/TypeScript-5-3178c6?logo=typescript&logoColor=white)

An open-source, self-hosted **Chess.com-style Game Review & Chess Engine** written in **Rust** and **React/TypeScript**. Analyze PGNs and Chess.com games locally with a **hybrid Stockfish UCI + custom Rust chess engine**, complete with MultiPV analysis, Expected Points (`UCI_ShowWDL`), move classification, CAPS accuracy, Coach annotations, and a Glicko-2 bot arena.

> **Architecture deep dive:** [`docs/POC_ARCHITECTURE.md`](docs/POC_ARCHITECTURE.md)

---

## Key Features

- **Hybrid analysis backend** — runs native **Stockfish** over UCI (`MultiPV >= 3`, `UCI_ShowWDL`, `searchmoves`) or falls back seamlessly to the built-in **custom Rust engine** with zero external dependencies.
- **Chess.com-style move classification** — `Book`, `Forced`, `Brilliant (!!)`, `Great (!)`, `Best`, `Excellent`, `Good`, `Inaccuracy`, `Mistake`, `Miss`, and `Blunder (??)` with strict mover-POV math and `PV1` self-contradiction guards.
- **CAPS accuracy & Win% graph** — two-pass reverse-order (`N -> 0`) TT-warmed analysis with smooth mate-to-centipawn mapping and volatility-weighted floored harmonic mean accuracy.
- **Coach notes & opening recognition** — Zobrist-keyed ECO opening lookup (`crates/chess-review/data/openings/`) plus tactical motif feedback.
- **Bot arena & Glicko-2 ratings** — play against rating-calibrated bots sampled with Boltzmann softmax temperatures and tracked with Glicko-2.
- **Streaming web UI** — React + TypeScript + Vite + Chessground board with SSE live progress, evaluation bar/graph, cancellation drop-guards, and PGN / Chess.com username import.

---

## Workspace Structure

```text
chess-review/
├── crates/
│   ├── chess-core/      # Bitboards, move gen, legal-EP Zobrist, SEE, perft, SAN/FEN
│   ├── chess-engine/    # Custom Rust engine: PVS, TT, QS, MultiPV, UCI binary
│   ├── chess-review/    # PGN parser, ECO book, Win%, Classifier, CAPS, Coach, Glicko-2
│   └── review-server/   # Axum HTTP + SSE server with cancellation drop-guards
├── web/                 # React + TypeScript + Vite + Chessground frontend
├── scripts/             # Parity validation script (validate_parity.py)
└── docs/                # Architecture & edge-case design notes
```

---

## Quick Start

### Prerequisites

- **Rust** (stable toolchain)
- **Node.js 20+** and npm
- **Optional:** Native **Stockfish** binary for full ~3600+ Elo Game Review accuracy

### 1. Clone and optionally attach Stockfish

```bash
git clone https://github.com/sairamg8/chess-review.git
cd chess-review
```

To use Stockfish (GPLv3 subprocess, not bundled in this repo), either:

- Set `CHESS_STOCKFISH_PATH=/path/to/stockfish`, **or**
- Place the executable at `engines/stockfish-bin`.

Without Stockfish, the server automatically uses the built-in custom Rust engine.

### 2. Build the frontend & run the server

```bash
cd web && npm install && npm run build && cd ..
cargo run --release -p review-server
```

Open [http://127.0.0.1:8080](http://127.0.0.1:8080).

### Development Mode

Run the backend and frontend dev servers in separate terminals:

```bash
cargo run -p review-server
```

```bash
cd web && npm run dev
```

### Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `CHESS_STOCKFISH_PATH` | `engines/stockfish-bin` | Path to optional native Stockfish binary |
| `CHESS_BIND_ADDR` | `127.0.0.1:8080` | HTTP server bind address |
| `CHESS_PROJECT_ROOT` | workspace root | Override root path for `data/` and `web/dist/` |

---

## Testing & Parity Validation

```bash
cargo test --workspace
```

With the server running locally, verify MultiPV completeness and accuracy parity on reference games:

```bash
python3 scripts/validate_parity.py --base http://127.0.0.1:8080 --preset standard
```

---

## Credits & Licensing

- **This repository:** MIT License — see [`LICENSE`](LICENSE).
- **Stockfish:** Optional external binary (GPLv3), invoked strictly as a separate UCI subprocess and **not bundled** here.
- **ECO Opening Data:** TSV files under `crates/chess-review/data/openings/` sourced from [Lichess chess-openings](https://github.com/lichess-org/chess-openings) (CC0).

---

*Built by Sairam Gudiputi · [sairamgudiputi8@gmail.com](mailto:sairamgudiputi8@gmail.com)*
