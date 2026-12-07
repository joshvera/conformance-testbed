# `ckpt` implementing agent

- Prompt: `prompt.txt`, verbatim. It is `specs/PROMPT.md` at ba0dac1 with the paths
  substituted, plus the working directory line; the agent read the spec and API from disk.
- Files on disk when the agent ran (no commit touched them in between): spec `specs/ckpt/ckpt.spock`
  blob 4885225df79b3120f19d93912c0022115807fd65, API `specs/ckpt/API.md` blob 5eb46b9baadddf5bc9282cda67254414c45c31c9, both at ba0dac1.
- Model: claude-opus-5-5 (inherited from this session; no model override); one general-purpose subagent, no repairs.
- Time: started after ba0dac1 (14:49:49 UTC), ended before 06f3410 (14:52:14 UTC); the agent ran 40 s.
- The agent's own report of what it did is summarized in `eval/targets/candidates.md`.
