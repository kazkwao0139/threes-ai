mod ai;
mod game;
mod tdl;

use game::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

struct Res {
    score: u32,
    top: u8,
    moves: u32,
    bonus: u32,
}

fn play(seed: u64, depth: Option<u32>) -> Res {
    let mut g = Game::new(seed);
    loop {
        let dir = match depth {
            Some(d) => match ai::choose(&g, d) {
                Some(dir) => dir,
                None => break,
            },
            None => {
                if g.over() {
                    break;
                }
                let mut d = g.rng.below(4) as u8;
                while mv(g.board, d).1 == 0 {
                    d = (d + 1) % 4;
                }
                d
            }
        };
        g.step(dir);
    }
    Res { score: score(g.board), top: max_code(g.board), moves: g.moves, bonus: g.bonus_tiles }
}

fn run(n: usize, depth: Option<u32>, seed0: u64) {
    run_with(n, seed0, |seed| play(seed, depth));
}

fn run_with(n: usize, seed0: u64, game: impl Fn(u64) -> Res + Sync) {
    let threads = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(4).min(n.max(1));
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(n));
    let t0 = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    break;
                }
                let r = game(seed0 + i as u64);
                out.lock().unwrap().push(r);
            });
        }
    });
    let mut res = out.into_inner().unwrap();
    res.sort_by_key(|r| r.score);
    let secs = t0.elapsed().as_secs_f64();
    let moves: u64 = res.iter().map(|r| r.moves as u64).sum();
    let mean = res.iter().map(|r| r.score as f64).sum::<f64>() / n as f64;
    println!("games {}  threads {}  time {:.1}s  moves/s {:.0}", n, threads, secs, moves as f64 / secs);
    println!(
        "score  mean {:.0}  median {}  min {}  max {}",
        mean,
        res[n / 2].score,
        res[0].score,
        res[n - 1].score
    );
    println!("moves per game {:.0}   bonus tiles per game {:.2}", moves as f64 / n as f64, res.iter().map(|r| r.bonus as f64).sum::<f64>() / n as f64);
    let mut tops: BTreeMap<u8, usize> = BTreeMap::new();
    for r in &res {
        *tops.entry(r.top).or_default() += 1;
    }
    let mut reached = n;
    println!("top tile   games   reached at least");
    for (&c, &k) in &tops {
        println!("{:>8}   {:>5}   {:>5.1}%", value(c), k, 100.0 * reached as f64 / n as f64);
        reached -= k;
    }
}

fn selftest() {
    // swapping 1s and 2s commutes with every move
    for seed in 0..200u64 {
        let mut g = Game::new(seed);
        for _ in 0..(seed % 60) {
            let d = g.rng.below(4) as u8;
            g.step(d);
        }
        let sb = tdl::swap12(g.board);
        assert_eq!(tdl::swap12(sb), g.board);
        assert_eq!(score(sb), score(g.board));
        for d in 0..4 {
            let (a, ma) = mv(g.board, d);
            let (b, mb) = mv(sb, d);
            assert_eq!((tdl::swap12(a), ma), (b, mb));
        }
    }
    let f = |l: [u8; 4]| fold(l);
    assert_eq!(f([0, 0, 0, 1]), [0, 0, 1, 0]);
    assert_eq!(f([1, 2, 3, 3]), [3, 3, 3, 0]);
    assert_eq!(f([3, 3, 4, 4]), [4, 4, 4, 0]);
    assert_eq!(f([1, 1, 2, 0]), [1, 3, 0, 0]);
    assert_eq!(f([2, 1, 0, 0]), [3, 0, 0, 0]);
    assert_eq!(f([1, 1, 0, 0]), [1, 1, 0, 0]);
    assert_eq!(f([3, 4, 3, 4]), [3, 4, 3, 4]);
    assert_eq!(f([0, 3, 3, 0]), [3, 3, 0, 0]);
    // cell (r, c) sits at nibble 4r + c
    let cell = |r: u32, c: u32, v: u64| v << (4 * (4 * r + c));
    let b = cell(0, 0, 1) | cell(1, 0, 2) | cell(3, 2, 3) | cell(2, 2, 3) | cell(0, 3, 5);
    assert_eq!(transpose(transpose(b)), b);
    assert_eq!(transpose(b), cell(0, 0, 1) | cell(0, 1, 2) | cell(2, 3, 3) | cell(2, 2, 3) | cell(3, 0, 5));
    let (u, m) = mv(b, UP);
    assert_eq!(u, cell(0, 0, 3) | cell(1, 2, 3) | cell(2, 2, 3) | cell(0, 3, 5));
    assert_eq!(m, 0b0101);
    assert_eq!(entry_shift(UP, 2), 4 * 14);
    let (d, m) = mv(b, DOWN);
    assert_eq!(d, cell(1, 0, 1) | cell(2, 0, 2) | cell(3, 2, 4) | cell(1, 3, 5));
    assert_eq!(m, 0b1101);
    let (l, m) = mv(b, LEFT);
    assert_eq!(l, cell(0, 0, 1) | cell(1, 0, 2) | cell(3, 1, 3) | cell(2, 1, 3) | cell(0, 2, 5));
    assert_eq!(m, 0b1101);
    assert_eq!(entry_shift(LEFT, 3), 4 * 15);
    let (r, m) = mv(b, RIGHT);
    assert_eq!(r, cell(0, 1, 1) | cell(1, 1, 2) | cell(3, 3, 3) | cell(2, 3, 3) | cell(0, 3, 5));
    assert_eq!(m, 0b1111);
    assert_eq!(entry_shift(RIGHT, 1), 4 * 4);
    assert_eq!(score(cell(0, 0, 3) | cell(1, 1, 4) | cell(2, 2, 1) | cell(3, 3, 6)), 3 + 9 + 81);
    assert_eq!(value(10), 384);
    // a fresh game: nine tiles, three of each value on the board plus deck and hint
    for seed in 0..200 {
        let g = Game::new(seed);
        assert_eq!(empties(g.board), 7);
        let mut cnt = [0u8; 3];
        let mut x = g.board;
        for _ in 0..16 {
            let c = (x & 15) as usize;
            if c > 0 {
                cnt[c - 1] += 1;
            }
            x >>= 4;
        }
        cnt[g.hint.vals[0] as usize - 1] += 1;
        for c in 0..3 {
            assert_eq!(cnt[c] + g.deck[c], 4);
        }
    }
    println!("selftest ok");
}

/// Reads positions from stdin, one per line, and answers with a move.
/// Line: 16 tile values row by row (0 = empty) | candidate values of the tile shown |
/// deck cards left after that tile was drawn (ones twos threes) | plies
/// Answer: U, D, L or R and the value, or "none" when no move is legal.
fn serve(weights: &str, late: Option<&str>) {
    use std::io::{BufRead, Write};
    let mut net = tdl::Net::load(weights).expect("could not load weights");
    if let Some(p) = late {
        net.late = Some(Box::new(tdl::Net::load(p).expect("could not load late-stage weights")));
    }
    println!("ready");
    std::io::stdout().flush().unwrap();
    let code = |v: u32| -> u8 { if v < 3 { v as u8 } else { (v / 3).trailing_zeros() as u8 + 3 } };
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let parts: Vec<Vec<u32>> = line.split('|').map(|p| p.split_whitespace().filter_map(|x| x.parse().ok()).collect()).collect();
        if parts.len() != 4 || parts[0].len() != 16 || parts[1].is_empty() || parts[2].len() != 3 || parts[3].len() != 1 {
            println!("error bad line");
        } else {
            let mut b = 0u64;
            for (i, &v) in parts[0].iter().enumerate() {
                b |= (code(v) as u64) << (4 * i);
            }
            let hint: Vec<u8> = parts[1].iter().map(|&v| code(v)).collect();
            let deck = [parts[2][0] as u8, parts[2][1] as u8, parts[2][2] as u8];
            match net.search_par(b, &hint, deck, parts[3][0]) {
                Some((dir, q)) => println!("{} {:.0}", ["U", "D", "L", "R"][dir as usize], q),
                None => println!("none"),
            }
        }
        std::io::stdout().flush().unwrap();
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let num = |i: usize, d: u64| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    match a.get(1).map(|s| s.as_str()) {
        Some("selftest") => selftest(),
        Some("random") => run(num(2, 10000) as usize, None, num(3, 1)),
        Some("play") => run(num(2, 32) as usize, Some(num(3, 4) as u32), num(4, 1)),
        Some("bench") => {
            let mut net = tdl::Net::load(a.get(5).map(|s| s.as_str()).unwrap_or("weights.bin")).expect("could not load weights");
            if let Some(p) = a.get(6) {
                net.late = Some(Box::new(tdl::Net::load(p).expect("could not load late-stage weights")));
            }
            let plies = num(3, 1) as u32;
            run_with(num(2, 200) as usize, num(4, 1), |seed| {
                let (score, top, moves, bonus) = tdl::play_search(&net, seed, plies);
                Res { score, top, moves, bonus }
            });
        }
        Some("serve") => serve(a.get(2).map(|s| s.as_str()).unwrap_or("weights.bin"), a.get(3).map(|s| s.as_str())),
        Some("collect") => {
            let net = tdl::Net::load("weights.bin").expect("could not load weights");
            tdl::collect(&net, num(2, 10000), num(3, 2) as u32, num(4, 5_000_000), a.get(5).map(|s| s.as_str()).unwrap_or("starts.bin"));
        }
        Some("train-late") => tdl::train_late(num(2, 600), num(3, 9_000_000), "starts.bin", "weights.bin", a.get(4).map(|s| s.as_str()).unwrap_or("weights_late.bin")),
        Some("timing") => {
            // one simulated game with parallel lookahead: how long a move takes
            let net = tdl::Net::load(a.get(4).map(|s| s.as_str()).unwrap_or("weights.bin")).expect("could not load weights");
            let (plies, limit) = (num(2, 5) as u32, num(3, 200) as u32);
            let mut g = Game::new(42);
            let mut times = Vec::new();
            while g.moves < limit {
                let p = if empties(g.board) <= 5 { plies } else { plies - 1 };
                let t = Instant::now();
                match net.search_par(g.board, g.hint.slice(), g.deck, p) {
                    Some((dir, _)) => g.step(dir),
                    None => break,
                };
                times.push(t.elapsed().as_secs_f64());
            }
            times.sort_by(|x, y| x.partial_cmp(y).unwrap());
            let n = times.len();
            println!("moves {}  mean {:.3}s  median {:.3}s  p90 {:.3}s  max {:.3}s  top {}", n, times.iter().sum::<f64>() / n as f64, times[n / 2], times[n * 9 / 10], times[n - 1], value(max_code(g.board)));
        }
        Some("train") => tdl::train(num(2, 300), num(3, 1), a.get(4).map(|s| s.as_str()).unwrap_or("weights.bin"), a.get(5).map(|s| s.as_str())),
        _ => println!("tile3 selftest | random [games] [seed] | play [games] [depth] [seed] | train [seconds] [seed] [out] [resume-from] | bench [games] [plies] [seed] [weights] [late weights] | timing [plies] [moves] | serve [weights] [late weights] | collect [games] [plies] [seed] [out] | train-late [seconds] [seed] [out]"),
    }
}
