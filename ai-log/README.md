# AI log

> Template. Put every raw export next to this file, unedited (remove only secrets and personal data).
> Any format works: chat exports, agent transcripts, JSONL, Markdown.

## Tools used

| Tool / model | What you used it for |
| --- | --- |
| Claude Code, Sonnet 5.5 | Implementation of the service, PKL, devenv, Docker and docs |
| Claude Opus (subagent) | Implementation plan and design (per my global rule: plan with Opus, implement with Sonnet) |

## Sessions

| File | Tool | Goal of the session | Outcome |
| --- | --- | --- | --- |
| `session-01-claude-code.md` | Claude Code | Running log of the whole build (the raw export is added next to it) | Service, PKL pipeline, devenv, stack and docs; checker passes with 3 replicas |

## Moments that mattered

1. **The plan was wrong about my environment.** The Opus plan assumed no nix/devenv/pkl and an old local Rust (1.81). I had said they were installed; they were just missing from the shell `PATH`. I corrected it, and I also required that everything but Docker/Nix/devenv comes from `devenv shell` (the first commit failed because the git hook used the host cargo 1.81, which proved why).
2. **The AI's own validation was hollow.** My first "constraint rejected" test used `pkl eval -x project`, which does not force other properties, and the `hidden _check` fields are lazy, so nothing was really validated. All "bad" configs were accepted. I fixed the schema with type constraints and forced a full render (`stack.json`); then all 8 bad configs were rejected.
3. **Test bug, not product bug.** The slow-consumer test failed twice: 25 MB fits in macOS loopback buffers, and the "fast" client was dropped when its task ended. I fixed the test (126 MB, keep the socket) rather than weakening the assertion.
4. **Cache trap in the Dockerfile.** The first image exited with code 0 and no logs: it was the dependency-cache stub `main`. `COPY` keeps old mtimes so cargo thought it was fresh. Fixed with `touch`.
5. **Port clash.** 8080 was taken by an unrelated local `kind` cluster; I did not stop it, I moved the public port in one place (PKL) and everything regenerated.

## How you would use AI differently next time

Make the AI prove each claim with a failing case first (negative tests), and have it check the real environment before planning instead of after.
