import React from 'react';
import { CLASS_META, PlyEval } from '../types';

interface EvalGraphProps {
  plies: PlyEval[];
  activePly: number;
  onSelectPly: (ply: number) => void;
}

export const EvalGraph: React.FC<EvalGraphProps> = ({ plies, activePly, onSelectPly }) => {
  if (plies.length === 0) return null;

  const w = 480;
  const h = 100;
  const n = plies.length;

  // Include initial 0.50 start point + each ply's win_prob_white
  const points: { x: number; y: number; ply: number; p?: PlyEval }[] = [
    { x: 0, y: h * 0.5, ply: -1 },
    ...plies.map((p, idx) => ({
      x: ((idx + 1) / n) * w,
      y: (1 - Math.max(0.02, Math.min(0.98, p.win_prob_white))) * h,
      ply: idx,
      p,
    })),
  ];

  const linePath = points
    .map((pt, i) => `${i === 0 ? 'M' : 'L'} ${pt.x.toFixed(1)} ${pt.y.toFixed(1)}`)
    .join(' ');

  const areaPath = `${linePath} L ${w} ${h} L 0 ${h} Z`;
  const activeX = activePly >= 0 ? ((activePly + 1) / n) * w : 0;

  const handleClick = (e: React.MouseEvent<SVGSVGElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const relX = (e.clientX - rect.left) / Math.max(rect.width, 1);
    const idx = Math.round(relX * n) - 1;
    onSelectPly(Math.max(-1, Math.min(n - 1, idx)));
  };

  return (
    <div className="graph-box">
      <div className="row" style={{ justifyContent: 'space-between', marginBottom: 4 }}>
        <span style={{ fontSize: '0.75rem', fontWeight: 700, color: '#a6a39b' }}>
          Advantage Graph (White POV — click to jump)
        </span>
        <span style={{ fontSize: '0.72rem', color: '#a6a39b' }}>
          {plies.filter((p) => p.is_key_moment).length} key moments
        </span>
      </div>
      <svg
        viewBox={`0 0 ${w} ${h}`}
        className="graph-svg"
        preserveAspectRatio="none"
        onClick={handleClick}
      >
        <rect x={0} y={0} width={w} height={h} fill="#21201d" rx={4} />
        <path d={areaPath} fill="#e8e6e0" fillOpacity={0.86} />
        <line x1={0} y1={h / 2} x2={w} y2={h / 2} stroke="#81b64c" strokeOpacity={0.45} strokeDasharray="3 3" />
        <path d={linePath} fill="none" stroke="#81b64c" strokeWidth={1.8} />

        {/* Key moment markers */}
        {points.map((pt) => {
          if (!pt.p || !pt.p.is_key_moment) return null;
          const color = CLASS_META[pt.p.classification].color;
          return (
            <circle
              key={pt.ply}
              cx={pt.x}
              cy={pt.y}
              r={3.4}
              fill={color}
              stroke="#1b1a18"
              strokeWidth={1}
            />
          );
        })}

        {/* Active ply indicator */}
        <line x1={activeX} y1={0} x2={activeX} y2={h} stroke="#26c2a3" strokeWidth={2} />
      </svg>
    </div>
  );
};

export const TimeChart: React.FC<EvalGraphProps> = ({ plies, activePly, onSelectPly }) => {
  const withTime = plies.filter((p) => p.time_spent_ms !== null && p.time_spent_ms > 0);
  if (withTime.length === 0) return null;

  const maxMs = Math.max(...withTime.map((p) => p.time_spent_ms ?? 0), 1000);
  const w = 480;
  const h = 64;
  const barW = Math.max(2, w / Math.max(plies.length, 1) - 1);

  return (
    <div className="graph-box">
      <div className="row" style={{ justifyContent: 'space-between', marginBottom: 4 }}>
        <span style={{ fontSize: '0.75rem', fontWeight: 700, color: '#a6a39b' }}>
          Time Spent per Move ([%clk])
        </span>
        <span style={{ fontSize: '0.72rem', color: '#a6a39b' }}>
          Peak {(maxMs / 1000).toFixed(1)}s
        </span>
      </div>
      <svg viewBox={`0 0 ${w} ${h}`} className="graph-svg" style={{ height: 64 }}>
        <rect x={0} y={0} width={w} height={h} fill="#21201d" rx={4} />
        {plies.map((p, idx) => {
          const spent = p.time_spent_ms ?? 0;
          const bh = Math.max(2, (spent / maxMs) * (h - 6));
          const x = (idx / plies.length) * w;
          const fill =
            idx === activePly
              ? '#26c2a3'
              : p.classification === 'Blunder' || p.classification === 'Mistake'
                ? '#e6912c'
                : p.side_to_move === 'white'
                  ? '#dcd9d0'
                  : '#6e6a62';
          return (
            <rect
              key={idx}
              x={x}
              y={h - bh}
              width={barW}
              height={bh}
              fill={fill}
              rx={1}
              onClick={() => onSelectPly(idx)}
            />
          );
        })}
      </svg>
    </div>
  );
};
