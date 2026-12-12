| run | kills | flips | acked | lost acked | diverged at end | monitor first (s, kind) | monitor violations (hole/loss) | healthz late | log signals |
|---|---|---|---|---|---|---|---|---|---|
| A-v2.12.1-0 | 26 | 26 | 196586 | 1 | True | 12.189 loss | 0/1397 | 7 | 0 |
| A-v2.12.1-1 | 26 | 26 | 197642 | 0 | True | 9.237 loss | 0/1362 | 3 | 0 |
| A-v2.12.1-2 | 22 | 22 | 193818 | 0 | False | 12.597 loss | 0/1334 | 1 | 0 |
| A-v2.12.1-3 | 27 | 27 | 199687 | 0 | True | 9.709 loss | 0/1364 | 0 | 2 |
| A-v2.12.1-4 | 28 | 28 | 169528 | 0 | True | 9.76 loss | 0/1524 | 0 | 0 |
| A-v2.12.1-5 | 23 | 23 | 164228 | 0 | False | 11.391 loss | 0/1604 | 24 | 1 |
| A-v2.12.1-6 | 25 | 25 | 151353 | 0 | False | 11.893 loss | 0/1167 | 0 | 0 |
| A-v2.12.1-7 | 23 | 23 | 227168 | 0 | True | 10.106 loss | 0/1308 | 1 | 0 |
| A-v2.12.1-8 | 26 | 26 | 135842 | 99177 | True | 9.547 loss | 0/1947 | 0 | 0 |
| A-v2.12.1-9 | 21 | 21 | 138730 | 0 | False | 10.633 loss | 0/1056 | 0 | 1 |
| B-v2.12.1-0 | 23 | 0 | 188740 | 0 | False | None  | 0/0 | 0 | 0 |
| B-v2.12.1-1 | 26 | 0 | 214325 | 0 | False | None  | 0/0 | 0 | 1 |
| B-v2.12.1-2 | 26 | 0 | 218043 | 0 | False | None  | 0/0 | 0 | 0 |
| B-v2.12.1-3 | 25 | 0 | 170274 | 0 | False | None  | 0/0 | 0 | 0 |
| B-v2.12.1-4 | 30 | 0 | 264159 | 0 | False | None  | 0/0 | 0 | 2 |
| C-v2.12.9-0 | 25 | 25 | 178366 | 0 | True | 12.042 loss | 0/1274 | 0 | 1 |
| C-v2.12.9-1 | 23 | 23 | 234682 | 0 | True | 9.201 loss | 214/1176 | 1 | 2 |
| C-v2.12.9-2 | 23 | 23 | 199368 | 0 | False | 12.528 loss | 0/1204 | 3 | 0 |
| C-v2.12.9-3 | 27 | 27 | 176998 | 0 | True | 9.587 loss | 0/1425 | 0 | 0 |
| C-v2.12.9-4 | 28 | 28 | 176718 | 0 | False | 9.933 loss | 0/1577 | 12 | 1 |
| C-v2.12.9-5 | 23 | 23 | 167340 | 0 | False | 11.188 loss | 0/1589 | 28 | 0 |
| C-v2.12.9-6 | 24 | 24 | 148381 | 0 | True | 11.969 loss | 0/1425 | 0 | 1 |
| C-v2.12.9-7 | 26 | 26 | 166946 | 0 | False | 9.963 loss | 0/1005 | 0 | 1 |
| C-v2.12.9-8 | 26 | 26 | 149881 | 113195 | True | 9.546 loss | 0/2065 | 0 | 0 |
| C-v2.12.9-9 | 21 | 21 | 162024 | 0 | False | 10.608 loss | 0/1132 | 0 | 1 |

A: 10 runs; monitor fired 10; gold loss 2; diverged 6; healthz late 5; log signals 3

B: 5 runs; monitor fired 0; gold loss 0; diverged 0; healthz late 0; log signals 2

C: 10 runs; monitor fired 10; gold loss 1; diverged 5; healthz late 4; log signals 6
