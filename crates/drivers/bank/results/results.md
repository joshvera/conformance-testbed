| workload | k | store bug | driver bug | runs | failed | bug showed | caught when shown | edges | wrong edges | as_expected | missed | inconclusive | unjudged | mean s | most |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| cases | 1 fresh | lost_update | none | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | none | ack_before_apply | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | none | applier_waits | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.007 | 1 |
| cases | 1 fresh | none | early_count | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.007 | 1 |
| cases | 1 fresh | none | late_clock | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | none | none | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.007 | 1 |
| cases | 1 fresh | overdraft | none | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.007 | 1 |
| cases | 1 fresh | torn_transfer | none | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | lost_update | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.007 | 1 |
| cases | 1 shared | none | ack_before_apply | 100 | 100 | 0 | 0 | 0 | 0 | 0 (0%) | 0 | 0 | 700 | 0.007 | 1 |
| cases | 1 shared | none | applier_waits | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.007 | 1 |
| cases | 1 shared | none | early_count | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.007 | 1 |
| cases | 1 shared | none | late_clock | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.007 | 1 |
| cases | 1 shared | none | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.007 | 1 |
| cases | 1 shared | overdraft | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.007 | 1 |
| cases | 1 shared | torn_transfer | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.007 | 1 |
| cases | 2 | lost_update | none | 100 | 97 | 97 | 97 | 260 | 0 | 11 (2%) | 104 | 0 | 585 | 0.007 | 2 |
| cases | 2 | none | ack_before_apply | 100 | 100 | 0 | 0 | 408 | 102 | 0 (0%) | 0 | 0 | 700 | 0.007 | 2 |
| cases | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 88 | 0 | 386 (55%) | 314 | 0 | 0 | 0.007 | 1 |
| cases | 2 | none | early_count | 100 | 2 | 0 | 0 | 271 | 2 | 380 (54%) | 312 | 0 | 8 | 0.007 | 1 |
| cases | 2 | none | late_clock | 100 | 4 | 0 | 0 | 262 | 5 | 370 (53%) | 310 | 0 | 20 | 0.006 | 1 |
| cases | 2 | none | none | 100 | 0 | 0 | 0 | 86 | 0 | 386 (55%) | 314 | 0 | 0 | 0.007 | 1 |
| cases | 2 | overdraft | none | 100 | 0 | 0 | 0 | 78 | 0 | 386 (55%) | 314 | 0 | 0 | 0.007 | 1 |
| cases | 2 | torn_transfer | none | 100 | 0 | 0 | 0 | 81 | 0 | 386 (55%) | 314 | 0 | 0 | 0.007 | 1 |
| cases | 4 | lost_update | none | 100 | 100 | 100 | 100 | 492 | 0 | 0 (0%) | 30 | 0 | 670 | 0.007 | 4 |
| cases | 4 | none | ack_before_apply | 100 | 100 | 0 | 0 | 780 | 124 | 0 (0%) | 0 | 0 | 700 | 0.007 | 4 |
| cases | 4 | none | applier_waits | 100 | 0 | 0 | 0 | 97 | 0 | 399 (57%) | 301 | 0 | 0 | 0.007 | 1 |
| cases | 4 | none | early_count | 100 | 14 | 0 | 0 | 515 | 18 | 342 (49%) | 288 | 0 | 70 | 0.007 | 1 |
| cases | 4 | none | late_clock | 100 | 7 | 0 | 0 | 499 | 7 | 368 (53%) | 297 | 0 | 35 | 0.007 | 1 |
| cases | 4 | none | none | 100 | 0 | 0 | 0 | 87 | 0 | 397 (57%) | 303 | 0 | 0 | 0.007 | 1 |
| cases | 4 | overdraft | none | 100 | 0 | 0 | 0 | 78 | 0 | 395 (56%) | 305 | 0 | 0 | 0.007 | 1 |
| cases | 4 | torn_transfer | none | 100 | 0 | 0 | 0 | 83 | 0 | 395 (56%) | 305 | 0 | 0 | 0.007 | 1 |
| held_apply | 2 | none | ack_before_apply | 100 | 41 | 0 | 0 | 54 | 41 | - | 0 | 0 | 0 | 0.007 | 2 |
| held_apply | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 14 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| held_apply | 2 | none | early_count | 100 | 0 | 0 | 0 | 100 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| held_apply | 2 | none | late_clock | 100 | 84 | 0 | 0 | 100 | 84 | - | 0 | 0 | 0 | 0.007 | 1 |
| held_apply | 2 | none | none | 100 | 0 | 0 | 0 | 13 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| held_return | 2 | none | ack_before_apply | 100 | 100 | 0 | 0 | 100 | 100 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_return | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 100 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| held_return | 2 | none | early_count | 100 | 100 | 0 | 0 | 100 | 100 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_return | 2 | none | late_clock | 100 | 0 | 0 | 0 | 100 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| held_return | 2 | none | none | 100 | 0 | 0 | 0 | 100 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 1 | lost_update | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 1 | none | ack_before_apply | 100 | 69 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | applier_waits | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 1 | none | early_count | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 1 | none | late_clock | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 1 | none | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 1 | overdraft | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 1 | torn_transfer | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 2 | lost_update | none | 100 | 56 | 56 | 56 | 419 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| random | 2 | none | ack_before_apply | 100 | 64 | 0 | 0 | 332 | 103 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 387 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| random | 2 | none | early_count | 100 | 2 | 0 | 0 | 530 | 10 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 2 | none | late_clock | 100 | 12 | 0 | 0 | 540 | 17 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 2 | none | none | 100 | 0 | 0 | 0 | 433 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| random | 2 | overdraft | none | 100 | 11 | 11 | 11 | 420 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| random | 2 | torn_transfer | none | 100 | 20 | 58 | 20 | 404 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| random | 4 | lost_update | none | 100 | 72 | 72 | 72 | 781 | 0 | - | 0 | 0 | 0 | 0.007 | 6 |
| random | 4 | none | ack_before_apply | 100 | 74 | 0 | 0 | 650 | 158 | - | 0 | 0 | 0 | 0.006 | 3 |
| random | 4 | none | applier_waits | 100 | 0 | 0 | 0 | 636 | 0 | - | 0 | 0 | 0 | 0.007 | 6 |
| random | 4 | none | early_count | 100 | 22 | 0 | 0 | 1365 | 61 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 4 | none | late_clock | 100 | 13 | 0 | 0 | 1402 | 33 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 4 | none | none | 100 | 0 | 0 | 0 | 740 | 0 | - | 0 | 0 | 0 | 0.007 | 6 |
| random | 4 | overdraft | none | 100 | 31 | 31 | 31 | 691 | 0 | - | 0 | 0 | 0 | 0.007 | 4 |
| random | 4 | torn_transfer | none | 100 | 26 | 63 | 26 | 680 | 0 | - | 0 | 0 | 0 | 0.007 | 5 |

| case | last input | 1 fresh | 1 shared | 2 | 4 |
|---|---|---|---|---|---|
| 3a66fffcb7ad | `audit()` taken | 100/100 | 100/100 | 100/100 | 100/100 |
| 3d7a9302dffb | `deposit("A",1)` taken | 100/100 | 100/100 | 100/100 | 100/100 |
| 5692ef8c2d28 | `transfer("A","B",1)` taken | 100/100 | 54/100 | 66/100 | 92/100 |
| 6003b282d603 | `transfer("B","A",2)` refused | 100/100 | 42/100 | 32/100 | 5/100 |
| 7561ccb56ef4 | `transfer("A","A",1)` refused | 100/100 | 48/100 | 64/100 | 94/100 |
| d569ec77c43a | `transfer("A","B",1)` refused | 100/100 | 0/100 | 0/100 | 0/100 |
| fb8282bbdd51 | `deposit("A",2)` refused | 100/100 | 40/100 | 24/100 | 6/100 |
