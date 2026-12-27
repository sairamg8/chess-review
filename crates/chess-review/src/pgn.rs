use std::io::Cursor;

use chess_core::{move_to_san, parse_san_move, Color, Move, Position};
use pgn_reader::{BufferedReader, RawComment, RawHeader, SanPlus, Skip, Visitor};

use crate::model::PgnHeaders;

#[derive(Clone, Debug)]
pub struct ParsedPly {
    pub ply: usize,
    pub move_number: u16,
    pub side_to_move: Color,
    pub mv: Move,
    pub uci: String,
    pub san: String,
    pub fen_before: String,
    pub fen_after: String,
    pub clock_ms: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct ParsedGame {
    pub headers: PgnHeaders,
    pub starting_fen: String,
    pub plies: Vec<ParsedPly>,
}

fn parse_clk_comment(raw: &str) -> Option<u64> {
    let idx = raw.find("[%clk")?;
    let rest = &raw[idx + 5..];
    let end = rest.find(']')?;
    let time_str = rest[..end].trim();
    let parts: Vec<&str> = time_str.split(':').collect();
    match parts.len() {
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let s: f64 = parts[2].parse().ok()?;
            Some(((h * 3600.0 + m * 60.0 + s) * 1000.0).round() as u64)
        }
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let s: f64 = parts[1].parse().ok()?;
            Some(((m * 60.0 + s) * 1000.0).round() as u64)
        }
        1 => {
            let s: f64 = parts[0].parse().ok()?;
            Some((s * 1000.0).round() as u64)
        }
        _ => None,
    }
}

struct PgnCollector {
    headers: PgnHeaders,
    custom_fen: Option<String>,
    pos: Position,
    starting_fen: String,
    plies: Vec<ParsedPly>,
    error: Option<String>,
}

impl PgnCollector {
    fn new() -> Self {
        Self {
            headers: PgnHeaders::default(),
            custom_fen: None,
            pos: Position::startpos(),
            starting_fen: Position::STARTPOS_FEN.to_string(),
            plies: Vec::with_capacity(96),
            error: None,
        }
    }
}

impl Visitor for PgnCollector {
    type Result = Result<ParsedGame, String>;

    fn header(&mut self, key: &[u8], value: RawHeader<'_>) {
        let k = std::str::from_utf8(key).unwrap_or("");
        let v = value.decode_utf8_lossy().trim().to_string();
        match k {
            "Event" => self.headers.event = Some(v),
            "White" => self.headers.white = Some(v),
            "Black" => self.headers.black = Some(v),
            "WhiteElo" => self.headers.white_elo = v.parse().ok(),
            "BlackElo" => self.headers.black_elo = v.parse().ok(),
            "Result" => self.headers.result = Some(v),
            "Date" => self.headers.date = Some(v),
            "ECO" => self.headers.eco = Some(v),
            "TimeControl" => self.headers.time_control = Some(v),
            "FEN" => self.custom_fen = Some(v),
            _ => {}
        }
    }

    fn end_headers(&mut self) -> Skip {
        if let Some(ref fen) = self.custom_fen {
            match Position::from_fen(fen) {
                Ok(p) => {
                    self.starting_fen = p.to_fen();
                    self.pos = p;
                }
                Err(e) => {
                    self.error = Some(e);
                    return Skip(true);
                }
            }
        } else {
            self.pos = Position::startpos();
            self.starting_fen = Position::STARTPOS_FEN.to_string();
        }
        Skip(false)
    }

    fn begin_variation(&mut self) -> Skip {
        // Ignore nested sideline variations; evaluate the played mainline only.
        Skip(true)
    }

    fn san(&mut self, san_plus: SanPlus) {
        if self.error.is_some() {
            return;
        }
        let san_raw = san_plus.to_string();
        let mv = match parse_san_move(&self.pos, &san_raw) {
            Ok(m) => m,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let ply = self.plies.len();
        let move_number = self.pos.fullmove_number;
        let side_to_move = self.pos.side;
        let fen_before = self.pos.to_fen();
        let canonical_san = move_to_san(&self.pos, mv);
        let uci = mv.to_uci();
        self.pos.make_move(mv);
        let fen_after = self.pos.to_fen();

        self.plies.push(ParsedPly {
            ply,
            move_number,
            side_to_move,
            mv,
            uci,
            san: canonical_san,
            fen_before,
            fen_after,
            clock_ms: None,
        });
    }

    fn comment(&mut self, comment: RawComment<'_>) {
        if let Some(last) = self.plies.last_mut() {
            let text = std::str::from_utf8(comment.as_bytes()).unwrap_or("");
            if let Some(clk) = parse_clk_comment(text) {
                last.clock_ms = Some(clk);
            }
        }
    }

    fn end_game(&mut self) -> Self::Result {
        if let Some(ref err) = self.error {
            return Err(err.clone());
        }
        Ok(ParsedGame {
            headers: self.headers.clone(),
            starting_fen: self.starting_fen.clone(),
            plies: std::mem::take(&mut self.plies),
        })
    }
}

pub fn parse_pgn(pgn_text: &str) -> Result<ParsedGame, String> {
    let trimmed = pgn_text.trim();
    if trimmed.is_empty() {
        return Err("Empty PGN input".to_string());
    }
    let mut reader = BufferedReader::new(Cursor::new(trimmed.as_bytes()));
    let mut collector = PgnCollector::new();
    match reader.read_game(&mut collector) {
        Ok(Some(res)) => res,
        Ok(None) => Err("No game found in PGN".to_string()),
        Err(e) => Err(format!("PGN I/O error: {e}")),
    }
}
