Rerun 1, 100 seeds, walk 24 inputs + probes vs stress 64 calls.

| bug | k | walks + probes caught | how | stress caught | how |
|---|---|---|---|---|---|
| held_leak | 2 | 1/100 | {"refused_enabled": 1} | 56/100 | {"nothing in flight": 56} |
| held_leak | 4 | 5/100 | {"refused_enabled": 5} | 90/100 | {"nothing in flight": 90} |
| lost_update | 2 | 48/100 | {"mismatch_lane": 48} | 87/100 | {"deposited": 87} |
| lost_update | 4 | 60/100 | {"mismatch_barrier": 3, "mismatch_lane": 57} | 94/100 | {"deposited": 94} |
| none | 2 | 0/100 | {} | 0/100 | {} |
| none | 4 | 0/100 | {} | 0/100 | {} |
| overdraft | 2 | 21/100 | {"mismatch_lane": 21} | 41/100 | {"outside": 41} |
| overdraft | 4 | 38/100 | {"mismatch_lane": 38} | 52/100 | {"outside": 52} |
| stale_row | 2 | 60/100 | {"mismatch_barrier": 2, "mismatch_lane": 58} | 92/100 | {"deposited": 92} |
| stale_row | 4 | 71/100 | {"mismatch_barrier": 5, "mismatch_lane": 66} | 98/100 | {"deposited": 98} |
| total_guard | 2 | 14/100 | {"mismatch_lane": 9, "mismatch_probe": 5} | 100/100 | {"total": 100} |
| total_guard | 4 | 14/100 | {"mismatch_lane": 6, "mismatch_probe": 8} | 100/100 | {"total": 100} |
