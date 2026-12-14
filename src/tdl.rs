//! Learned evaluation: pattern tables trained by self-play.
//!
//! What is valued is a position right after a tile has entered, before the next tile is shown:
//! the board plus the cards left in the deck. Its value is the score still to be gained.
//! The learning rule is the consistency of that value with the next one: for the tile that is
//! then shown, take the best move's average over where the tile can enter of
//! (score gained + value of the resulting position). That average is exact, not sampled.
//!
//! Features: four 6-cell patterns, each read in all 8 rotations/reflections of the board and
//! sharing one table per pattern, so symmetric positions share what is learned. Each pattern
//! index also carries whether the deck holds more of one of 1 and 2 or equally many - the
//! pairing of 1s and 2s is what blocks a board - and positions that differ only by swapping
//! all 1s with all 2s (board and deck) share entries too. One small table sees the whole deck and the number of
//! empty cells.
//! Step sizes adapt per table entry (temporal coherence): entries whose errors keep changing
//! sign slow down.

use crate::game::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PATTERNS: [[u8; 6]; 4] = [[0, 1, 2, 3, 4, 5], [4, 5, 6, 7, 8, 9], [0, 1, 2, 4, 5, 6], [4, 5, 6, 8, 9, 10]];
const TSIZE: usize = 2 << 24;
const DECK_SIZE: usize = 125 * 17 * 2;
const NF: usize = 33;
const BETA: f32 = 1.0;

struct Arr(*mut f32);
unsafe impl Sync for Arr {}
unsafe impl Send for Arr {}

fn arr(n: usize) -> Arr {
    Arr(Box::leak(vec![0f32; n].into_boxed_slice()).as_mut_ptr())
}

pub struct Net {
    w: Arr,
    e: Arr,
    a: Arr,
    cells: [[u8; 6]; 32],
    /// Tables used instead of these once the board holds the late-stage tile.
    pub late: Option<Box<Net>>,
}

/// Top tile (6144) from which the late-stage tables take over.
pub const LATE_CODE: u8 = 14;

/// Deck as it stands before the next card is drawn: an empty deck is a full one.
pub fn deck_norm(d: [u8; 3]) -> [u8; 3] {
    if d == [0, 0, 0] { [4, 4, 4] } else { d }
}

/// The board with every 1 turned into a 2 and every 2 into a 1.
pub fn swap12(b: Board) -> Board {
    const L: u64 = 0x1111_1111_1111_1111;
    let m = (b ^ (b >> 1)) & !(b >> 2) & !(b >> 3) & L;
    b ^ (m * 3)
}

/// What is known about the next bonus tile. The game deals bonus tiles one per block of 21
/// draws, so counting gives the exact chance for the next draw: 0 once this block's bonus place
/// has passed, otherwise 1 / (draws left in the block).
#[derive(Clone, Copy)]
pub struct Bk {
    /// The bonus place of the current block has passed.
    pub seen: bool,
    /// Draws left in the current block, the next draw included (1..=21).
    pub m: u8,
    /// How many more draws of the lookahead still open a bonus branch.
    pub look: u8,
}

impl Bk {
    pub fn new(seen: bool, m: u8) -> Bk {
        Bk { seen, m: m.clamp(1, 21), look: bonus_look() }
    }

    /// Chance that the next draw is this block's bonus place.
    fn p(&self) -> f32 {
        if self.look == 0 || self.seen {
            0.0
        } else {
            1.0 / self.m as f32
        }
    }

    /// The state one draw later; `now` says that draw was the bonus place.
    fn next(&self, now: bool) -> Bk {
        if self.m <= 1 {
            Bk { seen: false, m: 21, look: self.look.saturating_sub(1) }
        } else {
            Bk { seen: self.seen || now, m: self.m - 1, look: self.look.saturating_sub(1) }
        }
    }
}

/// Lookahead draws that open a bonus branch (BONUS_LOOK in the environment; 0 turns counting off).
pub fn bonus_look() -> u8 {
    static V: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("BONUS_LOOK").ok().and_then(|v| v.parse().ok()).unwrap_or(1))
}

impl Net {
    pub fn new(learn: bool) -> Net {
        let n = 4 * TSIZE + DECK_SIZE;
        let mut cells = [[0u8; 6]; 32];
        for (p, pat) in PATTERNS.iter().enumerate() {
            for s in 0..8 {
                for (j, &c) in pat.iter().enumerate() {
                    let (r, c) = (c / 4, c % 4);
                    let (r, c) = if s & 4 != 0 { (c, r) } else { (r, c) };
                    let r = if s & 2 != 0 { 3 - r } else { r };
                    let c = if s & 1 != 0 { 3 - c } else { c };
                    cells[p * 8 + s][j] = 4 * (4 * r + c);
                }
            }
        }
        Net { w: arr(n), e: arr(if learn { n } else { 1 }), a: arr(if learn { n } else { 1 }), cells, late: None }
    }

    fn index(&self, b: Board, deck: [u8; 3], out: &mut [usize; NF]) {
        // Swapping every 1 with a 2, on the board and in the deck, changes nothing about the
        // game. Positions are read from the side where the deck holds at least as many 1s; with
        // equally many, a pattern and its swapped twin share an entry.
        let ord = deck[0].cmp(&deck[1]);
        let cls = (ord == std::cmp::Ordering::Equal) as usize;
        let sb = swap12(b);
        for k in 0..32 {
            let cs = &self.cells[k];
            let mut p = 0usize;
            for j in 0..6 {
                p |= ((b >> cs[j]) & 15) as usize;
                p = p.rotate_right(4);
            }
            p >>= usize::BITS - 24;
            if ord != std::cmp::Ordering::Greater {
                let mut q = 0usize;
                for j in 0..6 {
                    q |= ((sb >> cs[j]) & 15) as usize;
                    q = q.rotate_right(4);
                }
                q >>= usize::BITS - 24;
                p = if ord == std::cmp::Ordering::Less { q } else { p.min(q) };
            }
            out[k] = (k / 8) * TSIZE + (cls << 24) + p;
        }
        let d = deck[0].max(deck[1]) as usize + 5 * deck[0].min(deck[1]) as usize + 25 * deck[2] as usize;
        let bonus = (max_code(b) >= BONUS_MIN_MAX) as usize;
        out[32] = 4 * TSIZE + d + 125 * (empties(b) as usize + 17 * bonus);
    }

    /// Score still to be gained from this position (board after a tile entered, deck before the next draw).
    pub fn value(&self, b: Board, deck: [u8; 3]) -> f32 {
        if let Some(late) = &self.late {
            if max_code(b) >= LATE_CODE {
                return late.value(b, deck);
            }
        }
        let mut ix = [0usize; NF];
        self.index(b, deck_norm(deck), &mut ix);
        ix.iter().map(|&i| unsafe { *self.w.0.add(i) }).sum()
    }

    fn update(&self, b: Board, deck: [u8; 3], target: f32) {
        let mut ix = [0usize; NF];
        self.index(b, deck_norm(deck), &mut ix);
        let v: f32 = ix.iter().map(|&i| unsafe { *self.w.0.add(i) }).sum();
        let delta = target - v;
        for &i in &ix {
            unsafe {
                let (e, a) = (self.e.0.add(i), self.a.0.add(i));
                let rate = if *a == 0.0 { 1.0 } else { (*e).abs() / *a };
                *self.w.0.add(i) += BETA * rate * delta / NF as f32;
                *e += delta;
                *a += delta.abs();
            }
        }
    }

    /// Best move for the tile shown, and its value: the average over entry lines and candidate
    /// tiles of (score gained + value after). None if no move is legal.
    pub fn best(&self, b: Board, hint: &[u8], deck_after: [u8; 3]) -> Option<(u8, f32)> {
        if max_code(b) >= 15 {
            return None; // the game ends when a 12288 is made
        }
        let s0 = score(b) as f32;
        let mut out: Option<(u8, f32)> = None;
        for dir in 0..4u8 {
            let (nb, mask) = mv(b, dir);
            if mask == 0 {
                continue;
            }
            let (mut q, mut n) = (0.0f32, 0.0f32);
            for i in 0..4u8 {
                if mask & (1 << i) == 0 {
                    continue;
                }
                let sh = entry_shift(dir, i);
                for &v in hint {
                    let b2 = nb | (v as u64) << sh;
                    q += score(b2) as f32 - s0 + self.value(b2, deck_after);
                    n += 1.0;
                }
            }
            let q = q / n;
            if out.map_or(true, |(_, best)| q > best) {
                out = Some((dir, q));
            }
        }
        out
    }

    /// Score still to be gained from a position (after entry, before the next tile is shown),
    /// looking `plies` further moves ahead: average over the next draw of the best move.
    /// The draw is a deck card, or with the counted chance `bk` a bonus tile.
    fn ahead(&self, b: Board, deck: [u8; 3], plies: u32, bk: Bk) -> f32 {
        if plies == 0 {
            return self.value(b, deck);
        }
        let p = if max_code(b) >= BONUS_MIN_MAX { bk.p() } else { 0.0 };
        let cards = self.ahead_cards(b, deck, plies, bk.next(false));
        if p == 0.0 {
            return cards;
        }
        (1.0 - p) * cards + p * self.ahead_bonus(b, deck, plies, bk.next(true))
    }

    /// The deck-card part of `ahead`; `bk` is the counting state after this draw.
    fn ahead_cards(&self, b: Board, deck: [u8; 3], plies: u32, bk: Bk) -> f32 {
        let deck = deck_norm(deck);
        let left: f32 = deck.iter().map(|&c| c as f32).sum();
        let s0 = score(b) as f32;
        let mut total = 0.0;
        for c in 0..3 {
            if deck[c] == 0 {
                continue;
            }
            let mut d = deck;
            d[c] -= 1;
            let mut best = 0.0f32;
            let mut any = false;
            for dir in 0..4u8 {
                let (nb, mask) = mv(b, dir);
                if mask == 0 {
                    continue;
                }
                let (mut q, mut n) = (0.0f32, 0.0f32);
                for i in 0..4u8 {
                    if mask & (1 << i) != 0 {
                        let b2 = nb | (c as u64 + 1) << entry_shift(dir, i);
                        q += score(b2) as f32 - s0 + self.ahead(b2, d, plies - 1, bk);
                        n += 1.0;
                    }
                }
                if !any || q / n > best {
                    best = q / n;
                    any = true;
                }
            }
            total += deck[c] as f32 / left * best;
        }
        total
    }

    /// The bonus-tile part of `ahead`: average over the tiles the game can show (one to three
    /// values, the player sees them but not which one comes) of the best move. A bonus tile
    /// does not use up a deck card.
    fn ahead_bonus(&self, b: Board, deck: [u8; 3], plies: u32, bk: Bk) -> f32 {
        let max = max_code(b);
        let s0 = score(b) as f32;
        let moves: Vec<(u8, Board, u8)> = (0..4u8).map(|d| (d, mv(b, d))).filter(|x| x.1 .1 != 0).map(|(d, (nb, mask))| (d, nb, mask)).collect();
        if moves.is_empty() {
            return 0.0;
        }
        // value of every (move, tile code) pair that can occur, averaged over the entry lines
        let (lo, hi) = (4u8, max - 3);
        let mut val = [[0f32; 16]; 4];
        for &(dir, nb, mask) in &moves {
            for v in lo..=hi {
                let (mut q, mut n) = (0.0f32, 0.0f32);
                for i in 0..4u8 {
                    if mask & (1 << i) != 0 {
                        let b2 = nb | (v as u64) << entry_shift(dir, i);
                        q += score(b2) as f32 - s0 + self.ahead(b2, deck, plies - 1, bk);
                        n += 1.0;
                    }
                }
                val[dir as usize][v as usize] = q / n;
            }
        }
        let best_for = |vals: std::ops::RangeInclusive<u8>| -> f32 {
            let k = vals.clone().count() as f32;
            moves.iter().map(|&(dir, _, _)| vals.clone().map(|v| val[dir as usize][v as usize]).sum::<f32>() / k).fold(f32::MIN, f32::max)
        };
        if max <= 9 {
            best_for(lo..=hi)
        } else {
            // the shown triple (top-2, top-1, top) with top uniform in 6..=max-3
            (6..=hi).map(|top| best_for(top - 2..=top)).sum::<f32>() / (hi - 5) as f32
        }
    }

    /// Move choice with lookahead: `plies` moves beyond the one being chosen.
    pub fn search(&self, b: Board, hint: &[u8], deck_after: [u8; 3], plies: u32, bk: Bk) -> Option<u8> {
        if max_code(b) >= 15 {
            return None; // the game ends when a 12288 is made
        }
        let s0 = score(b) as f32;
        let mut out: Option<(u8, f32)> = None;
        for dir in 0..4u8 {
            let (nb, mask) = mv(b, dir);
            if mask == 0 {
                continue;
            }
            let (mut q, mut n) = (0.0f32, 0.0f32);
            for i in 0..4u8 {
                if mask & (1 << i) == 0 {
                    continue;
                }
                for &v in hint {
                    let b2 = nb | (v as u64) << entry_shift(dir, i);
                    q += score(b2) as f32 - s0 + self.ahead(b2, deck_after, plies, bk);
                    n += 1.0;
                }
            }
            if out.map_or(true, |(_, best)| q / n > best) {
                out = Some((dir, q / n));
            }
        }
        out.map(|(d, _)| d)
    }

    /// Same choice as `search`, with the positions after the first move evaluated on separate
    /// threads. Returns the move and its value.
    pub fn search_par(&self, b: Board, hint: &[u8], deck_after: [u8; 3], plies: u32, bk: Bk) -> Option<(u8, f32)> {
        if max_code(b) >= 15 {
            return None; // the game ends when a 12288 is made
        }
        let s0 = score(b) as f32;
        let mut kids: Vec<(u8, Board)> = Vec::new();
        for dir in 0..4u8 {
            let (nb, mask) = mv(b, dir);
            for i in 0..4u8 {
                if mask & (1 << i) != 0 {
                    for &v in hint {
                        kids.push((dir, nb | (v as u64) << entry_shift(dir, i)));
                    }
                }
            }
        }
        if kids.is_empty() {
            return None;
        }
        if plies >= 2 && std::env::var_os("NARROW").is_none() {
            return self.search_wide(s0, &kids, deck_after, plies, bk);
        }
        let vals: Vec<f32> = std::thread::scope(|s| {
            let hs: Vec<_> = kids
                .iter()
                .map(|&(_, b2)| s.spawn(move || score(b2) as f32 - s0 + self.ahead(b2, deck_after, plies, bk)))
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let mut out: Option<(u8, f32)> = None;
        for dir in 0..4u8 {
            let (mut q, mut n) = (0.0f32, 0.0f32);
            for (k, &(d, _)) in kids.iter().enumerate() {
                if d == dir {
                    q += vals[k];
                    n += 1.0;
                }
            }
            if n > 0.0 && out.map_or(true, |(_, best)| q / n > best) {
                out = Some((dir, q / n));
            }
        }
        out
    }

    /// Deep searches: the tree is opened one more level (next card, move, entry line) so there
    /// are enough separate pieces for every core, and threads take pieces from a shared counter.
    fn search_wide(&self, s0: f32, kids: &[(u8, Board)], deck_after: [u8; 3], plies: u32, bk: Bk) -> Option<(u8, f32)> {
        let after_card = bk.next(false);
        let deck = deck_norm(deck_after);
        let left: f32 = deck.iter().map(|&c| c as f32).sum();
        // (kid, card, direction, board, deck after the card)
        let mut tasks: Vec<(usize, usize, usize, Board, [u8; 3])> = Vec::new();
        for (k, &(_, b2)) in kids.iter().enumerate() {
            for c in 0..3 {
                if deck[c] == 0 {
                    continue;
                }
                let mut d = deck;
                d[c] -= 1;
                for dir in 0..4u8 {
                    let (nb, mask) = mv(b2, dir);
                    for i in 0..4u8 {
                        if mask & (1 << i) != 0 {
                            tasks.push((k, c, dir as usize, nb | (c as u64 + 1) << entry_shift(dir, i), d));
                        }
                    }
                }
            }
        }
        let next = AtomicU64::new(0);
        let threads = std::thread::available_parallelism().map_or(8, |n| n.get()).min(tasks.len().max(1));
        let mut vals = vec![0f32; tasks.len()];
        let parts: Vec<Vec<(usize, f32)>> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..threads)
                .map(|_| {
                    s.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let t = next.fetch_add(1, Ordering::Relaxed) as usize;
                            if t >= tasks.len() {
                                return out;
                            }
                            let (_, _, _, b3, d) = tasks[t];
                            out.push((t, score(b3) as f32 + self.ahead(b3, d, plies - 1, after_card)));
                        }
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for part in parts {
            for (t, v) in part {
                vals[t] = v;
            }
        }
        let mut q = vec![[[0f32; 4]; 3]; kids.len()];
        let mut n = vec![[[0f32; 4]; 3]; kids.len()];
        for (t, &(k, c, dir, _, _)) in tasks.iter().enumerate() {
            q[k][c][dir] += vals[t];
            n[k][c][dir] += 1.0;
        }
        // the bonus-tile part for each position after the first move, one thread per position
        let after_bonus = bk.next(true);
        let p_bonus: Vec<f32> = kids.iter().map(|&(_, b2)| if max_code(b2) >= BONUS_MIN_MAX { bk.p() } else { 0.0 }).collect();
        let bonus: Vec<f32> = std::thread::scope(|s| {
            let hs: Vec<_> = kids
                .iter()
                .zip(&p_bonus)
                .map(|(&(_, b2), &p)| s.spawn(move || if p > 0.0 { self.ahead_bonus(b2, deck, plies, after_bonus) } else { 0.0 }))
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let mut out: Option<(u8, f32)> = None;
        for dir0 in 0..4u8 {
            let (mut sum, mut cnt) = (0.0f32, 0.0f32);
            for (k, &(d0, b2)) in kids.iter().enumerate() {
                if d0 != dir0 {
                    continue;
                }
                let s2 = score(b2) as f32;
                let mut total = 0.0;
                for c in 0..3 {
                    if deck[c] == 0 {
                        continue;
                    }
                    let mut best: Option<f32> = None;
                    for dir in 0..4 {
                        if n[k][c][dir] > 0.0 {
                            let v = q[k][c][dir] / n[k][c][dir] - s2;
                            if best.map_or(true, |b| v > b) {
                                best = Some(v);
                            }
                        }
                    }
                    total += deck[c] as f32 / left * best.unwrap_or(0.0);
                }
                let total = (1.0 - p_bonus[k]) * total + p_bonus[k] * bonus[k];
                sum += s2 - s0 + total;
                cnt += 1.0;
            }
            if cnt > 0.0 && out.map_or(true, |(_, best)| sum / cnt > best) {
                out = Some((dir0, sum / cnt));
            }
        }
        out
    }

    /// Starts these tables from another set's values.
    pub fn copy_from(&self, other: &Net) {
        unsafe { std::ptr::copy_nonoverlapping(other.w.0, self.w.0, 4 * TSIZE + DECK_SIZE) };
    }

    pub fn save(&self, path: &str) -> std::io::Result<()> {
        let n = 4 * TSIZE + DECK_SIZE;
        let bytes = unsafe { std::slice::from_raw_parts(self.w.0 as *const u8, 4 * n) };
        std::fs::write(path, bytes)
    }

    pub fn load(path: &str) -> std::io::Result<Net> {
        let net = Net::new(false);
        let data = std::fs::read(path)?;
        let n = 4 * TSIZE + DECK_SIZE;
        if data.len() != 4 * n {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "weights file has the wrong size"));
        }
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), net.w.0 as *mut u8, 4 * n) };
        Ok(net)
    }
}

/// Deck before the shown tile was drawn.
fn deck_before(g: &Game) -> [u8; 3] {
    let mut d = g.deck;
    if g.hint.n == 1 && g.hint.vals[0] <= 3 {
        d[g.hint.vals[0] as usize - 1] += 1;
    }
    d
}

/// Plays one game by the tables. With `learn`, every position's value is pulled toward the
/// value of the move then chosen.
pub fn play(net: &Net, seed: u64, learn: bool) -> (u32, u8, u32) {
    let mut g = start_game(seed);
    loop {
        let before = deck_before(&g);
        match net.best(g.board, g.hint.slice(), g.deck) {
            Some((dir, q)) => {
                if learn {
                    net.update(g.board, before, q);
                }
                g.step(dir);
            }
            None => {
                if learn {
                    net.update(g.board, before, 0.0);
                }
                break;
            }
        }
    }
    (score(g.board), max_code(g.board), g.moves)
}

/// The bonus count of a simulated game, as a player who counted from the first move has it.
pub fn bk_of(g: &Game) -> Bk {
    let (seen, m) = g.bonus_count();
    Bk::new(seen, m)
}

/// A new game; with START_CODE in the environment (12 = 1536, 11 = 768) it starts from that tile.
pub fn start_game(seed: u64) -> Game {
    match std::env::var("START_CODE").ok().and_then(|v| v.parse::<u8>().ok()) {
        Some(c) => Game::new_from(seed, c),
        None => Game::new(seed),
    }
}

/// Plays one game with lookahead: `plies` extra moves on a crowded board (4 or fewer empty
/// cells), one fewer otherwise.
pub fn play_search(net: &Net, seed: u64, plies: u32) -> (u32, u8, u32, u32) {
    let mut g = start_game(seed);
    loop {
        let p = if empties(g.board) <= 4 { plies } else { plies.saturating_sub(1) };
        match net.search(g.board, g.hint.slice(), g.deck, p, bk_of(&g)) {
            Some(dir) => g.step(dir),
            None => break,
        };
    }
    (score(g.board), max_code(g.board), g.moves, g.bonus_tiles)
}

/// Plays one game with the search depth used in real play: `base` plies, one more when 5 or fewer
/// cells are empty, and one more again when a 6144 is on the board and 3 or fewer are empty.
/// Stops as soon as a tile with code `stop` (15 = 12288) appears; pass 0 to play to the end.
/// Returns score, top tile code, moves, bonus tiles, and whether it stopped on the target.
/// `up` is called at the start and every time the top tile grows (top tile code, moves so far).
/// With `par` the search itself runs on every core.
/// `up(top, moves, board, grew)`: `grew` is true when the top tile just grew, false for the 100-move tick.
/// The last element returned is the final board.
pub fn play_deep(net: &Net, seed: u64, base: u32, stop: u8, par: bool, up: &dyn Fn(u8, u32, Board, bool)) -> (u32, u8, u32, u32, bool, Board) {
    let mut g = start_game(seed);
    let mut seen = 0u8;
    loop {
        if max_code(g.board) > seen {
            seen = max_code(g.board);
            if seen >= 10 || g.moves == 0 {
                up(seen, g.moves, g.board, true);
            }
        } else if g.moves % 100 == 0 && g.moves > 0 {
            up(seen, g.moves, g.board, false);
        }
        if stop != 0 && max_code(g.board) >= stop {
            return (score(g.board), max_code(g.board), g.moves, g.bonus_tiles, true, g.board);
        }
        let e = empties(g.board);
        let p = base + (e <= 5) as u32 + (max_code(g.board) >= 14 && e <= 3) as u32;
        let pick = if par { net.search_par(g.board, g.hint.slice(), g.deck, p, bk_of(&g)).map(|x| x.0) } else { net.search(g.board, g.hint.slice(), g.deck, p, bk_of(&g)) };
        match pick {
            Some(dir) => g.step(dir),
            None => break,
        };
    }
    (score(g.board), max_code(g.board), g.moves, g.bonus_tiles, false, g.board)
}

#[derive(Default)]
struct Window {
    games: u64,
    sum: f64,
    max: u32,
    moves: u64,
    tops: [u64; 16],
}

/// A position to start late-stage games from.
#[derive(Clone, Copy)]
pub struct Start {
    pub board: Board,
    pub deck: [u8; 3],
    pub hint: Hint,
}

const START_BYTES: usize = 15;

pub fn load_starts(path: &str) -> Vec<Start> {
    let data = std::fs::read(path).expect("could not read start positions");
    data.chunks_exact(START_BYTES)
        .map(|c| Start {
            board: u64::from_le_bytes(c[0..8].try_into().unwrap()),
            deck: [c[8], c[9], c[10]],
            hint: Hint { vals: [c[11], c[12], c[13]], n: c[14] },
        })
        .collect()
}

/// Plays games with lookahead by `net` until the late-stage tile first appears, and saves
/// those positions.
pub fn collect(net: &Net, games: u64, plies: u32, seed0: u64, out: &str) {
    let threads = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(4);
    let next = AtomicU64::new(0);
    let found = Mutex::new(Vec::<u8>::new());
    let t0 = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= games {
                    break;
                }
                let mut g = Game::new(seed0.wrapping_add(i));
                loop {
                    if max_code(g.board) >= LATE_CODE {
                        let mut f = found.lock().unwrap();
                        f.extend_from_slice(&g.board.to_le_bytes());
                        f.extend_from_slice(&g.deck);
                        f.extend_from_slice(&g.hint.vals);
                        f.push(g.hint.n);
                        break;
                    }
                    let p = if empties(g.board) <= 4 { plies } else { plies.saturating_sub(1) };
                    match net.search(g.board, g.hint.slice(), g.deck, p, bk_of(&g)) {
                        Some(dir) => g.step(dir),
                        None => break,
                    };
                }
            });
        }
    });
    let f = found.into_inner().unwrap();
    std::fs::write(out, &f).expect("could not save start positions");
    println!("{} games, {} reached the late stage, {:.0}s, saved {}", games, f.len() / START_BYTES, t0.elapsed().as_secs_f64(), out);
}

/// One late-stage game from a saved position, played by the tables. Returns score, top tile, moves.
pub fn play_from(net: &Net, st: &Start, seed: u64, learn: bool) -> (u32, u8, u32) {
    let mut g = Game::from_state(st.board, st.deck, st.hint, seed);
    loop {
        let before = deck_before(&g);
        match net.best(g.board, g.hint.slice(), g.deck) {
            Some((dir, q)) => {
                if learn {
                    net.update(g.board, before, q);
                }
                g.step(dir);
            }
            None => {
                if learn {
                    net.update(g.board, before, 0.0);
                }
                break;
            }
        }
    }
    (score(g.board), max_code(g.board), g.moves)
}

/// Runs `episode` on every core for `seconds`, printing progress every 30 s.
/// `cols` are the top-tile codes whose reach rates are shown.
fn train_loop(seconds: u64, seed0: u64, cols: [u8; 4], episode: impl Fn(u64) -> (u32, u8, u32) + Sync) {
    let threads = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(4);
    let next = AtomicU64::new(0);
    let stop = AtomicBool::new(false);
    let win = Mutex::new(Window::default());
    let t0 = Instant::now();
    println!("training {} s on {} threads", seconds, threads);
    print!("{:>6} {:>9} {:>8} {:>10} {:>10} {:>8}", "sec", "games", "games/s", "mean", "max", "moves");
    for c in cols {
        print!(" {:>8}", format!(">={}", value(c)));
    }
    println!();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let (sc, top, moves) = episode(seed0.wrapping_add(i));
                    let mut w = win.lock().unwrap();
                    w.games += 1;
                    w.sum += sc as f64;
                    w.max = w.max.max(sc);
                    w.moves += moves as u64;
                    w.tops[top as usize] += 1;
                }
            });
        }
        let mut total = 0u64;
        let mut last = Instant::now();
        while t0.elapsed() < Duration::from_secs(seconds) {
            std::thread::sleep(Duration::from_secs(30).min(Duration::from_secs(seconds).saturating_sub(t0.elapsed())));
            let w = std::mem::take(&mut *win.lock().unwrap());
            if w.games == 0 {
                continue;
            }
            total += w.games;
            print!(
                "{:>6} {:>9} {:>8.0} {:>10.0} {:>10} {:>8.0}",
                t0.elapsed().as_secs(),
                total,
                w.games as f64 / last.elapsed().as_secs_f64(),
                w.sum / w.games as f64,
                w.max,
                w.moves as f64 / w.games as f64
            );
            for c in cols {
                print!(" {:>7.2}%", 100.0 * w.tops[c as usize..].iter().sum::<u64>() as f64 / w.games as f64);
            }
            println!();
            last = Instant::now();
        }
        stop.store(true, Ordering::Relaxed);
    });
}

/// Trains late-stage tables: games start from saved positions that already hold the late-stage
/// tile, and the tables start as a copy of the general ones.
pub fn train_late(seconds: u64, seed0: u64, starts: &str, base: &str, out: &str) {
    let starts = load_starts(starts);
    assert!(!starts.is_empty(), "no start positions");
    let net = Net::new(true);
    net.copy_from(&Net::load(base).expect("could not load weights"));
    println!("{} start positions", starts.len());
    train_loop(seconds, seed0, [14, 15, 15, 15], |seed| {
        let st = &starts[(Rng::new(seed ^ 0x5EED).next() % starts.len() as u64) as usize];
        play_from(&net, st, seed, true)
    });
    net.save(out).expect("could not save weights");
    println!("saved {}", out);
}

pub fn train(seconds: u64, seed0: u64, out: &str, resume: Option<&str>) {
    let net = Net::new(true);
    if let Some(p) = resume {
        net.copy_from(&Net::load(p).expect("could not load weights"));
    }
    train_loop(seconds, seed0, [11, 12, 13, 14], |seed| play(&net, seed, true));
    net.save(out).expect("could not save weights");
    println!("saved {}", out);
}
