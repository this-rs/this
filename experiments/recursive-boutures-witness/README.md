# Recursive local boutures — bounded native witness

Target: This main 5c0be16368eefbdc3a93372a1c806121bfb79d2e (merged #687);
Obrain b238f84b78e7d89a45e7b9117ab142aa77b6847b. Reuses actual This
resolve/descent, actual UsageDesc/UsageStep/ArgSource and ModuleDescriptor
check_usages. One real temporary substrate graph, independent Obrain
sessions persist candidate trials concurrently. No user DB or external tools.

A deliberately unordered host registry supplies typed, pure, bounded
integer primitives. DFS enumerates only compatible pre/post transitions,
with 4 direct steps, 3 recursive levels, 8 expanded primitive calls and at
most 64 candidates. No sequence hard-coded into generation. Distinct train
and held-out inputs have independently specified exact target formulas.
A cheap shortcut fits all training samples but fails held-out. Native
resolve proves only the actual admitted/rejected checks. Native descent
chooses the optimum among admissible candidates (expanded leaf cost first,
reuse of certified hierarchy as a tie-break), and an independent rank
oracle checks optimum. Reuse never reduces declared expanded execution
cost. Each descent selects one plan; the hierarchy comes from recursively
reusing prior exact UsageDesc compositions, not a claim of general
multiscale reasoning.

Learn three levels: Raw -> Scaled, Raw -> Adjusted, Raw -> Score. Exact
UsageDesc, versioned dependency references, observations, proofs and
selection receipts are stored; real REQUIRES/QUALIFIED_BY edges checked.
Reopen the same Obrain store and reconstruct the registry from actual
stored graph, not original memory. Replay all historical trial evidence
and native proof/selection receipts. A new held-out input 35 reveals a
deliberate synthetic flaw in scale v1, captured and refuted. A supplied
corrected primitive v2 is available (no code generated/executed
autonomously). Traverse **actual persisted reverse dependency links** to
invalidate the primitive and all three dependent versions, reject normal
execution of stale keys, persist old counterexample/history and new
SUPERSEDES/INVALIDATES edges. Requalify all three recursive compositions
against expanded held-out inputs. Reopen and verify again. Historical
pure replay occurs only in a local audit clone; never resurrects stale
live graph versions or grants.

Scope and host grants are immutable, pure local bounded integer operations
only. A scope escalation, unknown tool and forward UsageDesc reference
must be refused. No arbitrary code, process launch, network, external
services, autonomous offensive workflow, action privileges or real
capability escalation. This is a bounded compositional-learning witness,
not a general assistant, LLM parity, actual language understanding,
unbounded self-modification or distributed benchmark.

Run in cloud/CI once qualified (not a heavy Mac build):
    cargo generate-lockfile
    cargo test --release --locked -- --nocapture
    cargo run --release --locked

Rustfmt and pin/API source inspection done. Native compilation and execution
not yet validated; no pass or performance result claimed. All fixture data
are synthetic, immutable and bounded. Temp database paths cannot be supplied
by a caller.

The isolated draft qualification workflow records the exact source SHA/tree,
compiler, host, generated lock and native test result, then runs a second
fresh rhizome and compares canonical JSON receipts. It does not weaken any
existing checks. No production capability/default or authority changed.
The corrected leaf operation is an explicitly supplied alternative, not a
claim that new executable code was autonomously learned.
