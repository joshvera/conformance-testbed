#!/usr/bin/env python3
"""Writes cases.json: the aimed walks, one or more per clean survivor (README.md)."""
import json
from pathlib import Path


def act(a, *args):
    return {"action": a, "args": list(args)}


def dl(kind, frm, to, **more):
    return {"deliver": {"kind": kind, "from": frm, "to": to, **more}}


def dr(kind, frm, to, **more):
    return {"drop": {"kind": kind, "from": frm, "to": to, **more}}


def elect(n, via, others, pre=True):
    """n campaigns and wins with via's vote; the requests to the third node are dropped."""
    s = [act("campaign", n)]
    if pre:
        s += [dl("MsgRequestPreVote", n, via), dl("MsgRequestPreVoteResponse", via, n),
              dr("MsgRequestPreVote", n, others)]
    s += [dl("MsgRequestVote", n, via), dl("MsgRequestVoteResponse", via, n),
          dr("MsgRequestVote", n, others)]
    return s


def commit_empty(n, via):
    """The new leader's empty entry reaches via and is committed."""
    return [dl("MsgAppend", n, via), dl("MsgAppendResponse", via, n)]


CASES = []


def case(name, model, targets, steps):
    CASES.append({"name": name, "model": model, "targets": targets, "steps": steps})


# 364: a local read on a leader that has not committed in its term is kept, not dropped.
case("364-early-read", "wide_restart", ["raftrs-364"],
     elect("n1", "n2", "n3") + [act("read", "n1", 1)] + commit_empty("n1", "n2"))

# 378: a leader that rejects a vote request carrying a higher commit index takes that commit.
# n3 knows commit 1 at term 1; n2 leads term 2 without knowing it; n3's pre-vote (term 2)
# reaches n2.
case("378-leader-commit-by-vote", "wide_restart", ["raftrs-378"],
     elect("n1", "n2", "n3")
     + [dl("MsgAppend", "n1", "n3"), dl("MsgAppendResponse", "n3", "n1"),
        dl("MsgAppend", "n1", "n3", commit=1),
        dl("MsgAppend", "n1", "n2"), dr("MsgAppendResponse", "n2", "n1"),
        act("restart", "n1")]
     + elect("n2", "n1", "n3")
     + [act("campaign", "n3"), dl("MsgRequestPreVote", "n3", "n2")])

# 384: a pre-candidate that commits a conf change by a vote response keeps campaigning
# instead of stepping down. n3 holds an unapplied conf change at index 2 and knows commit 1;
# n2 knows commit 2 and, restarted, has no leader, so it answers n3's pre-vote (rejecting it
# on priority) with commit 2.
case("384-precandidate-cc-by-vote", "wide_conf", ["raftrs-384"],
     elect("n1", "n2", "n3") + commit_empty("n1", "n2")
     + [dl("MsgAppend", "n1", "n3", index=0), dl("MsgAppendResponse", "n3", "n1"),
        act("propose_cc", "n1", {"Simple": {"AddVoter": "n3"}}),
        dl("MsgAppend", "n1", "n2", index=1, commit=1, entries=[{"term": 1, "data": {"Conf": {"Simple": {"AddVoter": "n3"}}}}]),
        dl("MsgAppendResponse", "n2", "n1", index=2),
        dl("MsgAppend", "n1", "n3", index=1, entries=[{"term": 1, "data": {"Conf": {"Simple": {"AddVoter": "n3"}}}}]),
        dl("MsgAppend", "n1", "n2", commit=2),
        act("restart", "n2"),
        act("campaign", "n3"), dl("MsgRequestPreVote", "n3", "n2"),
        dl("MsgRequestPreVoteResponse", "n2", "n3")])

# 257: the lease check counts election_elapsed == election_timeout as inside the lease. Only
# a node that never campaigns (here n3, demoted to learner) lets its elapsed reach the
# timeout while it knows a leader; n2, which has not applied the demotion, asks it to vote.
LEARNER_N3 = {"Simple": {"AddLearner": "n3"}}
CC_ENT = [{"term": 1, "data": {"Conf": LEARNER_N3}}]
case("257-learner-lease-edge", "wide_conf", ["raftrs-257"],
     elect("n1", "n2", "n3") + commit_empty("n1", "n2")
     + [dl("MsgAppend", "n1", "n3", index=0), dl("MsgAppendResponse", "n3", "n1"),
        act("propose_cc", "n1", LEARNER_N3),
        dl("MsgAppend", "n1", "n3", index=1, entries=CC_ENT), dl("MsgAppendResponse", "n3", "n1", index=2),
        dl("MsgAppend", "n1", "n3", commit=2),
        dl("MsgAppend", "n1", "n2", index=1, commit=1, entries=CC_ENT),
        act("tick", "n3"), act("tick", "n3"), act("tick", "n3"),
        act("campaign", "n2"), dl("MsgRequestPreVote", "n2", "n3")])

# 442: restore refuses a snapshot whose configuration is the receiver alone. n1 removes n3,
# then itself (it stays leader, a raft-rs finding), so its storage's configuration is {n2};
# it compacts, and n2 asks for a snapshot.
def ent(cc):
    return [{"term": 1, "data": {"Conf": cc}}]


RM3, RM1 = {"Simple": {"Remove": "n3"}}, {"Simple": {"Remove": "n1"}}
case("442-snapshot-conf-is-receiver", "wide_snap", ["raftrs-442"],
     elect("n1", "n2", "n3") + commit_empty("n1", "n2")
     + [act("propose_cc", "n1", RM3),
        dl("MsgAppend", "n1", "n2", entries=ent(RM3)), dl("MsgAppendResponse", "n2", "n1", index=2),
        act("propose_cc", "n1", RM1),
        dl("MsgAppend", "n1", "n2", entries=ent(RM1)), dl("MsgAppendResponse", "n2", "n1", index=3),
        dl("MsgAppend", "n1", "n2", commit=3),
        act("compact", "n1"),
        act("request_snapshot", "n2"),
        dl("MsgAppendResponse", "n2", "n1", request_snapshot=3),
        dl("MsgSnapshot", "n1", "n2")])

if __name__ == "__main__":
    out = Path(__file__).with_name("cases.json")
    out.write_text(json.dumps(CASES, indent=1) + "\n")
    print(f"{len(CASES)} cases -> {out}")
