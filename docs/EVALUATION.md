# Evaluation and personalization

The purpose of evaluation is to answer two questions separately:

1. Does the cascade keep the good jobs alive?
2. Does the final rank put the best jobs near the top?

## Build a labeled set

Sample jobs across the score distribution, not only the top results. Label at least:

```text
great
reasonable
bad
```

Prefer richer reason codes:

```text
wrong role family
seniority too high
seniority too low
location impossible
strong skill match
interesting domain
poor compensation
management-heavy
contract-only
```

Keep labels chronological.

## Retrieval metrics

For jobs labeled `great`, measure:

- Recall@lexical_k
- Recall@dense_k
- Recall@fused_score_k
- Recall@rerank_k

The most important early-stage failure is a great job disappearing before expensive reasoning can see it.

## Ranking metrics

Measure:

- nDCG@25 / @50 / @100
- MAP
- MRR when appropriate
- Precision@25 / @50

Human review time can also be treated as a utility metric: how many genuinely interesting jobs are found per 25 reviewed?

## Ablations

Compare:

```text
FTS only
Dense only
FTS + dense RRF
+ title-role feature
+ skill feature
+ requirement evidence
+ reranker
+ personalized policy
```

Then compare embedding models under otherwise identical settings.

## Learning-to-rank path

Once enough feedback exists, add a small ranker over the existing components rather than replacing the pipeline.

Candidate features include:

- all current component scores
- title family
- company/domain features
- job age
- compensation availability/range
- application complexity
- source/ATS
- requirement coverage distribution
- number and quality of evidence facts

A tree ranker such as LambdaMART is a sensible early personalized model because it works well on heterogeneous structured features and remains inspectable.

Only after the personalized dataset is large enough should the project fine-tune a candidate/job bi-encoder or distill an LLM/cross-encoder.

## Outcome leakage

When evaluating a historical model, do not use facts or outcomes that were only observed after the ranking date. Personalized job search is highly susceptible to temporal leakage because the profile and outcome set grow continuously.
