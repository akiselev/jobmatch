use serde_json::{json, Value};
use std::{fs,process::{Command,Output}};
fn invoke(home:&std::path::Path,args:&[&str])->Output {
    Command::new(env!("CARGO_BIN_EXE_jobmatch")).arg("--home").arg(home).args(args)
        .env("OPENROUTER_API_KEY","not-a-real-key").output().unwrap()
}
fn ok(home:&std::path::Path,args:&[&str])->Output {
    let output=invoke(home,args);assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));output
}
fn parsed(o:Output)->Value{serde_json::from_slice(&o.stdout).unwrap()}
fn fixture(home:&std::path::Path,dir:&std::path::Path){
    let file=dir.join("jobs.ndjson");
    let jobs=[
        json!({"id":"a","canonical_url":"https://example.invalid/a","title":"Software Engineer","company":"A","description":"Qualifications\n- Bachelor's or Master's degree in engineering"}),
        json!({"id":"b","canonical_url":"https://example.invalid/b","title":"Engineer","description":"Fix things on a team"}),
        json!({"id":"c","canonical_url":"https://example.invalid/c","title":"Technician","description":"Build equipment"}),
    ];
    fs::write(&file,jobs.iter().map(|j|j.to_string()+"\n").collect::<String>()).unwrap();
    ok(home,&["sync","jsonl",file.to_str().unwrap()]);
}
fn score_run_count(home:&std::path::Path)->u32 {
    let conn=rusqlite::Connection::open(home.join("jobmatch.sqlite")).unwrap();
    conn.query_row("SELECT COUNT(*) FROM score_runs",[],|r|r.get(0)).unwrap()
}
#[test]
fn config_cli_strict_and_sample_never_saves_rank_run(){
    let dir=tempfile::tempdir().unwrap();let home=dir.path().join("db");let file=dir.path().join("variant.json");
    let mut default=parsed(ok(&home,&["evaluation-config","default"]));
    assert!(!home.exists(),"config-only commands must not create database");
    fs::write(&file,serde_json::to_vec(&default).unwrap()).unwrap();
    let validated=parsed(ok(&home,&["evaluation-config","validate",file.to_str().unwrap()]));
    assert_eq!(validated["config"],default);
    assert_eq!(validated["valid"],true);let default_digest=validated["digest"].clone();
    default["variant"]=json!("new-variant");
    default["questions"]["role_family"]["criteria"]["software"]=json!("Changed wording");
    fs::write(&file,serde_json::to_vec_pretty(&default).unwrap()).unwrap();
    let validated=parsed(ok(&home,&["evaluation-config","validate",file.to_str().unwrap()]));
    assert_ne!(validated["digest"],default_digest);
    assert_eq!(validated["config"],default);
    assert!(!home.exists());
    let mut invalid=default.clone();invalid["notes"]=json!("local-only note must not be accepted");
    let bad=dir.path().join("bad.json");fs::write(&bad,serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert!(!invoke(&home,&["evaluation-config","validate",bad.to_str().unwrap()]).status.success());
    invalid=default.clone();invalid["questions"]["role_family"]["instructions"]=json!("x".repeat(2049));
    fs::write(&bad,serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert!(!invoke(&home,&["evaluation-config","validate",bad.to_str().unwrap()]).status.success());
    assert!(!home.exists());
    fixture(&home,dir.path());
    let base=parsed(ok(&home,&["--json","rank-v2","--degree-gate","--top","0"]));
    assert_eq!(base["results"].as_array().unwrap().len(),3);
    let before=score_run_count(&home);
    let sample=parsed(ok(&home,&["--json","rank-v2","--degree-gate","--top","0","--evaluation-config",file.to_str().unwrap(),"--sample-job-id","a","--sample-job-id","b"]));
    assert_eq!(score_run_count(&home),before);
    assert_eq!(sample["summary"]["comparison_only"],true);
    assert_eq!(sample["summary"]["requests"],0);
    assert_eq!(sample["results"].as_array().unwrap().len(),2);
    for row in sample["results"].as_array().unwrap(){
        let original=base["results"].as_array().unwrap().iter().find(|x|x["job_id"]==row["job_id"]).unwrap();
        assert_eq!(row["metadata"]["eligibility"],original["metadata"]["eligibility"]);
        assert_eq!(row["rank_score"],original["rank_score"]);
        assert_eq!(row["metadata"]["public_classification"]["public_input_digest"],original["metadata"]["public_classification"]["public_input_digest"]);
        assert_eq!(row["metadata"]["public_classification"]["evaluation_config_digest"],validated["digest"]);
        assert_eq!(row["metadata"]["public_classification"]["evaluation_variant"],"new-variant");
        assert_eq!(row["metadata"]["public_classification"]["remote_state"],"disabled");
    }
    for bad in [vec!["--sample-job-id","absent"],vec!["--sample-job-id","a","--sample-job-id","a"],vec!["--sample-job-id","a","--sample-job-id","b","--top","1"]] {
        let mut args=vec!["rank-v2"];args.extend(bad);
        assert!(!invoke(&home,&args).status.success());
        assert_eq!(score_run_count(&home),before);
    }
}
#[cfg(feature="openrouter")]
#[test]
fn cache_only_mock_preserves_cost_and_isolates_variants_without_paid_requests(){
    let dir=tempfile::tempdir().unwrap();let home=dir.path().join("db");let file=dir.path().join("variant.json");
    fixture(&home,dir.path());
    let default=serde_json::to_value(jobmatch::evaluation_config::EvaluationConfig::legacy()).unwrap();
    fs::write(&file,serde_json::to_vec(&default).unwrap()).unwrap();
    let validated=parsed(ok(&home,&["evaluation-config","validate",file.to_str().unwrap()]));
    let state=json!({"title":"Software Engineer","company":"A","description":"Qualifications\n- Bachelor's or Master's degree in engineering","location":null,"remote":null,"department":null,"employment_type":null,"compensation":null});
    // The legacy cache entry is a normalized, already-validated provider result.
    let legacy_key=blake3::hash(&serde_json::to_vec(&json!(["public-posting-v1","typesafe/jev-1.16",state])).unwrap()).to_hex().to_string();
    let mock=json!({"model":"typesafe/jev-1.16","provider":"TypeSafe","answers":{"role_family":{"choice":"software","confidence":0.9},"degree_status":{"choice":"not_stated","confidence":0.8}},"input_tokens":123,"cost":0.00001});
    let conn=rusqlite::Connection::open(home.join("jobmatch.sqlite")).unwrap();
    conn.execute("INSERT INTO public_classifications(cache_key,result_json,created_at) VALUES(?1,?2,'test')",rusqlite::params![legacy_key,mock.to_string()]).unwrap();
    // One byte cannot fit a serialized request; even on a cache miss, the
    // fixed endpoint cannot be called. Fake credential is never used remotely.
    let args=["--json","rank-v2","--degree-gate","--top","0","--sample-job-id","a","--openrouter","--max-requests","1","--max-input-chars","1","--evaluation-config",file.to_str().unwrap()];
    let first=parsed(ok(&home,&args));
    assert_eq!(first["summary"]["requests"],0);
    assert_eq!(first["summary"]["remote_cache_hits"],1);
    let row=&first["results"][0];
    assert_eq!(row["metadata"]["eligibility"]["status"],"ineligible"); // model cannot override known local mandatory degree
    let public=&row["metadata"]["public_classification"];
    assert_eq!(public["evaluation_config_digest"],validated["digest"]);
    assert_eq!(public["remote_state"],"cached");
    assert_eq!(public["decision"]["cost"],0.00001);
    assert!(public["decision"]["answers"]["role_family"]["probabilities"].is_null());
    assert!(public["decision"]["output_tokens"].is_null());
    let key=public["remote_cache_key"].as_str().unwrap();
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM public_classifications WHERE cache_key=?1",[key],|r|r.get::<_,u32>(0)).unwrap(),1);
    let mut changed=default;changed["variant"]=json!("alternative");
    fs::write(&file,serde_json::to_vec(&changed).unwrap()).unwrap();
    let second=parsed(ok(&home,&args));
    let pub2=&second["results"][0]["metadata"]["public_classification"];
    assert_eq!(second["summary"]["requests"],0);
    assert_eq!(pub2["remote_state"],"budget_fallback");
    assert_ne!(pub2["remote_cache_key"],public["remote_cache_key"]);
    assert!(pub2["decision"].is_null());
    assert_eq!(second["results"][0]["metadata"]["eligibility"]["status"],"ineligible");
    assert_eq!(score_run_count(&home),0);
}
