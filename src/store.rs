use crate::model::{CandidateFact, CandidateFactInput, FactKind, Feedback, JobRecord, Profile, ProfileImport, RankingPolicy, RankedJob};
use anyhow::{Context, Result};
use chrono::Utc;
use directories::ProjectDirs;
use rusqlite::{params, Connection, OptionalExtension};
use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub db_path: PathBuf,
    pub model_cache_dir: PathBuf,
}

impl AppPaths {
    pub fn discover(home: Option<&Path>) -> Result<Self> {
        let (data_dir, cache_dir) = if let Some(home) = home {
            (home.to_path_buf(), home.join("cache"))
        } else {
            let dirs = ProjectDirs::from("dev", "jobmatch", "jobmatch")
                .context("could not determine platform data directories")?;
            (dirs.data_dir().to_path_buf(), dirs.cache_dir().to_path_buf())
        };
        let db_path = data_dir.join("jobmatch.sqlite");
        let model_cache_dir = cache_dir.join("models");
        std::fs::create_dir_all(&data_dir)?;
        std::fs::create_dir_all(&cache_dir)?;
        std::fs::create_dir_all(&model_cache_dir)?;
        Ok(Self { data_dir, cache_dir, db_path, model_cache_dir })
    }
}

pub struct Store {
    conn: Connection,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SyncSummary {
    pub seen: usize,
    pub inserted: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub marked_inactive: usize,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
        let conn = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(r#"
CREATE TABLE IF NOT EXISTS profiles (
  name TEXT PRIMARY KEY,
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS facts (
  id TEXT PRIMARY KEY,
  profile TEXT NOT NULL REFERENCES profiles(name) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  text TEXT NOT NULL,
  weight REAL NOT NULL,
  confidence REAL NOT NULL,
  source TEXT NOT NULL,
  tags_json TEXT NOT NULL DEFAULT '[]',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS facts_profile_kind ON facts(profile, kind);

CREATE TABLE IF NOT EXISTS jobs (
  id TEXT PRIMARY KEY,
  tenant_id TEXT NOT NULL DEFAULT '',
  ats_json TEXT NOT NULL DEFAULT 'null',
  tenant_key TEXT NOT NULL DEFAULT '',
  external_id TEXT NOT NULL DEFAULT '',
  canonical_url TEXT NOT NULL,
  apply_url TEXT NOT NULL DEFAULT '',
  company TEXT NOT NULL DEFAULT '',
  title TEXT NOT NULL DEFAULT '',
  description TEXT NOT NULL DEFAULT '',
  location TEXT,
  remote INTEGER,
  department TEXT,
  employment_type TEXT,
  compensation TEXT,
  published_at TEXT,
  active INTEGER NOT NULL DEFAULT 1,
  status_json TEXT NOT NULL DEFAULT '"new"',
  tags_json TEXT NOT NULL DEFAULT '[]',
  notes TEXT,
  raw_json TEXT NOT NULL DEFAULT 'null',
  content_hash TEXT NOT NULL,
  last_synced_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS jobs_active_status ON jobs(active, status_json);
CREATE INDEX IF NOT EXISTS jobs_content_hash ON jobs(content_hash);

CREATE VIRTUAL TABLE IF NOT EXISTS jobs_fts USING fts5(
  job_id UNINDEXED,
  title,
  company,
  description,
  location,
  department,
  tokenize='unicode61 remove_diacritics 2'
);

CREATE TABLE IF NOT EXISTS embeddings (
  kind TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  model TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  dims INTEGER NOT NULL,
  vector BLOB NOT NULL,
  updated_at TEXT NOT NULL,
  PRIMARY KEY(kind, entity_id, model)
);
CREATE INDEX IF NOT EXISTS embeddings_model_kind ON embeddings(model, kind);

CREATE TABLE IF NOT EXISTS feedback (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id TEXT NOT NULL,
  profile TEXT NOT NULL,
  outcome TEXT NOT NULL,
  reason TEXT,
  metadata_json TEXT NOT NULL DEFAULT 'null',
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS feedback_profile_created ON feedback(profile, created_at DESC);

CREATE TABLE IF NOT EXISTS policies (
  name TEXT PRIMARY KEY,
  policy_json TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS public_classifications (
  cache_key TEXT PRIMARY KEY,
  result_json TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS score_runs (
  id TEXT PRIMARY KEY,
  profile TEXT NOT NULL,
  model TEXT NOT NULL,
  reranker TEXT,
  policy TEXT NOT NULL,
  options_json TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS job_scores (
  run_id TEXT NOT NULL REFERENCES score_runs(id) ON DELETE CASCADE,
  job_id TEXT NOT NULL,
  rank INTEGER NOT NULL,
  score REAL NOT NULL,
  result_json TEXT NOT NULL,
  PRIMARY KEY(run_id, job_id)
);
"#)?;
        Ok(())
    }

    pub fn ensure_default_profile(&self) -> Result<()> {
        if self.get_profile("default")?.is_none() {
            self.create_profile("default")?;
        }
        Ok(())
    }

    pub fn create_profile(&self, name: &str) -> Result<Profile> {
        let now = Utc::now();
        self.conn.execute(
            "INSERT INTO profiles(name,metadata_json,created_at,updated_at) VALUES(?1,'{}',?2,?2)
             ON CONFLICT(name) DO UPDATE SET updated_at=excluded.updated_at",
            params![name, now.to_rfc3339()],
        )?;
        self.get_profile(name)?.context("profile missing after creation")
    }

    pub fn get_profile(&self, name: &str) -> Result<Option<Profile>> {
        self.conn.query_row(
            "SELECT name,metadata_json,created_at,updated_at FROM profiles WHERE name=?1",
            [name],
            |r| {
                let metadata: String = r.get(1)?;
                let created: String = r.get(2)?;
                let updated: String = r.get(3)?;
                Ok(Profile {
                    name: r.get(0)?,
                    metadata: serde_json::from_str(&metadata).unwrap_or(serde_json::Value::Null),
                    created_at: chrono::DateTime::parse_from_rfc3339(&created).unwrap().with_timezone(&Utc),
                    updated_at: chrono::DateTime::parse_from_rfc3339(&updated).unwrap().with_timezone(&Utc),
                })
            },
        ).optional().map_err(anyhow::Error::from)
    }

    pub fn list_profiles(&self) -> Result<Vec<Profile>> {
        let mut stmt = self.conn.prepare("SELECT name,metadata_json,created_at,updated_at FROM profiles ORDER BY name")?;
        let rows = stmt.query_map([], |r| {
            let metadata: String = r.get(1)?;
            let created: String = r.get(2)?;
            let updated: String = r.get(3)?;
            Ok(Profile {
                name: r.get(0)?,
                metadata: serde_json::from_str(&metadata).unwrap_or(serde_json::Value::Null),
                created_at: chrono::DateTime::parse_from_rfc3339(&created).unwrap().with_timezone(&Utc),
                updated_at: chrono::DateTime::parse_from_rfc3339(&updated).unwrap().with_timezone(&Utc),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn delete_profile(&self, name: &str) -> Result<usize> {
        self.conn.execute(
            "DELETE FROM embeddings WHERE kind='fact' AND entity_id IN (SELECT id FROM facts WHERE profile=?1)",
            [name],
        )?;
        Ok(self.conn.execute("DELETE FROM profiles WHERE name=?1", [name])?)
    }

    pub fn import_profile(&mut self, name: &str, import: ProfileImport, replace: bool) -> Result<Profile> {
        let tx = self.conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO profiles(name,metadata_json,created_at,updated_at) VALUES(?1,?2,?3,?3)
             ON CONFLICT(name) DO UPDATE SET metadata_json=excluded.metadata_json, updated_at=excluded.updated_at",
            params![name, serde_json::to_string(&import.metadata)?, now],
        )?;
        if replace {
            tx.execute("DELETE FROM embeddings WHERE kind='fact' AND entity_id IN (SELECT id FROM facts WHERE profile=?1)", [name])?;
            tx.execute("DELETE FROM facts WHERE profile=?1", [name])?;
        }
        for input in import.facts {
            let id = input.id.unwrap_or_else(|| format!("fact_{}", Uuid::new_v4().simple()));
            let weight = input.weight.unwrap_or(input.kind.default_weight());
            tx.execute(
                "INSERT INTO facts(id,profile,kind,text,weight,confidence,source,tags_json,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)
                 ON CONFLICT(id) DO UPDATE SET profile=excluded.profile,kind=excluded.kind,text=excluded.text,weight=excluded.weight,confidence=excluded.confidence,source=excluded.source,tags_json=excluded.tags_json,updated_at=excluded.updated_at",
                params![id, name, input.kind.as_str(), input.text, weight, input.confidence.unwrap_or(1.0), input.source.unwrap_or_else(|| "import".into()), serde_json::to_string(&input.tags)?, now],
            )?;
        }
        tx.commit()?;
        self.get_profile(name)?.context("profile missing after import")
    }

    pub fn add_fact(&self, profile: &str, input: CandidateFactInput) -> Result<CandidateFact> {
        self.get_profile(profile)?.with_context(|| format!("profile '{profile}' does not exist"))?;
        let now = Utc::now();
        let id = input.id.unwrap_or_else(|| format!("fact_{}", Uuid::new_v4().simple()));
        let weight = input.weight.unwrap_or(input.kind.default_weight());
        self.conn.execute(
            "INSERT INTO facts(id,profile,kind,text,weight,confidence,source,tags_json,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
            params![id, profile, input.kind.as_str(), input.text, weight, input.confidence.unwrap_or(1.0), input.source.unwrap_or_else(|| "manual".into()), serde_json::to_string(&input.tags)?, now.to_rfc3339()],
        )?;
        self.get_fact(&id)?.context("fact missing after insert")
    }

    pub fn get_fact(&self, id: &str) -> Result<Option<CandidateFact>> {
        self.conn.query_row(
            "SELECT id,profile,kind,text,weight,confidence,source,tags_json,created_at,updated_at FROM facts WHERE id=?1",
            [id], row_to_fact,
        ).optional().map_err(anyhow::Error::from)
    }

    pub fn list_facts(&self, profile: &str, kind: Option<FactKind>) -> Result<Vec<CandidateFact>> {
        let (sql, kind_string) = if let Some(k) = kind {
            ("SELECT id,profile,kind,text,weight,confidence,source,tags_json,created_at,updated_at FROM facts WHERE profile=?1 AND kind=?2 ORDER BY kind, created_at", Some(k.as_str().to_string()))
        } else {
            ("SELECT id,profile,kind,text,weight,confidence,source,tags_json,created_at,updated_at FROM facts WHERE profile=?1 ORDER BY kind, created_at", None)
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = if let Some(kind) = kind_string {
            stmt.query_map(params![profile, kind], row_to_fact)?.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            stmt.query_map([profile], row_to_fact)?.collect::<rusqlite::Result<Vec<_>>>()?
        };
        Ok(rows)
    }

    pub fn remove_facts(&self, ids: &[String]) -> Result<usize> {
        let mut removed = 0;
        for id in ids {
            removed += self.conn.execute("DELETE FROM facts WHERE id=?1", [id])?;
            self.conn.execute("DELETE FROM embeddings WHERE kind='fact' AND entity_id=?1", [id])?;
        }
        Ok(removed)
    }

    pub fn sync_jobs<I>(&mut self, jobs: I, authoritative: bool) -> Result<SyncSummary>
    where
        I: IntoIterator<Item = Result<JobRecord>>,
    {
        let tx = self.conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        let mut summary = SyncSummary { seen: 0, inserted: 0, updated: 0, unchanged: 0, marked_inactive: 0 };
        let mut seen = HashSet::new();

        for job in jobs {
            let job = job?;
            summary.seen += 1;
            seen.insert(job.id.clone());
            let content_hash = job.stable_content_hash();
            let old: Option<String> = tx.query_row("SELECT content_hash FROM jobs WHERE id=?1", [&job.id], |r| r.get(0)).optional()?;
            match old.as_deref() {
                None => summary.inserted += 1,
                Some(v) if v == content_hash => summary.unchanged += 1,
                Some(_) => summary.updated += 1,
            }
            tx.execute(
                r#"INSERT INTO jobs(id,tenant_id,ats_json,tenant_key,external_id,canonical_url,apply_url,company,title,description,location,remote,department,employment_type,compensation,published_at,active,status_json,tags_json,notes,raw_json,content_hash,last_synced_at)
                   VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23)
                   ON CONFLICT(id) DO UPDATE SET tenant_id=excluded.tenant_id,ats_json=excluded.ats_json,tenant_key=excluded.tenant_key,external_id=excluded.external_id,canonical_url=excluded.canonical_url,apply_url=excluded.apply_url,company=excluded.company,title=excluded.title,description=excluded.description,location=excluded.location,remote=excluded.remote,department=excluded.department,employment_type=excluded.employment_type,compensation=excluded.compensation,published_at=excluded.published_at,active=excluded.active,status_json=excluded.status_json,tags_json=excluded.tags_json,notes=excluded.notes,raw_json=excluded.raw_json,content_hash=excluded.content_hash,last_synced_at=excluded.last_synced_at"#,
                params![job.id,job.tenant_id,serde_json::to_string(&job.ats)?,job.tenant_key,job.external_id,job.canonical_url,job.apply_url,job.company,job.title,job.description,job.location,job.remote.map(|v| if v { 1i64 } else { 0i64 }),job.department,job.employment_type,job.compensation,job.published_at,if job.active { 1i64 } else { 0i64 },serde_json::to_string(&job.status)?,serde_json::to_string(&job.tags)?,job.notes,serde_json::to_string(&job.raw)?,content_hash,now],
            )?;
            tx.execute("DELETE FROM jobs_fts WHERE job_id=?1", [&job.id])?;
            tx.execute(
                "INSERT INTO jobs_fts(job_id,title,company,description,location,department) VALUES(?1,?2,?3,?4,?5,?6)",
                params![job.id,job.title,job.company,job.description,job.location,job.department],
            )?;
        }

        if authoritative {
            let ids: Vec<String> = {
                let mut stmt = tx.prepare("SELECT id FROM jobs WHERE active=1")?;
                stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?
            };
            for id in ids {
                if !seen.contains(&id) {
                    summary.marked_inactive += tx.execute("UPDATE jobs SET active=0,last_synced_at=?2 WHERE id=?1", params![id, now])?;
                }
            }
        }
        tx.commit()?;
        Ok(summary)
    }

    pub fn get_job(&self, id: &str) -> Result<Option<JobRecord>> {
        self.conn.query_row(
            "SELECT id,tenant_id,ats_json,tenant_key,external_id,canonical_url,apply_url,company,title,description,location,remote,department,employment_type,compensation,published_at,active,status_json,tags_json,notes,raw_json,content_hash FROM jobs WHERE id=?1",
            [id], row_to_job,
        ).optional().map_err(anyhow::Error::from)
    }

    pub fn public_classification(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let value: Option<String> = self.conn.query_row(
            "SELECT result_json FROM public_classifications WHERE cache_key=?1",
            [key], |r| r.get(0)).optional()?;
        value.map(|s| serde_json::from_str(&s).map_err(anyhow::Error::from)).transpose()
    }

    pub fn put_public_classification(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO public_classifications(cache_key,result_json,created_at) VALUES(?1,?2,?3)",
            params![key,serde_json::to_string(value)?,Utc::now().to_rfc3339()])?;
        Ok(())
    }

    pub fn jobs_for_index(&self, model: &str, force: bool, limit: usize) -> Result<Vec<JobRecord>> {
        let sql = if force {
            "SELECT id,tenant_id,ats_json,tenant_key,external_id,canonical_url,apply_url,company,title,description,location,remote,department,employment_type,compensation,published_at,active,status_json,tags_json,notes,raw_json,content_hash FROM jobs WHERE active=1 ORDER BY id"
        } else {
            "SELECT j.id,j.tenant_id,j.ats_json,j.tenant_key,j.external_id,j.canonical_url,j.apply_url,j.company,j.title,j.description,j.location,j.remote,j.department,j.employment_type,j.compensation,j.published_at,j.active,j.status_json,j.tags_json,j.notes,j.raw_json,j.content_hash FROM jobs j LEFT JOIN embeddings e ON e.kind='job' AND e.entity_id=j.id AND e.model=?1 WHERE j.active=1 AND (e.entity_id IS NULL OR e.content_hash != j.content_hash) ORDER BY j.id"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let mut jobs = if force {
            stmt.query_map([], row_to_job)?.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            stmt.query_map([model], row_to_job)?.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if limit > 0 && jobs.len() > limit { jobs.truncate(limit); }
        Ok(jobs)
    }

    pub fn put_embedding(&self, kind: &str, entity_id: &str, model: &str, content_hash: &str, vector: &[f32]) -> Result<()> {
        let blob = f32_to_blob(vector);
        self.conn.execute(
            "INSERT INTO embeddings(kind,entity_id,model,content_hash,dims,vector,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(kind,entity_id,model) DO UPDATE SET content_hash=excluded.content_hash,dims=excluded.dims,vector=excluded.vector,updated_at=excluded.updated_at",
            params![kind, entity_id, model, content_hash, vector.len() as i64, blob, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn get_embedding(&self, kind: &str, entity_id: &str, model: &str) -> Result<Option<Vec<f32>>> {
        let blob: Option<Vec<u8>> = self.conn.query_row(
            "SELECT vector FROM embeddings WHERE kind=?1 AND entity_id=?2 AND model=?3",
            params![kind,entity_id,model],
            |r| r.get(0),
        ).optional()?;
        Ok(blob.map(|b| blob_to_f32(&b)))
    }

    pub fn all_job_embeddings(&self, model: &str, include_inactive: bool, status: Option<&str>) -> Result<Vec<(String, Vec<f32>)>> {
        let mut sql = String::from("SELECT e.entity_id,e.vector FROM embeddings e JOIN jobs j ON j.id=e.entity_id WHERE e.kind='job' AND e.model=?1");
        if !include_inactive { sql.push_str(" AND j.active=1"); }
        if status.is_some() { sql.push_str(" AND json_extract(j.status_json,'$')=?2"); }
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = if let Some(status) = status {
            stmt.query_map(params![model,status], |r| { let id:String=r.get(0)?; let b:Vec<u8>=r.get(1)?; Ok((id,blob_to_f32(&b))) })?.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            stmt.query_map([model], |r| { let id:String=r.get(0)?; let b:Vec<u8>=r.get(1)?; Ok((id,blob_to_f32(&b))) })?.collect::<rusqlite::Result<Vec<_>>>()?
        };
        Ok(rows)
    }

    pub fn lexical_candidates(&self, query: &str, limit: usize, include_inactive: bool, status: Option<&str>) -> Result<Vec<(String, f32)>> {
        if query.trim().is_empty() { return Ok(Vec::new()); }
        let mut sql = String::from(
            "SELECT f.job_id,bm25(jobs_fts,0.0,4.0,1.0,1.0,0.5,0.5) AS rank FROM jobs_fts f JOIN jobs j ON j.id=f.job_id WHERE jobs_fts MATCH ?1"
        );
        if !include_inactive { sql.push_str(" AND j.active=1"); }
        if status.is_some() { sql.push_str(" AND json_extract(j.status_json,'$')=?3"); }
        sql.push_str(" ORDER BY rank LIMIT ?2");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows: Vec<(String,f64)> = if let Some(status) = status {
            stmt.query_map(params![query,limit as i64,status], |r| Ok((r.get(0)?,r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            stmt.query_map(params![query,limit as i64], |r| Ok((r.get(0)?,r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?
        };
        // FTS5 bm25 is better when numerically smaller. Rank position is more stable than raw score.
        Ok(rows.into_iter().enumerate().map(|(i,(id,_))| (id, 1.0 / (60.0 + i as f32))).collect())
    }

    pub fn fetch_jobs(&self, ids: &[String]) -> Result<HashMap<String, JobRecord>> {
        let mut out = HashMap::new();
        for id in ids {
            if let Some(job) = self.get_job(id)? { out.insert(id.clone(), job); }
        }
        Ok(out)
    }

    pub fn put_policy(&self, policy: &RankingPolicy) -> Result<()> {
        self.conn.execute(
            "INSERT INTO policies(name,policy_json,updated_at) VALUES(?1,?2,?3) ON CONFLICT(name) DO UPDATE SET policy_json=excluded.policy_json,updated_at=excluded.updated_at",
            params![policy.name,serde_json::to_string(policy)?,Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn get_policy(&self, name: &str) -> Result<Option<RankingPolicy>> {
        if name == "default" || name == "default-v1" { return Ok(Some(RankingPolicy::default())); }
        let json: Option<String> = self.conn.query_row("SELECT policy_json FROM policies WHERE name=?1", [name], |r| r.get(0)).optional()?;
        match json {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn list_policies(&self) -> Result<Vec<RankingPolicy>> {
        let mut out = vec![RankingPolicy::default()];
        let mut stmt = self.conn.prepare("SELECT policy_json FROM policies ORDER BY name")?;
        let rows = stmt.query_map([], |r| r.get::<_,String>(0))?;
        for row in rows {
            if let Ok(p) = serde_json::from_str::<RankingPolicy>(&row?) { out.push(p); }
        }
        Ok(out)
    }

    pub fn add_feedback(&self, feedback: &Feedback) -> Result<()> {
        self.conn.execute(
            "INSERT INTO feedback(job_id,profile,outcome,reason,metadata_json,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
            params![feedback.job_id,feedback.profile,feedback.outcome,feedback.reason,serde_json::to_string(&feedback.metadata)?,feedback.created_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn list_feedback(&self, profile: &str, limit: usize) -> Result<Vec<Feedback>> {
        let mut stmt = self.conn.prepare("SELECT job_id,profile,outcome,reason,metadata_json,created_at FROM feedback WHERE profile=?1 ORDER BY created_at DESC LIMIT ?2")?;
        let rows = stmt.query_map(params![profile,limit as i64], |r| {
            let metadata:String=r.get(4)?; let created:String=r.get(5)?;
            Ok(Feedback{job_id:r.get(0)?,profile:r.get(1)?,outcome:r.get(2)?,reason:r.get(3)?,metadata:serde_json::from_str(&metadata).unwrap_or_default(),created_at:chrono::DateTime::parse_from_rfc3339(&created).unwrap().with_timezone(&Utc)})
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn save_run(&mut self, profile: &str, model: &str, reranker: Option<&str>, policy: &str, options: serde_json::Value, results: &[RankedJob]) -> Result<String> {
        let run_id = format!("run_{}", Uuid::new_v4().simple());
        let tx = self.conn.transaction()?;
        tx.execute("INSERT INTO score_runs(id,profile,model,reranker,policy,options_json,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)", params![run_id,profile,model,reranker,policy,serde_json::to_string(&options)?,Utc::now().to_rfc3339()])?;
        for (rank, result) in results.iter().enumerate() {
            tx.execute("INSERT INTO job_scores(run_id,job_id,rank,score,result_json) VALUES(?1,?2,?3,?4,?5)", params![run_id,result.job_id,rank as i64 + 1,result.rank_score,serde_json::to_string(result)?])?;
        }
        tx.commit()?;
        Ok(run_id)
    }

    pub fn stats(&self) -> Result<serde_json::Value> {
        let profiles:i64=self.conn.query_row("SELECT count(*) FROM profiles",[],|r|r.get(0))?;
        let facts:i64=self.conn.query_row("SELECT count(*) FROM facts",[],|r|r.get(0))?;
        let jobs:i64=self.conn.query_row("SELECT count(*) FROM jobs",[],|r|r.get(0))?;
        let active_jobs:i64=self.conn.query_row("SELECT count(*) FROM jobs WHERE active=1",[],|r|r.get(0))?;
        let embeddings:i64=self.conn.query_row("SELECT count(*) FROM embeddings",[],|r|r.get(0))?;
        let feedback:i64=self.conn.query_row("SELECT count(*) FROM feedback",[],|r|r.get(0))?;
        Ok(serde_json::json!({"profiles":profiles,"facts":facts,"jobs":jobs,"active_jobs":active_jobs,"embeddings":embeddings,"feedback":feedback}))
    }
}

fn row_to_fact(r: &rusqlite::Row<'_>) -> rusqlite::Result<CandidateFact> {
    let kind:String=r.get(2)?; let tags:String=r.get(7)?; let created:String=r.get(8)?; let updated:String=r.get(9)?;
    Ok(CandidateFact {
        id:r.get(0)?, profile:r.get(1)?, kind:kind.parse().unwrap_or(FactKind::Other), text:r.get(3)?, weight:r.get(4)?, confidence:r.get(5)?, source:r.get(6)?,
        tags:serde_json::from_str(&tags).unwrap_or_default(),
        created_at:chrono::DateTime::parse_from_rfc3339(&created).unwrap().with_timezone(&Utc),
        updated_at:chrono::DateTime::parse_from_rfc3339(&updated).unwrap().with_timezone(&Utc),
    })
}

fn row_to_job(r: &rusqlite::Row<'_>) -> rusqlite::Result<JobRecord> {
    let ats:String=r.get(2)?; let status:String=r.get(17)?; let tags:String=r.get(18)?; let raw:String=r.get(20)?;
    Ok(JobRecord {
        id:r.get(0)?, tenant_id:r.get(1)?, ats:serde_json::from_str(&ats).unwrap_or_default(), tenant_key:r.get(3)?, external_id:r.get(4)?, canonical_url:r.get(5)?, apply_url:r.get(6)?, company:r.get(7)?, title:r.get(8)?, description:r.get(9)?, location:r.get(10)?, remote:r.get::<_,Option<i64>>(11)?.map(|v|v!=0), department:r.get(12)?, employment_type:r.get(13)?, compensation:r.get(14)?, published_at:r.get(15)?, active:r.get::<_,i64>(16)?!=0, status:serde_json::from_str(&status).unwrap_or_default(), tags:serde_json::from_str(&tags).unwrap_or_default(), notes:r.get(19)?, raw:serde_json::from_str(&raw).unwrap_or_default(), content_hash:r.get(21)?,
    })
}

pub fn f32_to_blob(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len()*4);
    for x in v { out.extend_from_slice(&x.to_le_bytes()); }
    out
}

pub fn blob_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0],c[1],c[2],c[3]])).collect()
}
