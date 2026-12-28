use serde_json::{json,Value};
use std::{fs,process::Command};
#[test]
fn rank_v2_all_jobs_cached_without_network_and_bounded_scores(){
    let dir=tempfile::tempdir().unwrap();
    let home=dir.path().join("home");
    let snapshot=dir.path().join("jobs.ndjson");
    let profile=dir.path().join("profile.json");
    let jobs=[
        json!({"id":"a","canonical_url":"https://example.invalid/a","title":"Software Engineer","company":"A","description":"Responsibilities\n- Build software in Rust\nQualifications\n- 5 years Rust experience\nPreferred Qualifications\n- Bachelor's degree preferred"}),
        json!({"id":"b","canonical_url":"https://example.invalid/b","title":"Software Engineer","description":"Required Qualifications\n- Bachelor's or Master's degree in engineering"}),
        json!({"id":"c","canonical_url":"https://example.invalid/c","title":"System Integration Engineer","description":"Work with teams and integrate physical equipment."}),
        json!({"id":"d","canonical_url":"https://example.invalid/d","title":"Developer","description":"Degree in engineering or equivalent."}),
    ];
    fs::write(&snapshot,jobs.iter().map(|j|j.to_string()+"\n").collect::<String>()).unwrap();
    fs::write(&profile,json!({"name":"synthetic","facts":[{"kind":"target_role","text":"Software Engineer"},{"kind":"skill","text":"Rust"}]}).to_string()).unwrap();
    let invoke=|args:&[&str]|{
        let o=Command::new(env!("CARGO_BIN_EXE_jobmatch")).arg("--home").arg(&home).args(args)
            .env("OPENROUTER_API_KEY","not-a-real-key").output().unwrap();
        assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));
        o
    };
    invoke(&["sync","jsonl",snapshot.to_str().unwrap()]);
    invoke(&["profile","import","synthetic",profile.to_str().unwrap()]);
    let args=["rank-v2","--profile","synthetic","--degree-gate","--top","0","--jsonl"];
    for pass in 0..2{
        let o=invoke(&args);
        let rows=String::from_utf8(o.stdout).unwrap().lines().map(|l|serde_json::from_str::<Value>(l).unwrap()).collect::<Vec<_>>();
        assert_eq!(rows.len(),4);
        assert_eq!(rows[0]["job_id"],"a");
        assert!(rows[0]["rank_score"].as_f64().unwrap()>0.0);
        assert_eq!(rows.last().unwrap()["metadata"]["eligibility"]["status"],"ineligible");
        assert!(rows.iter().any(|r|r["job_id"]=="c"));
        assert!(rows.iter().any(|r|r["job_id"]=="d" && r["metadata"]["eligibility"]["status"]=="review"));
        assert!(rows.iter().all(|r|r["metadata"]["public_classification"]["cached"]==json!(pass>0)));
        assert!(rows.iter().all(|r|r["metadata"]["public_classification"]["remote_state"]=="disabled"));
        for r in &rows {
            let job=jobs.iter().find(|j|j["id"]==r["job_id"]).unwrap();
            let source=job["description"].as_str().unwrap();
            for evidence in r["metadata"]["eligibility"]["evidence"].as_array().unwrap(){
                assert_eq!(source.get(evidence["start_byte"].as_u64().unwrap() as usize..evidence["end_byte"].as_u64().unwrap() as usize),evidence["quote"].as_str());
            }
        }
    }
    let o=invoke(&["rank-v2","--profile","synthetic","--degree-gate","--top","1","--jsonl"]);
    assert_eq!(String::from_utf8(o.stdout).unwrap().lines().count(),1);
    let rejected=Command::new(env!("CARGO_BIN_EXE_jobmatch")).arg("--home").arg(&home)
        .args(["rank-v2","--openrouter","--profile","synthetic"]).output().unwrap();
    assert!(!rejected.status.success());
}
