//! 4x4 one-step sliding merge puzzle: rules only, no UI.
//!
//! Cell codes: 0 empty, 1, 2, 3 = "3", 4 = "6", ... code c >= 3 is the value 3 * 2^(c-3).
//! A move slides every line one step toward the pushed side: the first gap or mergeable pair
//! (1+2, or equal values >= 3) closes and the rest of the line follows. A new tile enters at
//! the far end of one of the lines that moved, chosen uniformly.
//! New tiles come from a 12-card deck (four each of 1, 2, 3), refilled when empty; once the
//! board holds a 48 a bonus tile can replace the deck draw.
//! Rules follow the public reimplementation in nneonneo/threes-ai (threes.py).

use std::sync::OnceLock;

pub type Board = u64;

/// Bonus tiles (possible once the top tile is 48 or more) average one draw in 21.
/// Measured on the real game (13,035 recorded moves): the draws after the first move come in
/// blocks of 21, each block holds exactly one bonus tile at a uniformly random place, the first
/// block has none, and a bonus whose turn comes while the top tile is under 48 is skipped.
/// (The reference implementation rolls 1/24 independently on every draw; that is not what the
/// game does: 379 blocks observed, 370 with exactly one bonus, none with two, the 9 empty ones
/// all first blocks or under 48.)
pub const BONUS_BLOCK: u32 = 21;
/// Lowest top-tile code (48) at which bonus tiles appear.
pub const BONUS_MIN_MAX: u8 = 7;

pub const UP: u8 = 0;
pub const DOWN: u8 = 1;
pub const LEFT: u8 = 2;
pub const RIGHT: u8 = 3;

pub struct Tables {
    pub left: Vec<u16>,
    pub right: Vec<u16>,
    pub score: Vec<u32>,
}

fn unpack(row: u16) -> [u8; 4] {
    [(row & 15) as u8, ((row >> 4) & 15) as u8, ((row >> 8) & 15) as u8, ((row >> 12) & 15) as u8]
}

fn pack(l: [u8; 4]) -> u16 {
    l[0] as u16 | (l[1] as u16) << 4 | (l[2] as u16) << 8 | (l[3] as u16) << 12
}

/// One step toward index 0.
pub fn fold(mut l: [u8; 4]) -> [u8; 4] {
    for i in 0..3 {
        let (a, b) = (l[i], l[i + 1]);
        let merged = if a == 0 && b != 0 {
            Some(b)
        } else if (a == 1 && b == 2) || (a == 2 && b == 1) {
            Some(3)
        } else if a == b && a >= 3 && a < 15 {
            Some(a + 1)
        } else {
            None
        };
        if let Some(v) = merged {
            l[i] = v;
            for j in i + 1..3 {
                l[j] = l[j + 1];
            }
            l[3] = 0;
            return l;
        }
    }
    l
}

pub fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut left = vec![0u16; 65536];
        let mut right = vec![0u16; 65536];
        let mut score = vec![0u32; 65536];
        for r in 0..65536usize {
            let l = unpack(r as u16);
            left[r] = pack(fold(l));
            let rev = [l[3], l[2], l[1], l[0]];
            let f = fold(rev);
            right[r] = pack([f[3], f[2], f[1], f[0]]);
            score[r] = l.iter().map(|&c| if c >= 3 { 3u32.pow(c as u32 - 2) } else { 0 }).sum();
        }
        Tables { left, right, score }
    })
}

pub fn transpose(x: Board) -> Board {
    let a1 = x & 0xF0F0_0F0F_F0F0_0F0F;
    let a2 = x & 0x0000_F0F0_0000_F0F0;
    let a3 = x & 0x0F0F_0000_0F0F_0000;
    let a = a1 | (a2 << 12) | (a3 >> 12);
    let b1 = a & 0xFF00_FF00_00FF_00FF;
    let b2 = a & 0x00FF_00FF_0000_0000;
    let b3 = a & 0x0000_0000_FF00_FF00;
    b1 | (b2 >> 24) | (b3 << 24)
}

fn rows(b: Board, tab: &[u16]) -> (Board, u8) {
    let mut nb = 0u64;
    let mut mask = 0u8;
    for r in 0..4 {
        let row = ((b >> (16 * r)) & 0xFFFF) as usize;
        let nr = tab[row];
        if nr as usize != row {
            mask |= 1 << r;
        }
        nb |= (nr as u64) << (16 * r);
    }
    (nb, mask)
}

/// Slides the board. Returns the board before the new tile enters, and which lines moved
/// (bit i = row i for LEFT/RIGHT, column i for UP/DOWN). A zero mask means the move is illegal.
pub fn mv(b: Board, dir: u8) -> (Board, u8) {
    let t = tables();
    match dir {
        LEFT => rows(b, &t.left),
        RIGHT => rows(b, &t.right),
        UP => {
            let (nb, m) = rows(transpose(b), &t.left);
            (transpose(nb), m)
        }
        _ => {
            let (nb, m) = rows(transpose(b), &t.right);
            (transpose(nb), m)
        }
    }
}

/// Bit offset of the cell where a new tile enters line `i` after a move in `dir`.
pub fn entry_shift(dir: u8, i: u8) -> u32 {
    let cell = match dir {
        UP => 12 + i,
        DOWN => i,
        LEFT => 4 * i + 3,
        _ => 4 * i,
    };
    4 * cell as u32
}

pub fn max_code(b: Board) -> u8 {
    let mut m = 0;
    let mut x = b;
    for _ in 0..16 {
        m = m.max((x & 15) as u8);
        x >>= 4;
    }
    m
}

pub fn empties(b: Board) -> u32 {
    let mut n = 0;
    let mut x = b;
    for _ in 0..16 {
        if x & 15 == 0 {
            n += 1;
        }
        x >>= 4;
    }
    n
}

pub fn score(b: Board) -> u32 {
    let t = tables();
    (0..4).map(|r| t.score[((b >> (16 * r)) & 0xFFFF) as usize]).sum()
}

pub fn value(code: u8) -> u32 {
    if code < 3 { code as u32 } else { 3 << (code - 3) }
}

pub fn can_move(b: Board) -> bool {
    (0..4).any(|d| mv(b, d).1 != 0)
}

pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03);
        for _ in 0..8 {
            r.next();
        }
        r
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u32) -> u32 {
        ((self.next() >> 32) * n as u64 >> 32) as u32
    }
}

/// What the player is shown about the next tile: the candidate codes (one for a deck card,
/// up to three for a bonus tile). The tile that enters is uniform over the candidates.
#[derive(Clone, Copy)]
pub struct Hint {
    pub vals: [u8; 3],
    pub n: u8,
}

impl Hint {
    pub fn slice(&self) -> &[u8] {
        &self.vals[..self.n as usize]
    }
}

pub struct Game {
    pub board: Board,
    /// Cards left in the deck: counts of 1, 2, 3.
    pub deck: [u8; 3],
    pub hint: Hint,
    pub moves: u32,
    pub bonus_tiles: u32,
    pub rng: Rng,
    /// Draws made after a move so far, and the place of the bonus tile in the current block of 21.
    pub draws: u32,
    pub bonus_at: u32,
}

impl Game {
    pub fn new(seed: u64) -> Game {
        let mut rng = Rng::new(seed);
        let mut cards: Vec<u8> = [1u8, 2, 3].iter().flat_map(|&c| [c; 4]).collect();
        for i in (1..cards.len()).rev() {
            cards.swap(i, rng.below(i as u32 + 1) as usize);
        }
        let mut cells: Vec<u32> = (0..16).collect();
        for i in (1..16).rev() {
            cells.swap(i, rng.below(i as u32 + 1) as usize);
        }
        let mut board = 0u64;
        for k in 0..9 {
            board |= (cards[k] as u64) << (4 * cells[k]);
        }
        let mut deck = [0u8; 3];
        for &c in &cards[9..] {
            deck[c as usize - 1] += 1;
        }
        let mut g = Game { board, deck, hint: Hint { vals: [0; 3], n: 0 }, moves: 0, bonus_tiles: 0, rng, draws: 0, bonus_at: 0 };
        g.draw_card();
        g
    }

    /// The game's "start from a high tile" option as observed in the real game (three starts
    /// out of three): the high tile in the top-right corner, eight deck cards on random other cells.
    pub fn new_from(seed: u64, top: u8) -> Game {
        let mut rng = Rng::new(seed);
        let mut cards: Vec<u8> = [1u8, 2, 3].iter().flat_map(|&c| [c; 4]).collect();
        for i in (1..cards.len()).rev() {
            cards.swap(i, rng.below(i as u32 + 1) as usize);
        }
        const CORNER: u32 = 3; // row 0, column 3
        let mut cells: Vec<u32> = (0..16).filter(|&c| c != CORNER).collect();
        for i in (1..cells.len()).rev() {
            cells.swap(i, rng.below(i as u32 + 1) as usize);
        }
        let mut board = (top as u64) << (4 * CORNER);
        for k in 0..8 {
            board |= (cards[k] as u64) << (4 * cells[k]);
        }
        let mut deck = [0u8; 3];
        for &c in &cards[8..] {
            deck[c as usize - 1] += 1;
        }
        let mut g = Game { board, deck, hint: Hint { vals: [0; 3], n: 0 }, moves: 0, bonus_tiles: 0, rng, draws: 0, bonus_at: 0 };
        g.draw_card();
        g
    }

    /// A game picked up mid-way: the board, the cards left after the shown tile was drawn, and that tile.
    pub fn from_state(board: Board, deck: [u8; 3], hint: Hint, seed: u64) -> Game {
        // the place inside the bonus block is unknown when resuming: start at a random one
        let mut rng = Rng::new(seed);
        let draws = BONUS_BLOCK + rng.below(BONUS_BLOCK);
        let bonus_at = rng.below(BONUS_BLOCK);
        Game { board, deck, hint, moves: 0, bonus_tiles: 0, rng, draws, bonus_at }
    }

    /// The draw made after a move: a bonus tile if this is the bonus place of the current block
    /// of 21 (never in the first block, and only with a 48 on the board), otherwise a deck card.
    fn draw_hint(&mut self) {
        let max = max_code(self.board);
        let place = self.draws % BONUS_BLOCK;
        if place == 0 {
            self.bonus_at = self.rng.below(BONUS_BLOCK);
        }
        let due = self.draws >= BONUS_BLOCK && place == self.bonus_at;
        self.draws += 1;
        if max >= BONUS_MIN_MAX && due {
            self.bonus_tiles += 1;
            self.hint = if max <= 9 {
                let mut h = Hint { vals: [0; 3], n: 0 };
                for c in 4..=max - 3 {
                    h.vals[h.n as usize] = c;
                    h.n += 1;
                }
                h
            } else {
                let top = 6 + self.rng.below(max as u32 - 8) as u8;
                Hint { vals: [top - 2, top - 1, top], n: 3 }
            };
            return;
        }
        self.draw_card();
    }

    /// What a player who counted the draws knows before the next draw: whether the current
    /// block's bonus place has passed (always so in the first block), and the draws left in it.
    pub fn bonus_count(&self) -> (bool, u8) {
        let place = self.draws % BONUS_BLOCK;
        let m = (BONUS_BLOCK - place) as u8;
        if self.draws < BONUS_BLOCK {
            (true, m)
        } else if place == 0 {
            (false, m)
        } else {
            (self.bonus_at < place, m)
        }
    }

    fn draw_card(&mut self) {
        let mut left = self.deck.iter().map(|&c| c as u32).sum::<u32>();
        if left == 0 {
            self.deck = [4; 3];
            left = 12;
        }
        let mut k = self.rng.below(left);
        for c in 0..3 {
            if k < self.deck[c] as u32 {
                self.deck[c] -= 1;
                self.hint = Hint { vals: [c as u8 + 1, 0, 0], n: 1 };
                return;
            }
            k -= self.deck[c] as u32;
        }
    }

    /// Plays a move. False (and no change) if the move is illegal.
    pub fn step(&mut self, dir: u8) -> bool {
        let (nb, mask) = mv(self.board, dir);
        if mask == 0 {
            return false;
        }
        let mut k = self.rng.below(mask.count_ones());
        let mut line = 0;
        for i in 0..4 {
            if mask & (1 << i) != 0 {
                if k == 0 {
                    line = i;
                    break;
                }
                k -= 1;
            }
        }
        let v = self.hint.vals[self.rng.below(self.hint.n as u32) as usize];
        self.board = nb | (v as u64) << entry_shift(dir, line);
        self.moves += 1;
        self.draw_hint();
        true
    }

    pub fn over(&self) -> bool {
        !can_move(self.board)
    }
}
