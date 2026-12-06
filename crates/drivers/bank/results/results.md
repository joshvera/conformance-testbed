| workload | k | store bug | driver bug | runs | failed | bug showed | caught when shown | edges | wrong edges | as_expected | missed | inconclusive | unjudged | mean s | most |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| cases | 1 fresh | lost_update | none | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | none | ack_before_apply | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | none | applier_waits | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | none | early_count | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | none | late_clock | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | none | none | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | overdraft | none | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 fresh | torn_transfer | none | 700 | 0 | 0 | 0 | 0 | 0 | 700 (100%) | 0 | 0 | 0 | 0.006 | 1 |
| cases | 1 replay | lost_update | none | 700 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.000 | 0 |
| cases | 1 replay | none | ack_before_apply | 700 | 500 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.000 | 0 |
| cases | 1 replay | none | applier_waits | 700 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.000 | 0 |
| cases | 1 replay | none | early_count | 700 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.000 | 0 |
| cases | 1 replay | none | late_clock | 700 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.000 | 0 |
| cases | 1 replay | none | none | 700 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.000 | 0 |
| cases | 1 replay | overdraft | none | 700 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.000 | 0 |
| cases | 1 replay | torn_transfer | none | 700 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.000 | 0 |
| cases | 1 shared | lost_update | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | none | ack_before_apply | 100 | 100 | 0 | 0 | 0 | 0 | 0 (0%) | 0 | 0 | 700 | 0.006 | 1 |
| cases | 1 shared | none | applier_waits | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | none | early_count | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | none | late_clock | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | none | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.007 | 1 |
| cases | 1 shared | overdraft | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | torn_transfer | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 2 | lost_update | none | 100 | 97 | 97 | 97 | 261 | 0 | 11 (2%) | 102 | 0 | 587 | 0.006 | 2 |
| cases | 2 | none | ack_before_apply | 100 | 100 | 0 | 0 | 414 | 103 | 0 (0%) | 0 | 0 | 700 | 0.006 | 2 |
| cases | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 92 | 0 | 386 (55%) | 314 | 0 | 0 | 0.006 | 1 |
| cases | 2 | none | early_count | 100 | 4 | 0 | 0 | 268 | 4 | 371 (53%) | 310 | 0 | 19 | 0.006 | 1 |
| cases | 2 | none | late_clock | 100 | 3 | 0 | 0 | 268 | 3 | 375 (54%) | 311 | 0 | 14 | 0.006 | 1 |
| cases | 2 | none | none | 100 | 0 | 0 | 0 | 84 | 0 | 386 (55%) | 314 | 0 | 0 | 0.006 | 1 |
| cases | 2 | overdraft | none | 100 | 0 | 0 | 0 | 88 | 0 | 386 (55%) | 314 | 0 | 0 | 0.006 | 2 |
| cases | 2 | torn_transfer | none | 100 | 0 | 0 | 0 | 87 | 0 | 386 (55%) | 314 | 0 | 0 | 0.006 | 1 |
| cases | 4 | lost_update | none | 100 | 100 | 100 | 100 | 489 | 0 | 0 (0%) | 32 | 0 | 668 | 0.006 | 4 |
| cases | 4 | none | ack_before_apply | 100 | 100 | 0 | 0 | 803 | 155 | 0 (0%) | 0 | 0 | 700 | 0.006 | 4 |
| cases | 4 | none | applier_waits | 100 | 0 | 0 | 0 | 97 | 0 | 399 (57%) | 301 | 0 | 0 | 0.006 | 1 |
| cases | 4 | none | early_count | 100 | 8 | 0 | 0 | 509 | 8 | 366 (52%) | 295 | 0 | 39 | 0.006 | 1 |
| cases | 4 | none | late_clock | 100 | 10 | 0 | 0 | 508 | 10 | 357 (51%) | 293 | 0 | 50 | 0.006 | 1 |
| cases | 4 | none | none | 100 | 0 | 0 | 0 | 85 | 0 | 394 (56%) | 306 | 0 | 0 | 0.006 | 1 |
| cases | 4 | overdraft | none | 100 | 0 | 0 | 0 | 86 | 0 | 398 (57%) | 302 | 0 | 0 | 0.006 | 1 |
| cases | 4 | torn_transfer | none | 100 | 0 | 0 | 0 | 83 | 0 | 397 (57%) | 303 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | ack_before_apply | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | early_count | 100 | 0 | 0 | 0 | 100 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | late_clock | 100 | 100 | 0 | 0 | 100 | 100 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_return | 2 | none | ack_before_apply | 100 | 100 | 0 | 0 | 100 | 100 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_return | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 5 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| held_return | 2 | none | early_count | 100 | 100 | 0 | 0 | 100 | 100 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_return | 2 | none | late_clock | 100 | 3 | 0 | 0 | 100 | 3 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_return | 2 | none | none | 100 | 0 | 0 | 0 | 65 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 1 | lost_update | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | ack_before_apply | 100 | 69 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | applier_waits | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | early_count | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | late_clock | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | overdraft | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | torn_transfer | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 2 | lost_update | none | 100 | 57 | 57 | 57 | 421 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | none | ack_before_apply | 100 | 63 | 0 | 0 | 331 | 98 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 388 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | none | early_count | 100 | 0 | 0 | 0 | 526 | 6 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 2 | none | late_clock | 100 | 12 | 0 | 0 | 542 | 17 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 2 | none | none | 100 | 0 | 0 | 0 | 434 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | overdraft | none | 100 | 10 | 10 | 10 | 412 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | torn_transfer | none | 100 | 21 | 62 | 21 | 405 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 4 | lost_update | none | 100 | 68 | 68 | 68 | 758 | 0 | - | 0 | 0 | 0 | 0.006 | 6 |
| random | 4 | none | ack_before_apply | 100 | 74 | 0 | 0 | 661 | 159 | - | 0 | 0 | 0 | 0.006 | 3 |
| random | 4 | none | applier_waits | 100 | 0 | 0 | 0 | 643 | 0 | - | 0 | 0 | 0 | 0.006 | 6 |
| random | 4 | none | early_count | 100 | 25 | 0 | 0 | 1383 | 64 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 4 | none | late_clock | 100 | 12 | 0 | 0 | 1402 | 29 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 4 | none | none | 100 | 0 | 0 | 0 | 738 | 0 | - | 0 | 0 | 0 | 0.006 | 4 |
| random | 4 | overdraft | none | 100 | 30 | 30 | 30 | 702 | 0 | - | 0 | 0 | 0 | 0.006 | 4 |
| random | 4 | torn_transfer | none | 100 | 29 | 70 | 29 | 685 | 0 | - | 0 | 0 | 0 | 0.006 | 4 |

| case | last input | 1 fresh | 1 shared | 2 | 4 |
|---|---|---|---|---|---|
| 3a66fffcb7ad | `audit()` taken | 100/100 | 100/100 | 100/100 | 100/100 |
| 3d7a9302dffb | `deposit("A",1)` taken | 100/100 | 100/100 | 100/100 | 100/100 |
| 5692ef8c2d28 | `transfer("A","B",1)` taken | 100/100 | 54/100 | 67/100 | 92/100 |
| 6003b282d603 | `transfer("B","A",2)` refused | 100/100 | 42/100 | 31/100 | 4/100 |
| 7561ccb56ef4 | `transfer("A","A",1)` refused | 100/100 | 48/100 | 66/100 | 93/100 |
| d569ec77c43a | `transfer("A","B",1)` refused | 100/100 | 0/100 | 0/100 | 0/100 |
| fb8282bbdd51 | `deposit("A",2)` refused | 100/100 | 40/100 | 22/100 | 5/100 |
