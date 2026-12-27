import React, { useEffect, useMemo, useRef } from 'react';
import { Chessground } from 'chessground';
import type { Api } from 'chessground/api';
import type { Key } from 'chessground/types';
import type { DrawShape } from 'chessground/draw';
import { Chess } from 'chess.js';
import { CLASS_META, MoveClass } from '../types';

export interface BoardArrow {
  orig: string;
  dest: string;
  brush: 'green' | 'red' | 'blue' | 'yellow' | 'paleGreen' | 'paleBlue';
}

interface ChessBoardViewProps {
  fen: string;
  orientation: 'white' | 'black';
  lastMove?: [string, string] | null;
  arrows?: BoardArrow[];
  badge?: { square: string; classification: MoveClass } | null;
  interactive?: boolean;
  movableColor?: 'white' | 'black' | 'both';
  onUserMove?: (from: string, to: string) => void;
}

function squareToPercent(square: string, orientation: 'white' | 'black'): { left: string; top: string } | null {
  if (square.length < 2) return null;
  const file = square.charCodeAt(0) - 97; // a=0..h=7
  const rank = parseInt(square[1], 10) - 1; // 1=0..8=7
  if (file < 0 || file > 7 || rank < 0 || rank > 7 || Number.isNaN(rank)) return null;

  const col = orientation === 'white' ? file : 7 - file;
  const row = orientation === 'white' ? 7 - rank : rank;
  // Top-right corner of destination square
  const left = (col + 1) * 12.5 - 3.0;
  const top = row * 12.5 + 0.5;
  return { left: `${left}%`, top: `${top}%` };
}

function computeLegalDests(fen: string): Map<Key, Key[]> {
  const dests = new Map<Key, Key[]>();
  try {
    const chess = new Chess(fen);
    const moves = chess.moves({ verbose: true });
    for (const m of moves) {
      const from = m.from as Key;
      const to = m.to as Key;
      const list = dests.get(from) ?? [];
      if (!list.includes(to)) list.push(to);
      dests.set(from, list);
    }
  } catch {
    // ignore invalid fen
  }
  return dests;
}

export const ChessBoardView: React.FC<ChessBoardViewProps> = ({
  fen,
  orientation,
  lastMove,
  arrows = [],
  badge = null,
  interactive = false,
  movableColor = 'both',
  onUserMove,
}) => {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const apiRef = useRef<Api | null>(null);
  const onMoveRef = useRef(onUserMove);
  onMoveRef.current = onUserMove;

  const shapes = useMemo<DrawShape[]>(() => {
    return arrows
      .filter((a) => a.orig.length === 2 && a.dest.length === 2)
      .map((a) => ({
        orig: a.orig as Key,
        dest: a.dest as Key,
        brush: a.brush,
      }));
  }, [arrows]);

  const turnColor = useMemo<'white' | 'black'>(() => {
    const parts = fen.split(' ');
    return parts[1] === 'b' ? 'black' : 'white';
  }, [fen]);

  const dests = useMemo(() => (interactive ? computeLegalDests(fen) : new Map<Key, Key[]>()), [fen, interactive]);

  useEffect(() => {
    if (!hostRef.current) return;
    const api = Chessground(hostRef.current, {
      fen,
      orientation,
      coordinates: true,
      animation: { enabled: true, duration: 200 },
      highlight: { lastMove: true, check: true },
      drawable: { enabled: true, visible: true, autoShapes: shapes },
      movable: {
        free: false,
        color: interactive ? movableColor : undefined,
        dests,
        events: {
          after: (orig, dest) => {
            onMoveRef.current?.(orig, dest);
          },
        },
      },
    });
    apiRef.current = api;
    return () => {
      api.destroy();
      apiRef.current = null;
    };
    // Mount once; updates flow through api.set below
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const api = apiRef.current;
    if (!api) return;
    api.set({
      fen,
      orientation,
      turnColor,
      lastMove: lastMove ? ([lastMove[0] as Key, lastMove[1] as Key] as [Key, Key]) : undefined,
      drawable: {
        autoShapes: shapes,
      },
      movable: {
        free: false,
        color: interactive ? movableColor : undefined,
        dests,
      },
    });
  }, [fen, orientation, turnColor, lastMove, shapes, interactive, movableColor, dests]);

  const badgePos = badge ? squareToPercent(badge.square, orientation) : null;
  const badgeMeta = badge ? CLASS_META[badge.classification] : null;

  return (
    <div className="cg-host-wrap">
      <div ref={hostRef} className="cg-host" />
      {badge && badgePos && badgeMeta && (
        <div
          className="square-badge"
          style={{
            left: badgePos.left,
            top: badgePos.top,
            background: badgeMeta.color,
          }}
          title={badgeMeta.label}
        >
          {badgeMeta.symbol}
        </div>
      )}
    </div>
  );
};
