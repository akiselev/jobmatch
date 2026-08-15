# Candidate profile schema

## Principle

The candidate profile should contain more information than a resume, but less speculation than an unconstrained agent memory.

A profile import document has this shape:

```json
{
  "name": "default",
  "metadata": {},
  "facts": [
    {
      "kind": "skill",
      "text": "Rust",
      "weight": 1.25,
      "confidence": 1.0,
      "source": "candidate",
      "tags": ["systems"]
    }
  ]
}
```

`id` is optional. jobmatch generates a stable local fact ID when it is absent.

## Weight vs confidence

`weight` answers: how important should this evidence be in matching?

`confidence` answers: how sure are we that this fact accurately describes the candidate?

Examples:

- confirmed core skill: weight 1.3, confidence 1.0
- old but real experience: weight 0.8, confidence 1.0
- plausible inference from source code: weight 0.8, confidence 0.5
- explicit target role: weight 1.5, confidence 1.0

## Source naming

Use useful provenance strings, for example:

```text
candidate
resume:2026-08
employment:metabase
employment:fitplan
github:akiselev/project-name
conversation:verified
agent-inference:repo-analysis
```

The source field is not interpreted by the scorer yet, but it is important for later verification and model training.

## Fact granularity

Prefer:

```text
Implemented and maintained Rust CLIs that use SQLite and JSON machine interfaces for agent workflows.
```

rather than:

```text
Rust SQLite JSON CLI agents Linux GitHub APIs databases systems programming architecture frontend TypeScript ...
```

The second example is keyword stuffing and weakens evidence attribution.

## Skills

A skill fact should normally be a canonical technology/capability name or concise phrase:

```text
Rust
TypeScript
React
SQLite
browser automation with Playwright
property-based testing
```

Aliases/skill ontologies are a planned subsystem. Until then, agents may add a small number of genuine aliases where needed, but should not explode each skill into dozens of synonyms.

## Constraints

Constraint facts preserve durable information, but v0.1 does not automatically interpret arbitrary natural-language constraints as hard filters. Use rank flags for implemented hard constraints, for example:

```bash
jobmatch rank --remote-only
```

A future policy engine can turn structured constraint facts into deterministic eligibility filters.
