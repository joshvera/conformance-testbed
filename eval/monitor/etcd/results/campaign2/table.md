| run | kills (mid-defrag) | last restart before detection (s) | monitor, prereg (s) | excess | monitor, slack 1 (s) | etcd check (s) | etcd check via |
|---|---|---|---|---|---|---|---|
| 3.5.5-10 | 22 (4) | 22.729 | 23.265 | 11 | 23.265 | 53.983 | alarm |
| 3.5.5-11 | 23 (5) | 16.312 | 17.526 | 45 | 17.526 | 54.625 | alarm |
| 3.5.5-12 | 23 (8) | 7.241 | 7.983 | 18 | 7.983 | 44.865 | alarm |
| 3.5.5-13 | 20 (2) | 28.447 | 29.753 | 29 | 29.753 | 42.594 | alarm |
| 3.5.5-14 | 23 (7) | 5.939 | 7.278 | 31 | 7.278 | 43.63 | alarm |
| 3.5.5-15 | 23 (7) | 34.069 | 35.26 | 17 | 35.26 | 44.074 | alarm |
| 3.5.5-16 | 22 (3) | 6.902 | 8.089 | 32 | 8.089 | 52.108 | alarm |
| 3.5.5-17 | 23 (7) | 14.96 | 16.222 | 43 | 16.222 | 52.211 | alarm |
| 3.5.5-18 | 24 (3) | 55.846 | 56.917 | 3 | 56.917 | 110.87 | m3.log: checkInitialHashKV failed |
| 3.5.5-19 | 19 (4) | 39.632 | 40.334 | 2 | 40.334 | 52.515 | alarm |
| 3.5.5-clean-10 | 22 (0) | None | None | None | None | None | None |
| 3.5.5-clean-11 | 23 (0) | None | None | None | None | None | None |
| 3.5.5-clean-12 | 23 (0) | None | None | None | None | None | None |
| 3.5.5-clean-13 | 23 (0) | None | None | None | None | None | None |
| 3.5.5-clean-14 | 23 (0) | None | None | None | None | None | None |
| 3.5.6-10 | 22 (7) | None | None | None | None | None | None |
| 3.5.6-11 | 23 (5) | None | None | None | None | None | None |
| 3.5.6-12 | 23 (9) | None | None | None | None | None | None |
| 3.5.6-13 | 20 (4) | None | None | None | None | None | None |
| 3.5.6-14 | 23 (4) | None | None | None | None | None | None |
| 3.5.6-15 | 23 (7) | None | None | None | None | None | None |
| 3.5.6-16 | 22 (7) | None | None | None | None | None | None |
| 3.5.6-17 | 23 (9) | None | None | None | None | None | None |
| 3.5.6-18 | 24 (5) | None | None | None | None | None | None |
| 3.5.6-19 | 19 (3) | None | None | None | None | None | None |

3.5.5: 10 runs, monitor fired in 10 (slack 1: 10), etcd's check in 10

3.5.6: 10 runs, monitor fired in 0 (slack 1: 0), etcd's check in 0

3.5.5-clean: 5 runs, monitor fired in 0 (slack 1: 0), etcd's check in 0
