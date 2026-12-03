//! Jobs de render em processo separado (`mozaik render --job <id>`), com estado em
//! `.mozaik/jobs/<id>.json`. O app e o MCP iniciam, acompanham e cancelam pelo mesmo arquivo;
//! o render continua mesmo se quem o iniciou fechar.

use crate::util::{absolute, command, now_secs, work_dir, write_atomic};
use anyhow::{anyhow, bail, Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Running,
    Done,
    Failed,
    Canceled,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub project: String,
    pub preset: String,
    pub status: JobStatus,
    pub stage: String,
    pub progress: f64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    pub started_at: u64,
    pub updated_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<u64>,
}

impl JobStatus {
    pub fn label(self) -> &'static str {
        match self {
            JobStatus::Queued => "na fila",
            JobStatus::Running => "gerando",
            JobStatus::Done => "pronto",
            JobStatus::Failed => "falhou",
            JobStatus::Canceled => "cancelado",
        }
    }
}

impl Job {
    pub fn is_active(&self) -> bool {
        matches!(self.status, JobStatus::Queued | JobStatus::Running)
    }

    pub fn summary(&self) -> String {
        let mut s = format!(
            "job {} [{}] {} {:.0}% — {}: {}",
            self.id,
            self.preset,
            self.status.label(),
            self.progress * 100.0,
            self.stage,
            self.message
        );
        if let Some(o) = &self.output {
            s.push_str(&format!("\nsaída: {o}"));
        }
        if let Some(e) = &self.error {
            s.push_str(&format!("\nerro: {e}"));
        }
        s
    }
}

pub fn jobs_dir(root: &Path) -> PathBuf {
    work_dir(root).join("jobs")
}

fn job_file(root: &Path, id: &str) -> PathBuf {
    jobs_dir(root).join(format!("{id}.json"))
}

pub fn write_job(root: &Path, job: &Job) -> Result<()> {
    write_atomic(&job_file(root, &job.id), serde_json::to_string_pretty(job)?.as_bytes())?;
    Ok(())
}

pub fn read_job(root: &Path, id: &str) -> Result<Job> {
    let text = std::fs::read_to_string(job_file(root, id)).map_err(|_| anyhow!("job não encontrado: {id}"))?;
    let mut job: Job = serde_json::from_str(&text)?;
    refresh(root, &mut job);
    Ok(job)
}

/// Jobs do projeto, mais recentes primeiro.
pub fn list_jobs(root: &Path) -> Vec<Job> {
    let mut v: Vec<Job> = std::fs::read_dir(jobs_dir(root))
        .map(|r| {
            r.filter_map(|e| e.ok())
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                .filter_map(|t| serde_json::from_str::<Job>(&t).ok())
                .collect()
        })
        .unwrap_or_default();
    for j in v.iter_mut() {
        refresh(root, j);
    }
    v.sort_by(|a, b| b.started_at.cmp(&a.started_at).then(b.id.cmp(&a.id)));
    v
}

/// Marca como falho um job "rodando" cujo processo morreu sem avisar.
fn refresh(root: &Path, job: &mut Job) {
    if job.status == JobStatus::Running && now_secs().saturating_sub(job.updated_at) > 20 {
        if let Some(pid) = job.pid {
            if !pid_alive(pid) {
                job.status = JobStatus::Failed;
                job.error = Some("o processo de render terminou inesperadamente".into());
                job.finished_at = Some(now_secs());
                let _ = write_job(root, job);
            }
        }
    }
}

pub fn pid_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        command("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
}

fn new_id() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("{}-{:04x}", t.as_secs(), (t.subsec_nanos() / 1000) & 0xffff)
}

/// Executável da CLI: variável MOZAIK_CLI, ou `mozaik(.exe)` ao lado do executável atual.
pub fn cli_exe() -> Result<PathBuf> {
    if let Ok(p) = std::env::var("MOZAIK_CLI") {
        return Ok(PathBuf::from(p));
    }
    let me = std::env::current_exe()?;
    let dir = me.parent().ok_or_else(|| anyhow!("sem pasta do executável"))?;
    for name in ["mozaik.exe", "mozaik"] {
        let c = dir.join(name);
        if c.exists() {
            return Ok(c);
        }
    }
    bail!("não achei o mozaik.exe ao lado de {} (compile com `cargo build -p mozaik-cli` ou defina MOZAIK_CLI)", me.display())
}

/// Inicia o render num processo destacado e devolve o job.
pub fn start(project_path: &Path, preset: &str) -> Result<Job> {
    let project_path = absolute(project_path);
    let root = crate::store::root_of(&project_path);
    if let Some(j) = list_jobs(&root).into_iter().find(|j| j.is_active() && j.preset == preset) {
        bail!("já existe um render {preset} em andamento: {} ({:.0}%)", j.id, j.progress * 100.0);
    }
    let id = new_id();
    let mut job = Job {
        id: id.clone(),
        project: project_path.display().to_string(),
        preset: preset.into(),
        status: JobStatus::Queued,
        stage: "fila".into(),
        progress: 0.0,
        message: "iniciando".into(),
        output: None,
        error: None,
        pid: None,
        started_at: now_secs(),
        updated_at: now_secs(),
        finished_at: None,
    };
    write_job(&root, &job)?;
    let log = std::fs::File::create(jobs_dir(&root).join(format!("{id}.log")))?;
    let exe = cli_exe()?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("render").arg(&project_path).args(["--preset", preset, "--job", &id]);
    cmd.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    #[cfg(windows)]
    let child = {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let base = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
        // tenta sair do Job Object de quem chamou (o render sobrevive ao fechamento do MCP)
        cmd.creation_flags(base | CREATE_BREAKAWAY_FROM_JOB);
        match cmd.spawn() {
            Ok(c) => c,
            Err(_) => {
                cmd.creation_flags(base);
                cmd.spawn().with_context(|| format!("não consegui iniciar {}", exe.display()))?
            }
        }
    };
    #[cfg(not(windows))]
    let child = cmd.spawn()?;
    job.pid = Some(child.id());
    // o processo filho também grava o pid; só grava aqui se ele ainda não começou
    if let Ok(cur) = read_job(&root, &id) {
        if cur.status == JobStatus::Queued {
            write_job(&root, &job)?;
        }
    }
    Ok(job)
}

pub fn cancel(root: &Path, id: &str) -> Result<Job> {
    let mut job = read_job(root, id)?;
    if !job.is_active() {
        return Ok(job);
    }
    if let Some(pid) = job.pid {
        #[cfg(windows)]
        let _ = command("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).output();
        #[cfg(not(windows))]
        let _ = command("kill").arg(pid.to_string()).output();
    }
    job.status = JobStatus::Canceled;
    job.message = "cancelado".into();
    job.finished_at = Some(now_secs());
    job.updated_at = now_secs();
    write_job(root, &job)?;
    Ok(job)
}

/// Usado pelo processo de render para publicar o progresso (no máximo 2x por segundo).
pub struct JobReporter {
    root: PathBuf,
    job: Mutex<(Job, Instant)>,
}

impl JobReporter {
    pub fn begin(root: &Path, id: &str) -> Result<Self> {
        let mut job = read_job(root, id)?;
        job.status = JobStatus::Running;
        job.pid = Some(std::process::id());
        job.updated_at = now_secs();
        write_job(root, &job)?;
        Ok(Self { root: root.to_path_buf(), job: Mutex::new((job, Instant::now())) })
    }

    pub fn update(&self, stage: &str, progress: f64, message: &str) {
        let mut g = self.job.lock().unwrap();
        g.0.stage = stage.into();
        g.0.progress = progress.max(g.0.progress);
        g.0.message = message.into();
        g.0.updated_at = now_secs();
        if g.1.elapsed().as_millis() >= 500 {
            g.1 = Instant::now();
            let _ = write_job(&self.root, &g.0);
        }
    }

    pub fn finish(&self, result: &Result<PathBuf>) {
        let mut g = self.job.lock().unwrap();
        // se alguém cancelou, não sobrescreve
        if let Ok(cur) = read_job(&self.root, &g.0.id) {
            if cur.status == JobStatus::Canceled {
                return;
            }
        }
        match result {
            Ok(p) => {
                g.0.status = JobStatus::Done;
                g.0.progress = 1.0;
                g.0.stage = "pronto".into();
                g.0.message = "vídeo pronto".into();
                g.0.output = Some(p.display().to_string());
            }
            Err(e) => {
                g.0.status = JobStatus::Failed;
                g.0.error = Some(format!("{e:#}"));
                g.0.message = "falhou".into();
            }
        }
        g.0.finished_at = Some(now_secs());
        g.0.updated_at = now_secs();
        let _ = write_job(&self.root, &g.0);
    }
}
