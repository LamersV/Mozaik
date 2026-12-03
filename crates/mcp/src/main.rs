//! `mozaik-mcp` — servidor MCP (stdio) do Mozaik.
//!
//! Registrar no Claude Code:
//!   claude mcp add -s user mozaik -- <repo>/target/release/mozaik-mcp.exe
//!   (ou, instalado: %LOCALAPPDATA%\Mozaik\mozaik-mcp.exe)

use base64::Engine;
use mozaik_core::importer::{self, Recipe};
use mozaik_core::media::Tools;
use mozaik_core::model::{Item, Project, Section};
use mozaik_core::render::{Renderer, PRESETS};
use mozaik_core::{jobs, preview, qa, store};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler, ServiceExt};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const INSTRUCTIONS: &str = "\
Mozaik monta vídeos de apresentação (escola, evento, família) a partir de um projeto *.mzk: seções com \
cartões (title, text, word, photo, collage, video) + trilha musical com regras. Fluxo típico: \
media_scan (com deep=true para achar vídeos corrompidos) → project_build (monta o storyboard da pasta \
'ETAPA 0', 'ETAPA 1'...) → estimate → storyboard (confira as telas) → ajustes com items_update / \
project_patch → render_start → render_status até terminar → qa_report + video_sheet/audio_envelope \
para conferir. Padrões já embutidos: textos em MAIÚSCULAS, tempo de texto por leitura média, fotos 2s, \
colagens 3,5s, vídeos inteiros a 1,25x, música muda durante os vídeos com fades, transições entre todos \
os cartões. Depois de project_open/project_build, o parâmetro `project` pode ser omitido.";

#[derive(Clone)]
struct Mozaik {
    current: Arc<Mutex<Option<PathBuf>>>,
    tool_router: ToolRouter<Self>,
}

fn err(e: impl std::fmt::Display) -> McpError {
    McpError::internal_error(e.to_string(), None)
}

fn text(s: impl Into<String>) -> Result<CallToolResult, McpError> {
    Ok(CallToolResult::success(vec![ContentBlock::text(s.into())]))
}

fn image(jpeg: &[u8], caption: impl Into<String>) -> Result<CallToolResult, McpError> {
    let b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
    Ok(CallToolResult::success(vec![ContentBlock::text(caption.into()), ContentBlock::image(b64, "image/jpeg")]))
}

/// Roda trabalho pesado (ffmpeg, imagens) fora do executor assíncrono.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Result<T, McpError> {
    tokio::task::spawn_blocking(f).await.map_err(err)?.map_err(|e| err(format!("{e:#}")))
}

/// JSON Merge Patch (RFC 7386): objetos se mesclam, `null` apaga, o resto substitui.
fn merge_patch(target: &mut Value, patch: &Value) {
    match patch {
        Value::Object(p) => {
            if !target.is_object() {
                *target = Value::Object(Default::default());
            }
            let t = target.as_object_mut().unwrap();
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else {
                    merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        }
        other => *target = other.clone(),
    }
}

fn default_video(project_path: &Path, suffix: &str) -> anyhow::Result<PathBuf> {
    let p = store::load(project_path)?;
    let root = store::root_of(project_path);
    Ok(mozaik_core::util::resolve_path(&root, &p.export.dir).join(format!("{}{suffix}.mp4", p.export.name)))
}

// ------------------------------------------------------------------ parâmetros --

#[derive(Deserialize, JsonSchema)]
struct ProjectArg {
    /// Caminho do projeto *.mzk (padrão: o último aberto).
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct OpenArgs {
    /// Caminho do projeto *.mzk.
    path: String,
}

#[derive(Deserialize, JsonSchema)]
struct BuildArgs {
    /// Pasta com as seções (ex.: ".../Material" com "ETAPA 0.png", "ETAPA 2.docx", "ETAPA 3/"...).
    folder: String,
    /// Arquivo do projeto a criar, ex.: ".../festa.mzk" (os caminhos ficam relativos à pasta dele; fundos em "Fundos/", música em "musica/").
    project: String,
    /// Receita opcional: name, backgroundsDir, backgroundBoxes, textBackgrounds {"2":"fundo-1"},
    /// textSplits {"8":[{"paragraphs":[0],"background":"fundo-1"}]}, autoSplitBelow, collageMinPhotos,
    /// videoSpeed, music [..], ending {"text":"FIM","background":"fundo-1","duration":7}, export {"dir","name"}.
    recipe: Option<Value>,
    /// Sobrescrever se o projeto já existir.
    #[serde(default)]
    overwrite: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ScanArgs {
    folder: String,
    /// Decodifica os vídeos inteiros para achar arquivos corrompidos (mais lento).
    #[serde(default)]
    deep: bool,
}

#[derive(Deserialize, JsonSchema)]
struct GetArgs {
    project: Option<String>,
    /// Só esta seção (id), em vez do projeto inteiro.
    section_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ValidateArgs {
    project: Option<String>,
    /// Também decodifica os vídeos para achar arquivos corrompidos.
    #[serde(default)]
    deep: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ItemPatch {
    /// Id do item.
    id: String,
    /// Campos a mudar (merge patch; null apaga). Ex.: {"text":"NOVO TEXTO","duration":8}, {"src":"novo.mp4"}.
    patch: Value,
}

#[derive(Deserialize, JsonSchema)]
struct UpdateArgs {
    project: Option<String>,
    updates: Vec<ItemPatch>,
}

#[derive(Deserialize, JsonSchema)]
struct AddArgs {
    project: Option<String>,
    /// Seção de destino (criada no fim se não existir; informe section_label para o nome).
    section_id: String,
    section_label: Option<String>,
    /// Itens completos (id, type e os campos do tipo).
    items: Vec<Value>,
    /// Posição na seção (padrão: no fim).
    position: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct RemoveArgs {
    project: Option<String>,
    ids: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct MoveArgs {
    project: Option<String>,
    id: String,
    to_section: String,
    position: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct PatchArgs {
    project: Option<String>,
    /// Merge patch no projeto inteiro. Ex.: {"rules":{"photoDuration":2.5}},
    /// {"music":{"fades":{"end":6}}}, {"style":{"textColor":"#123456"}}, {"export":{"name":"Video"}}.
    patch: Value,
}

#[derive(Deserialize, JsonSchema)]
struct ItemArg {
    project: Option<String>,
    id: String,
}

#[derive(Deserialize, JsonSchema)]
struct StoryboardArgs {
    project: Option<String>,
    /// Primeiro cartão (0 = início).
    #[serde(default)]
    from: usize,
    /// Quantos cartões (padrão 40).
    count: Option<usize>,
    /// Colunas da grade (padrão 8).
    cols: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct RenderArgs {
    project: Option<String>,
    /// projetor-1080p (padrão), whatsapp-100mb ou rascunho-540p.
    preset: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct JobArgs {
    project: Option<String>,
    /// Id do job (padrão: o mais recente).
    job_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct FileArgs {
    project: Option<String>,
    /// Arquivo de vídeo (padrão: o export projetor-1080p do projeto).
    file: Option<String>,
    /// Com deep=true procura telas pretas (decodifica o vídeo todo).
    #[serde(default)]
    deep: bool,
}

#[derive(Deserialize, JsonSchema)]
struct FrameArgs {
    project: Option<String>,
    file: Option<String>,
    /// Tempo em segundos.
    t: f64,
}

#[derive(Deserialize, JsonSchema)]
struct SheetArgs {
    project: Option<String>,
    file: Option<String>,
    /// Uma miniatura a cada N segundos (padrão 15).
    every: Option<f64>,
    from: Option<f64>,
    to: Option<f64>,
    cols: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct EnvelopeArgs {
    project: Option<String>,
    file: Option<String>,
    /// Passo em segundos (padrão 2).
    step: Option<f64>,
    from: Option<f64>,
    to: Option<f64>,
}

// ---------------------------------------------------------------------- tools --

impl Mozaik {
    fn new() -> Self {
        Self { current: Arc::new(Mutex::new(None)), tool_router: Self::tool_router() }
    }

    fn project_path(&self, p: Option<&str>) -> Result<PathBuf, McpError> {
        match p {
            Some(p) => {
                let pb = mozaik_core::util::absolute(Path::new(p));
                *self.current.lock().unwrap() = Some(pb.clone());
                Ok(pb)
            }
            None => self
                .current
                .lock()
                .unwrap()
                .clone()
                .ok_or_else(|| McpError::invalid_params("nenhum projeto aberto: informe `project` ou use project_open", None)),
        }
    }

    fn video_file(&self, project: Option<&str>, file: Option<&str>) -> Result<PathBuf, McpError> {
        match file {
            Some(f) => Ok(PathBuf::from(f)),
            None => default_video(&self.project_path(project)?, "").map_err(err),
        }
    }

    /// Lê, aplica `f` e grava com controle de revisão.
    async fn edit(
        &self,
        project: Option<&str>,
        f: impl FnOnce(&mut Project) -> anyhow::Result<String> + Send + 'static,
    ) -> Result<CallToolResult, McpError> {
        let path = self.project_path(project)?;
        let msg = blocking(move || {
            let mut p = store::load(&path)?;
            let rev = p.revision;
            let antes = serde_json::to_value(&p)?;
            let msg = f(&mut p)?;
            if serde_json::to_value(&p)? == antes {
                return Ok(format!("{msg}
nada mudou (revisão {rev})"));
            }
            let root = store::root_of(&path);
            let errors: Vec<String> = p
                .validate(&root)
                .into_iter()
                .filter(|i| i.level == mozaik_core::model::Level::Error)
                .map(|i| format!("{}{}", i.item_id.map(|x| format!("{x}: ")).unwrap_or_default(), i.message))
                .collect();
            let new_rev = store::save(&path, &mut p, Some(rev))?;
            let mut out = format!("{msg}\nrevisão {new_rev}");
            if !errors.is_empty() {
                out.push_str(&format!("\natenção, o projeto tem erros:\n- {}", errors.join("\n- ")));
            }
            Ok(out)
        })
        .await?;
        text(msg)
    }
}

fn summary_text(path: &Path) -> anyhow::Result<String> {
    let r = Renderer::open(path)?;
    let plan = r.plan()?;
    let mut s = format!("projeto: {} ({})\n", r.project.name, path.display());
    s.push_str(&plan.summary());
    s.push_str("seções e itens:\n");
    for sec in &r.project.sections {
        let ids: Vec<String> = sec.items.iter().map(|i| format!("{}({:?})", i.id, i.kind).to_lowercase()).collect();
        let shown = if ids.len() > 8 {
            format!("{} … {} ({} itens)", ids[..3].join(", "), ids[ids.len() - 2..].join(", "), ids.len())
        } else {
            ids.join(", ")
        };
        s.push_str(&format!("  [{}] {}: {}\n", sec.id, sec.label, shown));
    }
    Ok(s)
}

#[tool_router]
impl Mozaik {
    /// Abre um projeto *.mzk e mostra o resumo (seções, itens, duração, música).
    #[tool]
    async fn project_open(&self, Parameters(a): Parameters<OpenArgs>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(Some(&a.path))?;
        text(blocking(move || summary_text(&path)).await?)
    }

    /// Monta um projeto novo a partir de uma pasta organizada por seções ("ETAPA 0", "ETAPA 1"...):
    /// imagem → abertura/foto, .docx → telas de texto, pasta de fotos → fotos ou colagens, pasta de vídeos → vídeos.
    #[tool]
    async fn project_build(&self, Parameters(a): Parameters<BuildArgs>) -> Result<CallToolResult, McpError> {
        let path = mozaik_core::util::absolute(&mozaik_core::util::with_project_ext(Path::new(&a.project)));
        if path.exists() && !a.overwrite {
            return Err(McpError::invalid_params(format!("{} já existe (use overwrite=true)", path.display()), None));
        }
        let recipe: Recipe = match a.recipe {
            Some(v) => serde_json::from_value(v).map_err(|e| McpError::invalid_params(format!("receita inválida: {e}"), None))?,
            None => Recipe::default(),
        };
        *self.current.lock().unwrap() = Some(path.clone());
        let out = blocking(move || {
            let tools = Tools::discover()?;
            let mut res = importer::build_from_folder(Path::new(&a.folder), &path, &recipe, &tools)?;
            store::save(&path, &mut res.project, None)?;
            let mut s = summary_text(&path)?;
            for n in res.notes {
                s.push_str(&format!("nota: {n}\n"));
            }
            Ok(s)
        })
        .await?;
        text(out)
    }

    /// Resumo do projeto: duração por seção, zonas de música e ids dos itens.
    #[tool]
    async fn project_summary(&self, Parameters(a): Parameters<ProjectArg>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(a.project.as_deref())?;
        text(blocking(move || summary_text(&path)).await?)
    }

    /// JSON do projeto inteiro, ou de uma seção.
    #[tool]
    async fn project_get(&self, Parameters(a): Parameters<GetArgs>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(a.project.as_deref())?;
        let p = store::load(&path).map_err(err)?;
        let v = match a.section_id {
            Some(id) => serde_json::to_value(
                p.sections
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| McpError::invalid_params(format!("seção não existe: {id}"), None))?,
            ),
            None => serde_json::to_value(&p),
        }
        .map_err(err)?;
        text(serde_json::to_string_pretty(&v).map_err(err)?)
    }

    /// Revisa o projeto: erros, letras pequenas, fotos de baixa resolução e (deep) vídeos corrompidos.
    #[tool]
    async fn project_validate(&self, Parameters(a): Parameters<ValidateArgs>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(a.project.as_deref())?;
        let out = blocking(move || {
            let r = Renderer::open(&path)?;
            let issues = qa::review_project(&r, a.deep)?;
            Ok(if issues.is_empty() {
                "nenhum problema encontrado".to_string()
            } else {
                issues
                    .iter()
                    .map(|i| format!("{}: {}{}", if i.level == mozaik_core::model::Level::Error { "erro" } else { "aviso" }, i.item_id.as_deref().map(|x| format!("{x}: ")).unwrap_or_default(), i.message))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        })
        .await?;
        text(out)
    }

    /// Inventário de mídia de uma pasta: tipos, resoluções, durações, textos dos .docx e problemas.
    #[tool]
    async fn media_scan(&self, Parameters(a): Parameters<ScanArgs>) -> Result<CallToolResult, McpError> {
        let out = blocking(move || {
            let entries = importer::scan(Path::new(&a.folder), &Tools::discover()?, a.deep)?;
            Ok(serde_json::to_string_pretty(&entries)?)
        })
        .await?;
        text(out)
    }

    /// Altera itens em lote (merge patch por id): texto, duração, fundo, src (trocar mídia), speed, transitionIn...
    #[tool]
    async fn items_update(&self, Parameters(a): Parameters<UpdateArgs>) -> Result<CallToolResult, McpError> {
        self.edit(a.project.as_deref(), move |p| {
            let mut changed = vec![];
            for u in &a.updates {
                let item = p.find_item_mut(&u.id).ok_or_else(|| anyhow::anyhow!("item não existe: {}", u.id))?;
                let mut v = serde_json::to_value(&*item)?;
                merge_patch(&mut v, &u.patch);
                *item = serde_json::from_value::<Item>(v).map_err(|e| anyhow::anyhow!("{}: patch inválido: {e}", u.id))?;
                changed.push(u.id.clone());
            }
            Ok(format!("{} item(ns) alterado(s): {}", changed.len(), changed.join(", ")))
        })
        .await
    }

    /// Adiciona itens a uma seção (cria a seção no fim se não existir).
    #[tool]
    async fn items_add(&self, Parameters(a): Parameters<AddArgs>) -> Result<CallToolResult, McpError> {
        self.edit(a.project.as_deref(), move |p| {
            let items: Vec<Item> = a
                .items
                .iter()
                .map(|v| serde_json::from_value(v.clone()).map_err(|e| anyhow::anyhow!("item inválido: {e}")))
                .collect::<anyhow::Result<_>>()?;
            for it in &items {
                if p.find_item(&it.id).is_some() {
                    anyhow::bail!("já existe item com id {}", it.id);
                }
            }
            if !p.sections.iter().any(|s| s.id == a.section_id) {
                p.sections.push(Section {
                    id: a.section_id.clone(),
                    label: a.section_label.clone().unwrap_or_else(|| a.section_id.clone()),
                    items: vec![],
                });
            }
            let sec = p.sections.iter_mut().find(|s| s.id == a.section_id).unwrap();
            let pos = a.position.unwrap_or(sec.items.len()).min(sec.items.len());
            let n = items.len();
            sec.items.splice(pos..pos, items);
            Ok(format!("{n} item(ns) adicionado(s) em {} na posição {pos}", a.section_id))
        })
        .await
    }

    /// Remove itens por id (seções que ficarem vazias são removidas).
    #[tool]
    async fn items_remove(&self, Parameters(a): Parameters<RemoveArgs>) -> Result<CallToolResult, McpError> {
        self.edit(a.project.as_deref(), move |p| {
            let missing: Vec<&str> = a.ids.iter().filter(|id| p.find_item(id).is_none()).map(|s| s.as_str()).collect();
            if !missing.is_empty() {
                anyhow::bail!("ids inexistentes (nada foi removido): {}", missing.join(", "));
            }
            let before: usize = p.sections.iter().map(|s| s.items.len()).sum();
            for s in p.sections.iter_mut() {
                s.items.retain(|i| !a.ids.contains(&i.id));
            }
            p.sections.retain(|s| !s.items.is_empty());
            let after: usize = p.sections.iter().map(|s| s.items.len()).sum();
            Ok(format!("{} item(ns) removido(s)", before - after))
        })
        .await
    }

    /// Move um item para outra seção/posição.
    #[tool]
    async fn items_move(&self, Parameters(a): Parameters<MoveArgs>) -> Result<CallToolResult, McpError> {
        self.edit(a.project.as_deref(), move |p| {
            let mut found = None;
            for s in p.sections.iter_mut() {
                if let Some(i) = s.items.iter().position(|i| i.id == a.id) {
                    found = Some(s.items.remove(i));
                }
            }
            let item = found.ok_or_else(|| anyhow::anyhow!("item não existe: {}", a.id))?;
            let sec = p
                .sections
                .iter_mut()
                .find(|s| s.id == a.to_section)
                .ok_or_else(|| anyhow::anyhow!("seção não existe: {}", a.to_section))?;
            let pos = a.position.unwrap_or(sec.items.len()).min(sec.items.len());
            sec.items.insert(pos, item);
            p.sections.retain(|s| !s.items.is_empty());
            Ok(format!("{} movido para {} posição {pos}", a.id, a.to_section))
        })
        .await
    }

    /// Merge patch no projeto (regras, estilo, música, fundos, exportação, seções inteiras).
    #[tool]
    async fn project_patch(&self, Parameters(a): Parameters<PatchArgs>) -> Result<CallToolResult, McpError> {
        self.edit(a.project.as_deref(), move |p| {
            let mut v = serde_json::to_value(&*p)?;
            let rev = p.revision;
            merge_patch(&mut v, &a.patch);
            *p = serde_json::from_value(v).map_err(|e| anyhow::anyhow!("patch inválido: {e}"))?;
            p.revision = rev;
            Ok("projeto alterado".into())
        })
        .await
    }

    /// Duração por seção, total e zonas de música — instantâneo, sem renderizar.
    #[tool]
    async fn estimate(&self, Parameters(a): Parameters<ProjectArg>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(a.project.as_deref())?;
        text(blocking(move || Ok(Renderer::open(&path)?.plan()?.summary())).await?)
    }

    /// Imagem de um cartão (tela gerada; para vídeo, um quadro já composto).
    #[tool]
    async fn preview_item(&self, Parameters(a): Parameters<ItemArg>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(a.project.as_deref())?;
        let (jpg, cap) = blocking(move || {
            let r = Renderer::open(&path)?;
            let it = r.project.find_item(&a.id).ok_or_else(|| anyhow::anyhow!("item não existe: {}", a.id))?.clone();
            let img = preview::item_image(&r, &it)?;
            let mut cap = format!("{} ({})", it.id, format!("{:?}", it.kind).to_lowercase());
            if it.kind != mozaik_core::model::ItemType::Video {
                if let Some(fs) = r.ensure_still(&it)?.font_size {
                    cap.push_str(&format!(", fonte {fs}px"));
                }
            }
            Ok((preview::small_jpeg(&img, 960)?, cap))
        })
        .await?;
        image(&jpg, cap)
    }

    /// Grade de miniaturas dos cartões (sem renderizar o vídeo) para conferir o storyboard.
    #[tool]
    async fn storyboard(&self, Parameters(a): Parameters<StoryboardArgs>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(a.project.as_deref())?;
        let count = a.count.unwrap_or(40);
        let from = a.from;
        let jpg = blocking(move || {
            let r = Renderer::open(&path)?;
            preview::storyboard_sheet(&r, from, count, a.cols.unwrap_or(8))
        })
        .await?;
        image(&jpg, format!("cartões {} a {}", from + 1, from + count))
    }

    /// Inicia o render em segundo plano (continua mesmo se a sessão acabar). Use render_status para acompanhar.
    #[tool]
    async fn render_start(&self, Parameters(a): Parameters<RenderArgs>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(a.project.as_deref())?;
        let preset = a.preset.unwrap_or_else(|| "projetor-1080p".into());
        if !PRESETS.iter().any(|p| p.0 == preset) {
            return Err(McpError::invalid_params(
                format!("preset desconhecido; use: {}", PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")),
                None,
            ));
        }
        let job = blocking(move || jobs::start(&path, &preset)).await?;
        text(format!("render iniciado\n{}", job.summary()))
    }

    /// Estado de um job de render (padrão: o mais recente) e dos que estão rodando.
    #[tool]
    async fn render_status(&self, Parameters(a): Parameters<JobArgs>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(a.project.as_deref())?;
        let root = store::root_of(&path);
        let out = blocking(move || {
            let all = jobs::list_jobs(&root);
            let job = match a.job_id {
                Some(id) => jobs::read_job(&root, &id)?,
                None => match all.first() {
                    Some(j) => j.clone(),
                    None => return Ok("nenhum render feito por job neste projeto ainda (use render_start)".to_string()),
                },
            };
            let mut s = job.summary();
            for j in all.iter().filter(|j| j.is_active() && j.id != job.id) {
                s.push_str(&format!("\ntambém rodando: {}", j.summary()));
            }
            Ok(s)
        })
        .await?;
        text(out)
    }

    /// Cancela um render.
    #[tool]
    async fn render_cancel(&self, Parameters(a): Parameters<JobArgs>) -> Result<CallToolResult, McpError> {
        let path = self.project_path(a.project.as_deref())?;
        let root = store::root_of(&path);
        let out = blocking(move || {
            let id = match a.job_id {
                Some(id) => id,
                None => jobs::list_jobs(&root)
                    .into_iter()
                    .find(|j| j.is_active())
                    .map(|j| j.id)
                    .ok_or_else(|| anyhow::anyhow!("nenhum render ativo"))?,
            };
            Ok(jobs::cancel(&root, &id)?.summary())
        })
        .await?;
        text(out)
    }

    /// Verifica o vídeo pronto: duração, sincronia áudio/vídeo, silêncios, volume (deep: telas pretas).
    #[tool]
    async fn qa_report(&self, Parameters(a): Parameters<FileArgs>) -> Result<CallToolResult, McpError> {
        let file = self.video_file(a.project.as_deref(), a.file.as_deref())?;
        let deep = a.deep;
        text(blocking(move || Ok(qa::check_file(&Tools::discover()?, &file, deep)?.summary())).await?)
    }

    /// Quadro do vídeo pronto no tempo t (s).
    #[tool]
    async fn video_frame(&self, Parameters(a): Parameters<FrameArgs>) -> Result<CallToolResult, McpError> {
        let file = self.video_file(a.project.as_deref(), a.file.as_deref())?;
        let t = a.t;
        let jpg = blocking(move || preview::frame_at(&Tools::discover()?, &file, t, 960)).await?;
        image(&jpg, format!("quadro em {}", mozaik_core::util::mmss(t)))
    }

    /// Grade de miniaturas do vídeo pronto (uma a cada N segundos) numa só imagem.
    #[tool]
    async fn video_sheet(&self, Parameters(a): Parameters<SheetArgs>) -> Result<CallToolResult, McpError> {
        let file = self.video_file(a.project.as_deref(), a.file.as_deref())?;
        let every = a.every.unwrap_or(15.0);
        let (from, to, cols) = (a.from.unwrap_or(0.0), a.to, a.cols.unwrap_or(8));
        let (jpg, times) = blocking(move || preview::video_sheet(&Tools::discover()?, &file, every, from, to, cols)).await?;
        image(&jpg, format!("{} miniaturas, a cada {every}s", times.len()))
    }

    /// Envelope de volume (dB) do vídeo pronto: confere fades da trilha, mudo nos vídeos e silêncios.
    #[tool]
    async fn audio_envelope(&self, Parameters(a): Parameters<EnvelopeArgs>) -> Result<CallToolResult, McpError> {
        let file = self.video_file(a.project.as_deref(), a.file.as_deref())?;
        let (step, from, to) = (a.step.unwrap_or(2.0), a.from.unwrap_or(0.0), a.to);
        let out = blocking(move || {
            let env = preview::audio_envelope(&Tools::discover()?, &file, step, from, to)?;
            Ok(preview::envelope_text(&env))
        })
        .await?;
        text(out)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Mozaik {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("mozaik", env!("CARGO_PKG_VERSION")).with_title("Mozaik (LamersV)"))
            .with_instructions(INSTRUCTIONS)
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let service = Mozaik::new().serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
