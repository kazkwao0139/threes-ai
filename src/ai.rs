//! Baseline player: expectimax over our moves, the entry line, and the next deck card,
//! with a hand-written line evaluation.

use crate::game::*;
use std::sync::OnceLock;

const BASE: f32 = 200_000.0;
const W_EMPTY: f32 = 270.0;
const W_MERGE: f32 = 700.0;
const W_MONO: f32 = 47.0;
const MONO_POW: f32 = 4.0;
const W_SUM: f32 = 11.0;
const SUM_POW: f32 = 3.5;
const W_BLOCK: f32 = 300.0;

fn rank(c: u8) -> f32 {
    match c {
        0 => 0.0,
        1 | 2 => 1.0,
        _ => (c - 1) as f32,
    }
}

fn line_table() -> &'static Vec<f32> {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| {
        (0..65536u32)
            .map(|r| {
                let l = [(r & 15) as u8, ((r >> 4) & 15) as u8, ((r >> 8) & 15) as u8, ((r >> 12) & 15) as u8];
                let empty = l.iter().filter(|&&c| c == 0).count() as f32;
                let (mut merges, mut blocked, mut up, mut down) = (0.0, 0.0, 0.0f32, 0.0f32);
                for i in 0..3 {
                    let (a, b) = (l[i], l[i + 1]);
                    if (a == 1 && b == 2) || (a == 2 && b == 1) || (a == b && a >= 3) {
                        merges += 1.0;
                    }
                    if a == b && (a == 1 || a == 2) {
                        blocked += 1.0;
                    }
                    let (ra, rb) = (rank(a).powf(MONO_POW), rank(b).powf(MONO_POW));
                    if ra > rb {
                        down += ra - rb;
                    } else {
                        up += rb - ra;
                    }
                }
                let sum: f32 = l.iter().map(|&c| rank(c).powf(SUM_POW)).sum();
                BASE + W_EMPTY * empty + W_MERGE * merges - W_MONO * up.min(down) - W_SUM * sum - W_BLOCK * blocked
            })
            .collect()
    })
}

pub fn eval(b: Board) -> f32 {
    let t = line_table();
    let tb = transpose(b);
    let mut s = 0.0;
    for r in 0..4 {
        s += t[((b >> (16 * r)) & 0xFFFF) as usize] + t[((tb >> (16 * r)) & 0xFFFF) as usize];
    }
    s
}

/// Value of a slid board once the new tile (uniform over `vals`) has entered a uniform moved line.
fn after_move(nb: Board, mask: u8, dir: u8, vals: &[u8], deck: [u8; 3], depth: u32) -> f32 {
    let mut total = 0.0;
    let mut n = 0.0;
    for i in 0..4u8 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let sh = entry_shift(dir, i);
        for &v in vals {
            total += after_entry(nb | (v as u64) << sh, deck, depth);
            n += 1.0;
        }
    }
    total / n
}

/// Value of a board after the tile entered: average over the next deck card.
/// Bonus tiles are left out of the lookahead below the root.
fn after_entry(b: Board, mut deck: [u8; 3], depth: u32) -> f32 {
    if depth == 0 {
        return eval(b);
    }
    let mut left: u32 = deck.iter().map(|&c| c as u32).sum();
    if left == 0 {
        deck = [4; 3];
        left = 12;
    }
    let mut total = 0.0;
    for c in 0..3 {
        if deck[c] == 0 {
            continue;
        }
        let mut d = deck;
        d[c] -= 1;
        total += deck[c] as f32 / left as f32 * best(b, &[c as u8 + 1], d, depth).0;
    }
    total
}

/// Best move value with `depth` of our moves still to look at. A dead board is worth 0.
fn best(b: Board, vals: &[u8], deck: [u8; 3], depth: u32) -> (f32, Option<u8>) {
    let mut out = (0.0f32, None);
    for dir in 0..4u8 {
        let (nb, mask) = mv(b, dir);
        if mask == 0 {
            continue;
        }
        let v = after_move(nb, mask, dir, vals, deck, depth - 1);
        if out.1.is_none() || v > out.0 {
            out = (v, Some(dir));
        }
    }
    out
}

/// Picks a move for the current position. `depth` is the lookahead on a crowded board;
/// open boards get a shallower search.
pub fn choose(g: &Game, depth: u32) -> Option<u8> {
    let e = empties(g.board);
    let d = if e <= 3 { depth } else if e <= 6 { depth.saturating_sub(1) } else { depth.saturating_sub(2) };
    best(g.board, g.hint.slice(), g.deck, d.max(1)).1
}
