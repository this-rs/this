"""Small independent upper-bound oracle for post-run tests only.

Enumerate interval partitions, not the native bitsets. No choice or tree is
exported. This module has no access to the producers, monitor or Rust policy.
"""
from functools import lru_cache
from itertools import product

FULL = ((0, 4),) * 3
PROFILES = {"?": "ATP", "TP": "TP", "A": "A", "T": "T", "P": "P"}
MODES = {"available": "A", "permanent": "P", "transient": "T"}


@lru_cache(None)
def children(mode, lost, box):
    # An already answered cut is outside the open interval. The only other
    # unavailable cut that might discriminate is the first refused threshold.
    moves = []
    for axis, (lo, hi) in enumerate(box):
        if axis == 0 and mode == "P":
            continue
        for cut in range(lo, hi):
            if axis == 0 and lost == cut:
                continue
            next_mode = mode
            branches = []
            if axis == 0 and mode == "?":
                branches.append(("TP", cut, box))
                next_mode = "A"
            elif axis == 0 and mode == "TP":
                branches.append(("P", None, box))
                next_mode = "T"
            for interval in ((lo, cut), (cut + 1, hi)):
                new = box[:axis] + (interval,) + box[axis + 1:]
                branches.append((next_mode, lost, new))
            moves.append(tuple(branches))
    return moves


def maxima(references, matched):
    """Count recoverable targets, then all singletons. None means impossible."""
    table = {}
    for old, run in references:
        local = old["local"]["live"]
        other = local if matched is None else run["local_plus"][str(matched)]["live"]
        obligations = []
        for a, b, goal in zip(local, other, old["learned"]["live"]):
            obligations.append((max(a[0], b[0]), min(a[-1], b[-1]), len(a) > 1 and len(goal) == 1))
        table[MODES[old["scenario"]], *old["classes"]] = obligations

    @lru_cache(None)
    def stop(mode, box):
        recovered = isolated = 0
        brain, physical, game = (range(lo, hi + 1) for lo, hi in box)
        for profile in PROFILES[mode]:
            for values in product((None,) if profile == "P" else brain, physical, game):
                for (lo, hi), (a, b, target) in zip(box, table[profile, *values]):
                    if lo < a or hi > b:
                        return None
                    if lo == hi:
                        isolated += 1
                        recovered += target
        return recovered, isolated

    @lru_cache(None)
    def best(mode, lost, box, left):
        result = stop(mode, box)
        if left:
            for move in children(mode, lost, box):
                recovered = isolated = 0
                for child in move:
                    score = best(*child, left - 1)
                    if score is None:
                        break
                    recovered += score[0]
                    isolated += score[1]
                else:
                    if result is None or (recovered, isolated) > result:
                        result = (recovered, isolated)
        return result

    budgets = (6, 7, 8) if matched is None else (matched,)
    answer = {b: best("?", None, FULL, b) for b in budgets}
    best.cache_clear()
    return answer
