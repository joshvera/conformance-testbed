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
| cases | 1 shared | none | ack_before_apply | 100 | 100 | 0 | 0 | 0 | 0 | 0 (0%) | 0 | 0 | 700 | 0.007 | 1 |
| cases | 1 shared | none | applier_waits | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | none | early_count | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | none | late_clock | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | none | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 1 shared | overdraft | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.007 | 1 |
| cases | 1 shared | torn_transfer | none | 100 | 0 | 0 | 0 | 0 | 0 | 384 (55%) | 316 | 0 | 0 | 0.006 | 1 |
| cases | 2 | lost_update | none | 100 | 97 | 97 | 97 | 256 | 0 | 11 (2%) | 104 | 0 | 585 | 0.006 | 2 |
| cases | 2 | none | ack_before_apply | 100 | 100 | 0 | 0 | 423 | 104 | 0 (0%) | 0 | 0 | 700 | 0.006 | 2 |
| cases | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 91 | 0 | 386 (55%) | 314 | 0 | 0 | 0.006 | 1 |
| cases | 2 | none | early_count | 100 | 1 | 0 | 0 | 270 | 1 | 382 (55%) | 313 | 0 | 5 | 0.006 | 1 |
| cases | 2 | none | late_clock | 100 | 8 | 0 | 0 | 267 | 8 | 356 (51%) | 306 | 0 | 38 | 0.006 | 1 |
| cases | 2 | none | none | 100 | 0 | 0 | 0 | 80 | 0 | 386 (55%) | 314 | 0 | 0 | 0.006 | 1 |
| cases | 2 | overdraft | none | 100 | 0 | 0 | 0 | 91 | 0 | 386 (55%) | 314 | 0 | 0 | 0.006 | 1 |
| cases | 2 | torn_transfer | none | 100 | 0 | 0 | 0 | 81 | 0 | 386 (55%) | 314 | 0 | 0 | 0.006 | 1 |
| cases | 4 | lost_update | none | 100 | 100 | 100 | 100 | 482 | 0 | 0 (0%) | 35 | 0 | 665 | 0.007 | 4 |
| cases | 4 | none | ack_before_apply | 100 | 100 | 0 | 0 | 782 | 160 | 0 (0%) | 0 | 0 | 700 | 0.006 | 6 |
| cases | 4 | none | applier_waits | 100 | 0 | 0 | 0 | 101 | 0 | 399 (57%) | 301 | 0 | 0 | 0.007 | 1 |
| cases | 4 | none | early_count | 100 | 7 | 0 | 0 | 512 | 7 | 370 (53%) | 296 | 0 | 34 | 0.006 | 1 |
| cases | 4 | none | late_clock | 100 | 9 | 0 | 0 | 507 | 9 | 363 (52%) | 292 | 0 | 45 | 0.006 | 1 |
| cases | 4 | none | none | 100 | 0 | 0 | 0 | 79 | 0 | 396 (57%) | 304 | 0 | 0 | 0.006 | 1 |
| cases | 4 | overdraft | none | 100 | 0 | 0 | 0 | 89 | 0 | 397 (57%) | 303 | 0 | 0 | 0.006 | 1 |
| cases | 4 | torn_transfer | none | 100 | 0 | 0 | 0 | 85 | 0 | 397 (57%) | 303 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | ack_before_apply | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | early_count | 100 | 0 | 0 | 0 | 100 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | late_clock | 100 | 100 | 0 | 0 | 100 | 100 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_apply | 2 | none | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_return | 2 | none | ack_before_apply | 100 | 100 | 0 | 0 | 100 | 100 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_return | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 2 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| held_return | 2 | none | early_count | 100 | 100 | 0 | 0 | 100 | 100 | - | 0 | 0 | 0 | 0.006 | 1 |
| held_return | 2 | none | late_clock | 100 | 4 | 0 | 0 | 100 | 4 | - | 0 | 0 | 0 | 0.007 | 1 |
| held_return | 2 | none | none | 100 | 0 | 0 | 0 | 49 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| random | 1 | lost_update | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | ack_before_apply | 100 | 69 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | applier_waits | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.007 | 1 |
| random | 1 | none | early_count | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | late_clock | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | none | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | overdraft | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 1 | torn_transfer | none | 100 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 2 | lost_update | none | 100 | 57 | 57 | 57 | 419 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | none | ack_before_apply | 100 | 64 | 0 | 0 | 337 | 105 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | none | applier_waits | 100 | 0 | 0 | 0 | 394 | 0 | - | 0 | 0 | 0 | 0.007 | 2 |
| random | 2 | none | early_count | 100 | 0 | 0 | 0 | 519 | 8 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 2 | none | late_clock | 100 | 15 | 0 | 0 | 541 | 23 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 2 | none | none | 100 | 0 | 0 | 0 | 435 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | overdraft | none | 100 | 11 | 11 | 11 | 416 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 2 | torn_transfer | none | 100 | 20 | 60 | 20 | 407 | 0 | - | 0 | 0 | 0 | 0.006 | 2 |
| random | 4 | lost_update | none | 100 | 72 | 72 | 72 | 771 | 0 | - | 0 | 0 | 0 | 0.006 | 6 |
| random | 4 | none | ack_before_apply | 100 | 75 | 0 | 0 | 655 | 150 | - | 0 | 0 | 0 | 0.006 | 4 |
| random | 4 | none | applier_waits | 100 | 0 | 0 | 0 | 637 | 0 | - | 0 | 0 | 0 | 0.007 | 6 |
| random | 4 | none | early_count | 100 | 27 | 0 | 0 | 1373 | 63 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 4 | none | late_clock | 100 | 11 | 0 | 0 | 1426 | 27 | - | 0 | 0 | 0 | 0.006 | 1 |
| random | 4 | none | none | 100 | 0 | 0 | 0 | 735 | 0 | - | 0 | 0 | 0 | 0.006 | 6 |
| random | 4 | overdraft | none | 100 | 25 | 25 | 25 | 685 | 0 | - | 0 | 0 | 0 | 0.006 | 7 |
| random | 4 | torn_transfer | none | 100 | 25 | 65 | 25 | 675 | 0 | - | 0 | 0 | 0 | 0.006 | 4 |

| case | last input | 1 fresh | 1 shared | 2 | 4 |
|---|---|---|---|---|---|
| 3a66fffcb7ad | `audit()` taken | 100/100 | 100/100 | 100/100 | 100/100 |
| 3d7a9302dffb | `deposit("A",1)` taken | 100/100 | 100/100 | 100/100 | 100/100 |
| 5692ef8c2d28 | `transfer("A","B",1)` taken | 100/100 | 54/100 | 65/100 | 93/100 |
| 6003b282d603 | `transfer("B","A",2)` refused | 100/100 | 42/100 | 31/100 | 2/100 |
| 7561ccb56ef4 | `transfer("A","A",1)` refused | 100/100 | 48/100 | 65/100 | 91/100 |
| d569ec77c43a | `transfer("A","B",1)` refused | 100/100 | 0/100 | 0/100 | 0/100 |
| fb8282bbdd51 | `deposit("A",2)` refused | 100/100 | 40/100 | 25/100 | 10/100 |
