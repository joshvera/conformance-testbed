#!/bin/sh
# Gate 3 on shipper small: 5 learner seeds and 5 random searches, then every arm on 4,000 walks.
# Usage: run_gate3.sh OUT_DIR CALIBRATION_BASE SEARCH_BASE MEASURE_BASE
#   recorded run (rev 6 fit, spock 19890ce + PR 89): out 20000 38000 30000
#   pre-registered rerun (box fit, batch walks):     out2 100000 120000 140000
# SPOCK_BIN needs `check --walk-plans` and `--walk-brief` (spock test-generation 9f6384c or later).
set -e
D=eval/targets/learned/$1; S=specs/shipper/shipper.spock; L=eval/targets/learned/lw.py
mkdir -p $D
for k in 0 1 2 3 4; do
  [ -f $D/learn$k.json ] || python3 -I $L learn $S small $D/learn$k.json --k $k --seed-base $2
  [ -f $D/search$k.json ] || python3 -I $L search $S small $D/search$k.json --k $k --seed-base $3
done
A="d60,d300,s60,inverse,iterated"
A="$A,fixed:State::append=16;State::seal=16@60,fixed:State::append=16;State::seal=16@300"
A="$A,fixed:State::append=12;State::seal=12@300"
A="$A,fixed:State::append=16;State::seal=16;State::ack=4@60,fixed:State::append=16;State::seal=16;State::ack=4@300"
for k in 0 1 2 3 4; do A="$A,learned:$D/learn$k.json@60,learned:$D/learn$k.json@300,learned:$D/search$k.json@60"; done
python3 -I $L arms $S small $D/small.json --target shipper --seed0 $4 --arms "$A"
