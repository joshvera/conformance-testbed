"""Derive flat baselines in a disposable hosted checkout of the staged specs."""
from pathlib import Path
import sys

path = Path("target/history/raftrs.spock")
source = path.read_text()
if sys.argv[1] == "flat":
    source += """
model flat_final {
    ..hist_bounded;
    covers = [reads::Reads::stale_reuse_answered];
}
"""
else:
    # Check every answer immediately, including earlier answers in one batch.
    reads = path.with_name("reads.spock")
    journal = reads.read_text().replace("answer(self, ctx: Int, position: Int)",
                                        "answer(self, ctx: Int, position: Int, index: Int)")
    journal = journal.replace("    #floor: Int,", "    #floor: Int, #breach: Bool,")
    journal = journal.replace("#floor: -1 }", "#floor: -1, #breach: false }")
    journal = journal.replace("#floor: floor }", "#floor: floor, #breach: self.#breach || floor > index }")
    journal = journal.replace("    spec fn floor(&self) -> Int;", "    spec fn ok(&self) -> Bool;\n    spec fn floor(&self) -> Int;")
    journal = journal.replace("    spec fn floor(&self) -> Int { self.#floor }",
                              "    spec fn ok(&self) -> Bool { !self.#breach }\n    spec fn floor(&self) -> Int { self.#floor }")
    journal = journal.replace("    spec fn floor(&self) -> Int { -1 }",
                              "    spec fn ok(&self) -> Bool { true }\n    spec fn floor(&self) -> Int { -1 }")
    reads.write_text(journal)
    source = source.replace("reads[i].ctx, i);", "reads[i].ctx, i, self.node[n].reads[i].index);")
    source = source.replace("    action hand(self,", """    spec fn history_read_commit(&self) -> Bool {
        all n: Node { self.#reads[n].ok() }
    }
    action hand(self,""")
    source += """
model flat_invariant {
    ..hist_bounded;
    covers = [];
    invariants = [State::election_safety, State::committed_agree, State::commit_in_log, State::history_read_commit];
}
"""
path.write_text(source)
