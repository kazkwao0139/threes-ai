//! Exact solution of the game on a small board (3x3, 2x4, ...): the greatest probability of ever
//! making a tile of a given value, under the same rules as the 4x4 simulator (lines slide one
//! step, a 1 and a 2 make 3, equal tiles of 3 or more double, a new tile enters at the far end
//! of one of the lines that moved, cards come from a 12-card deck, bonus tiles with chance 1/21
//! once a 48 is on the board).
//!
//! The bonus tile is modelled here as an independent 1/21 chance on every draw. The real game
//! deals one per block of 21 draws; carrying that count would multiply the table by the place
//! in the block. Targets up to 48 are not affected (no bonus tile can come before a 48 exists).
//!
//! Every move adds a tile, so no position repeats. Positions are filled in from the heaviest
//! down, each exactly once. "Weight" counts a 1 and a 2 alike (3 each) and a tile of 3*2^k as
//! 6*2^k, so it is unchanged by sliding and merging, grows with every tile that enters, and is
//! the same for a board and its 1<->2 swap.
//!
//! U(board, deck) = value before the next tile is revealed, `deck` = cards left to draw.
//! Symmetry: rotations/reflections of the board, and swapping every 1 with a 2 on the board
//! together with the deck's counts of ones and twos (16 images on a square board, 8 on 2x4).
//!   small <rows> <cols> <target code: 7 = 48, 8 = 96, 9 = 192, 10 = 384, 11 = 768, 12 = 1536> [out.bin]

use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::time::Instant;

const P_BONUS: f64 = 1.0 / 21.0;
const MAXN: usize = 9;
const SWAPPED: u32 = 1 << 31;

fn value(code: u8) -> u32 {
    if code < 3 { code as u32 } else { 3 << (code - 3) }
}
fn weight(code: u8) -> usize {
    match code {
        0 => 0,
        1 | 2 => 3,
        c => 6 << (c - 3),
    }
}

type Cells = [u8; MAXN];

struct Shape {
    n: usize,
    /// for each direction, the lines listed from the end tiles slide toward
    lines: [Vec<Vec<usize>>; 4],
    syms: Vec<Vec<usize>>,
}

fn shape(rows: usize, cols: usize) -> Shape {
    let at = |r: usize, c: usize| r * cols + c;
    let up = (0..cols).map(|c| (0..rows).map(|r| at(r, c)).collect()).collect();
    let down = (0..cols).map(|c| (0..rows).rev().map(|r| at(r, c)).collect()).collect();
    let left = (0..rows).map(|r| (0..cols).map(|c| at(r, c)).collect()).collect();
    let right = (0..rows).map(|r| (0..cols).rev().map(|c| at(r, c)).collect()).collect();
    let mut syms: Vec<Vec<usize>> = Vec::new();
    for flip_r in [false, true] {
        for flip_c in [false, true] {
            for transpose in [false, true] {
                if transpose && rows != cols {
                    continue;
                }
                let mut p = vec![0; rows * cols];
                for r in 0..rows {
                    for c in 0..cols {
                        let (mut r2, mut c2) = (if flip_r { rows - 1 - r } else { r }, if flip_c { cols - 1 - c } else { c });
                        if transpose {
                            std::mem::swap(&mut r2, &mut c2);
                        }
                        p[at(r, c)] = at(r2, c2);
                    }
                }
                syms.push(p);
            }
        }
    }
    Shape { n: rows * cols, lines: [up, down, left, right], syms }
}

struct Moved {
    cells: Cells,
    entries: [usize; 4],
    n: usize,
    won: bool,
}

fn mv(sh: &Shape, b: &Cells, dir: usize, target: u8) -> Moved {
    let mut out = Moved { cells: *b, entries: [0; 4], n: 0, won: false };
    for ln in &sh.lines[dir] {
        let len = ln.len();
        for i in 0..len - 1 {
            let (x, y) = (b[ln[i]], b[ln[i + 1]]);
            let merged = if x == 0 && y != 0 {
                Some(y)
            } else if (x == 1 && y == 2) || (x == 2 && y == 1) {
                Some(3)
            } else if x == y && x >= 3 {
                Some(x + 1)
            } else {
                None
            };
            if let Some(v) = merged {
                out.cells[ln[i]] = v;
                for j in i + 1..len - 1 {
                    out.cells[ln[j]] = b[ln[j + 1]];
                }
                out.cells[ln[len - 1]] = 0;
                out.entries[out.n] = ln[len - 1];
                out.n += 1;
                out.won |= v >= target;
                break;
            }
        }
    }
    out
}

fn encode(b: &Cells, n: usize, base: usize) -> usize {
    let mut x = 0;
    for i in (0..n).rev() {
        x = x * base + b[i] as usize;
    }
    x
}
fn decode(mut x: usize, n: usize, base: usize) -> Cells {
    let mut b = [0u8; MAXN];
    for c in b.iter_mut().take(n) {
        *c = (x % base) as u8;
        x /= base;
    }
    b
}
fn swap12(c: u8) -> u8 {
    match c {
        1 => 2,
        2 => 1,
        c => c,
    }
}
fn deck_index(d: [u8; 3]) -> usize {
    d[0] as usize + 5 * d[1] as usize + 25 * d[2] as usize
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let num = |i: usize, d: usize| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let (rows, cols) = (num(1, 3), num(2, 3));
    let target = num(3, 7) as u8;
    let sh = shape(rows, cols);
    let n = sh.n;
    let base = target as usize; // codes 0..target-1 can be on the board
    let boards = base.pow(n as u32);
    let threads = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(4);
    let t0 = Instant::now();
    println!("{}x{} board, target tile {}: {} boards, {} images per class at most", rows, cols, value(target), boards, 2 * sh.syms.len());

    // class of every board; the high bit says the class representative is reached through a 1<->2 swap
    let mut class = vec![u32::MAX; boards];
    let mut reps: Vec<u32> = Vec::new();
    for x in 0..boards {
        if class[x] != u32::MAX {
            continue;
        }
        let b = decode(x, n, base);
        let id = reps.len() as u32;
        reps.push(x as u32);
        for s in &sh.syms {
            let (mut t, mut ts) = ([0u8; MAXN], [0u8; MAXN]);
            for i in 0..n {
                t[i] = b[s[i]];
                ts[i] = swap12(t[i]);
            }
            class[encode(&t, n, base)] = id;
            let e = encode(&ts, n, base);
            if class[e] == u32::MAX {
                class[e] = id | SWAPPED;
            }
        }
    }
    let nc = reps.len();
    println!("{} board classes, table {:.1} GB  ({:.0}s)", nc, nc as f64 * 125.0 * 2.0 / 1e9, t0.elapsed().as_secs_f64());

    // classes ordered by weight, heaviest first
    let wt = |x: usize| -> usize { decode(x, n, base).iter().take(n).map(|&c| weight(c)).sum() };
    let max_w = weight(target - 1) * n;
    let mut count = vec![0usize; max_w + 2];
    for &r in &reps {
        count[wt(r as usize)] += 1;
    }
    let mut start = vec![0usize; max_w + 2];
    let mut acc = 0;
    for s in (0..=max_w).rev() {
        start[s] = acc;
        acc += count[s];
    }
    let mut order = vec![0u32; nc];
    let mut fill = start.clone();
    for (id, &r) in reps.iter().enumerate() {
        let s = wt(r as usize);
        order[fill[s]] = id as u32;
        fill[s] += 1;
    }

    let table: Vec<AtomicU16> = (0..nc * 125).map(|_| AtomicU16::new(0)).collect();
    let look = |cells: &Cells, d: [u8; 3]| -> f64 {
        let d = if d == [0, 0, 0] { [4, 4, 4] } else { d };
        let c = class[encode(cells, n, base)];
        let d = if c & SWAPPED != 0 { [d[1], d[0], d[2]] } else { d };
        table[(c & !SWAPPED) as usize * 125 + deck_index(d)].load(Ordering::Relaxed) as f64 / 65535.0
    };

    let solve = |b: &Cells, d: [u8; 3]| -> f64 {
        let ms: Vec<Moved> = (0..4).map(|dir| mv(&sh, b, dir, target)).filter(|m| m.n > 0).collect();
        if ms.is_empty() {
            return 0.0;
        }
        if ms.iter().any(|m| m.won) {
            return 1.0;
        }
        let best = |tiles: &[u8], dn: [u8; 3]| -> f64 {
            let mut bv = 0.0f64;
            for m in &ms {
                let mut sum = 0.0;
                for k in 0..m.n {
                    for &t in tiles {
                        let mut c = m.cells;
                        c[m.entries[k]] = t;
                        sum += look(&c, dn);
                    }
                }
                let v = sum / (m.n * tiles.len()) as f64;
                if v > bv {
                    bv = v;
                }
            }
            bv
        };
        let left = (d[0] + d[1] + d[2]) as f64;
        let mut from_deck = 0.0;
        for c in 0..3 {
            if d[c] > 0 {
                let mut dn = d;
                dn[c] -= 1;
                from_deck += d[c] as f64 / left * best(&[c as u8 + 1], dn);
            }
        }
        let top = *b.iter().take(n).max().unwrap();
        if top < 7 {
            return from_deck;
        }
        // bonus tile, as the simulator draws it
        let bonus = if top <= 9 {
            let cands: Vec<u8> = (4..=top - 3).collect();
            best(&cands, d)
        } else {
            let tops: Vec<u8> = (6..=top - 3).collect();
            tops.iter().map(|&t| best(&[t - 2, t - 1, t], d)).sum::<f64>() / tops.len() as f64
        };
        (1.0 - P_BONUS) * from_deck + P_BONUS * bonus
    };

    for s in (0..=max_w).rev() {
        let (lo, hi) = (start[s], start[s] + count[s]);
        if lo == hi {
            continue;
        }
        let next = AtomicUsize::new(lo);
        std::thread::scope(|sc| {
            for _ in 0..threads {
                sc.spawn(|| loop {
                    let i = next.fetch_add(256, Ordering::Relaxed);
                    if i >= hi {
                        break;
                    }
                    for j in i..(i + 256).min(hi) {
                        let id = order[j] as usize;
                        let b = decode(reps[id] as usize, n, base);
                        for d0 in 0..5u8 {
                            for d1 in 0..5u8 {
                                for d2 in 0..5u8 {
                                    if d0 + d1 + d2 == 0 {
                                        continue;
                                    }
                                    let v = solve(&b, [d0, d1, d2]);
                                    table[id * 125 + deck_index([d0, d1, d2])].store((v * 65535.0).round() as u16, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                });
            }
        });
    }
    println!("solved in {:.0}s", t0.elapsed().as_secs_f64());

    // average over random starts: about half the cells filled from a shuffled deck
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut rnd = |m: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) % m
    };
    let filled = (n + 1) / 2;
    let (mut sum, trials) = (0.0, 200000);
    for _ in 0..trials {
        let mut deck: Vec<u8> = [1u8, 2, 3].iter().flat_map(|&c| [c; 4]).collect();
        for i in (1..12).rev() {
            deck.swap(i, rnd(i as u64 + 1) as usize);
        }
        let mut cells: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            cells.swap(i, rnd(i as u64 + 1) as usize);
        }
        let mut b = [0u8; MAXN];
        let mut d = [4u8; 3];
        for k in 0..filled {
            b[cells[k]] = deck[k];
            d[deck[k] as usize - 1] -= 1;
        }
        sum += look(&b, d);
    }
    println!("RESULT {}x{} target {}: best play reaches it from a random start ({} tiles) with probability {:.4}", rows, cols, value(target), filled, sum / trials as f64);
    if let Some(path) = a.get(4) {
        let bytes: Vec<u8> = table.iter().flat_map(|x| x.load(Ordering::Relaxed).to_le_bytes()).collect();
        std::fs::write(path, bytes).expect("could not write");
        println!("table written to {}", path);
    }
}
