//! Backend do app: comandos Tauri sobre o mozaik-core.

use mozaik_core::importer::{self, Recipe};
use mozaik_core::jobs::{self, Job};
use mozaik_core::media::Tools;
use mozaik_core::model::{Issue, Item, Project};
use mozaik_core::render::{Renderer, PRESETS};
use mozaik_core::resolve::Plan;
use mozaik_core::{preview, qa, store};
use notify::{RecursiveMode, Watcher};
use serde::Serialize;
use anyhow::Context;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct AppState {
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectView {
    path: String,
    root: String,
    project: Project,
    plan: Option<Plan>,
    plan_error: Option<String>,
    issues: Vec<Issue>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewOut {
    path: String,
    thumb: String,
    font_size: Option<u32>,
    source_size: Option<(u32, u32)>,
}

type Res<T> = Result<T, String>;

fn e(err: impl std::fmt::Display) -> String {
    err.to_string()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(e)?.map_err(|err| format!("{err:#}"))
}

fn view(path: &Path) -> anyhow::Result<ProjectView> {
    let project = store::load(path)?;
    let root = store::root_of(path);
    let issues = project.validate(&root);
    let (plan, plan_error) = match Renderer::new(project.clone(), path).and_then(|r| r.plan()) {
        Ok(p) => (Some(p), None),
        Err(err) => (None, Some(format!("{err:#}"))),
    };
    Ok(ProjectView {
        path: path.display().to_string(),
        root: root.display().to_string(),
        project,
        plan,
        plan_error,
        issues,
    })
}

#[tauri::command]
async fn open_project(path: String) -> Res<ProjectView> {
    blocking(move || view(Path::new(&path))).await
}

/// Grava o projeto editado no app (recusa se outra pessoa/MCP gravou no meio).
#[tauri::command]
async fn save_project(path: String, project: Project, expected_revision: u64) -> Res<ProjectView> {
    blocking(move || {
        let mut p = project;
        store::save(Path::new(&path), &mut p, Some(expected_revision))?;
        view(Path::new(&path))
    })
    .await
}

/// Plano (durações) de um projeto ainda não salvo.
#[tauri::command]
async fn estimate(path: String, project: Project) -> Res<Plan> {
    blocking(move || Renderer::new(project, Path::new(&path))?.plan()).await
}

/// Imagem de um item. Recebe o item atual do editor (pode não estar salvo).
/// Miniatura (360 px) ao lado da imagem cheia; o storyboard não precisa decodificar 1080p por cartão.
fn thumbnail(full: &Path) -> anyhow::Result<String> {
    let mut name = full.file_name().unwrap_or_default().to_os_string();
    name.push(".thumb.jpg");
    let thumb = full.with_file_name(name);
    if !thumb.exists() {
        let bytes = mozaik_core::imaging::thumbnail_jpeg(full, 360)?;
        mozaik_core::util::write_atomic(&thumb, &bytes)?;
    }
    Ok(thumb.display().to_string())
}

#[tauri::command]
async fn item_preview(path: String, project: Project, item: Item) -> Res<PreviewOut> {
    blocking(move || {
        let r = Renderer::new(project, Path::new(&path))?;
        if item.kind == mozaik_core::model::ItemType::Video {
            let p = preview::item_image(&r, &item)?;
            let thumb = thumbnail(&p)?;
            return Ok(PreviewOut { path: p.display().to_string(), thumb, font_size: None, source_size: None });
        }
        let s = r.ensure_still(&item)?;
        let thumb = thumbnail(&s.path)?;
        Ok(PreviewOut { path: s.path.display().to_string(), thumb, font_size: s.font_size, source_size: s.source_size })
    })
    .await
}

#[tauri::command]
async fn review(path: String, deep: bool) -> Res<Vec<Issue>> {
    blocking(move || qa::review_project(&Renderer::open(Path::new(&path))?, deep)).await
}

#[tauri::command]
async fn build_project(folder: String, project_path: String, recipe_path: Option<String>, overwrite: bool) -> Res<ProjectView> {
    blocking(move || {
        let out = PathBuf::from(&project_path);
        if out.exists() && !overwrite {
            anyhow::bail!("{} já existe", out.display());
        }
        let recipe: Recipe = match recipe_path.filter(|p| !p.trim().is_empty()) {
            Some(p) => {
                let text = std::fs::read_to_string(&p).with_context(|| format!("lendo a receita {p}"))?;
                serde_json::from_str(&text).with_context(|| format!("receita inválida: {p}"))?
            }
            None => Recipe::default(),
        };
        let mut res = importer::build_from_folder(Path::new(&folder), &out, &recipe, &Tools::discover()?)?;
        store::save(&out, &mut res.project, None)?;
        view(&out)
    })
    .await
}

#[tauri::command]
fn presets() -> Vec<(String, String)> {
    PRESETS.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

#[tauri::command]
async fn start_render(path: String, preset: String) -> Res<Job> {
    blocking(move || jobs::start(Path::new(&path), &preset)).await
}

#[tauri::command]
async fn list_jobs(path: String) -> Res<Vec<Job>> {
    blocking(move || Ok(jobs::list_jobs(&store::root_of(Path::new(&path))))).await
}

#[tauri::command]
async fn cancel_job(path: String, id: String) -> Res<Job> {
    blocking(move || jobs::cancel(&store::root_of(Path::new(&path)), &id)).await
}

/// Mostra o arquivo no Explorer.
#[tauri::command]
fn reveal(path: String) -> Res<()> {
    std::process::Command::new("explorer.exe").arg(format!("/select,{}", path.replace('/', "\\"))).spawn().map_err(e)?;
    Ok(())
}

/// Observa o arquivo do projeto e avisa o front quando ele muda no disco (ex.: edição pelo MCP).
#[tauri::command]
fn watch_project(app: AppHandle, state: State<'_, AppState>, path: String) -> Res<()> {
    let file = PathBuf::from(&path);
    let name = file.file_name().map(|n| n.to_os_string()).ok_or("caminho inválido")?;
    let dir = file.parent().ok_or("caminho inválido")?.to_path_buf();
    let target = path.clone();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res {
            if ev.paths.iter().any(|p| p.file_name() == Some(name.as_os_str())) {
                let rev = store::current_revision(Path::new(&target)).unwrap_or(0);
                let _ = app.emit("project-changed", serde_json::json!({ "path": target, "revision": rev }));
            }
        }
    })
    .map_err(e)?;
    watcher.watch(&dir, RecursiveMode::NonRecursive).map_err(e)?;
    *state.watcher.lock().unwrap() = Some(watcher);
    Ok(())
}

/// Primeiro argumento que é um projeto existente (`mozaik-app.exe festa.mzk`, duplo clique ou "Abrir com").
fn project_arg(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().skip(1).find(|a| mozaik_core::util::is_project_file(Path::new(a)) && Path::new(a).is_file())
}

/// Projeto passado na linha de comando ao abrir o app.
#[tauri::command]
fn initial_project() -> Option<String> {
    project_arg(std::env::args())
}

/// Em desenvolvimento o mozaik.exe fica em target/release; o job de render precisa dele.
fn locate_cli() {
    if std::env::var_os("MOZAIK_CLI").is_some() {
        return;
    }
    if let Ok(me) = std::env::current_exe() {
        let dir = me.parent().unwrap_or(Path::new("."));
        for cand in [dir.join("mozaik.exe"), dir.join("..").join("release").join("mozaik.exe")] {
            if cand.exists() {
                std::env::set_var("MOZAIK_CLI", cand);
                return;
            }
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    locate_cli();
    tauri::Builder::default()
        // um app só: abrir outro .mzk com o Mozaik aberto entrega o arquivo à janela existente
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            let arg = project_arg(argv).map(|a| {
                let p = PathBuf::from(&a);
                if p.is_absolute() { a } else { Path::new(&cwd).join(p).display().to_string() }
            });
            if let Some(path) = arg {
                let _ = app.emit("open-project", path);
            }
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            open_project,
            save_project,
            estimate,
            item_preview,
            review,
            build_project,
            presets,
            start_render,
            list_jobs,
            cancel_job,
            reveal,
            watch_project,
            initial_project
        ])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar o Mozaik");
}
