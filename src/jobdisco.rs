use crate::{cli::SyncJobdiscoArgs, model::JobRecord, store::{Store, SyncSummary}};
use anyhow::{Context, Result};
use std::{fs::File, io::{BufRead, BufReader, Lines, Read}, path::Path, process::{Command, Stdio}};

pub struct JsonlJobs<R: BufRead> {
    lines: Lines<R>,
    line_no: usize,
}

impl<R: BufRead> JsonlJobs<R> {
    pub fn new(reader: R) -> Self { Self { lines: reader.lines(), line_no: 0 } }
}

impl<R: BufRead> Iterator for JsonlJobs<R> {
    type Item = Result<JobRecord>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let line = self.lines.next()?;
            self.line_no += 1;
            match line {
                Err(e) => return Some(Err(e).with_context(|| format!("read JSONL line {}", self.line_no))),
                Ok(line) if line.trim().is_empty() => continue,
                Ok(line) => return Some(
                    serde_json::from_str::<JobRecord>(&line)
                        .with_context(|| format!("parse job JSON at line {}", self.line_no))
                ),
            }
        }
    }
}

pub fn sync_jsonl(store: &mut Store, path: &Path, authoritative: bool) -> Result<SyncSummary> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    store.sync_jobs(JsonlJobs::new(BufReader::new(file)), authoritative)
}

pub fn sync_jobdisco(store: &mut Store, args: &SyncJobdiscoArgs) -> Result<SyncSummary> {
    let mut cmd = Command::new(&args.executable);
    cmd.arg("job").arg("export");
    if !args.active_only { cmd.arg("--all"); }
    if let Some(status) = &args.status { cmd.arg("--status").arg(status); }
    cmd.arg("--limit").arg(args.limit.to_string());
    cmd.stdout(Stdio::piped()).stderr(Stdio::inherit());

    let mut child = cmd.spawn().with_context(|| format!("launch {}", args.executable.display()))?;
    let stdout = child.stdout.take().context("jobdisco stdout was not piped")?;
    let sync_result = store.sync_jobs(JsonlJobs::new(BufReader::new(stdout)), false);
    let status = child.wait().context("wait for jobdisco export")?;
    let summary = sync_result?;
    if !status.success() {
        anyhow::bail!("jobdisco job export exited with {status}; rows emitted before failure may have been synchronized")
    }
    Ok(summary)
}

pub fn read_profile_import(path: &Path) -> Result<crate::model::ProfileImport> {
    let mut s = String::new();
    File::open(path).with_context(|| format!("open {}", path.display()))?.read_to_string(&mut s)?;
    serde_json::from_str(&s).with_context(|| format!("parse {} as profile JSON", path.display()))
}
