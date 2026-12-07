#!/bin/sh
# Gate 3 on shipper small: 5 learner seeds and 5 random searches, then every arm on 4,000 walks
# (seeds 30000-33999). SPOCK_BIN needs `check --walk-seed` (spock PR 77) and `offered` in walk
# JSON (spock PR 89); the recorded run used PR 77 head 19890ce plus the PR 89 change.
set -e
D=eval/targets/learned/out; S=specs/shipper/shipper.spock; L=eval/targets/learned/lw.py
for k in 0 1 2 3 4; do
  [ -f $D/learn$k.json ] || python3 -I $L learn $S small $D/learn$k.json --k $k
  [ -f $D/search$k.json ] || python3 -I $L search $S small $D/search$k.json --k $k
done
A="inverse,iterated"
A="$A,fixed:State::append=16;State::seal=16@60,fixed:State::append=16;State::seal=16@300"
A="$A,fixed:State::append=12;State::seal=12@300"
A="$A,fixed:State::append=16;State::seal=16;State::ack=4@60,fixed:State::append=16;State::seal=16;State::ack=4@300"
for k in 0 1 2 3 4; do A="$A,learned:$D/learn$k.json@60,learned:$D/learn$k.json@300,learned:$D/search$k.json@60"; done
python3 -I $L arms $S small $D/small.json --target shipper --arms "$A"
