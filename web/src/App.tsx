import React, { useEffect, useState } from 'react';
import { Bot, Sparkles } from 'lucide-react';
import { fetchEngines } from './api';
import { EnginesResp } from './types';
import { ReviewWorkspace } from './components/ReviewWorkspace';
import { BotArena } from './components/BotArena';

export const App: React.FC = () => {
  const [mode, setMode] = useState<'review' | 'bot'>('review');
  const [engines, setEngines] = useState<EnginesResp | null>(null);
  const [incomingPgn, setIncomingPgn] = useState<string | null>(null);

  useEffect(() => {
    fetchEngines().then(setEngines).catch(() => {});
  }, []);

  const handleSendToReview = (pgn: string) => {
    setIncomingPgn(pgn);
    setMode('review');
  };

  return (
    <div>
      <header className="topbar">
        <div className="brand">
          <div className="brand-dot">♞</div>
          <span>Chess Review Studio</span>
        </div>

        <nav className="nav-tabs">
          <button
            className={`nav-tab ${mode === 'review' ? 'active' : ''}`}
            onClick={() => setMode('review')}
          >
            <Sparkles size={15} /> Game Review
          </button>
          <button
            className={`nav-tab ${mode === 'bot' ? 'active' : ''}`}
            onClick={() => setMode('bot')}
          >
            <Bot size={15} /> Play vs Bot
          </button>
        </nav>

        <div className="engine-pill">
          <span
            className="status-dot"
            style={{ background: engines?.stockfish_available ? '#81b64c' : '#e6912c' }}
          />
          <span>
            {engines
              ? engines.stockfish_available
                ? 'Stockfish NNUE Ready'
                : 'Custom Rust Engine'
              : 'Connecting...'}
          </span>
        </div>
      </header>

      {mode === 'review' ? (
        <ReviewWorkspace
          engines={engines}
          incomingPgn={incomingPgn}
          onConsumedIncomingPgn={() => setIncomingPgn(null)}
        />
      ) : (
        <BotArena engines={engines} onSendToReview={handleSendToReview} />
      )}
    </div>
  );
};

export default App;
