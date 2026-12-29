//! Evidence-first, full-corpus local ranking. Remote decisions are optional
//! public-posting observations, never authoritative candidate eligibility.
use crate::{cli::RankV2Args, degree::assess_degree, evaluation_config::{EvaluationConfig,MODEL}, model::{CandidateFact, FactKind, JobRecord, RankedJob, RequirementEvidence, ScoreComponents}, store::Store, text::{token_set, weighted_containment}};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const BATTERY: &str = "public-posting-v1";
const LOCAL: &str = "local-posting-parser-v2";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Span {
    quote: String, start_byte: usize, end_byte: usize,
}
impl Span {
    fn at(source: &str, start: usize, end: usize) -> Option<Self> {
        let quote = source.get(start..end)?;
        Some(Self { quote: quote.to_owned(), start_byte: start, end_byte: end })
    }
    fn find(source: &str, quote: &str) -> Option<Self> {
        let start = source.find(quote)?;
        Self::at(source,start,start+quote.len())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all="snake_case")]
enum Modality { Required, Preferred, Unknown }

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Claim { category: String, modality: Modality, evidence: Span }

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PublicFacts { degree_status: String, degree_evidence: Vec<Span>, claims: Vec<Claim>, role_family: String }

// Only public normalized input; never notes, raw metadata, status history,
// personal candidate fields, private location query, URLs, or feedback.
fn public_state(job: &JobRecord) -> Value {
    json!({"title":job.title,"company":job.company,"description":job.description,
        "location":job.location,"remote":job.remote,"department":job.department,
        "employment_type":job.employment_type,"compensation":job.compensation})
}
fn cache_key(state: &Value, model: &str) -> String {
    blake3::hash(&serde_json::to_vec(&json!([BATTERY,model,state])).expect("serializable")).to_hex().to_string()
}

fn family(title: &str) -> &'static str {
    let title=title.to_ascii_lowercase();
    if ["software","developer","compiler","frontend","backend","full stack","data engineer","devops","it engineer"].iter().any(|x|title.contains(x)) {"software"}
    else if ["engineer","technician","machinist","robotics"].iter().any(|x|title.contains(x)) {"engineering"}
    else if ["scientist","researcher","chemist","physicist","theorist"].iter().any(|x|title.contains(x)) {"science"}
    else if ["operations","procurement","controller","accountant"].iter().any(|x|title.contains(x)) {"operations"}
    else if ["sales","business development","account executive","marketing"].iter().any(|x|title.contains(x)) {"sales"}
    else if title.is_empty() {"unclear"} else {"other"}
}

fn typed_claims(description: &str) -> Vec<Claim> {
    let mut offset=0;
    let mut section=Modality::Unknown;
    let mut in_qualifications=false;
    let mut out=Vec::new();
    for raw in description.split_inclusive('\n') {
        let line=raw.trim();
        let start=offset+raw.find(line).unwrap_or(0);
        offset+=raw.len();
        let lower=line.to_ascii_lowercase();
        let head=lower.trim_end_matches(':').trim();
        if ["required qualifications","basic requirements","basic qualifications","minimum qualifications","minimum requirements","requirements","qualifications","what we're looking for","what we’re looking for","what you bring","what you'll need","what you’ll need"].contains(&head) {
            section=Modality::Required; in_qualifications=true; continue;
        }
        if ["preferred qualifications","preferred requirements","nice to have","bonus points","preferred","preferred skills","preferred skills & experience","preferred skills and experience"].contains(&head) {
            section=Modality::Preferred; in_qualifications=true; continue;
        }
        if ["responsibilities","what you'll do","what you’ll do","what you will do","benefits","compensation","about us","about the company","why join us","what we offer","professional qualities","key responsibilities"].contains(&head) {
            section=Modality::Unknown; in_qualifications=false; continue;
        }
        if line.is_empty() || line.len()>2500 {continue;}
        let preferred=lower.contains("preferred") || lower.contains("desirable") || lower.contains("not required") || lower.contains("nice to have") || lower.contains("a plus");
        let explicitly_required=lower.contains("must have") || lower.contains("is required") || lower.contains("minimum of");
        let modality=if preferred {Modality::Preferred} else if explicitly_required {Modality::Required} else if in_qualifications {section} else {Modality::Unknown};
        let category=if lower.contains("year") && (lower.contains("experience") || lower.contains("professional")) {"years_experience"}
        else if lower.contains("licen") || lower.contains("certification") {"license_or_certification"}
        else if lower.contains("travel") {"travel"}
        else if lower.contains("work authorization") || lower.contains("citizenship") || lower.contains("itar") || lower.contains("visa sponsorship") {"authorization"}
        else if lower.contains("remote") || lower.contains("onsite") || lower.contains("on-site") || lower.contains("hybrid") {"work_arrangement"}
        else if lower.contains("degree") || lower.contains("bachelor") || lower.contains("ph.d") {"education"}
        else if modality != Modality::Unknown { "qualification" }
        else {continue};
        // Unknown modality claims are evidence hints only, not obligations.
        if let Some(evidence)=Span::at(description,start,start+line.len()) {
            out.push(Claim{category:category.into(),modality,evidence});
        }
    }
    out
}

fn local_facts(job:&JobRecord) -> PublicFacts {
    let d=assess_degree(&job.description);
    let degree_status=serde_json::to_value(d.status).unwrap().as_str().unwrap().to_owned();
    let degree_evidence=d.evidence.iter().filter_map(|q| Span::find(&job.description,q)).collect();
    PublicFacts{degree_status,degree_evidence,claims:typed_claims(&job.description),role_family:family(&job.title).into()}
}

fn remote_cache_key(state:&Value, config_digest:&str)->String {
    blake3::hash(&serde_json::to_vec(&json!([BATTERY,MODEL,config_digest,state])).expect("serializable")).to_hex().to_string()
}
#[cfg(test)]
fn validate_response(response:&Value)->Result<Value>{
    validate_decisions(response,&EvaluationConfig::legacy().request(&Value::Null))
}
fn validate_decisions(response:&Value,request:&Value)->Result<Value>{
    let model=response.get("model").and_then(Value::as_str).ok_or_else(||anyhow::anyhow!("missing model identity"))?;
    ensure!(model==MODEL || model.strip_prefix(MODEL).is_some_and(|rest|rest.starts_with('-')),"unexpected decisions model");
    let choices=response.get("answers").and_then(Value::as_object).ok_or_else(||anyhow::anyhow!("missing decisions answers"))?;
    let mut clean=BTreeMap::new();
    let questions=request["questions"].as_object().context("missing questions")?;
    ensure!(questions.len()==choices.len(),"incomplete or extra answers");
    for (question,spec) in questions {
        let allowed=spec["criteria"].as_object().context("missing choices")?;
        let a=choices.get(question).ok_or_else(||anyhow::anyhow!("missing decisions answer"))?;
        ensure!(a.get("type").and_then(Value::as_str)==Some("choice"),"wrong answer type");
        let choice=a.get("choice").and_then(Value::as_str).filter(|x|allowed.contains_key(*x)).ok_or_else(||anyhow::anyhow!("unexpected answer choice"))?;
        let confidence=match a.get("confidence") {
            None|Some(Value::Null)=>None,
            Some(v)=>Some(v.as_f64().filter(|x|(0.0..=1.0).contains(x)).ok_or_else(||anyhow::anyhow!("invalid confidence"))?),
        };
        let probabilities=match a.get("probabilities") {
            None|Some(Value::Null)=>None,
            Some(v)=>{
                let map=v.as_object().ok_or_else(||anyhow::anyhow!("invalid probabilities"))?;
                ensure!(map.len()==allowed.len() && allowed.keys().all(|key|map.contains_key(key)), "unknown or missing probability choice");
                let mut total=0.0;
                for probability in map.values() {
                    let p=probability.as_f64().filter(|p|(0.0..=1.0).contains(p)).ok_or_else(||anyhow::anyhow!("invalid probability"))?;
                    total+=p;
                }
                // Providers may round distributions. Seven choices rounded to
                // two decimals can deviate from 1 by up to 0.035.
                ensure!((total-1.0).abs()<=0.05,"probability distribution does not sum to one");
                Some(v.clone())
            }
        };
        clean.insert(question.clone(),json!({"choice":choice,"confidence":confidence,"probabilities":probabilities}));
    }
    Ok(json!({"model":model,"answers":clean,"provider":response.get("provider"),
        "input_tokens":response.pointer("/usage/input_tokens").and_then(Value::as_u64),
        "output_tokens":response.pointer("/usage/output_tokens").and_then(Value::as_u64),
        "cost":response.pointer("/usage/cost").and_then(Value::as_f64).filter(|x|*x>=0.0)}))
}

#[cfg(feature="openrouter")]
struct Remote { client:reqwest::blocking::Client, key:String }
#[cfg(feature="openrouter")]
impl Remote {
    fn new()->Result<Self>{
        let key=std::env::var("OPENROUTER_API_KEY").map_err(|_|anyhow::anyhow!("OPENROUTER_API_KEY is missing"))?;
        ensure!(!key.is_empty(),"OPENROUTER_API_KEY is empty");
        Ok(Self{client:reqwest::blocking::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().timeout(std::time::Duration::from_secs(30)).build()?,key})
    }
    fn decide(&self,request:&Value)->Result<Value>{
        let response=self.client.post("https://openrouter.ai/api/v1/decisions")
            .bearer_auth(&self.key).json(request).send()?;
        ensure!(response.status().is_success(),"OpenRouter HTTP {}",response.status());
        let mut body=Vec::new();
        std::io::Read::take(response,1_048_577).read_to_end(&mut body)?;
        ensure!(body.len()<=1_048_576,"oversized OpenRouter response");
        validate_decisions(&serde_json::from_slice(&body)?,request)
    }
}
#[cfg(feature="openrouter")]
use std::io::Read;
#[cfg(not(feature="openrouter"))]
struct Remote;
#[cfg(not(feature="openrouter"))]
impl Remote {
    fn new()->Result<Self>{bail!("rebuild jobmatch with --features openrouter")}
    fn decide(&self,_:&Value)->Result<Value>{bail!("OpenRouter feature unavailable")}
}

fn status(facts:&PublicFacts,gate:bool,decision:Option<&Value>)->(&'static str,&'static str) {
    if facts.degree_status=="required_without_experience_alternative" && gate {
        // Model never creates a veto and a missing source span cannot veto.
        if !facts.degree_evidence.is_empty() {
            return ("ineligible","explicit mandatory degree; no experience alternative stated");
        }
        return ("review","degree requirement lacks validated source evidence");
    }
    if facts.degree_status=="review" {return ("review","degree wording or posting is ambiguous");}
    if gate && decision.and_then(|x|x.pointer("/answers/degree_status/choice")).and_then(Value::as_str)
        .is_some_and(|model|model!=facts.degree_status && model!="review") {
        return ("review","public degree classification disagrees with local evidence; verify posting");
    }
    ("eligible","no configured hard veto found; other qualifications not verified")
}

fn score(job:&JobRecord,facts:&[CandidateFact],public:&PublicFacts,skills:&Value)->(f32,ScoreComponents,Vec<RequirementEvidence>){
    let title=token_set(&job.title);
    let role=facts.iter().filter(|f|f.kind==FactKind::TargetRole && f.confidence==1.0 && f.weight>0.0)
        .map(|f|weighted_containment(&token_set(&f.text),&title)).fold(0.0,f32::max);
    let mut evidence=Vec::new();
    for claim in &public.claims {
        if claim.modality==Modality::Unknown {continue;}
        let tokens=token_set(&claim.evidence.quote);
        let best=facts.iter().filter(|f|f.confidence==1.0 && f.weight>0.0 && matches!(f.kind,FactKind::Skill|FactKind::Experience|FactKind::Project|FactKind::Achievement|FactKind::Education))
            .map(|f|(f,weighted_containment(&tokens,&token_set(&f.text))*f.confidence.clamp(0.0,1.0)))
            .max_by(|(_,a),(_,b)|a.total_cmp(b));
        let (fact,score)=best.filter(|(_,s)|*s>0.0).map_or((None,0.0),|(f,s)|(Some(f),s));
        evidence.push(RequirementEvidence{requirement:claim.evidence.quote.clone(),required:claim.modality==Modality::Required,score,
            fact_id:fact.map(|f|f.id.clone()),fact_text:fact.map(|f|f.text.clone())});
    }
    // Portable retrieval score. The Jobs inbox adds its local seniority and geography policy.
    let count=|v:&Value| v.as_array().map_or(0,Vec::len) as f32;
    let required=&skills["required"];
    let known=count(&required["matched"]);
    let total=known+count(&required["unknown"]);
    let core=if total>0.0 {known/total} else {(count(&skills["matched"])/6.0).min(0.5)};
    let transfer=(count(&skills["work"]["matched"])/2.0).min(1.0);
    let components=ScoreComponents{title_role_fit:role,skill_fit:core,experience_evidence_fit:transfer,..Default::default()};
    let fit=((35.0*core+25.0*role+20.0*transfer)/80.0).clamp(0.0,1.0);
    (fit,components,evidence)
}
fn lane(result:&RankedJob)->u8{
    match result.metadata["eligibility"]["status"].as_str() {Some("eligible")=>0,Some("review")=>1,_=>2}
}

pub fn run(store:&mut Store,args:RankV2Args,json_output:bool)->Result<()>{
    let config=match args.evaluation_config.as_deref() {
        Some(path)=>EvaluationConfig::load(path)?,
        None=>EvaluationConfig::default(),
    };
    let config_digest=config.digest();
    let sample_mode=!args.sample_job_id.is_empty();
    let facts=store.list_facts(&args.profile,None)?;
    let (profile_terms,experience_terms)=crate::skills::confirmed_terms(&facts);
    let jobs=if sample_mode {
        let ids:std::collections::BTreeSet<_>=args.sample_job_id.iter().cloned().collect();
        ensure!(ids.len()==args.sample_job_id.len() && ids.len()<=250, "sample requires at most 250 unique job IDs");
        ensure!(args.top==0 || args.top>=ids.len(), "--top must retain every selected sample row");
        let mut jobs=Vec::with_capacity(ids.len());
        for id in ids {
            jobs.push(store.get_job(&id)?.ok_or_else(||anyhow::anyhow!("sample job ID not found: {id}"))?);
        }
        jobs
    } else {store.jobs_for_index(LOCAL,true,0)?};
    if args.openrouter {ensure!(args.max_requests>0 && args.max_input_chars>0,"--openrouter requires positive --max-requests and --max-input-chars");}
    let remote=if args.openrouter {Some(Remote::new()?)} else {None};
    let mut requests=0usize;let mut input_bytes=0usize;let mut cache_hits=0usize;let mut failures=0usize;
    let mut disable_remote=false;
    let mut results=Vec::with_capacity(jobs.len());
    for job in jobs {
        let state=public_state(&job);let local_key=cache_key(&state,LOCAL);
        let (public,local_cached)=match store.public_classification(&local_key)? {
            Some(v)=>(serde_json::from_value::<PublicFacts>(v)?,true),
            None=>{let f=local_facts(&job);store.put_public_classification(&local_key,&serde_json::to_value(&f)?)?;(f,false)}
        };
        let mut remote_state="disabled"; let mut decision=None;let remote_key=remote_cache_key(&state,&config_digest);
        let public_input_digest=blake3::hash(&serde_json::to_vec(&state)?).to_hex().to_string();
        if let Some(client)=&remote {
            let mut cached=store.public_classification(&remote_key)?;
            if cached.is_none() && config==EvaluationConfig::legacy() {
                // Legacy v2 cached responses represented exactly this fixed
                // battery. Promote only the exact default config without a new call.
                if let Some(mut v)=store.public_classification(&cache_key(&state,MODEL))? {
                    // Older v2 did not preserve distributions or output tokens.
                    // Explicit unknown is distinct from a zero probability or cost.
                    for key in ["role_family","degree_status"] {
                        if let Some(answer)=v["answers"][key].as_object_mut() {
                            answer.entry("probabilities").or_insert(Value::Null);
                        }
                    }
                    if let Some(obj)=v.as_object_mut(){obj.entry("output_tokens").or_insert(Value::Null);}
                    store.put_public_classification(&remote_key,&v)?;
                    cached=Some(v);
                }
            }
            if let Some(v)=cached {decision=Some(v);cache_hits+=1;remote_state="cached";}
            else if disable_remote {remote_state="error_fallback";}
            else {
                let body=config.request(&state);
                let bytes=serde_json::to_vec(&body)?.len();
                if requests<args.max_requests && bytes<=args.max_input_chars.saturating_sub(input_bytes) {
                    requests+=1;input_bytes+=bytes;
                    match client.decide(&body) {
                        Ok(v)=>{store.put_public_classification(&remote_key,&v)?;decision=Some(v);remote_state="classified";}
                        Err(_)=>{failures+=1;disable_remote=true;remote_state="error_fallback";eprintln!("OpenRouter request failed; using local evidence for remaining rows (no retries)");}
                    }
                } else {remote_state="budget_fallback";}
            }
        }
        let (eligibility,reason)=status(&public,args.degree_gate,decision.as_ref());

        let mut metadata=BTreeMap::new();
        metadata.insert("active".into(),json!(job.active));metadata.insert("status".into(),json!(job.status_string()));
        metadata.insert("location".into(),json!(job.location));metadata.insert("remote".into(),json!(job.remote));
        metadata.insert("compensation".into(),json!(job.compensation));metadata.insert("content_hash".into(),json!(job.stable_content_hash()));
        metadata.insert("degree_requirement".into(),json!({"status":public.degree_status,"evidence":public.degree_evidence.iter().map(|x|&x.quote).collect::<Vec<_>>()}));
        metadata.insert("eligibility".into(),json!({"status":eligibility,"degree_status":public.degree_status,"reason":reason,"evidence":public.degree_evidence}));
        metadata.insert("public_classification".into(),json!({"battery":if config.schema_version==2 {"public-posting-v2"} else {BATTERY},"local_model":LOCAL,"cache_key":local_key,"cached":local_cached,
            "role_family":public.role_family,"claims":public.claims,"remote_state":remote_state,"decision":decision,"remote_cache_key":if args.openrouter{Some(remote_key)}else{None},
            "evaluation_config_digest":config_digest,"evaluation_variant":config.variant,"evaluation_model":config.model,"public_input_digest":public_input_digest}));
        let posting=format!("{} {}",job.title,job.description);
        let mut skills=crate::skills::overlap(&posting,&profile_terms);
        skills["experience"]=crate::skills::overlap(&posting,&experience_terms)["matched"].clone();
        skills["confirmed_only"]=json!(true);
        skills["work"]=crate::skills::work_patterns(&posting,&experience_terms);
        for (name,modality) in [("required",Modality::Required),("preferred",Modality::Preferred)] {
            let excerpts=public.claims.iter().filter(|c|c.modality==modality)
                .map(|c|c.evidence.quote.as_str()).collect::<Vec<_>>().join("\n");
            skills[name]=crate::skills::overlap(&excerpts,&profile_terms);
        }
        let (rank_score,components,evidence)=score(&job,&facts,&public,&skills);
        metadata.insert("skill_overlap".into(),skills);
        metadata.insert("fit_semantics".into(),json!("required technology, target role and transferable work overlap; unknowns are not disqualifications"));
        results.push(RankedJob{job_id:job.id,company:job.company,title:job.title,canonical_url:job.canonical_url,
            apply_url:job.apply_url,rank_score,components,evidence,missing_required:Vec::new(),metadata});
    }
    results.sort_by(|a,b|lane(a).cmp(&lane(b)).then_with(||b.rank_score.total_cmp(&a.rank_score)).then_with(||a.job_id.cmp(&b.job_id)));
    let total=results.len();
    if args.top>0 {results.truncate(args.top);}
    let options=json!({"version":"v2","degree_gate":args.degree_gate,"openrouter":args.openrouter,
        "requests":requests,"input_bytes":input_bytes,"remote_cache_hits":cache_hits,"remote_failures":failures,"total":total,
        "comparison_only":sample_mode,"evaluation_config_digest":config_digest,"evaluation_variant":config.variant,"evaluation_model":config.model});
    let run_id=if sample_mode {format!("comparison-{}",uuid::Uuid::new_v4())}
        else {store.save_run(&args.profile,LOCAL,None,"evidence-first-v2",options.clone(),&results)?};
    for r in &mut results {r.metadata.insert("run_id".into(),json!(run_id));r.metadata.insert("comparison_only".into(),json!(sample_mode));}
    if args.jsonl {for result in &results {println!("{}",serde_json::to_string(result)?);}eprintln!("{}",options);}
    else if json_output {println!("{}",serde_json::to_string_pretty(&json!({"run_id":run_id,"summary":options,"results":results}))?);}
    else {for r in results {println!("{:.3}\t{}\t{}\t{}",r.rank_score,r.metadata["eligibility"]["status"],r.company,r.title);}eprintln!("{}",options);}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn claims_have_exact_spans_and_never_make_duties_requirements(){
        let s="Responsibilities\n- Build systems\nQualifications\n- 5 years of experience\nPreferred Qualifications\n- Python preferred\nBenefits\n- Reimbursement for degree\n";
        let c=typed_claims(s);
        assert!(!c.iter().any(|x|x.evidence.quote.contains("Build systems")));
        assert_eq!(c.iter().find(|x|x.category=="years_experience").unwrap().modality,Modality::Required);
        assert!(c.iter().any(|x|x.modality==Modality::Preferred));
        assert!(c.iter().all(|x|s.get(x.evidence.start_byte..x.evidence.end_byte)==Some(x.evidence.quote.as_str())));
    }
    #[test] fn expanded_contract_fails_closed(){
        let request=EvaluationConfig::default().request(&json!({"title":"Engineer"}));
        let mut response=json!({"model":MODEL,"answers":{}});
        for (key,q) in request["questions"].as_object().unwrap(){
            let first=q["criteria"].as_object().unwrap().keys().next().unwrap();
            response["answers"][key]=json!({"type":"choice","choice":first});
        }
        assert!(validate_decisions(&response,&request).is_ok());
        response["answers"]["clearance"]["choice"]=json!("bogus");
        assert!(validate_decisions(&response,&request).is_err());
        response["answers"].as_object_mut().unwrap().remove("clearance");
        assert!(validate_decisions(&response,&request).is_err());
    }
    #[test] fn response_strict_and_non_authoritative(){
        let r=json!({"model":"typesafe/jev-1.16-20261201","answers":{"role_family":{"type":"choice","choice":"software"},"degree_status":{"type":"choice","choice":"required_without_experience_alternative"}}});
        let valid=validate_response(&r).unwrap();
        let public=PublicFacts{degree_status:"not_stated".into(),degree_evidence:vec![],claims:vec![],role_family:"software".into()};
        assert_eq!(status(&public,true,Some(&valid)).0,"review");
        assert!(validate_response(&json!({"model":"wrong","answers":{}})).is_err());
        let mut invalid=r;invalid["answers"]["degree_status"]["choice"]=json!("hallucinated");
        assert!(validate_response(&invalid).is_err());
    }
    #[test] fn probability_distributions_are_validated_and_preserved(){
        let mut r=json!({"model":MODEL,"provider":"TypeSafe","usage":{"input_tokens":100,"output_tokens":10,"cost":0.00001},"answers":{
            "role_family":{"type":"choice","choice":"software","confidence":0.81,"probabilities":{"software":0.8,"engineering":0.1,"science":0.1,"operations":0,"sales":0,"other":0,"unclear":0}},
            "degree_status":{"type":"choice","choice":"not_stated"}}});
        let output=validate_response(&r).unwrap();
        assert_eq!(output["answers"]["role_family"]["probabilities"]["software"],0.8);
        assert!(output["answers"]["degree_status"]["probabilities"].is_null());
        assert_eq!(output["output_tokens"],10);
        assert_eq!(output["cost"],0.00001);
        r["answers"]["role_family"]["probabilities"]["software"]=json!(0.2);
        assert!(validate_response(&r).is_err());
        r["answers"]["role_family"]["probabilities"]["software"]=json!(0.8);
        r["answers"]["role_family"]["probabilities"]["unrecognized"]=json!(0);
        assert!(validate_response(&r).is_err());
        r["answers"]["role_family"]["probabilities"]=Value::Null;
        r["answers"]["role_family"]["confidence"]=json!("not a probability");
        assert!(validate_response(&r).is_err());
    }
    #[test] fn evaluation_variant_isolated_cache_keys() {
        let a=EvaluationConfig::default();
        let mut b=a.clone();b.variant="variant-b".into();
        let state=json!({"title":"Engineer"});
        assert_ne!(remote_cache_key(&state,&a.digest()),remote_cache_key(&state,&b.digest()));
        assert_ne!(remote_cache_key(&state,&a.digest()),cache_key(&state,MODEL));
    }
    #[test] fn key_changes_on_public_inputs_model_but_no_private_fields(){
        let job:JobRecord=serde_json::from_value(json!({"id":"1","canonical_url":"https://invalid.example","title":"Engineer","description":"hello","notes":"private","raw":{"secret":"private"}})).unwrap();
        let state=public_state(&job);
        assert!(!state.to_string().contains("private"));assert_ne!(cache_key(&state,MODEL),cache_key(&state,LOCAL));
        let mut changed=state.clone();changed["location"]=json!("CA");assert_ne!(cache_key(&state,MODEL),cache_key(&changed,MODEL));
    }
}
