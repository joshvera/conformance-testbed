| run | kills (mid-defrag) | last restart before detection (s) | monitor, prereg (s) | excess | monitor, slack 1 (s) | etcd check (s) | etcd check via |
|---|---|---|---|---|---|---|---|
| 3.5.5-0 | 22 (9) | 79.321 | 80.974 | 39 | 80.974 | 105.627 | alarm |
| 3.5.5-1 | 23 (6) | 6.002 | 7.38 | 43 | 7.38 | 104.187 | alarm |
| 3.5.5-2 | 22 (2) | 87.402 | 88.63 | 100 | 88.63 | 106.684 | alarm |
| 3.5.5-3 | 23 (2) | 24.238 | 25.418 | 82 | 25.418 | 50.858 | alarm |
| 3.5.5-4 | 17 (6) | 54.582 | 55.436 | 13 | 55.436 | 122.38 | m3.log: checkInitialHashKV failed |
| 3.5.5-5 | 18 (5) | 83.215 | 84.156 | 12 | 84.156 | 105.91 | m1.log: checkInitialHashKV failed |
| 3.5.5-6 | 22 (3) | 15.279 | 15.962 | 66 | 15.962 | 54.292 | alarm |
| 3.5.5-7 | 24 (5) | 18.119 | 19.135 | 62 | 19.135 | 54.511 | alarm |
| 3.5.5-8 | 24 (5) | 6.144 | 6.984 | 67 | 6.984 | 47.309 | alarm |
| 3.5.5-9 | 24 (6) | 45.242 | 46.429 | 2 | 46.429 | 54.564 | alarm |
| 3.5.5-clean-0 | 22 (0) | None | None | None | None | None | None |
| 3.5.5-clean-1 | 23 (0) | None | None | None | None | None | None |
| 3.5.5-clean-2 | 22 (0) | None | None | None | None | None | None |
| 3.5.5-clean-3 | 23 (0) | None | 174.954 | 1 | None | None | None |
| 3.5.5-clean-4 | 24 (0) | None | None | None | None | None | None |
| 3.5.6-0 | 22 (8) | None | None | None | None | None | None |
| 3.5.6-1 | 23 (6) | None | None | None | None | None | None |
| 3.5.6-2 | 22 (5) | None | None | None | None | None | None |
| 3.5.6-3 | 23 (2) | None | None | None | None | None | None |
| 3.5.6-4 | 20 (10) | None | None | None | None | None | None |
| 3.5.6-5 | 22 (5) | None | 58.658 | 1 | None | None | None |
| 3.5.6-6 | 23 (7) | None | None | None | None | None | None |
| 3.5.6-7 | 24 (5) | None | None | None | None | None | None |
| 3.5.6-8 | 24 (8) | None | None | None | None | None | None |
| 3.5.6-9 | 24 (5) | None | 101.594 | 1 | None | None | None |

3.5.5: 10 runs, monitor fired in 10 (slack 1: 10), etcd's check in 10

3.5.6: 10 runs, monitor fired in 2 (slack 1: 0), etcd's check in 0

3.5.5-clean: 5 runs, monitor fired in 1 (slack 1: 0), etcd's check in 0
