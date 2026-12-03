//! `mozaik` — linha de comando do Mozaik.

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use mozaik_core::importer::{self, Recipe};
use mozaik_core::jobs::{self, JobReporter};
use mozaik_core::media::Tools;
use mozaik_core::render::{Renderer, PRESETS};
use mozaik_core::{preview, qa, store, util};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "mozaik", version, about = "Mozaik — monta vídeos de storyboard + trilha")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Monta um projeto a partir de uma pasta organizada por seções (ETAPA 0, ETAPA 1...).
    Build {
        folder: PathBuf,
        /// Arquivo do projeto a criar (ex.: festa.mzk; sem extensão, ganha .mzk).
        #[arg(long, short)]
        out: PathBuf,
        /// Receita JSON (fundos por seção, divisões de texto, tela final...).
        #[arg(long)]
        recipe: Option<PathBuf>,
        /// Sobrescreve um projeto existente.
        #[arg(long)]
        force: bool,
    },
    /// Inventário de mídia de uma pasta (--deep confere se os vídeos estão íntegros).
    Scan {
        folder: PathBuf,
        #[arg(long)]
        deep: bool,
        #[arg(long)]
        json: bool,
    },
    /// Duração por seção, total e zonas de música (instantâneo).
    Estimate {
        project: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Erros e alertas do projeto (letra pequena, foto de baixa resolução, vídeo corrompido com --deep).
    Validate {
        project: PathBuf,
        #[arg(long)]
        deep: bool,
    },
    /// Gera (ou confere no cache) todas as telas estáticas.
    Stills { project: PathBuf },
    /// Renderiza o vídeo (no próprio terminal; com --job, atualiza o arquivo do job).
    Render {
        project: PathBuf,
        #[arg(long, default_value = "projetor-1080p")]
        preset: String,
        #[arg(long)]
        job: Option<String>,
    },
    /// Inicia o render em segundo plano e devolve o id do job.
    Start {
        project: PathBuf,
        #[arg(long, default_value = "projetor-1080p")]
        preset: String,
    },
    /// Lista os jobs de render do projeto.
    Jobs { project: PathBuf },
    /// Cancela um job de render.
    Cancel { project: PathBuf, id: String },
    /// Verifica um vídeo pronto (sincronia, silêncios, volume; --deep: telas pretas).
    Qa {
        file: PathBuf,
        #[arg(long)]
        deep: bool,
    },
    /// Envelope de volume do vídeo (confere fades e buracos de silêncio).
    Envelope {
        file: PathBuf,
        #[arg(long, default_value_t = 1.0)]
        step: f64,
        #[arg(long, default_value_t = 0.0)]
        from: f64,
        #[arg(long)]
        to: Option<f64>,
    },
    /// Salva um quadro do vídeo no tempo indicado (s).
    Frame {
        file: PathBuf,
        t: f64,
        #[arg(long, short)]
        out: PathBuf,
    },
    /// Grade de miniaturas: do storyboard (projeto) ou do vídeo pronto (arquivo .mp4).
    Sheet {
        input: PathBuf,
        #[arg(long, short)]
        out: PathBuf,
        /// Vídeo: uma miniatura a cada N segundos.
        #[arg(long, default_value_t = 10.0)]
        every: f64,
        #[arg(long, default_value_t = 8)]
        cols: u32,
    },
    /// JSON Schema do projeto (base do Zod do app e das tools MCP).
    Schema {
        #[arg(long, short)]
        out: Option<PathBuf>,
    },
    /// Apaga o cache de render do projeto.
    CacheClean { project: PathBuf },
    /// Lista os presets de exportação.
    Presets,
}

fn main() {
    if let Err(e) = run() {
        eprintln!("erro: {e:#}");
        std::process::exit(1);
    }
}

fn print_progress(stage: &str, f: f64, msg: &str) {
    eprintln!("[{:>5.1}%] {stage}: {msg}", f * 100.0);
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Build { folder, out, recipe, force } => {
            let out = mozaik_core::util::with_project_ext(&out);
            if out.exists() && !force {
                bail!("{} já existe (use --force para sobrescrever)", out.display());
            }
            let recipe: Recipe = match recipe {
                Some(p) => serde_json::from_str(&std::fs::read_to_string(&p)?)?,
                None => Recipe::default(),
            };
            let tools = Tools::discover()?;
            let mut res = importer::build_from_folder(&folder, &out, &recipe, &tools)?;
            store::save(&out, &mut res.project, None)?;
            for n in &res.notes {
                println!("nota: {n}");
            }
            let n: usize = res.project.sections.iter().map(|s| s.items.len()).sum();
            println!("projeto criado: {} ({} seções, {n} cartões)", out.display(), res.project.sections.len());
            let r = Renderer::open(&out)?;
            print!("{}", r.plan()?.summary());
        }
        Cmd::Scan { folder, deep, json } => {
            let entries = importer::scan(&folder, &Tools::discover()?, deep)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&entries)?);
            } else {
                print_scan(&entries, 0);
            }
        }
        Cmd::Estimate { project, json } => {
            let plan = Renderer::open(&project)?.plan()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&plan)?);
            } else {
                print!("{}", plan.summary());
            }
        }
        Cmd::Validate { project, deep } => {
            let r = Renderer::open(&project)?;
            let issues = qa::review_project(&r, deep)?;
            if issues.is_empty() {
                println!("nenhum problema encontrado");
            }
            for i in &issues {
                println!("{}: {}{}", if i.level == mozaik_core::model::Level::Error { "erro" } else { "aviso" }, i.item_id.as_deref().map(|x| format!("{x}: ")).unwrap_or_default(), i.message);
            }
        }
        Cmd::Stills { project } => {
            let r = Renderer::open(&project)?;
            let stills = r.ensure_stills(&print_progress)?;
            for (_, it) in r.project.items() {
                if let Some(s) = stills.get(&it.id) {
                    let extra = s.font_size.map(|f| format!(" (fonte {f}px)")).unwrap_or_default();
                    println!("{:<32} {}{extra}", it.id, s.path.display());
                }
            }
        }
        Cmd::Render { project, preset, job } => {
            let root = store::root_of(&project);
            let r = Renderer::open(&project)?;
            match job {
                Some(id) => {
                    let rep = JobReporter::begin(&root, &id)?;
                    let res = r.render(&preset, &|s, f, m| {
                        rep.update(s, f, m);
                        print_progress(s, f, m);
                    });
                    rep.finish(&res);
                    let out = res?;
                    println!("pronto: {}", out.display());
                }
                None => {
                    let t0 = std::time::Instant::now();
                    let out = r.render(&preset, &print_progress)?;
                    println!("pronto: {} ({:.0}s)", out.display(), t0.elapsed().as_secs_f64());
                }
            }
        }
        Cmd::Start { project, preset } => {
            let job = jobs::start(&project, &preset)?;
            println!("{}", job.id);
        }
        Cmd::Jobs { project } => {
            for j in jobs::list_jobs(&store::root_of(&project)) {
                println!("{}", j.summary());
            }
        }
        Cmd::Cancel { project, id } => {
            let j = jobs::cancel(&store::root_of(&project), &id)?;
            println!("{}", j.summary());
        }
        Cmd::Qa { file, deep } => {
            let rep = qa::check_file(&Tools::discover()?, &file, deep)?;
            print!("{}", rep.summary());
            if !rep.ok {
                std::process::exit(2);
            }
        }
        Cmd::Envelope { file, step, from, to } => {
            let env = preview::audio_envelope(&Tools::discover()?, &file, step, from, to)?;
            println!("{}", preview::envelope_text(&env));
        }
        Cmd::Frame { file, t, out } => {
            let bytes = preview::frame_at(&Tools::discover()?, &file, t, 1920)?;
            std::fs::write(&out, bytes)?;
            println!("{}", out.display());
        }
        Cmd::Sheet { input, out, every, cols } => {
            let bytes = if is_project(&input) {
                let r = Renderer::open(&input)?;
                preview::storyboard_sheet(&r, 0, usize::MAX, cols)?
            } else {
                preview::video_sheet(&Tools::discover()?, &input, every, 0.0, None, cols)?.0
            };
            std::fs::write(&out, bytes)?;
            println!("{}", out.display());
        }
        Cmd::Schema { out } => {
            let s = serde_json::to_string_pretty(&mozaik_core::project_json_schema())?;
            match out {
                Some(p) => std::fs::write(p, s)?,
                None => println!("{s}"),
            }
        }
        Cmd::CacheClean { project } => {
            let dir = util::work_dir(&store::root_of(&project)).join("cache");
            if dir.exists() {
                std::fs::remove_dir_all(&dir)?;
            }
            println!("cache apagado: {}", dir.display());
        }
        Cmd::Presets => {
            for (id, desc) in PRESETS {
                println!("{id:<16} {desc}");
            }
        }
    }
    Ok(())
}

fn is_project(p: &Path) -> bool {
    mozaik_core::util::is_project_file(p)
}

fn print_scan(entries: &[importer::ScanEntry], depth: usize) {
    for e in entries {
        let pad = "  ".repeat(depth);
        let mut info = vec![e.kind.clone()];
        if let (Some(w), Some(h)) = (e.width, e.height) {
            info.push(format!("{w}x{h}"));
        }
        if let Some(d) = e.duration {
            info.push(format!("{d:.1}s"));
        }
        if let Some(p) = &e.paragraphs {
            info.push(format!("{} parágrafos", p.len()));
        }
        if !e.children.is_empty() {
            info.push(format!("{} arquivos", e.children.len()));
        }
        println!("{pad}{}  [{}]", e.path, info.join(", "));
        for p in &e.problems {
            println!("{pad}  ⚠ {p}");
        }
        if depth == 0 && e.children.len() > 12 {
            let problems: Vec<_> = e.children.iter().filter(|c| !c.problems.is_empty()).cloned().collect();
            print_scan(&problems, depth + 1);
        } else {
            print_scan(&e.children, depth + 1);
        }
    }
}
