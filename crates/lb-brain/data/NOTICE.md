# Free provider catalogue — third-party data

`free_providers.json` is a curated subset of the machine-readable catalogue
published by **Free-LLM** — https://github.com/nejib1/Free-LLM
(snapshot commit `277177b`, catalogue date 2026-11-26).

- Upstream licence: **MIT** (see the upstream `LICENSE`).
- What was taken: provider slug, display name, OpenAI-compatible base URL,
  one or more chat model ids, the upstream rate-limit sentence, and the link to
  the provider's key page.
- What was added: the environment variable name this deployment reads the key
  from (upstream does not prescribe one), and the ordering used as the free
  ladder.
- This project is not affiliated with Free-LLM. Model names in a snapshot go
  stale: `LB_FREE_MODEL`/`LB_FREE_<SLUG>_MODEL` override them without editing
  this file.

The upstream catalogue is MIT-licensed and regenerated nightly; refresh this
file from a newer snapshot rather than editing entries by hand.
