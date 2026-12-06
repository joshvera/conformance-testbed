#!/usr/bin/env python3
"""Where replayed guard cases went: for each run `cargo xtask runs` kept, asks
`spock trace --cover guards --json` which guard goals held, and whether a guard case's run held
its own goal, with its probe's arguments, after its last line.

    SPOCK_BIN=... scripts/hit_rate.py SPEC MODEL FORM DIR...

FORM is the goals' form as `spock check --cover guards` reports it (unique_cause or
short_circuit). Each DIR holds a replay tier's runs (`index.jsonl` and the runs).
Per case, the target is:
  reached    held after the last line, in every state the run could be in
  possibly   held there in some of them
  elsewhere  held with those arguments, but at another line
  other      held only with other arguments
  never      not held in this run
"""
import json, os, re, subprocess, sys
from collections import Counter

S = os.environ.get('SPOCK_BIN', 'spock')
spec, model, form, *dirs = sys.argv[1:]
PIN = re.compile(r'(.+)#(\d+)(?:\.(\d+))?$')


def goals_of(run):
    p = subprocess.run([S, 'trace', '--cover', 'guards', '--guard-form', form, '--json',
                        '--model', model, spec, run], capture_output=True, text=True)
    out = json.loads(p.stdout)
    return out['outcome']['kind'], out.get('guards')


def target(entry, guards):
    m = PIN.match(entry['witness'])
    if not m or not guards:
        return None
    key = (m.group(1), int(m.group(2)), int(m.group(3)) if m.group(3) else None)
    goal = next(g for g in guards['goals'] if (g['action'], g['require'], g['part']) == key)
    args = entry['probe']['args'] if entry['probe'] else None
    end = [h for h in goal['hits'] if h['after'] == entry['observed'] and h['args'] == args]
    if end:
        return 'reached' if end[0]['states'] == end[0]['of'] else 'possibly'
    if any(h['args'] == args for h in goal['hits']):
        return 'elsewhere'
    return 'other' if goal['hits'] else 'never'


print('| runs | verdicts | cases reached / total | not reached | goals held (union) |')
print('|---|---|---|---|---|')
for d in dirs:
    entries = [json.loads(l) for l in open(os.path.join(d, 'index.jsonl'))]
    held, total, outcomes, missed, verdicts = set(), 0, Counter(), [], Counter()
    for e in entries:
        kind, guards = goals_of(os.path.join(d, e['run']))
        verdicts['pass' if e['verdict'] == 'pass' else 'fail'] += 1
        if guards:
            total = guards['total']
            held |= {(g['action'], g['require'], g['part'])
                     for g in guards['goals'] if g['status'] == 'held'}
        t = target(e, guards)
        if t:
            outcomes[t] += 1
            if t != 'reached':
                missed.append(f"{e['witness'].split('::')[-1]} ({t}, {e['verdict'][:4]})")
    cases = sum(outcomes.values())
    print(f"| {os.path.basename(d.rstrip('/'))} | {verdicts['pass']} pass, {verdicts['fail']} fail "
          f"| {outcomes['reached']} / {cases} | {', '.join(missed) or '-'} | {len(held)} of {total} |")
