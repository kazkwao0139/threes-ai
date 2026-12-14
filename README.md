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
| 2 | 392,154 | 28.6% | 1.9% |
| 3 | 504,305 | 41.9% | 5.6% |

The simulator's bonus tile rule was wrong and has been corrected. It rolled 1/21 independently on every draw; the real game deals exactly one bonus tile in every block of 21 draws (checked on 13,035 recorded moves of the real game: 379 blocks, none with two). The search now counts this: the chance of a bonus tile on the next draw is 0 once the block's bonus has come, otherwise 1 / (draws left in the block). The game also ends when a 12288 is made. The numbers above are with the corrected rule; before the correction they were 371,982 / 25.3% / 2.2% and 476,148 / 35.6% / 6.4%. The released tables are unchanged (trained under the old rule).

In the real game, with search depth 4-6: best score 810,261 (6144) from a normal start, and a 12288 from each of the two games started from a high tile (768 and 1536).

Training longer (3 h + 1 h) made play after 6144 worse (12288 rate 6.4% → 2.2% on the same 360 games, measured before the rule correction).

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

## Aside

I haven't posted benchmarks at deeper search because I couldn't be bothered, but search is very efficient here. The rate of reaching 12288 is much better than the numbers above, and my guess is that this is because the conditional probabilities along the Markov chain can be computed exactly.

## License

Apache-2.0

---

# 한국어

갑자기 생각나서 해 봤다. Threes! 규칙을 옮긴 시뮬레이터와, 자가 대전으로 학습하는 AI. Rust, 외부 의존성 없음.

## 방법

- **시뮬레이터**: 판은 `u64` 하나(칸당 4비트). 12장 덱, 다음 타일 예고, 보너스 타일까지 포함. 규칙은 [nneonneo/threes-ai](https://github.com/nneonneo/threes-ai)의 `threes.py`를 기준으로 맞췄다.
- **평가**: 6칸 패턴 4종의 표(n-tuple)를 TD로 학습. 값을 매기는 대상은 "타일이 들어온 직후"의 판과 덱 잔량이고, 학습 목표는 예고된 타일에 대한 최선 수의 기댓값이다(타일이 들어올 줄에 대해 정확히 평균).
- **대칭 16가지 공유**: 회전·뒤집기 8가지 × 1과 2를 통째로 맞바꾸기(판과 덱 모두).
- **단계 분리**: 6144가 생긴 뒤는 전용 표를 쓴다. 6144가 처음 나온 판들을 모아 거기서부터 따로 학습.
- **탐색**: 둘 때는 기댓값 탐색. 덱에 남은 1·2·3 장수 비율대로 가지를 치고 끝에서 표로 평가.
- 학습률은 표의 칸마다 적응(temporal coherence).

## 결과

시뮬레이터, 같은 360판 (학습 20분 + 전용 표 15분, 18코어 노트북)

| 탐색 깊이 | 평균 점수 | 6144 도달 | 12288 도달 |
|---|---|---|---|
| 2 | 392,154 | 28.6% | 1.9% |
| 3 | 504,305 | 41.9% | 5.6% |

시뮬레이터의 보너스 타일 규칙이 틀려 있어서 고쳤다. 뽑을 때마다 독립으로 1/21을 굴렸는데, 실제 게임은 21번 뽑는 묶음마다 보너스 타일을 정확히 한 번 준다(실제 게임 기록 13,035수로 확인: 379묶음 중 두 번 나온 묶음 없음). 탐색도 이걸 센다. 다음 뽑기가 보너스일 확률은 이번 묶음의 보너스가 이미 나왔으면 0, 아니면 1 / (묶음에 남은 뽑기 수)다. 12288을 만들면 게임이 끝나는 것도 반영했다. 위 표는 고친 규칙 기준이고, 고치기 전에는 371,982 / 25.3% / 2.2%, 476,148 / 35.6% / 6.4%였다. 릴리스의 표는 그대로다(옛 규칙에서 학습).

실제 게임에서는 탐색 깊이 4~6으로 일반 시작 최고 810,261점(6144), 높은 타일에서 시작한 두 판(768, 1536)은 둘 다 12288을 만들었다.

학습을 3시간 + 1시간으로 늘리면 6144 이후가 오히려 나빠졌다(같은 360판에서 12288 도달 6.4% → 2.2%, 규칙을 고치기 전에 잰 값).

## 실행

위 Usage의 명령 그대로. 표 하나가 메모리 약 0.5GB, 학습 중에는 그 세 배를 쓴다. 위 숫자를 낸 학습된 표는 [릴리스](https://github.com/kazkwao0139/threes-ai/releases)에 있다. 받아서 `gunzip`으로 풀어 실행 파일 옆에 두면 된다.

## 범위

어뷰징 용도가 아니라서 실제 게임에 적용 가능한 인터페이스는 제외한다.

## 여담

탐색을 깊게 한 벤치마크는 귀찮아서 안 올리지만, 탐색 효율이 매우 좋다. 12288 도달 효율은 명시한 것보다 훨씬 좋으며, 아마도 마르코프 체인으로 이어지는 조건부확률이 확실하게 계산되기 때문이라고 추정 중이다.
