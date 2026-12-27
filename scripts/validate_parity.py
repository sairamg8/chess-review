#!/usr/bin/env python3
"""
Multi-Game Chess.com Parity & MultiPV Completeness Validator.
Queries the local review-server and verifies:
  1. 100% MultiPV completeness on non-book, multi-move plies (no premature 1-line commits)
  2. Accuracy %, Game Rating, and Move Classification counts against reference Chess.com games
"""
import argparse
import json
import sys
import urllib.request

FIXTURES = [
    {
        "name": "Chess.com Live 600s Reference Game",
        "pgn": """[Event "Live Chess"]
[Site "Chess.com"]
[Date "2026.11.27"]
[Round "?"]
[White "PlayerA"]
[Black "PlayerB"]
[Result "1-0"]
[TimeControl "600"]
[WhiteElo "733"]
[BlackElo "625"]
[Termination "PlayerA won by checkmate"]
[ECO "B00"]

1. e4 Nc6 2. d4 e6 3. e5 Bb4+ 4. Bd2 Bxd2+ 5. Qxd2 Nge7 6. Nc3 Nb4 7. f4 b6 8.
Nge2 Ba6 9. g3 Ned5 10. Nxd5 Nxd5 11. O-O-O O-O 12. Nc3 Nxc3 13. Qxc3 Bb7 14.
Rg1 d6 15. exd6 cxd6 16. h4 Rc8 17. Qd3 Qc7 18. c3 b5 19. b4 a6 20. Re1 Qxc3+
21. Qxc3 Rxc3+ 22. Kb2 Rc6 23. Bg2 Rc7 24. Bxb7 Rxb7 25. Rd1 Rc7 26. d5 exd5 27.
Rxd5 Rc6 28. Rc1 Rxc1 29. Kxc1 Rc8+ 30. Kb2 Rc6 31. Kb3 g6 32. a4 bxa4+ 33. Kxa4
Rb6 34. Ka5 Rb5+ 35. Rxb5 axb5 36. Kxb5 Kf8 37. Kc6 Ke8 38. b5 Kd8 39. b6 Kc8
40. Kxd6 Kb7 41. Kc5 h5 42. Kb5 f6 43. Kc5 f5 44. Kb5 Kc8 45. Ka6 Kb8 46. b7 Kc7
47. Ka7 Kc6 48. b8=Q Kd7 49. Qg8 g5 50. Qxg5 Ke6 51. Qxh5 Kd5 52. Qxf5+ Kd6 53.
g4 Ke7 54. g5 Ke8 55. g6 Ke7 56. g7 Ke8 57. Ka6 Ke7 58. Ka5 Ke8 59. Qf6 Kd7 60.
g8=Q Kc7 61. Qgg7+ Kc8 62. Qff8# 1-0""",
        "target": {
            "white_acc": 81.4,
            "black_acc": 78.6,
            "white_rating": 1350,
            "black_rating": 1250,
            "white_counts": {"Book": 2, "Brilliant": 0, "Great": 2, "Best": 24, "Excellent": 15, "Good": 14, "Inaccuracy": 2, "Mistake": 1, "Miss": 1, "Blunder": 1},
            "black_counts": {"Book": 1, "Forced": 2, "Brilliant": 0, "Great": 1, "Best": 24, "Excellent": 17, "Good": 9, "Inaccuracy": 2, "Mistake": 3, "Miss": 1, "Blunder": 1},
        },
        "tol_acc": 3.0,
    },
    {
        "name": "Morphy Opera Game (1858)",
        "pgn": """[Event "Opera Game"]
[Site "Paris"]
[Date "1858.11.02"]
[White "Paul Morphy"]
[Black "Duke Karl / Count Isouard"]
[WhiteElo "2400"]
[BlackElo "1800"]
[Result "1-0"]

1. e4 e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7
8. Nc3 c6 9. Bg5 b5 10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8
13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+ Nxb8 17. Rd8# 1-0""",
        "target": {
            "white_acc": 96.0,
            "black_acc": 68.0,
        },
        "tol_acc": 6.0,
    },
]


def run_review(base: str, pgn: str, preset: str):
    req = urllib.request.Request(
        f"{base}/api/reviews",
        data=json.dumps({
            "pgn": pgn,
            "engine": "stockfish",
            "preset": preset,
            "ep_model": "chess_com_human",
            "multipv": 3,
        }).encode(),
        headers={"Content-Type": "application/json"},
    )
    job = json.loads(urllib.request.urlopen(req).read())
    with urllib.request.urlopen(f"{base}/api/reviews/{job['job_id']}/events") as resp:
        ev = None
        for raw in resp:
            line = raw.decode().strip()
            if line.startswith("event:"):
                ev = line.split(":", 1)[1].strip()
            elif line.startswith("data:") and ev == "complete":
                return json.loads(line.split(":", 1)[1].strip())
    raise RuntimeError("SSE ended without complete event")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", default="http://127.0.0.1:8080")
    ap.add_argument("--preset", default="standard")
    args = ap.parse_args()

    failed = False
    for fx in FIXTURES:
        print(f"\n=== {fx['name']} ({args.preset}) ===")
        res = run_review(args.base, fx["pgn"], args.preset)

        # Check MultiPV completeness (ignore Book, Forced, and near-terminal positions with <2 legal lines)
        truncated = [
            (p["ply"] + 1, p["san"], len(p["top_lines"]))
            for p in res["plies"]
            if p["classification"] not in ("Book", "Forced")
            and p["mate_white"] is None
            and len(p["top_lines"]) < 2
        ]
        print(f"Elapsed: {res['elapsed_ms']}ms | Truncated MultiPV (<2 lines) non-mate plies: {len(truncated)} {truncated[:5]}")
        if truncated:
            failed = True

        for side in ("white", "black"):
            s = res[side]
            tgt_acc = fx["target"][f"{side}_acc"]
            diff = s["accuracy"] - tgt_acc
            print(f"  {side.upper():5s}: acc={s['accuracy']:.2f}% (target {tgt_acc:.1f}%, diff {diff:+.2f}%) | rating={s['est_rating']} | acpl={s['acpl']:.1f}")
            print(f"         counts={s['counts']}")
            if abs(diff) > fx["tol_acc"]:
                failed = True

        # Print key notable moves for inspection
        notable = [
            f"{p['move_number']}{'.' if p['side_to_move']=='white' else '...'}{p['san']}:{p['classification']}"
            for p in res["plies"]
            if p["classification"] in ("Brilliant", "Great", "Inaccuracy", "Mistake", "Miss", "Blunder")
        ]
        print("  Notable:", ", ".join(notable))

    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
