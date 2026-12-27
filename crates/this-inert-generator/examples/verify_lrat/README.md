# Offline LRAT and LPR verification

This example replays a **supplied** formula and proof. It never invokes a solver,
fills in missing hints, or switches to a weaker profile after a refusal.
Use trusted local files and executables. The implementation holds the input in
memory and reads full subprocess transcripts. It is intended for bounded
fixtures. The Rust implementation has no formal correctness proof.

Binary proofs are decoded one record at a time from the staged byte slice.
The checker reuses its lemma and hint buffers across records.
It no longer creates a second copy of the proof as decimal text. Both readers
use the same checks for record IDs, active premises, deletions, witnesses and
conclusions. The text conversion used as a test oracle is compiled only in
tests. Invalid input may be rejected before the rest of the file is decoded.

Premises and nearby additions share a contiguous literal buffer. Deletion
invalidates a row immediately. That buffer retains deleted rows, with up to
65,536 extra slots and 262,144 extra literals beyond the input. These are
logical counts, not a limit on peak memory. Larger gaps and overflow use an
ordered map that frees deleted rows. The assignment index is bounded by the
number of input rows and uses a separate map for large variable numbers.
Each dense slot stores an end offset and an inactive bit in one word.
Lemma IDs distinguish assignments across records. Each witness block rolls
back only its local assignments. A repeated hint must already be satisfied
by an earlier unit step of that same chain. The reader indexes the preceding
IDs on demand and never accepts a different ID merely because its clause
is already satisfied.

## Run

From the repository root, build the checker example and run the offline tests.
The tests need no external programs.

```sh
cargo test --locked -p this-inert-generator --test verify_lrat
cargo build --release --locked -p this-inert-generator --example verify_lrat
```

For external replay, set `CAKE` and `TRIM` to the paths of trusted executables.
The expected transcripts were tested with
[cake_lpr](https://github.com/tanyongkiam/cake_lpr/tree/2f20b1486c7c22d9e78417c6e956004b3f0bf1f2)
and [LRAT-TRIM 0.2.1-rc3](https://github.com/arminbiere/lrat-trim/tree/423194927df747528d5b7364806b5b77b2660c12).
Use the original checker for replay even when an optional separate writer is used.
The LRAT-TRIM adapter expects the standard transcript of the pinned version.
It checks the requested mode, input and output paths, ordered messages,
verdict, exit code and empty stderr. Statistics have a required shape and
are not independently recomputed. Path bytes may be non-ASCII, but control
characters are rejected. A new transcript format requires a reviewed update.

```sh
set -eu
V="$(pwd)/target/release/examples/verify_lrat"
F=crates/this-inert-generator/examples/verify_lrat/fixtures
D="$(mktemp -d)"
"$V" --help
"$V" "$F/tiny.cnf" "$F/tiny.lrat" "$D/strict" "$CAKE" "$TRIM"
"$V" --certify "$F/pigeons.cnf" "$F/pigeons.lrat" "$D/dual" "$CAKE"
"$V" --trim-binary "$F/tiny.cnf" "$F/tiny.lrat" "$D/rewrite" "$TRIM"
"$V" --interchange "$F/tiny.cnf" "$D/rewrite/reduced.lrit" "$D/binary" "$CAKE" "$TRIM"
```

Each output directory must be new. It contains the staged inputs and logs.
Discard partial results on failure. Inspect the specific result in addition to
the exit code. For example, successful prefix verification prints `INCOMPLETE`.

## Contracts

| Mode | Checks and output |
| --- | --- |
| Default | Canonical text, ordered positive RUP hints and an explicit empty conclusion. Rust, cake_lpr and LRAT-TRIM must all accept. |
| `--interchange` | All three, with the wider Rust reader for ASCII or binary LRAT/LPR. |
| `--certify` | Wider Rust reader and cake_lpr. Useful for signed blocks or LPR witnesses outside the tested LRAT-TRIM dialect. |
| `--normalize-cake` | Check the original with cake_lpr and require all three strict checks on a freshly numbered copy. |
| `--normalize-trim` | Check the original with LRAT-TRIM and require all three strict checks after reducing duplicate literals and tautologies. |
| `--cake` | Only cake_lpr checks the refutation. Require the exact UNSAT message, successful exit and empty stderr. |
| `--dump`, `--transform`, `--range`, `--cover` | Distinct cake_lpr results. None certifies UNSAT. Coverage requires rechecking each supplied piece against the same staged files and a complete interval chain. |
| `--trim`, `--forward`, `--resolution` | LRAT-TRIM alone, respectively standard, all additions in forward order, or resolution chains with a mandatory additional standard check. |
| `--prefix` | Require the forward mode and exact missing-conclusion diagnostics. No refutation verdict. |
| `--trim-ascii`, `--trim-binary`, `--core` | Verify the input and replay the output with LRAT-TRIM. For a core, check that its clauses form an ordered subsequence of the original CNF, with unchanged variable numbering, literal order and multiplicity. |

In exchange mode, Rust accepts checked deletions after the conclusion and
repeated unit hints from the current chain. It checks every affected residual
for the pivot or explicit witness. It rejects missing blocks, inactive
references, repeated variables in a premise and noncanonical binary integers.
In exchange mode an empty DIMACS premise suffices when the trace
contains no additions. Once an addition appears, replay must reach an
explicit empty conclusion. The strict profile always requires one.
Use signed 32-bit identifiers and literals. The cake_lpr subprocess uses
64 MiB of heap and 32 MiB of stack. An interrupted or inconclusive check
never certifies a refutation.

The two fixtures preserve the original premise order. Their annotated
additions are compared against fixed RUP additions in the tests.
Raw DRAT files do not contain the required LRAT identifiers and hints.
See the [LRAT format](https://www.cs.utexas.edu/~marijn/publications/lrat.pdf)
and [the LPR checker description](https://satcompetition.github.io/2024/downloads/checkers/cakelpr.pdf).

## Explicit normalization for text RUP proofs

The modes below cover three edge cases in the pinned LRAT-TRIM examples.
Each command requires both external checkers. It stages the original bytes,
checks the canonical pair in Rust, and checks the **original** with the
reference named by the flag. Both external checkers must then verify the
**normalized** pair. The terminal message distinguishes the two results.
No other mode uses normalization.

```sh
"$V" --normalize-cake "$F/tiny.cnf" "$F/tiny.lrat" "$D/cake-copy" "$CAKE" "$TRIM"
"$V" --normalize-trim "$F/tiny.cnf" "$F/tiny.lrat" "$D/trim-copy" "$CAKE" "$TRIM"
```

- The cake adapter supports idempotent deletions of positive IDs up to the
  last addition. Only the final empty clause may reuse the most recent
  live addition ID. Every reference is resolved against the preceding
  state, and the conclusion gets a fresh ID. This covers `deltwice` and
  `delnonexist2`.
- The trim adapter preserves the first occurrence of each literal.
  Clauses containing both signs are true under every assignment. They
  remain addressable until deletion and cannot justify a unit or a
  conflict. Only references to active tautologies may be omitted. This
  covers `dup`.
- Both accept a narrow text syntax with LF endings, a single DIMACS
  header, one clause or record per line, positive RUP hints and an
  explicit final empty addition. Variables must fit the original header.
  Comments, signed blocks, trailing records and binary inputs are outside
  these adapters. Use the existing exchange profiles for LRAT/LPR.
- Recheck `normalized.cnf` and `normalized.lrat` with the default command.
  The rows in `mapping.tsv` follow the source premises and additions in
  order. A target zero means the row was tautological. In the cake
  adapter a reused final ID appears twice with distinct targets.

The normalized files and the mapping are useful for independent inspection.
As with other modes, discard the entire output directory on any error.
