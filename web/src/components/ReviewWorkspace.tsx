import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Chess } from 'chess.js';
import {
  AlertTriangle,
  ChevronFirst,
  ChevronLast,
  ChevronLeft,
  ChevronRight,
  Compass,
  Download,
  FlipVertical2,
  Pause,
  Play,
  RotateCcw,
  Search,
  Sparkles,
  Square,
  Target,
  Upload,
  Zap,
} from 'lucide-react';
import { BoardArrow, ChessBoardView } from './ChessBoardView';
import { EvalGraph, TimeChart } from './EvalGraph';
import {
  analyzePosition,
  cancelReviewJob,
  fetchChessComRecentGames,
  formatDurationMs,
  formatEvalScore,
  startReviewJob,
  subscribeReviewEvents,
} from '../api';
import {
  CLASS_META,
  ChessComGameItem,
  DepthPreset,
  EngineKind,
  EnginesResp,
  ExpectedPointsModel,
  GameReviewResult,
  PlyEval,
  PvLineDto,
  ReviewProgressEvent,
  SUMMARY_CLASSES,
} from '../types';

const SAMPLE_PGN = `[Event "Opera Game"]
[Site "Paris"]
[Date "1858.11.02"]
[White "Paul Morphy"]
[Black "Duke Karl / Count Isouard"]
[WhiteElo "2400"]
[BlackElo "1800"]
[Result "1-0"]

1. e4 e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7
8. Nc3 c6 9. Bg5 b5 10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8
13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+ Nxb8 17. Rd8# 1-0`;

interface ExploreNode {
  fen: string;
  lastMove: [string, string] | null;
  san: string | null;
  lines: PvLineDto[];
}

interface ReviewWorkspaceProps {
  engines: EnginesResp | null;
  incomingPgn: string | null;
  onConsumedIncomingPgn: () => void;
}

function computeBarWhitePct(
  cp: number | null,
  mate: number | null,
  fallbackWpWhite: number,
  plyForMateCheck?: PlyEval | null,
): number {
  if (mate !== null) {
    if (mate === 0) {
      if (plyForMateCheck) {
        return plyForMateCheck.side_to_move === 'white' ? 100 : 0;
      }
      return fallbackWpWhite >= 0.5 ? 100 : 0;
    }
    return mate > 0 ? 100 : 0;
  }
  if (cp !== null) {
    const pct = 100 / (1 + Math.exp(-0.004 * Math.max(-2000, Math.min(2000, cp))));
    return Math.max(4, Math.min(96, pct));
  }
  return Math.max(4, Math.min(96, fallbackWpWhite * 100));
}

export const ReviewWorkspace: React.FC<ReviewWorkspaceProps> = ({
  engines,
  incomingPgn,
  onConsumedIncomingPgn,
}) => {
  const [pgnInput, setPgnInput] = useState(SAMPLE_PGN);
  const [engineKind, setEngineKind] = useState<EngineKind>('stockfish');
  const [preset, setPreset] = useState<DepthPreset>('standard');
  const [epModel, setEpModel] = useState<ExpectedPointsModel>('chess_com_human');

  // Chess.com username import
  const [ccUser, setCcUser] = useState('');
  const [ccLoading, setCcLoading] = useState(false);
  const [ccGames, setCcGames] = useState<ChessComGameItem[]>([]);
  const [ccError, setCcError] = useState<string | null>(null);

  // Active review job & result
  const [runningJobId, setRunningJobId] = useState<string | null>(null);
  const [progress, setProgress] = useState<ReviewProgressEvent | null>(null);
  const [review, setReview] = useState<GameReviewResult | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const unsubRef = useRef<(() => void) | null>(null);

  // Board & interactive modes
  const [activePly, setActivePly] = useState<number>(-1);
  const [orientation, setOrientation] = useState<'white' | 'black'>('white');
  const [rightTab, setRightTab] = useState<'import' | 'summary' | 'moves'>('import');

  // Auto-play state
  const [isAutoPlaying, setIsAutoPlaying] = useState(false);
  const [autoSpeedMs, setAutoSpeedMs] = useState<number>(800);

  // "Show Moves" PV playback
  const [followUpMode, setFollowUpMode] = useState<{
    title: string;
    fens: string[];
    movesUci: string[];
    movesSan: string[];
    step: number;
  } | null>(null);

  // "Retry Mistake" interactive mode
  const [retryState, setRetryState] = useState<{
    plyIdx: number;
    fen: string;
    status: 'waiting' | 'checking' | 'success' | 'wrong';
    message: string;
    playedUci?: string;
  } | null>(null);

  // "Explore" free analysis mode with full step-by-step history stack
  const [exploreStack, setExploreStack] = useState<ExploreNode[]>([]);
  const [exploreIdx, setExploreIdx] = useState<number>(-1);
  const [exploreLoading, setExploreLoading] = useState(false);
  const isExploring = exploreStack.length > 0 && exploreIdx >= 0;
  const activeExploreNode = isExploring ? exploreStack[exploreIdx] : null;

  // Threat arrow toggle
  const [showThreat, setShowThreat] = useState(false);
  const [threatArrow, setThreatArrow] = useState<BoardArrow | null>(null);

  useEffect(() => {
    if (engines && !engines.stockfish_available) {
      setEngineKind('custom_rust');
    }
  }, [engines]);

  const clearInteractiveModes = useCallback(() => {
    setIsAutoPlaying(false);
    setFollowUpMode(null);
    setRetryState(null);
    setExploreStack([]);
    setExploreIdx(-1);
    setThreatArrow(null);
  }, []);

  const runReview = useCallback(
    async (pgnText: string) => {
      if (!pgnText.trim()) return;
      clearInteractiveModes();
      if (unsubRef.current) {
        unsubRef.current();
        unsubRef.current = null;
      }
      setErrorMsg(null);
      setProgress(null);
      try {
        const { job_id } = await startReviewJob({
          pgn: pgnText,
          engine: engineKind,
          preset,
          ep_model: epModel,
          multipv: 3,
        });
        setRunningJobId(job_id);
        unsubRef.current = subscribeReviewEvents(job_id, {
          onProgress: (ev) => setProgress(ev),
          onComplete: (res) => {
            setRunningJobId(null);
            setProgress(null);
            setReview(res);
            setActivePly(res.plies.length > 0 ? 0 : -1);
            setRightTab('summary');
          },
          onError: (msg) => {
            setRunningJobId(null);
            setProgress(null);
            if (msg !== 'cancelled') {
              setErrorMsg(msg);
            }
          },
        });
      } catch (e) {
        setRunningJobId(null);
        setErrorMsg(e instanceof Error ? e.message : 'Failed to start review');
      }
    },
    [engineKind, preset, epModel, clearInteractiveModes],
  );

  // Handle game passed from Bot Arena
  useEffect(() => {
    if (incomingPgn) {
      setPgnInput(incomingPgn);
      onConsumedIncomingPgn();
      void runReview(incomingPgn);
    }
  }, [incomingPgn, onConsumedIncomingPgn, runReview]);

  useEffect(() => {
    return () => {
      unsubRef.current?.();
    };
  }, []);

  // Auto-Play timer
  useEffect(() => {
    if (!isAutoPlaying || !review || review.plies.length === 0) return;
    if (activePly >= review.plies.length - 1) {
      setIsAutoPlaying(false);
      return;
    }
    const timer = window.setTimeout(() => {
      setActivePly((p) => {
        if (!review) return p;
        return Math.min(review.plies.length - 1, p + 1);
      });
    }, autoSpeedMs);
    return () => window.clearTimeout(timer);
  }, [isAutoPlaying, activePly, review, autoSpeedMs]);

  const toggleAutoPlay = () => {
    if (!review || review.plies.length === 0) return;
    if (isAutoPlaying) {
      setIsAutoPlaying(false);
      return;
    }
    setFollowUpMode(null);
    setRetryState(null);
    setExploreStack([]);
    setExploreIdx(-1);
    if (activePly >= review.plies.length - 1) {
      setActivePly(-1);
    }
    setIsAutoPlaying(true);
  };

  const handleCancel = async () => {
    if (!runningJobId) return;
    const id = runningJobId;
    unsubRef.current?.();
    unsubRef.current = null;
    setRunningJobId(null);
    setProgress(null);
    await cancelReviewJob(id).catch(() => {});
  };

  const handleFetchChessCom = async () => {
    setCcError(null);
    setCcLoading(true);
    try {
      const games = await fetchChessComRecentGames(ccUser);
      setCcGames(games);
      if (games.length === 0) setCcError('No recent games found for this user.');
    } catch (e) {
      setCcError(e instanceof Error ? e.message : 'Failed to fetch Chess.com games');
    } finally {
      setCcLoading(false);
    }
  };

  const handleUploadPgn = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') {
        setPgnInput(reader.result);
      }
    };
    reader.readAsText(file);
  };

  const currentPly: PlyEval | null =
    review && activePly >= 0 && activePly < review.plies.length ? review.plies[activePly] : null;

  const selectPly = useCallback(
    (plyIdx: number) => {
      clearInteractiveModes();
      setActivePly(plyIdx);
    },
    [clearInteractiveModes],
  );

  // Step backward/forward aware of FollowUp, Explore, and Mainline
  const stepBackward = useCallback(() => {
    setIsAutoPlaying(false);
    if (followUpMode) {
      setFollowUpMode((f) => (f ? { ...f, step: Math.max(0, f.step - 1) } : null));
      return;
    }
    if (isExploring) {
      setExploreIdx((idx) => Math.max(0, idx - 1));
      return;
    }
    if (review) {
      selectPly(Math.max(-1, activePly - 1));
    }
  }, [followUpMode, isExploring, review, activePly, selectPly]);

  const stepForward = useCallback(() => {
    setIsAutoPlaying(false);
    if (followUpMode) {
      setFollowUpMode((f) =>
        f ? { ...f, step: Math.min(f.fens.length - 1, f.step + 1) } : null,
      );
      return;
    }
    if (isExploring) {
      setExploreIdx((idx) => Math.min(exploreStack.length - 1, idx + 1));
      return;
    }
    if (review) {
      selectPly(Math.min(review.plies.length - 1, activePly + 1));
    }
  }, [followUpMode, isExploring, exploreStack.length, review, activePly, selectPly]);

  // Keyboard navigation
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === 'TEXTAREA' || tag === 'INPUT' || tag === 'SELECT') return;
      if (e.key === 'ArrowRight') {
        e.preventDefault();
        stepForward();
      } else if (e.key === 'ArrowLeft') {
        e.preventDefault();
        stepBackward();
      } else if (e.key === 'Home' && review) {
        e.preventDefault();
        if (isExploring) setExploreIdx(0);
        else selectPly(-1);
      } else if (e.key === 'End' && review) {
        e.preventDefault();
        if (isExploring) setExploreIdx(exploreStack.length - 1);
        else selectPly(review.plies.length - 1);
      } else if (e.key === 'f' || e.key === 'F') {
        setOrientation((o) => (o === 'white' ? 'black' : 'white'));
      } else if (e.key === ' ') {
        if (review && !isExploring && !followUpMode && !retryState) {
          e.preventDefault();
          toggleAutoPlay();
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  });

  // Displayed FEN
  const displayFen = useMemo(() => {
    if (followUpMode) return followUpMode.fens[followUpMode.step];
    if (retryState) return retryState.fen;
    if (activeExploreNode) return activeExploreNode.fen;
    if (currentPly) return currentPly.fen_after;
    return review?.starting_fen ?? 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1';
  }, [followUpMode, retryState, activeExploreNode, currentPly, review]);

  // Threat indicator fetch
  useEffect(() => {
    if (!showThreat) {
      setThreatArrow(null);
      return;
    }
    let cancelled = false;
    analyzePosition({ fen: displayFen, multipv: 1, depth: 12, engine: engineKind, threat: true })
      .then((res) => {
        if (cancelled) return;
        const uci = res.lines[0]?.pv_uci[0];
        if (uci && uci.length >= 4) {
          setThreatArrow({ orig: uci.slice(0, 2), dest: uci.slice(2, 4), brush: 'red' });
        } else {
          setThreatArrow(null);
        }
      })
      .catch(() => {
        if (!cancelled) setThreatArrow(null);
      });
    return () => {
      cancelled = true;
    };
  }, [showThreat, displayFen, engineKind]);

  // Start "Show Moves" follow-up playback
  const handleShowFollowUp = () => {
    if (!currentPly) return;
    setIsAutoPlaying(false);
    const isError = ['Inaccuracy', 'Mistake', 'Blunder', 'Miss'].includes(currentPly.classification);
    const baseFen = isError ? currentPly.fen_before : currentPly.fen_after;
    const lineUci = isError
      ? currentPly.top_lines[0]?.pv_uci ?? []
      : currentPly.refutation_pv_uci.length > 0
        ? currentPly.refutation_pv_uci
        : (currentPly.top_lines[0]?.pv_uci ?? []).slice(1);

    if (lineUci.length === 0) return;

    const chess = new Chess(baseFen);
    const fens = [baseFen];
    const usedUci: string[] = [];
    const usedSan: string[] = [];
    for (const u of lineUci.slice(0, 6)) {
      try {
        const mv = chess.move({
          from: u.slice(0, 2),
          to: u.slice(2, 4),
          promotion: u.length > 4 ? u[4] : undefined,
        });
        if (!mv) break;
        fens.push(chess.fen());
        usedUci.push(u);
        usedSan.push(mv.san);
      } catch {
        break;
      }
    }
    if (fens.length <= 1) return;
    setRetryState(null);
    setExploreStack([]);
    setExploreIdx(-1);
    setFollowUpMode({
      title: isError ? `Best Line (${usedSan[0]})` : 'Follow-Up Continuation',
      fens,
      movesUci: usedUci,
      movesSan: usedSan,
      step: 1,
    });
  };

  // Start "Retry Mistake" interactive mode
  const handleStartRetry = () => {
    if (!currentPly) return;
    setIsAutoPlaying(false);
    setFollowUpMode(null);
    setExploreStack([]);
    setExploreIdx(-1);
    setRetryState({
      plyIdx: currentPly.ply,
      fen: currentPly.fen_before,
      status: 'waiting',
      message: `Find a stronger move than ${currentPly.san} on the board!`,
    });
  };

  // Push a move onto the Explore history stack (and preserve prior steps!)
  const pushExploreMove = useCallback(
    async (from: string, to: string, promo: string = 'q') => {
      if (!activeExploreNode) return;
      const chess = new Chess(activeExploreNode.fen);
      let mv;
      try {
        mv = chess.move({ from, to, promotion: promo });
      } catch {
        return;
      }
      if (!mv) return;
      const nextFen = chess.fen();
      const targetIdx = exploreIdx + 1;
      const nextNode: ExploreNode = {
        fen: nextFen,
        lastMove: [from, to],
        san: mv.san,
        lines: [],
      };
      setExploreStack((prev) => [...prev.slice(0, exploreIdx + 1), nextNode]);
      setExploreIdx(targetIdx);
      setExploreLoading(true);
      try {
        const res = await analyzePosition({ fen: nextFen, multipv: 3, depth: 16, engine: engineKind });
        setExploreStack((prev) =>
          prev.map((node, idx) =>
            idx === targetIdx && node.fen === nextFen ? { ...node, lines: res.lines } : node,
          ),
        );
      } catch {
        // leave lines empty on error
      } finally {
        setExploreLoading(false);
      }
    },
    [activeExploreNode, exploreIdx, engineKind],
  );

  // Handle user dragging piece in Retry or Explore mode
  const handleBoardMove = async (from: string, to: string) => {
    if (retryState && currentPly) {
      const chess = new Chess(retryState.fen);
      let mv;
      try {
        mv = chess.move({ from, to, promotion: 'q' });
      } catch {
        return;
      }
      if (!mv) return;
      const playedUci = `${from}${to}${mv.promotion ?? ''}`;
      const newFen = chess.fen();

      const matchedPv = currentPly.top_lines.find((l) => l.pv_uci[0] === playedUci);
      if (playedUci === currentPly.best_move_uci) {
        setRetryState({
          plyIdx: retryState.plyIdx,
          fen: newFen,
          status: 'success',
          message: `Best move! ${mv.san} is the #1 engine choice.`,
          playedUci,
        });
        return;
      }
      if (matchedPv) {
        const moverWp =
          currentPly.side_to_move === 'white'
            ? matchedPv.win_prob_white
            : 1 - matchedPv.win_prob_white;
        if (currentPly.win_prob_mover_best - moverWp <= 0.04) {
          setRetryState({
            plyIdx: retryState.plyIdx,
            fen: newFen,
            status: 'success',
            message: `Great find! ${mv.san} is nearly as strong as ${currentPly.best_move_san}.`,
            playedUci,
          });
          return;
        }
      }

      setRetryState({
        plyIdx: retryState.plyIdx,
        fen: newFen,
        status: 'checking',
        message: `Evaluating ${mv.san} with engine...`,
        playedUci,
      });
      try {
        const res = await analyzePosition({ fen: newFen, multipv: 1, depth: 14, engine: engineKind });
        const oppLine = res.lines[0];
        if (oppLine) {
          const moverWp =
            currentPly.side_to_move === 'white'
              ? oppLine.win_prob_white
              : 1 - oppLine.win_prob_white;
          const loss = Math.max(0, currentPly.win_prob_mover_best - moverWp);
          if (loss <= 0.05) {
            setRetryState({
              plyIdx: retryState.plyIdx,
              fen: newFen,
              status: 'success',
              message: `Nice! ${mv.san} is a strong improvement (only ${(loss * 100).toFixed(1)}% EP loss).`,
              playedUci,
            });
          } else {
            setRetryState({
              plyIdx: retryState.plyIdx,
              fen: currentPly.fen_before,
              status: 'wrong',
              message: `${mv.san} still loses ${(loss * 100).toFixed(1)}% win chance. Try again — hint: look at ${currentPly.best_move_san[0]}...`,
            });
          }
        }
      } catch {
        setRetryState({
          plyIdx: retryState.plyIdx,
          fen: currentPly.fen_before,
          status: 'wrong',
          message: `Not quite — best move was ${currentPly.best_move_san}. Try again!`,
        });
      }
      return;
    }

    if (isExploring) {
      await pushExploreMove(from, to, 'q');
    }
  };

  const toggleExplore = async () => {
    setIsAutoPlaying(false);
    if (isExploring) {
      setExploreStack([]);
      setExploreIdx(-1);
      return;
    }
    const base = displayFen;
    const baseLastMove =
      currentPly && currentPly.uci.length >= 4
        ? ([currentPly.uci.slice(0, 2), currentPly.uci.slice(2, 4)] as [string, string])
        : null;
    setFollowUpMode(null);
    setRetryState(null);
    setExploreStack([{ fen: base, lastMove: baseLastMove, san: null, lines: [] }]);
    setExploreIdx(0);
    setExploreLoading(true);
    try {
      const res = await analyzePosition({ fen: base, multipv: 3, depth: 16, engine: engineKind });
      setExploreStack((prev) =>
        prev.map((node, idx) => (idx === 0 && node.fen === base ? { ...node, lines: res.lines } : node)),
      );
    } catch {
      // ignore
    } finally {
      setExploreLoading(false);
    }
  };

  // Jump to next/prev key moment
  const jumpKeyMoment = (dir: 1 | -1) => {
    if (!review || review.key_moments.length === 0) return;
    if (dir > 0) {
      const next = review.key_moments.find((k) => k > activePly);
      selectPly(next ?? review.key_moments[0]);
    } else {
      const prev = [...review.key_moments].reverse().find((k) => k < activePly);
      selectPly(prev ?? review.key_moments[review.key_moments.length - 1]);
    }
  };

  // Board arrows + badge
  const arrows = useMemo<BoardArrow[]>(() => {
    const out: BoardArrow[] = [];
    if (followUpMode && followUpMode.step > 0) {
      const u = followUpMode.movesUci[followUpMode.step - 1];
      if (u && u.length >= 4) {
        out.push({ orig: u.slice(0, 2), dest: u.slice(2, 4), brush: 'blue' });
      }
    } else if (activeExploreNode) {
      const top = activeExploreNode.lines[0]?.pv_uci[0];
      if (top && top.length >= 4) {
        out.push({ orig: top.slice(0, 2), dest: top.slice(2, 4), brush: 'green' });
      }
    } else if (!retryState && currentPly) {
      if (currentPly.best_move_uci.length >= 4 && currentPly.best_move_uci !== currentPly.uci) {
        out.push({
          orig: currentPly.best_move_uci.slice(0, 2),
          dest: currentPly.best_move_uci.slice(2, 4),
          brush: 'green',
        });
      }
      if (currentPly.top_lines[1]?.pv_uci[0]?.length >= 4) {
        const alt = currentPly.top_lines[1].pv_uci[0];
        if (alt !== currentPly.uci && alt !== currentPly.best_move_uci) {
          out.push({ orig: alt.slice(0, 2), dest: alt.slice(2, 4), brush: 'paleBlue' });
        }
      }
    }
    if (threatArrow) out.push(threatArrow);
    return out;
  }, [followUpMode, activeExploreNode, retryState, currentPly, threatArrow]);

  const lastMove = useMemo<[string, string] | null>(() => {
    if (followUpMode && followUpMode.step > 0) {
      const u = followUpMode.movesUci[followUpMode.step - 1];
      return u ? [u.slice(0, 2), u.slice(2, 4)] : null;
    }
    if (activeExploreNode) return activeExploreNode.lastMove;
    if (retryState) {
      return retryState.playedUci
        ? [retryState.playedUci.slice(0, 2), retryState.playedUci.slice(2, 4)]
        : null;
    }
    if (currentPly && currentPly.uci.length >= 4) {
      return [currentPly.uci.slice(0, 2), currentPly.uci.slice(2, 4)];
    }
    return null;
  }, [followUpMode, activeExploreNode, retryState, currentPly]);

  const activeBadge = useMemo(() => {
    if (followUpMode || retryState || isExploring || !currentPly) return null;
    return {
      square: currentPly.uci.slice(2, 4),
      classification: currentPly.classification,
    };
  }, [followUpMode, retryState, isExploring, currentPly]);

  // Eval bar values (responsive to move strength and board orientation!)
  const evalBarData = useMemo(() => {
    if (activeExploreNode && activeExploreNode.lines[0]) {
      const l = activeExploreNode.lines[0];
      return {
        whitePct: computeBarWhitePct(l.eval_white_cp, l.mate_white, l.win_prob_white),
        label: formatEvalScore(l.eval_white_cp, l.mate_white),
      };
    }
    if (currentPly) {
      return {
        whitePct: computeBarWhitePct(
          currentPly.eval_white_cp,
          currentPly.mate_white,
          currentPly.win_prob_white,
          currentPly,
        ),
        label: formatEvalScore(currentPly.eval_white_cp, currentPly.mate_white),
      };
    }
    return { whitePct: 50, label: '0.0' };
  }, [activeExploreNode, currentPly]);

  const whiteAhead = evalBarData.whitePct >= 50;
  // When orientation === 'white', Black is at TOP and White is at BOTTOM.
  // When orientation === 'black', White is at TOP and Black is at BOTTOM.
  const topSegColor = orientation === 'white' ? '#2b2926' : '#f0eee9';
  const bottomSegColor = orientation === 'white' ? '#f0eee9' : '#2b2926';
  const topSegPct = orientation === 'white' ? 100 - evalBarData.whitePct : evalBarData.whitePct;
  const bottomSegPct = 100 - topSegPct;
  const labelAtBottom = orientation === 'white' ? whiteAhead : !whiteAhead;
  const labelColor =
    labelAtBottom === (orientation === 'white') ? '#1b1a18' : '#f0eee9';

  // Clocks at active ply
  const latestClocks = useMemo(() => {
    if (!review) return { white: null as number | null, black: null as number | null };
    let w: number | null = null;
    let b: number | null = null;
    for (let i = 0; i <= activePly && i < review.plies.length; i++) {
      const p = review.plies[i];
      if (p.clock_ms !== null) {
        if (p.side_to_move === 'white') w = p.clock_ms;
        else b = p.clock_ms;
      }
    }
    return { white: w, black: b };
  }, [review, activePly]);

  const topColor = orientation === 'white' ? 'black' : 'white';
  const bottomColor = orientation;

  const renderPlayerStrip = (color: 'white' | 'black') => {
    const name =
      color === 'white' ? review?.headers.white ?? 'White' : review?.headers.black ?? 'Black';
    const elo = color === 'white' ? review?.headers.white_elo : review?.headers.black_elo;
    const clk = color === 'white' ? latestClocks.white : latestClocks.black;
    const summary = review ? (color === 'white' ? review.white : review.black) : null;
    return (
      <div className="player-strip">
        <div className="player-meta">
          <div className={`avatar ${color}`}>{color === 'white' ? 'W' : 'B'}</div>
          <div>
            <span className="player-name">{name}</span>
            {elo && <span className="player-elo">({elo})</span>}
          </div>
        </div>
        <div className="row">
          {summary && (
            <span className="rating-badge" style={{ marginTop: 0 }}>
              {summary.accuracy.toFixed(1)}%
            </span>
          )}
          {clk !== null && <div className="clock-pill">{formatDurationMs(clk)}</div>}
        </div>
      </div>
    );
  };

  const moveRows = useMemo(() => {
    if (!review) return [];
    const rows: { num: number; white?: PlyEval; black?: PlyEval }[] = [];
    for (const p of review.plies) {
      let row = rows.find((r) => r.num === p.move_number);
      if (!row) {
        row = { num: p.move_number };
        rows.push(row);
      }
      if (p.side_to_move === 'white') row.white = p;
      else row.black = p;
    }
    return rows;
  }, [review]);

  const canStepBack = followUpMode
    ? followUpMode.step > 0
    : isExploring
      ? exploreIdx > 0
      : Boolean(review && activePly >= 0);

  const canStepFwd = followUpMode
    ? followUpMode.step < followUpMode.fens.length - 1
    : isExploring
      ? exploreIdx < exploreStack.length - 1
      : Boolean(review && activePly < review.plies.length - 1);

  return (
    <div className="workspace">
      {/* LEFT: BOARD + EVAL BAR + CONTROLS */}
      <div className="board-col">
        {renderPlayerStrip(topColor)}

        <div className="board-stage">
          <div className="eval-bar" title={`Evaluation: ${evalBarData.label}`}>
            <div
              className="eval-bar-seg"
              style={{ height: `${topSegPct}%`, background: topSegColor }}
            />
            <div
              className="eval-bar-seg"
              style={{ height: `${bottomSegPct}%`, background: bottomSegColor }}
            />
            <span
              className={`eval-bar-label ${labelAtBottom ? 'bottom' : 'top'}`}
              style={{ color: labelColor }}
            >
              {evalBarData.label}
            </span>
          </div>

          <ChessBoardView
            fen={displayFen}
            orientation={orientation}
            lastMove={lastMove}
            arrows={arrows}
            badge={activeBadge}
            interactive={Boolean(
              retryState?.status === 'waiting' || retryState?.status === 'wrong' || isExploring,
            )}
            movableColor={retryState ? currentPly?.side_to_move ?? 'both' : 'both'}
            onUserMove={handleBoardMove}
          />
        </div>

        {renderPlayerStrip(bottomColor)}

        {/* Transport & Tool Bar */}
        <div className="transport">
          <div className="transport-group">
            <button
              className="icon-btn"
              disabled={!review || (isExploring ? exploreIdx <= 0 : activePly < 0)}
              onClick={() => (isExploring ? setExploreIdx(0) : selectPly(-1))}
              title="Start (Home)"
            >
              <ChevronFirst size={16} />
            </button>
            <button
              className="icon-btn"
              disabled={!canStepBack}
              onClick={stepBackward}
              title="Previous (←)"
            >
              <ChevronLeft size={16} />
            </button>
            <button
              className={`icon-btn ${isAutoPlaying ? 'active' : ''}`}
              disabled={!review || review.plies.length === 0}
              onClick={toggleAutoPlay}
              title="Auto-Play Game (Space)"
            >
              {isAutoPlaying ? <Pause size={15} /> : <Play size={15} />}
            </button>
            {review && (
              <select
                className="select"
                style={{ padding: '4px 6px', fontSize: '0.74rem' }}
                value={autoSpeedMs}
                onChange={(e) => setAutoSpeedMs(Number(e.target.value))}
                title="Auto-Play Speed"
              >
                <option value={1200}>0.7x</option>
                <option value={800}>1x</option>
                <option value={500}>1.5x</option>
                <option value={300}>2.5x</option>
              </select>
            )}
            <button
              className="icon-btn"
              disabled={!canStepFwd}
              onClick={stepForward}
              title="Next (→)"
            >
              <ChevronRight size={16} />
            </button>
            <button
              className="icon-btn"
              disabled={
                !review ||
                (isExploring
                  ? exploreIdx >= exploreStack.length - 1
                  : activePly >= review.plies.length - 1)
              }
              onClick={() =>
                isExploring
                  ? setExploreIdx(exploreStack.length - 1)
                  : review && selectPly(review.plies.length - 1)
              }
              title="End (End)"
            >
              <ChevronLast size={16} />
            </button>
          </div>

          <div className="transport-group">
            <button
              className="icon-btn"
              onClick={() => setOrientation((o) => (o === 'white' ? 'black' : 'white'))}
              title="Flip Board (F)"
            >
              <FlipVertical2 size={15} /> Flip
            </button>
            <button
              className={`icon-btn ${showThreat ? 'active' : ''}`}
              onClick={() => setShowThreat((v) => !v)}
              title="Show opponent's immediate threat"
            >
              <AlertTriangle size={15} /> Threat
            </button>
            <button
              className={`icon-btn ${isExploring ? 'active' : ''}`}
              onClick={toggleExplore}
              title="Free Self-Analysis: drag pieces to test variations"
            >
              <Compass size={15} /> {isExploring ? 'Exit Explore' : 'Explore'}
            </button>
            {review && review.key_moments.length > 0 && (
              <button
                className="icon-btn"
                onClick={() => jumpKeyMoment(1)}
                title="Jump to next Key Moment"
              >
                <Zap size={15} color="#f0c15c" /> Key Moment
              </button>
            )}
          </div>
        </div>
      </div>

      {/* RIGHT: COACH + REVIEW TABS */}
      <div className="panel">
        <div className="sub-tabs">
          <button
            className={`sub-tab ${rightTab === 'import' ? 'active' : ''}`}
            onClick={() => setRightTab('import')}
          >
            Load PGN / Chess.com
          </button>
          <button
            className={`sub-tab ${rightTab === 'summary' ? 'active' : ''}`}
            disabled={!review}
            onClick={() => setRightTab('summary')}
          >
            Review Summary
          </button>
          <button
            className={`sub-tab ${rightTab === 'moves' ? 'active' : ''}`}
            disabled={!review}
            onClick={() => setRightTab('moves')}
          >
            Moves & Coach
          </button>
        </div>

        {/* Live SSE Progress Banner */}
        {runningJobId && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
            <div className="row" style={{ justifyContent: 'space-between' }}>
              <span style={{ fontWeight: 700, fontSize: '0.88rem' }}>
                {progress?.stage === 'fast_scan' ? 'Pass 1: Fast Scan' : 'Pass 2: Deep Stockfish Analysis'}{' '}
                — {progress ? `${progress.completed_plies}/${progress.total_plies} plies` : 'Starting...'}
              </span>
              <button className="danger-btn" onClick={handleCancel}>
                <Square size={12} style={{ verticalAlign: 'middle', marginRight: 4 }} /> Cancel
              </button>
            </div>
            <div className="progress-track">
              <div className="progress-fill" style={{ width: `${progress?.percent ?? 4}%` }} />
            </div>
            {progress && (
              <div className="row" style={{ justifyContent: 'space-between', fontSize: '0.76rem', color: '#a6a39b' }}>
                <span>Move: {progress.current_san || '—'}</span>
                <span>{progress.nps > 0 ? `${(progress.nps / 1000).toFixed(0)}k NPS` : ''}</span>
                <span>ETA: {progress.eta_ms > 0 ? formatDurationMs(progress.eta_ms) : '…'}</span>
              </div>
            )}
          </div>
        )}

        {errorMsg && <div className="error-box">{errorMsg}</div>}

        {/* Active Interactive Coach / Follow-up / Retry / Explore Card */}
        {followUpMode && (
          <div className="coach-card" style={{ borderLeftColor: '#5c8bb0' }}>
            <div className="coach-head">
              <span className="coach-title">{followUpMode.title}</span>
              <button className="icon-btn" onClick={() => setFollowUpMode(null)}>
                <RotateCcw size={13} /> Back to Game
              </button>
            </div>
            <div className="coach-detail">
              {followUpMode.movesSan.map((s, idx) => (
                <span
                  key={idx}
                  onClick={() => setFollowUpMode((f) => (f ? { ...f, step: idx + 1 } : null))}
                  style={{
                    cursor: 'pointer',
                    marginRight: 8,
                    fontWeight: followUpMode.step === idx + 1 ? 800 : 500,
                    color: followUpMode.step === idx + 1 ? '#f3f2ef' : '#a6a39b',
                    textDecoration: followUpMode.step === idx + 1 ? 'underline' : 'none',
                  }}
                >
                  {idx + 1}. {s}
                </span>
              ))}
            </div>
            <div className="coach-actions">
              <button
                className="icon-btn"
                disabled={followUpMode.step <= 0}
                onClick={() =>
                  setFollowUpMode((f) => (f ? { ...f, step: Math.max(0, f.step - 1) } : null))
                }
              >
                <ChevronLeft size={14} /> Prev
              </button>
              <button
                className="icon-btn"
                disabled={followUpMode.step >= followUpMode.fens.length - 1}
                onClick={() =>
                  setFollowUpMode((f) =>
                    f ? { ...f, step: Math.min(f.fens.length - 1, f.step + 1) } : null,
                  )
                }
              >
                Next <ChevronRight size={14} />
              </button>
            </div>
          </div>
        )}

        {retryState && (
          <div className={`retry-banner ${retryState.status === 'success' ? 'success' : ''}`}>
            <div className="row" style={{ justifyContent: 'space-between', marginBottom: 4 }}>
              <b>
                <Target size={14} style={{ verticalAlign: 'middle', marginRight: 5 }} />
                Retry Mistake
              </b>
              <button className="icon-btn" onClick={() => setRetryState(null)}>
                Done
              </button>
            </div>
            <div>{retryState.message}</div>
          </div>
        )}

        {isExploring && activeExploreNode && (
          <div className="coach-card" style={{ borderLeftColor: '#26c2a3' }}>
            <div className="coach-head">
              <span className="coach-title">Self-Analysis (Drag pieces or step back/forward)</span>
              <div className="row">
                <button
                  className="icon-btn"
                  disabled={exploreIdx <= 0}
                  onClick={() => setExploreIdx((i) => Math.max(0, i - 1))}
                  title="Step Back 1 Move"
                >
                  <ChevronLeft size={13} /> Back
                </button>
                <button
                  className="icon-btn"
                  disabled={exploreIdx >= exploreStack.length - 1}
                  onClick={() => setExploreIdx((i) => Math.min(exploreStack.length - 1, i + 1))}
                  title="Step Forward 1 Move"
                >
                  Fwd <ChevronRight size={13} />
                </button>
                <button className="icon-btn" onClick={toggleExplore}>
                  Exit
                </button>
              </div>
            </div>

            {exploreStack.length > 1 && (
              <div className="coach-detail" style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                {exploreStack.map((node, idx) => (
                  <button
                    key={idx}
                    className={`icon-btn ${idx === exploreIdx ? 'active' : ''}`}
                    style={{ padding: '2px 7px', fontSize: '0.74rem' }}
                    onClick={() => setExploreIdx(idx)}
                  >
                    {idx === 0 ? 'Root' : node.san}
                  </button>
                ))}
              </div>
            )}

            {exploreLoading ? (
              <div className="coach-detail">Calculating MultiPV lines...</div>
            ) : (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                {activeExploreNode.lines.map((l) => {
                  const topUci = l.pv_uci[0];
                  return (
                    <div
                      key={l.multipv}
                      className="pv-line"
                      style={{ cursor: topUci ? 'pointer' : 'default' }}
                      title={topUci ? `Click to play ${l.pv_san[0]}` : undefined}
                      onClick={() => {
                        if (topUci && topUci.length >= 4) {
                          void pushExploreMove(
                            topUci.slice(0, 2),
                            topUci.slice(2, 4),
                            topUci.length > 4 ? topUci[4] : 'q',
                          );
                        }
                      }}
                    >
                      <span className="pv-score">
                        {formatEvalScore(l.eval_white_cp, l.mate_white)}
                      </span>
                      <span className="pv-moves">
                        d{l.depth} · {l.pv_san.join(' ')}
                      </span>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {!followUpMode && !retryState && !isExploring && currentPly && rightTab !== 'import' && (
          <div
            className="coach-card"
            style={{ borderLeftColor: CLASS_META[currentPly.classification].color }}
          >
            <div className="coach-head">
              <div className="coach-title">
                <span
                  className="class-pill"
                  style={{
                    background: CLASS_META[currentPly.classification].bg,
                    color: CLASS_META[currentPly.classification].color,
                  }}
                >
                  {CLASS_META[currentPly.classification].symbol}{' '}
                  {CLASS_META[currentPly.classification].label}
                </span>
                <span>{currentPly.coach_note.headline}</span>
              </div>
              <span style={{ fontSize: '0.76rem', color: '#a6a39b' }}>
                Move Acc: <b>{currentPly.accuracy.toFixed(0)}%</b>
                {currentPly.time_spent_ms !== null &&
                  ` · ${formatDurationMs(currentPly.time_spent_ms)}`}
              </span>
            </div>
            <div className="coach-detail">{currentPly.coach_note.detail}</div>
            <div className="coach-actions">
              {(currentPly.top_lines[0]?.pv_uci.length ?? 0) > 0 && (
                <button className="icon-btn" onClick={handleShowFollowUp}>
                  <Play size={13} /> Show Moves
                </button>
              )}
              {['Inaccuracy', 'Mistake', 'Blunder', 'Miss'].includes(currentPly.classification) && (
                <button className="icon-btn" onClick={handleStartRetry}>
                  <Target size={13} /> Retry Mistake
                </button>
              )}
            </div>
          </div>
        )}

        {/* TAB 1: IMPORT PGN / CHESS.COM */}
        {rightTab === 'import' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <div>
              <div style={{ fontSize: '0.8rem', fontWeight: 700, color: '#a6a39b', marginBottom: 6 }}>
                Import Recent Games from Chess.com Username (Public API)
              </div>
              <div className="row">
                <input
                  className="input"
                  style={{ flex: 1 }}
                  placeholder="Chess.com username (e.g. MagnusCarlsen, Hikaru)"
                  value={ccUser}
                  onChange={(e) => setCcUser(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && handleFetchChessCom()}
                />
                <button
                  className="icon-btn"
                  disabled={ccLoading || !ccUser.trim()}
                  onClick={handleFetchChessCom}
                >
                  <Search size={14} /> {ccLoading ? 'Fetching...' : 'Fetch Games'}
                </button>
              </div>
              {ccError && <div style={{ color: '#ff9c9a', fontSize: '0.8rem', marginTop: 6 }}>{ccError}</div>}
              {ccGames.length > 0 && (
                <div
                  style={{
                    display: 'flex',
                    flexDirection: 'column',
                    gap: 5,
                    marginTop: 8,
                    maxHeight: 165,
                    overflowY: 'auto',
                  }}
                >
                  {ccGames.map((g) => (
                    <button
                      key={g.url}
                      className="game-list-item"
                      onClick={() => {
                        setPgnInput(g.pgn);
                        void runReview(g.pgn);
                      }}
                    >
                      <span>
                        <b>{g.white.username}</b> ({g.white.rating}) vs <b>{g.black.username}</b> (
                        {g.black.rating})
                      </span>
                      <span style={{ color: '#a6a39b', textTransform: 'capitalize' }}>
                        {g.time_class} · <Download size={12} style={{ verticalAlign: 'middle' }} />
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>

            <div>
              <div className="row" style={{ justifyContent: 'space-between', marginBottom: 6 }}>
                <span style={{ fontSize: '0.8rem', fontWeight: 700, color: '#a6a39b' }}>
                  Or Paste Chess.com PGN Export
                </span>
                <div className="row">
                  <label className="icon-btn" style={{ cursor: 'pointer' }}>
                    <Upload size={13} /> Upload .pgn
                    <input
                      type="file"
                      accept=".pgn,.txt"
                      onChange={handleUploadPgn}
                      style={{ display: 'none' }}
                    />
                  </label>
                  <button className="icon-btn" onClick={() => setPgnInput(SAMPLE_PGN)}>
                    Sample Game
                  </button>
                </div>
              </div>
              <textarea
                className="textarea"
                value={pgnInput}
                onChange={(e) => setPgnInput(e.target.value)}
                placeholder="Paste exported PGN from Chess.com here..."
              />
            </div>

            <div className="row">
              <select
                className="select"
                value={engineKind}
                onChange={(e) => setEngineKind(e.target.value as EngineKind)}
                title="Analysis Engine"
              >
                {engines?.stockfish_available && <option value="stockfish">Native Stockfish NNUE</option>}
                <option value="custom_rust">Custom Rust Engine</option>
              </select>

              <select
                className="select"
                value={preset}
                onChange={(e) => setPreset(e.target.value as DepthPreset)}
                title="Search Depth Preset"
              >
                <option value="fast">Fast (Depth 16)</option>
                <option value="standard">Chess.com Standard (Depth 18)</option>
                <option value="deep">Deep Review (Depth 20)</option>
              </select>

              <select
                className="select"
                value={epModel}
                onChange={(e) => setEpModel(e.target.value as ExpectedPointsModel)}
                title="Expected Points Calibration"
              >
                <option value="chess_com_human">Chess.com Human EP</option>
                <option value="stockfish_wdl">Stockfish WDL EP</option>
              </select>
            </div>

            <button
              className="primary-btn"
              disabled={Boolean(runningJobId) || !pgnInput.trim()}
              onClick={() => runReview(pgnInput)}
            >
              <Sparkles size={16} /> Start Game Review
            </button>
          </div>
        )}

        {/* TAB 2: SUMMARY */}
        {rightTab === 'summary' && review && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            {review.opening_name && (
              <div
                style={{
                  fontSize: '0.82rem',
                  color: '#c4a484',
                  fontWeight: 700,
                  display: 'flex',
                  justifyContent: 'space-between',
                }}
              >
                <span>
                  📖 {review.opening_eco ? `${review.opening_eco} · ` : ''}
                  {review.opening_name}
                </span>
                <span style={{ color: '#a6a39b', fontWeight: 500 }}>
                  {(review.elapsed_ms / 1000).toFixed(1)}s
                </span>
              </div>
            )}

            <div className="summary-grid">
              <div className="side-card">
                <div className="side-card-label">{review.headers.white ?? 'White'}</div>
                <div className="accuracy-big">{review.white.accuracy.toFixed(1)}%</div>
                <div className="rating-badge">Game Rating ~{review.white.est_rating}</div>
                <div className="acpl-sub">ACPL: {review.white.acpl.toFixed(0)}</div>
              </div>
              <div className="side-card">
                <div className="side-card-label">{review.headers.black ?? 'Black'}</div>
                <div className="accuracy-big">{review.black.accuracy.toFixed(1)}%</div>
                <div className="rating-badge">Game Rating ~{review.black.est_rating}</div>
                <div className="acpl-sub">ACPL: {review.black.acpl.toFixed(0)}</div>
              </div>
            </div>

            {/* Phase Breakdown */}
            <div className="phase-grid">
              {(['opening', 'middlegame', 'endgame'] as const).map((ph) => {
                const ws = review.white.phases[ph];
                const bs = review.black.phases[ph];
                return (
                  <div key={ph} className="phase-box">
                    <div className="phase-title">{ph}</div>
                    <div className="phase-vals">
                      <span title={`White: ${ws.grade}`}>
                        {ws.accuracy !== null ? `${ws.accuracy.toFixed(0)}%` : '—'}
                      </span>
                      <span style={{ color: '#6e6a62' }}>|</span>
                      <span title={`Black: ${bs.grade}`} style={{ color: '#c4c1b8' }}>
                        {bs.accuracy !== null ? `${bs.accuracy.toFixed(0)}%` : '—'}
                      </span>
                    </div>
                  </div>
                );
              })}
            </div>

            <EvalGraph plies={review.plies} activePly={activePly} onSelectPly={selectPly} />
            <TimeChart plies={review.plies} activePly={activePly} onSelectPly={selectPly} />

            {/* Move Quality Classification Table */}
            <div className="class-table">
              {SUMMARY_CLASSES.map((cls) => {
                const wc = review.white.counts[cls] ?? 0;
                const bc = review.black.counts[cls] ?? 0;
                const meta = CLASS_META[cls];
                return (
                  <div key={cls} className="class-row">
                    <span style={{ textAlign: 'center', fontWeight: 800 }}>{wc}</span>
                    <div className="class-row-mid">
                      <span
                        className="class-pill"
                        style={{ background: meta.bg, color: meta.color, minWidth: 26, textAlign: 'center' }}
                      >
                        {meta.symbol}
                      </span>
                      <span>{meta.label}</span>
                    </div>
                    <span style={{ textAlign: 'center', fontWeight: 800 }}>{bc}</span>
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {/* TAB 3: MOVES & MULTI-PV */}
        {rightTab === 'moves' && review && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
            {currentPly && currentPly.top_lines.length > 0 && (
              <div style={{ display: 'flex', flexDirection: 'column', gap: 5 }}>
                <div style={{ fontSize: '0.75rem', fontWeight: 700, color: '#a6a39b' }}>
                  Engine Top Lines before {currentPly.san}
                </div>
                {currentPly.top_lines.map((l) => (
                  <div key={l.multipv} className="pv-line">
                    <span className="pv-score">
                      {formatEvalScore(l.eval_white_cp, l.mate_white)}
                    </span>
                    <span className="pv-moves">
                      d{l.depth} · {l.pv_san.join(' ')}
                    </span>
                  </div>
                ))}
              </div>
            )}

            <div className="move-list">
              {moveRows.map((row) => (
                <React.Fragment key={row.num}>
                  <div className="move-num">{row.num}.</div>
                  {row.white ? (
                    <button
                      className={`move-cell ${activePly === row.white.ply ? 'active' : ''}`}
                      onClick={() => selectPly(row.white!.ply)}
                    >
                      <span>{row.white.san}</span>
                      <span
                        style={{
                          color: CLASS_META[row.white.classification].color,
                          fontWeight: 900,
                          fontSize: '0.76rem',
                        }}
                      >
                        {CLASS_META[row.white.classification].symbol}
                      </span>
                    </button>
                  ) : (
                    <div />
                  )}
                  {row.black ? (
                    <button
                      className={`move-cell ${activePly === row.black.ply ? 'active' : ''}`}
                      onClick={() => selectPly(row.black!.ply)}
                    >
                      <span>{row.black.san}</span>
                      <span
                        style={{
                          color: CLASS_META[row.black.classification].color,
                          fontWeight: 900,
                          fontSize: '0.76rem',
                        }}
                      >
                        {CLASS_META[row.black.classification].symbol}
                      </span>
                    </button>
                  ) : (
                    <div />
                  )}
                </React.Fragment>
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
