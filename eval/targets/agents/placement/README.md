# `placement` implementing agent

- Prompt: `prompt.txt`, verbatim. It is `specs/PROMPT.md` at ba0dac1 with the paths
  substituted, plus the working directory line; the agent read the spec and API from disk.
- Files on disk when the agent ran (no commit touched them in between): spec `specs/placement/placement.spock`
  blob e3e64d144ff65aae7e696dfcac9f6d7ba6e59ecf, API `specs/placement/API.md` blob 834800ff70046f10aeb05197b4dc7eaf350b442a, both at 9fe4b7b.
- Model: claude-opus-5-5 (requested explicitly); one general-purpose subagent, no repairs.
- Time: started after 9fe4b7b (15:11:05 UTC), ended before 15:12:09 UTC; the agent ran 52 s.
- The agent's own report of what it did is summarized in `eval/targets/candidates.md`.
