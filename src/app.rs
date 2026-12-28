use crate::{
    cli::{Cli, Command, FactCommand, FeedbackCommand, ModelCommand, PolicyCommand, ProfileCommand, RankArgs, ScoreArgs, SyncCommand},
    degree::DegreeStatus,
    jobdisco,
    ml::{self, EmbeddingEngine, RerankEngine},
    model::{CandidateFactInput, Feedback, ProfileImport, RankedJob, RankingPolicy},
    scoring::{cosine, cosine_to_unit, normalize_rrf_score, rescore_with_reranker, rrf, score_job, sigmoid},
    store::{AppPaths, Store},
    text::{fts_or_query, profile_query_text, token_set, weighted_profile_terms, weighted_containment},
};
use anyhow::{Context, Result};
use chrono::Utc;
use std::{collections::HashMap, fs::File, io::{BufRead, BufReader, Write}, path::Path};

pub fn run(cli: Cli) -> Result<()> {
    // Config-only CLI can run even on an uninitialized or read-only data home.
    if let Command::EvaluationConfig { command } = &cli.command {
        use crate::{cli::EvaluationConfigCommand, evaluation_config::EvaluationConfig};
        return match command {
            EvaluationConfigCommand::Default => print_value(&EvaluationConfig::default()),
            EvaluationConfigCommand::Validate { file } => {
                let config=EvaluationConfig::load(file)?;
                print_value(&serde_json::json!({"valid":true,"digest":config.digest(),"config":config}))
            }
        };
    }
    let paths = AppPaths::discover(cli.home.as_deref())?;
    let mut store = Store::open(&paths.db_path)?;

    match cli.command {
        Command::Init => {
            let profile = store.create_profile("default")?;
            print_json_or(&profile, cli.json, || format!("initialized {} with profile '{}'", paths.db_path.display(), profile.name))
        }
        Command::Paths => print_value(&serde_json::json!({
            "data_dir": paths.data_dir,
            "cache_dir": paths.cache_dir,
            "db": paths.db_path,
            "model_cache": paths.model_cache_dir,
        })),
        Command::Stats => print_value(&store.stats()?),
        Command::Profile { command } => run_profile(&mut store, command, cli.json),
        Command::Fact { command } => run_fact(&store, command, cli.json),
        Command::Sync { command } => run_sync(&mut store, command, cli.json),
        Command::Index(args) => run_index(&store, &paths, args, cli.json),
        Command::Rank(args) => run_rank(&mut store, &paths, args, cli.json),
        Command::RankV2(args) => crate::v2::run(&mut store, args, cli.json),
        Command::EvaluationConfig { .. } => unreachable!("config command handled without store"),
        Command::Score(args) => run_score(&store, &paths, args, cli.json, false),
        Command::Explain(args) => run_score(&store, &paths, args, cli.json, true),
        Command::Feedback { command } => run_feedback(&store, command, cli.json),
        Command::Model { command } => run_model(&paths, command, cli.json),
        Command::Policy { command } => run_policy(&store, command, cli.json),
    }
}

fn run_profile(store: &mut Store, command: ProfileCommand, json: bool) -> Result<()> {
    match command {
        ProfileCommand::Create { name } => {
            let p = store.create_profile(&name)?;
            print_json_or(&p, json, || format!("created profile {}", p.name))
        }
        ProfileCommand::List => {
            let rows = store.list_profiles()?;
            if json { print_value(&rows) } else {
                for p in rows { println!("{}", p.name); }
                Ok(())
            }
        }
        ProfileCommand::Show { name } => {
            let profile = store.get_profile(&name)?.with_context(|| format!("profile '{name}' not found"))?;
            let facts = store.list_facts(&name, None)?;
            print_value(&serde_json::json!({"profile":profile,"facts":facts}))
        }
        ProfileCommand::Import { name, file, replace } => {
            let import = jobdisco::read_profile_import(&file)?;
            let p = store.import_profile(&name, import, replace)?;
            print_json_or(&p, json, || format!("imported profile {}", p.name))
        }
        ProfileCommand::Export { name, out } => {
            let profile = store.get_profile(&name)?.with_context(|| format!("profile '{name}' not found"))?;
            let facts = store.list_facts(&name, None)?;
            let export = serde_json::json!({
                "name": profile.name,
                "metadata": profile.metadata,
                "facts": facts.into_iter().map(|f| serde_json::json!({
                    "id":f.id,"kind":f.kind,"text":f.text,"weight":f.weight,"confidence":f.confidence,"source":f.source,"tags":f.tags
                })).collect::<Vec<_>>()
            });
            if let Some(path) = out {
                std::fs::write(&path, serde_json::to_vec_pretty(&export)?).with_context(|| format!("write {}", path.display()))?;
                if json { print_value(&serde_json::json!({"written":path})) } else { println!("{}", path.display()); Ok(()) }
            } else { print_value(&export) }
        }
        ProfileCommand::Delete { name, yes } => {
            if !yes { anyhow::bail!("refusing to delete profile without --yes"); }
            let removed = store.delete_profile(&name)?;
            print_value(&serde_json::json!({"removed":removed,"profile":name}))
        }
    }
}

fn run_fact(store: &Store, command: FactCommand, json: bool) -> Result<()> {
    match command {
        FactCommand::Add(args) => {
            let fact = store.add_fact(&args.profile, CandidateFactInput {
                id: None,
                kind: args.kind,
                text: args.text,
                weight: args.weight,
                confidence: Some(args.confidence),
                source: Some(args.source),
                tags: args.tag,
            })?;
            print_json_or(&fact, json, || format!("{}\t{}\t{}", fact.id, fact.kind, fact.text))
        }
        FactCommand::Import { profile, file } => {
            let inputs = read_fact_inputs(&file)?;
            let mut facts = Vec::with_capacity(inputs.len());
            for input in inputs { facts.push(store.add_fact(&profile, input)?); }
            if json { print_value(&facts) } else { println!("imported {} facts", facts.len()); Ok(()) }
        }
        FactCommand::List { profile, kind } => {
            let facts = store.list_facts(&profile, kind)?;
            if json { print_value(&facts) } else {
                for f in facts { println!("{}\t{}\t{:.2}\t{}", f.id, f.kind, f.confidence, f.text.replace('\n', " ")); }
                Ok(())
            }
        }
        FactCommand::Get { id } => {
            let fact = store.get_fact(&id)?.with_context(|| format!("fact '{id}' not found"))?;
            print_value(&fact)
        }
        FactCommand::Remove { ids } => {
            let removed = store.remove_facts(&ids)?;
            print_value(&serde_json::json!({"removed":removed}))
        }
    }
}

fn run_sync(store: &mut Store, command: SyncCommand, json: bool) -> Result<()> {
    let summary = match command {
        SyncCommand::Jobdisco(args) => jobdisco::sync_jobdisco(store, &args)?,
        SyncCommand::Jsonl(args) => jobdisco::sync_jsonl(store, &args.file, args.authoritative)?,
    };
    print_json_or(&summary, json, || format!(
        "seen={} inserted={} updated={} unchanged={} inactive={}",
        summary.seen, summary.inserted, summary.updated, summary.unchanged, summary.marked_inactive
    ))
}

fn run_index(store: &Store, paths: &AppPaths, args: crate::cli::IndexArgs, json: bool) -> Result<()> {
    let mut engine = EmbeddingEngine::new(&args.model, &paths.model_cache_dir)?;
    let canonical_model = engine.id().to_string();
    let jobs = store.jobs_for_index(&canonical_model, args.force, args.limit)?;
    let mut indexed = 0usize;

    for chunk in jobs.chunks(args.batch_size.max(1)) {
        let docs: Vec<String> = chunk.iter().map(|j| j.searchable_text()).collect();
        let vectors = engine.embed_documents(&docs, args.batch_size.max(1))?;
        anyhow::ensure!(vectors.len() == chunk.len(), "embedding backend returned {} vectors for {} jobs", vectors.len(), chunk.len());
        for (job, vector) in chunk.iter().zip(vectors) {
            store.put_embedding("job", &job.id, &canonical_model, &job.stable_content_hash(), &vector)?;
            indexed += 1;
        }
        eprintln!("indexed {indexed}/{} jobs", jobs.len());
    }

    let mut indexed_facts = 0usize;
    if let Some(profile) = &args.profile {
        let facts = store.list_facts(profile, None)?;
        for chunk in facts.chunks(args.batch_size.max(1)) {
            let docs: Vec<String> = chunk.iter().map(|f| f.text.clone()).collect();
            let vectors = engine.embed_documents(&docs, args.batch_size.max(1))?;
            for (fact, vector) in chunk.iter().zip(vectors) {
                let hash = blake3::hash(fact.text.as_bytes()).to_hex().to_string();
                store.put_embedding("fact", &fact.id, &canonical_model, &hash, &vector)?;
                indexed_facts += 1;
            }
        }
    }
    let value = serde_json::json!({"model":canonical_model,"jobs_indexed":indexed,"facts_indexed":indexed_facts});
    if json { print_value(&value) } else { println!("model={} jobs_indexed={} facts_indexed={}", canonical_model,indexed,indexed_facts); Ok(()) }
}

fn run_rank(store: &mut Store, paths: &AppPaths, args: RankArgs, json: bool) -> Result<()> {
    let facts = store.list_facts(&args.profile, None)?;
    anyhow::ensure!(!facts.is_empty(), "profile '{}' has no facts; import/add candidate context first", args.profile);
    let policy = store.get_policy(&args.policy)?.with_context(|| format!("policy '{}' not found", args.policy))?;

    let terms = weighted_profile_terms(&facts, 72);
    let fts = fts_or_query(&terms);
    let lexical = store.lexical_candidates(&fts, args.lexical_k, args.include_inactive, args.status.as_deref())?;
    let lexical_max = lexical.first().map(|x| x.1).unwrap_or(0.0);
    let lexical_score: HashMap<String,f32> = lexical.iter().map(|(id,s)|(id.clone(),normalize_rrf_score(*s,lexical_max))).collect();

    let query_text = profile_query_text(&facts);
    let mut dense: Vec<(String,f32)> = Vec::new();
    let mut canonical_model = args.model.clone();
    if !args.no_dense {
        let mut engine = EmbeddingEngine::new(&args.model, &paths.model_cache_dir)?;
        canonical_model = engine.id().to_string();
        let query_vector = engine.embed_query(&query_text)?;
        let mut vectors = store.all_job_embeddings(&canonical_model, args.include_inactive, args.status.as_deref())?;
        if vectors.is_empty() {
            eprintln!("no '{}' job embeddings are indexed; run `jobmatch index --model {}`; continuing lexical-only", canonical_model, args.model);
        } else {
            dense = vectors.drain(..).map(|(id,v)| {
                let s = cosine(&query_vector,&v);
                (id,s)
            }).collect();
            dense.sort_by(|a,b| b.1.total_cmp(&a.1).then_with(||a.0.cmp(&b.0)));
            dense.truncate(args.dense_k);
        }
    }
    let dense_score: HashMap<String,f32> = dense.iter().map(|(id,s)|(id.clone(),cosine_to_unit(*s))).collect();

    let fused = rrf(&[lexical.clone(), dense.clone()], 60.0);
    let fused_max = fused.first().map(|x| x.1).unwrap_or(0.0);
    let mut results = Vec::new();
    let mut degree_excluded = 0usize;
    // When the gate is active, continue through retrieval candidates until the
    // requested scoring budget is filled instead of letting vetoes consume it.
    let candidate_count = if args.degree_gate { fused.len() } else { fused.len().min(args.score_k) };
    for chunk in fused[..candidate_count].chunks(args.score_k.max(1)) {
        if results.len() >= args.score_k { break; }
        let candidate_ids: Vec<String> = chunk.iter().map(|(id,_)| id.clone()).collect();
        let jobs = store.fetch_jobs(&candidate_ids)?;
        for (id,fused_score) in chunk {
            if results.len() >= args.score_k { break; }
            let Some(job) = jobs.get(id) else { continue };
            if args.remote_only && job.remote != Some(true) { continue; }
            let search_lower = job.searchable_text().to_ascii_lowercase();
            if args.exclude.iter().any(|x| search_lower.contains(&x.to_ascii_lowercase())) { continue; }
            let lexical_fit = lexical_score.get(id).copied().unwrap_or_else(|| normalize_rrf_score(*fused_score,fused_max) * 0.30);
            let semantic_fit = dense_score.get(id).copied().unwrap_or(0.0);
            let result = score_job(job,&facts,lexical_fit,semantic_fit,0.5,&policy);
            if args.degree_gate && result.metadata.get("degree_requirement")
                .and_then(|v| v.get("status"))
                == Some(&serde_json::to_value(DegreeStatus::RequiredWithoutExperienceAlternative)?) {
                degree_excluded += 1;
                continue;
            }
            results.push(result);
        }
    }
    if args.degree_gate {
        eprintln!("degree gate excluded {degree_excluded} candidate(s); uncertain degree evidence retained");
    }
    results.sort_by(rank_cmp);

    let mut reranker_id: Option<String> = None;
    if !args.no_rerank && !results.is_empty() {
        let count = args.rerank_k.min(results.len());
        let rerank_ids: Vec<String> = results.iter().take(count).map(|r| r.job_id.clone()).collect();
        let rerank_jobs = store.fetch_jobs(&rerank_ids)?;
        let docs: Vec<String> = rerank_ids.iter().map(|id| {
            let j=&rerank_jobs[id];
            truncate_chars(&j.searchable_text(), 16_000)
        }).collect();
        let mut reranker = RerankEngine::new(&args.reranker,&paths.model_cache_dir)?;
        reranker_id = Some(reranker.id().to_string());
        let scores = reranker.scores(&query_text,&docs,32)?;
        let score_by_id: HashMap<_,_> = rerank_ids.into_iter().zip(scores.into_iter().map(sigmoid)).collect();
        for result in &mut results {
            if let Some(s)=score_by_id.get(&result.job_id) { rescore_with_reranker(result,*s,&policy); }
        }
        results.sort_by(rank_cmp);
    }
    results.truncate(args.top);

    let options = serde_json::json!({
        "top":args.top,"lexical_k":args.lexical_k,"dense_k":args.dense_k,"score_k":args.score_k,"rerank_k":args.rerank_k,
        "no_dense":args.no_dense,"no_rerank":args.no_rerank,"remote_only":args.remote_only,"status":args.status,"exclude":args.exclude,
        "degree_gate":args.degree_gate,"degree_excluded":degree_excluded
    });
    let run_id = store.save_run(&args.profile,&canonical_model,reranker_id.as_deref(),&policy.name,options,&results)?;
    for r in &mut results { r.metadata.insert("run_id".into(),run_id.clone().into()); }

    if args.jsonl {
        for result in &results { println!("{}",serde_json::to_string(result)?); }
        Ok(())
    } else if json {
        print_value(&serde_json::json!({"run_id":run_id,"results":results,"degree_gate":args.degree_gate,"degree_excluded":degree_excluded}))
    } else {
        println!("{:<6} {:<8} {:<28} {:<50} {}","RANK","SCORE","COMPANY","TITLE","JOB ID");
        for (i,r) in results.iter().enumerate() {
            println!("{:<6} {:<8.3} {:<28} {:<50} {}",i+1,r.rank_score,truncate_chars(&r.company,28),truncate_chars(&r.title,50),r.job_id);
        }
        eprintln!("run_id={run_id}");
        Ok(())
    }
}

fn run_score(store: &Store, paths: &AppPaths, args: ScoreArgs, json: bool, explain: bool) -> Result<()> {
    let facts = store.list_facts(&args.profile,None)?;
    anyhow::ensure!(!facts.is_empty(), "profile '{}' has no facts", args.profile);
    let job = store.get_job(&args.job_id)?.with_context(|| format!("job '{}' not found",args.job_id))?;
    let policy = store.get_policy(&args.policy)?.with_context(||format!("policy '{}' not found",args.policy))?;
    let profile_terms: std::collections::HashSet<_> = weighted_profile_terms(&facts,128).into_iter().collect();
    let job_tokens = token_set(&job.searchable_text());
    let lexical_fit = weighted_containment(&profile_terms,&job_tokens);

    let mut semantic_fit = 0.0;
    #[cfg(feature = "onnx")]
    {
        let mut engine=EmbeddingEngine::new(&args.model,&paths.model_cache_dir)?;
        if let Some(job_vector)=store.get_embedding("job",&job.id,engine.id())? {
            let query=engine.embed_query(&profile_query_text(&facts))?;
            semantic_fit=cosine_to_unit(cosine(&query,&job_vector));
        }
    }
    let result=score_job(&job,&facts,lexical_fit,semantic_fit,0.5,&policy);
    if json || !explain { return print_value(&result); }

    println!("{} — {}",result.company,result.title);
    println!("score: {:.3}",result.rank_score);
    println!("components:");
    println!("  lexical              {:.3}",result.components.lexical_fit);
    println!("  semantic             {:.3}",result.components.semantic_fit);
    println!("  title/role           {:.3}",result.components.title_role_fit);
    println!("  skills               {:.3}",result.components.skill_fit);
    println!("  experience evidence  {:.3}",result.components.experience_evidence_fit);
    println!("  domain               {:.3}",result.components.domain_fit);
    println!("  interest             {:.3}",result.components.interest_fit);
    println!("  remote               {:.3}",result.components.remote_fit);
    if let Some(degree) = result.metadata.get("degree_requirement") {
        println!("degree requirement: {}", degree["status"].as_str().unwrap_or("review"));
        if let Some(excerpts) = degree["evidence"].as_array() {
            for excerpt in excerpts.iter().filter_map(|v| v.as_str()) {
                println!("  - {excerpt}");
            }
        }
    }
    println!("requirements/evidence:");
    for e in &result.evidence {
        println!("  [{}] {:.3} {}",if e.required{"required"}else{"preferred"},e.score,e.requirement);
        if let Some(text)=&e.fact_text { println!("      -> {}",truncate_chars(text,140)); }
    }
    if !result.missing_required.is_empty() {
        println!("missing required:");
        for r in &result.missing_required { println!("  - {r}"); }
    }
    Ok(())
}

fn run_feedback(store: &Store, command: FeedbackCommand, json: bool) -> Result<()> {
    match command {
        FeedbackCommand::Add { job_id,outcome,profile,reason } => {
            store.get_job(&job_id)?.with_context(||format!("job '{job_id}' not found"))?;
            let feedback=Feedback{job_id,profile,outcome,reason,metadata:serde_json::Value::Null,created_at:Utc::now()};
            store.add_feedback(&feedback)?;
            print_json_or(&feedback,json,||"feedback recorded".into())
        }
        FeedbackCommand::List { profile,limit } => {
            let rows=store.list_feedback(&profile,limit)?;
            if json { print_value(&rows) } else {
                for f in rows { println!("{}\t{}\t{}\t{}",f.created_at.to_rfc3339(),f.outcome,f.job_id,f.reason.unwrap_or_default()); }
                Ok(())
            }
        }
    }
}

fn run_model(paths: &AppPaths, command: ModelCommand, json: bool) -> Result<()> {
    match command {
        ModelCommand::List => {
            let catalog=ml::model_catalog();
            if json { print_value(&catalog) } else {
                for m in catalog { println!("{:<30} {:<26} {:<22} {}{}",m.id,m.backend,m.purpose,m.notes,if m.compiled{""}else{" [not compiled]"}); }
                Ok(())
            }
        }
        ModelCommand::Doctor { model,reranker } => {
            let mut engine=EmbeddingEngine::new(&model,&paths.model_cache_dir)?;
            let docs=vec!["Rust and TypeScript frontend engineering".to_string(),"commercial real estate accounting".to_string()];
            let vectors=engine.embed_documents(&docs,2)?;
            let mut value=serde_json::json!({"embedding_model":engine.id(),"dimensions":vectors.first().map(Vec::len),"self_similarity":vectors.first().map(|v|cosine(v,v))});
            if let Some(reranker)=reranker {
                let mut r=RerankEngine::new(&reranker,&paths.model_cache_dir)?;
                let scores=r.scores("senior Rust frontend engineer",&docs,2)?;
                value["reranker"]=serde_json::json!({"id":r.id(),"scores":scores});
            }
            print_value(&value)
        }
    }
}

fn run_policy(store: &Store, command: PolicyCommand, json: bool) -> Result<()> {
    match command {
        PolicyCommand::List => {
            let p=store.list_policies()?;
            if json { print_value(&p) } else { for x in p { println!("{}",x.name); } Ok(()) }
        }
        PolicyCommand::Show { name } => {
            let p=store.get_policy(&name)?.with_context(||format!("policy '{name}' not found"))?;
            print_value(&p)
        }
        PolicyCommand::Put { name,file } => {
            let mut p:RankingPolicy=serde_json::from_slice(&std::fs::read(&file)?).with_context(||format!("parse {}",file.display()))?;
            p.name=name;
            store.put_policy(&p)?;
            print_json_or(&p,json,||format!("stored policy {}",p.name))
        }
    }
}

fn read_fact_inputs(path: &Path) -> Result<Vec<CandidateFactInput>> {
    let text=std::fs::read_to_string(path).with_context(||format!("read {}",path.display()))?;
    if text.trim_start().starts_with('[') {
        return serde_json::from_str(&text).with_context(||format!("parse {} as fact array",path.display()));
    }
    let mut out=Vec::new();
    for (i,line) in text.lines().enumerate() {
        if line.trim().is_empty() { continue; }
        out.push(serde_json::from_str(line).with_context(||format!("parse {} line {}",path.display(),i+1))?);
    }
    Ok(out)
}

fn rank_cmp(a:&RankedJob,b:&RankedJob)->std::cmp::Ordering {
    b.rank_score.total_cmp(&a.rank_score).then_with(||a.job_id.cmp(&b.job_id))
}

fn truncate_chars(s:&str,n:usize)->String {
    if s.chars().count()<=n { return s.to_string(); }
    let mut out=s.chars().take(n.saturating_sub(1)).collect::<String>();
    out.push('…'); out
}

fn print_value<T: serde::Serialize + ?Sized>(value:&T)->Result<()> {
    println!("{}",serde_json::to_string_pretty(value)?); Ok(())
}

fn print_json_or<T,F>(value:&T,json:bool,human:F)->Result<()>
where T:serde::Serialize,F:FnOnce()->String {
    if json { print_value(value) } else { println!("{}",human()); Ok(()) }
}
