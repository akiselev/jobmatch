use serde_json::{Value, json};
use std::process::{Command, Output};

fn run(home: &std::path::Path, args: &[&str]) -> anyhow::Result<Output> {
    let output = Command::new(env!("CARGO_BIN_EXE_jobmatch"))
        .arg("--home")
        .arg(home)
        .args(args)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

#[test]
fn cli_degree_gate_is_opt_in_and_preserves_review_and_equivalence() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("state");
    run(&home, &["init"])?;
    run(
        &home,
        &[
            "fact",
            "add",
            "default",
            "--kind",
            "skill",
            "--text",
            "Rust Python",
        ],
    )?;
    let jobs = tmp.path().join("jobs.jsonl");
    let rows = [
        ("mandatory", "Bachelor’s degree in engineering is required."),
        (
            "alternative",
            "Bachelor’s degree in engineering or equivalent experience.",
        ),
        ("preferred", "Bachelor's degree preferred."),
        ("review", "Bachelor's degree or equivalent."),
        ("not_stated", "High school diploma. Python and Rust."),
    ];
    let data: Vec<String> = rows
        .iter()
        .map(|(id, desc)| {
            json!({
                "id":id,
                "canonical_url":format!("https://example.invalid/jobs/{id}"),
                "title":"Rust Python engineer",
                "description":desc,
                "active":true
            })
            .to_string()
        })
        .collect();
    std::fs::write(&jobs, data.join("\n"))?;
    run(&home, &["sync", "jsonl", jobs.to_str().unwrap()])?;

    let output = run(
        &home,
        &[
            "rank",
            "--no-dense",
            "--no-rerank",
            "--jsonl",
            "--top",
            "10",
        ],
    )?;
    let parse = |output: Output| -> anyhow::Result<Vec<Value>> {
        Ok(String::from_utf8(output.stdout)?
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?)
    };
    let all = parse(output)?;
    assert_eq!(all.len(), 5);

    let output = run(
        &home,
        &[
            "rank",
            "--degree-gate",
            "--no-dense",
            "--no-rerank",
            "--jsonl",
            "--top",
            "10",
            "--score-k",
            "4",
        ],
    )?;
    let gated = parse(output)?;
    assert_eq!(gated.len(), 4, "vetoes must not consume the scoring budget");
    assert!(!gated.iter().any(|row| row["job_id"] == "mandatory"));
    for (id, status) in [
        ("alternative", "experience_alternative"),
        ("preferred", "preferred_or_not_required"),
        ("review", "review"),
        ("not_stated", "not_stated"),
    ] {
        let row = gated.iter().find(|row| row["job_id"] == id).unwrap();
        assert_eq!(row["metadata"]["degree_requirement"]["status"], status);
    }

    let explain = run(&home, &["--json", "explain", "mandatory"])?;
    let result: Value = serde_json::from_slice(&explain.stdout)?;
    assert_eq!(
        result["metadata"]["degree_requirement"]["status"],
        "required_without_experience_alternative"
    );
    assert_eq!(
        result["metadata"]["degree_requirement"]["evidence"][0],
        rows[0].1
    );
    Ok(())
}
