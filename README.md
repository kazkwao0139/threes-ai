# threes-ai

Tried this on a whim. A rules simulator for Threes! and an AI that learns by self-play. Rust, no dependencies.

## Method

- **Simulator**: the board is a single `u64` (4 bits per cell). Includes the 12-card deck, the next-tile preview and bonus tiles. Rules follow `threes.py` in [nneonneo/threes-ai](https://github.com/nneonneo/threes-ai).
- **Evaluation**: four 6-cell pattern tables (n-tuple), trained by TD learning. What is valued is the position right after a tile has entered, together with the cards left in the deck. The training target is the expected value of the best move for the previewed tile, averaged exactly over the lines the tile can enter.
- **16 shared symmetries**: 8 rotations/reflections × swapping every 1 with a 2 (on the board and in the deck).
- **Stage split**: once a 6144 is on the board a separate table takes over. It is trained from positions collected at the moment the first 6144 appears.
- **Search**: expectimax when playing. Branches follow the counts of 1s, 2s and 3s left in the deck; leaves are evaluated with the tables.
- Step sizes adapt per table entry (temporal coherence).

## Results

Simulator, the same 360 games (20 min of training + 15 min for the late table, 18-core laptop)

| Search depth | Mean score | Reached 6144 | Reached 12288 |
|---|---|---|---|
| 2 | 371,982 | 25.3% | 2.2% |
| 3 | 476,148 | 35.6% | 6.4% |

In the real game, with search depth 4-6: best score 810,261 (6144) from a normal start, and one 12288 from a game started at 768.

Training longer (3 h + 1 h) made play after 6144 worse (12288 rate 6.4% → 2.2% on the same 360 games).

## Usage

```
cargo build --release
./target/release/tile3 selftest
./target/release/tile3 train 1200 1 weights.bin      # main table, 20 min
./target/release/tile3 collect 16000 2               # positions where the first 6144 appears -> starts.bin
./target/release/tile3 train-late 900                # late table, 15 min -> weights_late.bin
./target/release/tile3 bench 360 3 1 weights.bin weights_late.bin
```

Each table takes about 0.5 GB of memory, three times that while training.

The trained tables behind the numbers above are attached to the [release](https://github.com/kazkwao0139/threes-ai/releases): `gunzip` them next to the binary.

## Scope

This is not meant for abuse, so no interface that could be applied to the real game is included.

## License

Apache-2.0
