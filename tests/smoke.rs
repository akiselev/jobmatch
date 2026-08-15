use jobmatch::{
    model::{CandidateFactInput, FactKind, JobRecord, RankingPolicy},
    scoring::score_job,
    store::Store,
    text::{fts_or_query, weighted_profile_terms},
};

#[test]
fn sync_retrieve_and_score_without_ml() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut store = Store::open(&tmp.path().join("jobmatch.sqlite"))?;
    store.create_profile("default")?;
    store.add_fact("default", CandidateFactInput {
        id: None,
        kind: FactKind::TargetRole,
        text: "Senior frontend engineer".into(),
        weight: None,
        confidence: Some(1.0),
        source: Some("test".into()),
        tags: vec![],
    })?;
    store.add_fact("default", CandidateFactInput {
        id: None,
        kind: FactKind::Skill,
        text: "TypeScript React".into(),
        weight: None,
        confidence: Some(1.0),
        source: Some("test".into()),
        tags: vec![],
    })?;
    store.add_fact("default", CandidateFactInput {
        id: None,
        kind: FactKind::Experience,
        text: "Led production TypeScript and React frontend architecture work.".into(),
        weight: None,
        confidence: Some(1.0),
        source: Some("test".into()),
        tags: vec![],
    })?;

    let job = JobRecord {
        id: "job_test".into(),
        tenant_id: "tenant_test".into(),
        ats: serde_json::json!("greenhouse"),
        tenant_key: "example".into(),
        external_id: "1".into(),
        canonical_url: "https://example.com/jobs/1".into(),
        apply_url: "https://example.com/jobs/1/apply".into(),
        company: "Example".into(),
        title: "Senior Frontend Engineer".into(),
        description: "Requirements\n- Strong TypeScript and React experience\n- Experience designing frontend architecture".into(),
        location: Some("Remote".into()),
        remote: Some(true),
        department: Some("Engineering".into()),
        employment_type: Some("full_time".into()),
        compensation: None,
        published_at: None,
        active: true,
        status: serde_json::json!("new"),
        tags: vec![],
        notes: None,
        raw: serde_json::Value::Null,
        content_hash: "hash-v1".into(),
    };
    store.sync_jobs(vec![Ok(job.clone())], false)?;

    let facts = store.list_facts("default", None)?;
    let terms = weighted_profile_terms(&facts, 32);
    let hits = store.lexical_candidates(&fts_or_query(&terms), 10, false, Some("new"))?;
    assert_eq!(hits.first().map(|x| x.0.as_str()), Some("job_test"));

    let scored = score_job(&job, &facts, 1.0, 0.0, 0.5, &RankingPolicy::default());
    assert!(scored.rank_score > 0.25);
    assert!(!scored.evidence.is_empty());
    Ok(())
}
