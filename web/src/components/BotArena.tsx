import React, { useEffect, useMemo, useState } from 'react';
import { Chess } from 'chess.js';
import { Bot, Flag, RotateCcw, Sparkles, Trophy } from 'lucide-react';
import { ChessBoardView } from './ChessBoardView';
import { fetchProfile, finishBotGame, requestBotMove } from '../api';
import { EngineKind, EnginesResp, PlayerProfile } from '../types';

interface BotArenaProps {
  engines: EnginesResp | null;
  onSendToReview: (pgn: string) => void;
}

export const BotArena: React.FC<BotArenaProps> = ({ engines, onSendToReview }) => {
  const [chess, setChess] = useState(() => new Chess());
  const [botElo, setBotElo] = useState(1200);
  const [playerSide, setPlayerSide] = useState<'white' | 'black'>('white');
  const [engineKind, setEngineKind] = useState<EngineKind>('stockfish');
  const [thinking, setThinking] = useState(false);
  const [lastMove, setLastMove] = useState<[string, string] | null>(null);
  const [statusMsg, setStatusMsg] = useState('Your turn to play');
  const [gameOver, setGameOver] = useState(false);
  const [profile, setProfile] = useState<PlayerProfile | null>(null);

  useEffect(() => {
    fetchProfile().then(setProfile).catch(() => {});
  }, []);

  useEffect(() => {
    if (engines && !engines.stockfish_available) {
      setEngineKind('custom_rust');
    }
  }, [engines]);

  const fen = chess.fen();
  const history = chess.history();

  const buildTaggedPgn = (game: Chess, result: string) => {
    const userElo = Math.round(profile?.rating.rating ?? 1200);
    const whiteName = playerSide === 'white' ? 'You' : `Bot (${botElo})`;
    const blackName = playerSide === 'black' ? 'You' : `Bot (${botElo})`;
    const whiteElo = playerSide === 'white' ? userElo : botElo;
    const blackElo = playerSide === 'black' ? userElo : botElo;
    const movesStr = game.pgn({ maxWidth: 80, newline: '\n' });
    return [
      `[Event "Local Bot Arena"]`,
      `[White "${whiteName}"]`,
      `[Black "${blackName}"]`,
      `[WhiteElo "${whiteElo}"]`,
      `[BlackElo "${blackElo}"]`,
      `[Result "${result}"]`,
      '',
      movesStr.includes(result) ? movesStr : `${movesStr} ${result}`,
    ].join('\n');
  };

  const concludeGame = async (game: Chess, forcedScore?: number) => {
    setGameOver(true);
    let score = 0.5;
    let result = '1/2-1/2';
    if (forcedScore !== undefined) {
      score = forcedScore;
      result = forcedScore === 1 ? (playerSide === 'white' ? '1-0' : '0-1') : playerSide === 'white' ? '0-1' : '1-0';
    } else if (game.isCheckmate()) {
      const winner = game.turn() === 'w' ? 'black' : 'white';
      score = winner === playerSide ? 1.0 : 0.0;
      result = winner === 'white' ? '1-0' : '0-1';
    }
    setStatusMsg(score === 1 ? 'You won!' : score === 0 ? 'Bot won!' : 'Game drawn');
    try {
      const pgn = buildTaggedPgn(game, result);
      const updated = await finishBotGame({ bot_elo: botElo, score, pgn });
      setProfile(updated);
    } catch {
      // ignore persistence error
    }
  };

  const triggerBotTurn = async (currentGame: Chess) => {
    if (currentGame.isGameOver()) {
      await concludeGame(currentGame);
      return;
    }
    setThinking(true);
    setStatusMsg(`Bot (${botElo}) is thinking...`);
    try {
      const resp = await requestBotMove({
        fen: currentGame.fen(),
        bot_elo: botElo,
        engine: engineKind,
      });
      const next = new Chess();
      next.loadPgn(currentGame.pgn());
      const from = resp.uci.slice(0, 2);
      const to = resp.uci.slice(2, 4);
      const promotion = resp.uci.length > 4 ? resp.uci[4] : undefined;
      next.move({ from, to, promotion });
      setChess(next);
      setLastMove([from, to]);
      if (next.isGameOver()) {
        await concludeGame(next);
      } else {
        setStatusMsg(`Bot played ${resp.san} — Your turn`);
      }
    } catch (e) {
      setStatusMsg(e instanceof Error ? e.message : 'Bot error');
    } finally {
      setThinking(false);
    }
  };

  const handleNewGame = (side: 'white' | 'black' = playerSide) => {
    const fresh = new Chess();
    setPlayerSide(side);
    setChess(fresh);
    setLastMove(null);
    setGameOver(false);
    if (side === 'black') {
      void triggerBotTurn(fresh);
    } else {
      setStatusMsg('New game started — Your turn');
    }
  };

  const handleUserMove = async (from: string, to: string) => {
    if (thinking || gameOver) return;
    const next = new Chess();
    next.loadPgn(chess.pgn());
    try {
      const moved = next.move({ from, to, promotion: 'q' });
      if (!moved) return;
    } catch {
      return;
    }
    setChess(next);
    setLastMove([from, to]);
    if (next.isGameOver()) {
      await concludeGame(next);
    } else {
      await triggerBotTurn(next);
    }
  };

  const pgnForReview = useMemo(() => buildTaggedPgn(chess, '*'), [chess, botElo, playerSide, profile]);

  return (
    <div className="workspace">
      <div className="board-col">
        <div className="player-strip">
          <div className="player-meta">
            <div className={`avatar ${playerSide === 'white' ? 'black' : 'white'}`}>
              <Bot size={16} />
            </div>
            <div>
              <span className="player-name">Adaptive Bot</span>
              <span className="player-elo">({botElo})</span>
            </div>
          </div>
          <span style={{ fontSize: '0.8rem', color: '#a6a39b' }}>{statusMsg}</span>
        </div>

        <ChessBoardView
          fen={fen}
          orientation={playerSide}
          lastMove={lastMove}
          interactive={!thinking && !gameOver}
          movableColor={playerSide}
          onUserMove={handleUserMove}
        />

        <div className="player-strip">
          <div className="player-meta">
            <div className={`avatar ${playerSide}`}>Y</div>
            <div>
              <span className="player-name">You</span>
              <span className="player-elo">
                ({Math.round(profile?.rating.rating ?? 1200)} ±{Math.round(profile?.rating.rd ?? 200)})
              </span>
            </div>
          </div>
          <div className="row">
            {!gameOver && history.length > 0 && (
              <button className="danger-btn" onClick={() => concludeGame(chess, 0.0)}>
                <Flag size={14} style={{ verticalAlign: 'middle', marginRight: 4 }} />
                Resign
              </button>
            )}
            <button className="icon-btn" onClick={() => handleNewGame(playerSide)}>
              <RotateCcw size={14} /> New Game
            </button>
          </div>
        </div>
      </div>

      <div className="panel">
        <div className="row" style={{ justifyContent: 'space-between' }}>
          <h3 style={{ margin: 0, display: 'flex', alignItems: 'center', gap: 8 }}>
            <Trophy size={18} color="#81b64c" /> Glicko-2 Bot Arena
          </h3>
          {profile && (
            <span className="rating-badge">
              Rating: {Math.round(profile.rating.rating)} ({profile.wins}W-{profile.draws}D-{profile.losses}L)
            </span>
          )}
        </div>

        <div className="row">
          <label style={{ fontSize: '0.82rem', color: '#a6a39b' }}>Bot Strength: <b>{botElo} Elo</b></label>
          <input
            type="range"
            min={400}
            max={2500}
            step={100}
            value={botElo}
            onChange={(e) => setBotElo(Number(e.target.value))}
            style={{ flex: 1 }}
          />
        </div>

        <div className="row">
          <select
            className="select"
            value={engineKind}
            onChange={(e) => setEngineKind(e.target.value as EngineKind)}
          >
            {engines?.stockfish_available && <option value="stockfish">Native Stockfish NNUE</option>}
            <option value="custom_rust">Custom Rust Engine</option>
          </select>

          <button className="icon-btn" onClick={() => handleNewGame('white')}>
            Play White
          </button>
          <button className="icon-btn" onClick={() => handleNewGame('black')}>
            Play Black
          </button>
        </div>

        {history.length >= 2 && (
          <button className="primary-btn" onClick={() => onSendToReview(pgnForReview)}>
            <Sparkles size={16} /> Run Game Review on This Match
          </button>
        )}

        <div>
          <div style={{ fontSize: '0.78rem', fontWeight: 700, color: '#a6a39b', marginBottom: 6 }}>
            Moves ({history.length} plies)
          </div>
          <div
            style={{
              background: '#1b1a18',
              border: '1px solid #3d3a35',
              borderRadius: 8,
              padding: 10,
              fontFamily: 'ui-monospace, monospace',
              fontSize: '0.8rem',
              minHeight: 80,
              maxHeight: 170,
              overflowY: 'auto',
            }}
          >
            {history.length === 0 ? 'Make a move to start playing...' : chess.pgn()}
          </div>
        </div>

        {profile && profile.history.length > 0 && (
          <div>
            <div style={{ fontSize: '0.78rem', fontWeight: 700, color: '#a6a39b', marginBottom: 6 }}>
              Recent Rated Games (click to review)
            </div>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 6, maxHeight: 190, overflowY: 'auto' }}>
              {profile.history.slice(0, 8).map((g) => (
                <button
                  key={g.id}
                  className="game-list-item"
                  onClick={() => onSendToReview(g.pgn)}
                >
                  <span>
                    vs Bot ({g.bot_elo}) — <b>{g.score === 1 ? 'Win' : g.score === 0 ? 'Loss' : 'Draw'}</b>
                  </span>
                  <span style={{ color: g.rating_after >= g.rating_before ? '#81b64c' : '#ff7769' }}>
                    {Math.round(g.rating_before)} → {Math.round(g.rating_after)}
                  </span>
                </button>
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
