import {
  AnalyzePosResp,
  BotMoveResp,
  ChessComGameItem,
  DepthPreset,
  EngineKind,
  EnginesResp,
  ExpectedPointsModel,
  GameReviewResult,
  PlayerProfile,
  ReviewProgressEvent,
} from './types';

export async function fetchEngines(): Promise<EnginesResp> {
  const res = await fetch('/api/engines');
  if (!res.ok) throw new Error('Failed to query engines');
  return res.json();
}

export async function startReviewJob(params: {
  pgn: string;
  engine: EngineKind;
  preset: DepthPreset;
  ep_model: ExpectedPointsModel;
  multipv?: number;
}): Promise<{ job_id: string; engine_mode: EngineKind }> {
  const res = await fetch('/api/reviews', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      pgn: params.pgn,
      engine: params.engine,
      preset: params.preset,
      ep_model: params.ep_model,
      multipv: params.multipv ?? 3,
      two_pass: true,
    }),
  });
  if (!res.ok) {
    const text = await res.text();
    throw new Error(text || 'Failed to start review');
  }
  return res.json();
}

export function subscribeReviewEvents(
  jobId: string,
  handlers: {
    onProgress: (ev: ReviewProgressEvent) => void;
    onComplete: (res: GameReviewResult) => void;
    onError: (msg: string) => void;
  },
): () => void {
  const es = new EventSource(`/api/reviews/${jobId}/events`);

  es.addEventListener('progress', (e) => {
    try {
      handlers.onProgress(JSON.parse((e as MessageEvent).data));
    } catch {
      // ignore malformed chunk
    }
  });

  es.addEventListener('complete', (e) => {
    try {
      const data: GameReviewResult = JSON.parse((e as MessageEvent).data);
      es.close();
      handlers.onComplete(data);
    } catch {
      es.close();
      handlers.onError('Failed to parse completed review');
    }
  });

  es.addEventListener('error', (e) => {
    const me = e as MessageEvent;
    if (me.data) {
      try {
        const parsed = JSON.parse(me.data);
        es.close();
        handlers.onError(parsed.message || 'Review error');
        return;
      } catch {
        // fall through
      }
    }
    if (es.readyState === EventSource.CLOSED) {
      handlers.onError('Connection closed before completion');
    }
  });

  return () => {
    es.close();
  };
}

export async function cancelReviewJob(jobId: string): Promise<void> {
  await fetch(`/api/reviews/${jobId}`, { method: 'DELETE' });
}

export async function analyzePosition(params: {
  fen: string;
  multipv?: number;
  depth?: number;
  engine?: EngineKind;
  threat?: boolean;
}): Promise<AnalyzePosResp> {
  const res = await fetch('/api/analyze-position', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(params),
  });
  if (!res.ok) {
    throw new Error((await res.text()) || 'Analysis failed');
  }
  return res.json();
}

export async function fetchProfile(): Promise<PlayerProfile> {
  const res = await fetch('/api/profile');
  if (!res.ok) throw new Error('Failed to load profile');
  return res.json();
}

export async function requestBotMove(params: {
  fen: string;
  bot_elo: number;
  engine: EngineKind;
}): Promise<BotMoveResp> {
  const res = await fetch('/api/play/bot-move', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(params),
  });
  if (!res.ok) throw new Error((await res.text()) || 'Bot move failed');
  return res.json();
}

export async function finishBotGame(params: {
  bot_elo: number;
  score: number;
  pgn: string;
}): Promise<PlayerProfile> {
  const res = await fetch('/api/play/finish', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(params),
  });
  if (!res.ok) throw new Error('Failed to record game');
  return res.json();
}

/**
 * Fetches recent games directly from Chess.com's free Public API (no auth required).
 */
export async function fetchChessComRecentGames(username: string): Promise<ChessComGameItem[]> {
  const clean = username.trim().toLowerCase();
  if (!clean) throw new Error('Enter a Chess.com username');

  const archRes = await fetch(`https://api.chess.com/pub/player/${encodeURIComponent(clean)}/games/archives`);
  if (!archRes.ok) {
    throw new Error(`Chess.com user "${username}" not found or archives unavailable`);
  }
  const archData: { archives?: string[] } = await archRes.json();
  const archives = archData.archives ?? [];
  if (archives.length === 0) {
    return [];
  }

  // Pull latest 2 months up to 25 recent games with PGNs
  const collected: ChessComGameItem[] = [];
  for (let idx = archives.length - 1; idx >= 0 && collected.length < 25; idx--) {
    const r = await fetch(archives[idx]);
    if (!r.ok) continue;
    const d: { games?: ChessComGameItem[] } = await r.json();
    const games = (d.games ?? []).filter((g) => Boolean(g.pgn)).reverse();
    for (const g of games) {
      collected.push(g);
      if (collected.length >= 25) break;
    }
    if (archives.length - idx >= 2) break;
  }
  return collected;
}

export function formatEvalScore(cp: number | null, mate: number | null): string {
  if (mate !== null) {
    if (mate === 0) return '#';
    return mate > 0 ? `M${mate}` : `-M${Math.abs(mate)}`;
  }
  if (cp === null) return '0.0';
  const pawns = cp / 100;
  return pawns > 0 ? `+${pawns.toFixed(1)}` : pawns.toFixed(1);
}

export function formatDurationMs(ms: number | null): string {
  if (ms === null || ms < 0) return '—';
  const secs = ms / 1000;
  if (secs < 60) return `${secs.toFixed(1)}s`;
  const m = Math.floor(secs / 60);
  const s = Math.floor(secs % 60);
  return `${m}:${s.toString().padStart(2, '0')}`;
}
