# Protocol v1, before the first run

Finite, deterministic experiments. No training on evaluation cases, no probabilistic
priors. Freeze fixtures and this file in Git before executing any comparison.
Keep all seeds 1 through 8. Fisher-Yates descending, xorshift64 (13,7,17)
modulo each prefix length, identical order for the three arms per seed.

* Fluids 7 acquisitions, situated dialogue 4. Cost 1 per acquisition. Each
  acquisition has the same two native calls, at most 1,000,000 steps each
  and as many checks per call. Separate offline replay. No replacement.
* Random draws the shuffled prefix. Fixed uses a static decreasing ranking by
  fraction guaranteed eliminated (1 - largest bin / domain), ties by fraction
  of separated ordered pairs, then shuffled order. Never update this ranking.
  Adaptive recomputes from live candidates, factoring in method history.
* Hold back all labels except the single queried training case each round.
  Independently enumerate models matching **all** oracle labels after training.
  Count discovery only when the live set is a singleton agreeing with the
  exhaustive oracle and the oracle uniquely identifies that model.
  Report acquired units / discoveries (undefined at zero), live ambiguity,
  factors touched and previous discoveries retained. Count revisions of
  candidate sets, and losses of a previous singleton, separately.
* On every held case require unanimous prediction from a nonempty live set,
  otherwise abstain. Count correct, incorrect and abstentions. Report raw counts
  for every run. Compare totals per domain, higher validated discoveries,
  more correct held predictions, no increase in errors. Report ties, regressions
  and compute overhead. No automatic promotion, no significance or speed claim.
  Seeds vary order only, not the underlying truth or the held set.
