Rerun 2, 100 seeds, walk 24 inputs + probes vs stress 64 calls.

| bug | k | walks + probes caught | how | stress caught | how |
|---|---|---|---|---|---|
| held_leak | 2 | 1/100 | {"refused_enabled": 1} | 49/100 | {"nothing in flight": 49} |
| held_leak | 4 | 6/100 | {"refused_enabled": 6} | 89/100 | {"nothing in flight": 89} |
| lost_update | 2 | 47/100 | {"mismatch_lane": 47} | 87/100 | {"deposited": 87} |
| lost_update | 4 | 58/100 | {"mismatch_barrier": 3, "mismatch_lane": 55} | 99/100 | {"deposited": 99} |
| none | 2 | 0/100 | {} | 0/100 | {} |
| none | 4 | 0/100 | {} | 0/100 | {} |
| overdraft | 2 | 21/100 | {"mismatch_lane": 21} | 29/100 | {"outside": 29} |
| overdraft | 4 | 39/100 | {"mismatch_lane": 39} | 55/100 | {"outside": 55} |
| stale_row | 2 | 57/100 | {"mismatch_barrier": 3, "mismatch_lane": 54} | 93/100 | {"deposited": 93} |
| stale_row | 4 | 72/100 | {"mismatch_barrier": 6, "mismatch_lane": 66} | 99/100 | {"deposited": 99} |
| total_guard | 2 | 18/100 | {"mismatch_lane": 10, "mismatch_probe": 8} | 100/100 | {"total": 100} |
| total_guard | 4 | 19/100 | {"mismatch_lane": 8, "mismatch_probe": 11} | 100/100 | {"total": 100} |
