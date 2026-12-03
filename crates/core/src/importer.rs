//! Monta um projeto a partir de uma pasta organizada por seções ("ETAPA 0", "ETAPA 1"...):
//! imagem solta → título (a primeira) ou foto; .docx → telas de texto; pasta de fotos →
//! fotos ou colagens; pasta de vídeos → vídeos. É o que o preparar_assets.py fazia à mão.

use crate::imaging;
use crate::media::{ProbeCache, Tools};
use crate::model::*;
use crate::text::TextFont;
use crate::util::{self, is_audio, is_docx, is_image, is_video, order_number, rel_path, resolve_path, slug};
use anyhow::{anyhow, bail, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Receita de montagem. Tudo é opcional: sem receita, os padrões já montam um vídeo completo.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Recipe {
    /// Nome do projeto (padrão: nome da pasta).
    pub name: Option<String>,
    /// Pasta dos fundos de texto (padrão: "Fundos" ao lado do projeto, se existir).
    pub backgrounds_dir: Option<String>,
    /// Área de texto por fundo [x0, y0, x1, y1] em frações; ausentes são detectadas.
    pub background_boxes: BTreeMap<String, [f32; 4]>,
    /// A primeira seção, se for uma imagem, vira a abertura (tela cheia).
    pub first_is_title: bool,
    /// Fundo do texto por número de seção (ex.: {"2": "fundo-1"}); sem isso, os fundos se alternam.
    pub text_backgrounds: BTreeMap<String, String>,
    /// Divisão manual de textos longos por número de seção.
    pub text_splits: BTreeMap<String, Vec<TextPart>>,
    /// Sem divisão manual, divide por parágrafos quando a letra ficaria menor que isso (px).
    pub auto_split_below: u32,
    /// Pastas com pelo menos esta quantidade de fotos viram colagens.
    pub collage_min_photos: usize,
    /// Fotos por colagem: em pé (grade 3x2) e deitadas (2x2).
    pub collage_portrait: usize,
    pub collage_landscape: usize,
    pub video_speed: Option<f64>,
    /// Faixas de música (padrão: arquivos de áudio da pasta "musica" ao lado do projeto).
    pub music: Vec<String>,
    /// Tela final (ex.: "FIM").
    pub ending: Option<Ending>,
    pub export: Option<Export>,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            name: None,
            backgrounds_dir: None,
            background_boxes: BTreeMap::new(),
            first_is_title: true,
            text_backgrounds: BTreeMap::new(),
            text_splits: BTreeMap::new(),
            auto_split_below: 56,
            collage_min_photos: 20,
            collage_portrait: 6,
            collage_landscape: 4,
            video_speed: None,
            music: vec![],
            ending: None,
            export: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TextPart {
    /// Índices dos parágrafos (0 = primeiro, sem contar o título "ETAPA N").
    pub paragraphs: Vec<usize>,
    pub background: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Ending {
    pub text: String,
    pub background: Option<String>,
    pub duration: Option<f64>,
}

/// Entrada da varredura de mídia.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScanEntry {
    pub path: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_audio: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paragraphs: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub problems: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub children: Vec<ScanEntry>,
}

/// Seções no nível de cima, em ordem numérica ("ETAPA 2" antes de "ETAPA 10").
fn top_entries(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|e| anyhow!("{}: {e}", folder.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            !n.starts_with('.') && !n.starts_with('~') && (p.is_dir() || is_image(p) || is_video(p) || is_docx(p))
        })
        .collect();
    v.sort_by_key(|p| {
        let n = p.file_name().unwrap().to_string_lossy().to_string();
        (order_number(&n).unwrap_or(u64::MAX), n)
    });
    Ok(v)
}

/// Arquivos de uma pasta em ordem de nome (como o sorted() do Python).
fn files_in(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && (is_image(p) || is_video(p)))
        .collect();
    v.sort_by_key(|p| p.file_name().unwrap().to_string_lossy().to_string());
    Ok(v)
}

fn stem(p: &Path) -> String {
    if p.is_dir() {
        p.file_name().unwrap_or_default().to_string_lossy().to_string()
    } else {
        p.file_stem().unwrap_or_default().to_string_lossy().to_string()
    }
}

/// Inventário da pasta (tipos, dimensões, durações, textos). `deep` decodifica os vídeos
/// inteiros para achar arquivos corrompidos.
pub fn scan(folder: &Path, tools: &Tools, deep: bool) -> Result<Vec<ScanEntry>> {
    let mut probes = ProbeCache::load(&util::work_dir(folder));
    let mut out = vec![];
    for p in top_entries(folder)? {
        out.push(scan_one(folder, &p, tools, &mut probes, deep)?);
    }
    probes.save();
    Ok(out)
}

fn scan_one(root: &Path, p: &Path, tools: &Tools, probes: &mut ProbeCache, deep: bool) -> Result<ScanEntry> {
    let mut e = ScanEntry {
        path: rel_path(root, p),
        kind: "outro".into(),
        order: order_number(&stem(p)),
        width: None,
        height: None,
        duration: None,
        has_audio: None,
        paragraphs: None,
        problems: vec![],
        children: vec![],
    };
    if p.is_dir() {
        e.kind = "pasta".into();
        for f in files_in(p)? {
            e.children.push(scan_one(root, &f, tools, probes, deep)?);
        }
    } else if is_image(p) {
        e.kind = "imagem".into();
        match imaging::oriented_dims(p) {
            Ok((w, h)) => {
                e.width = Some(w);
                e.height = Some(h);
                if w.max(h) < 800 {
                    e.problems.push(format!("baixa resolução ({w}x{h})"));
                }
            }
            Err(err) => e.problems.push(format!("imagem ilegível: {err}")),
        }
    } else if is_video(p) {
        e.kind = "video".into();
        match probes.video(tools, p) {
            Ok(v) => {
                e.width = Some(v.width);
                e.height = Some(v.height);
                e.duration = Some(v.duration);
                e.has_audio = Some(v.has_audio);
            }
            Err(err) => e.problems.push(format!("vídeo ilegível: {err}")),
        }
        if deep {
            let errs = tools.integrity_errors(p)?;
            if !errs.is_empty() {
                e.problems.push(format!(
                    "possivelmente corrompido ({} erros de decodificação, ex.: {})",
                    errs.len(),
                    errs[0].chars().take(120).collect::<String>()
                ));
            }
        }
    } else if is_docx(p) {
        e.kind = "docx".into();
        match crate::docx::read_paragraphs(p) {
            Ok(ps) => e.paragraphs = Some(ps),
            Err(err) => e.problems.push(format!("docx ilegível: {err}")),
        }
    }
    Ok(e)
}

pub struct BuildResult {
    pub project: Project,
    pub notes: Vec<String>,
}

/// Monta o projeto. Os caminhos ficam relativos à pasta do arquivo do projeto.
pub fn build_from_folder(folder: &Path, project_path: &Path, recipe: &Recipe, tools: &Tools) -> Result<BuildResult> {
    let folder = util::absolute(folder);
    if !folder.is_dir() {
        bail!("pasta não encontrada: {}", folder.display());
    }
    let root = crate::store::root_of(project_path);
    let mut notes = vec![];
    let name = recipe.name.clone().unwrap_or_else(|| stem(&folder));
    let mut project = Project::new(&name);
    let (w, h) = (project.output.width, project.output.height);
    if let Some(s) = recipe.video_speed {
        project.rules.video_speed = s;
    }
    project.export = recipe.export.clone().unwrap_or(Export { dir: "video_final".into(), name: slug(&name).replace('-', "_") });

    // fundos
    let bg_dir = match &recipe.backgrounds_dir {
        Some(d) => Some(resolve_path(&root, d)),
        None => ["Fundos", "fundos", "Backgrounds"].iter().map(|d| root.join(d)).find(|d| d.is_dir()),
    };
    if let Some(dir) = &bg_dir {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| is_image(p)).collect();
        files.sort();
        for f in files {
            let id = stem(&f);
            let text_box = match recipe.background_boxes.get(&id) {
                Some(b) => Some(*b),
                None => {
                    let img = imaging::load_background(&f, w, h)?;
                    let b = imaging::detect_text_box(&img);
                    notes.push(format!("fundo {id}: área de texto detectada {b:.3?}"));
                    Some(b)
                }
            };
            project.backgrounds.insert(id, Background { src: rel_path(&root, &f), text_box });
        }
    }
    let bg_ids: Vec<String> = project.backgrounds.keys().cloned().collect();
    let font = TextFont::load(&resolve_path(&root, &project.style.font)).ok();
    let mut rotate = 0usize;
    let mut probes = ProbeCache::load(&util::work_dir(&root));

    let entries = top_entries(&folder)?;
    for (n, p) in entries.iter().enumerate() {
        let label = stem(p);
        let num = order_number(&label);
        let key = num.map(|x| x.to_string()).unwrap_or_else(|| label.clone());
        let sec_id = match num {
            Some(x) if label.to_lowercase().starts_with("etapa") => format!("etapa-{x:02}"),
            _ => slug(&label),
        };
        let mut sec = Section { id: sec_id.clone(), label: label.clone(), items: vec![] };
        let item = |suffix: String, kind: ItemType| Item {
            id: format!("{sec_id}-{suffix}"),
            kind,
            src: None,
            srcs: None,
            background: None,
            text: None,
            duration: None,
            speed: None,
            fill: None,
            columns: None,
            transition_in: None,
            note: None,
        };

        if p.is_file() && is_image(p) {
            let kind = if n == 0 && recipe.first_is_title { ItemType::Title } else { ItemType::Photo };
            let mut it = item(if kind == ItemType::Title { "abertura".into() } else { "foto".into() }, kind);
            it.src = Some(rel_path(&root, p));
            sec.items.push(it);
        } else if p.is_file() && is_video(p) {
            let mut it = item("video".into(), ItemType::Video);
            it.src = Some(rel_path(&root, p));
            sec.items.push(it);
        } else if p.is_file() && is_docx(p) {
            let paras = crate::docx::read_paragraphs(p)?;
            if paras.is_empty() {
                notes.push(format!("{label}: docx sem texto, ignorado"));
                continue;
            }
            let default_bg = recipe.text_backgrounds.get(&key).cloned().or_else(|| {
                (!bg_ids.is_empty()).then(|| {
                    let b = bg_ids[rotate % bg_ids.len()].clone();
                    rotate += 1;
                    b
                })
            });
            let Some(default_bg) = default_bg else {
                bail!("{label}: não há fundos para telas de texto (crie a pasta Fundos ou informe backgroundsDir)");
            };
            let parts: Vec<(Vec<usize>, String)> = match recipe.text_splits.get(&key) {
                Some(split) => split
                    .iter()
                    .map(|t| (t.paragraphs.clone(), t.background.clone().unwrap_or_else(|| default_bg.clone())))
                    .collect(),
                None => auto_split(&paras, &default_bg, &project, font.as_ref(), recipe.auto_split_below, &mut notes, &label),
            };
            let total = parts.len();
            for (k, (idx, bg)) in parts.into_iter().enumerate() {
                let text: Vec<String> = idx.iter().filter_map(|i| paras.get(*i).cloned()).collect();
                let suffix = if total > 1 { format!("texto-{}de{total}", k + 1) } else { "texto".into() };
                let mut it = item(suffix, ItemType::Text);
                it.background = Some(bg);
                it.text = Some(text.join("\n"));
                sec.items.push(it);
            }
        } else if p.is_dir() {
            let files = files_in(p)?;
            let imgs: Vec<&PathBuf> = files.iter().filter(|f| is_image(f)).collect();
            let vids = files.len() - imgs.len();
            if imgs.len() >= recipe.collage_min_photos && vids == 0 {
                for (k, (grupo, cols)) in group_collages(&imgs, recipe)?.into_iter().enumerate() {
                    let mut it = item(format!("colagem-{:03}", k + 1), ItemType::Collage);
                    it.srcs = Some(grupo.iter().map(|f| rel_path(&root, f)).collect());
                    it.columns = Some(cols);
                    sec.items.push(it);
                }
            } else {
                let (mut nf, mut nv) = (0, 0);
                for f in &files {
                    let it = if is_video(f) {
                        nv += 1;
                        if let Ok(info) = probes.video(tools, f) {
                            if info.duration < 1.0 {
                                notes.push(format!("{}: vídeo muito curto ({:.1}s)", rel_path(&root, f), info.duration));
                            }
                        }
                        let mut it = item(format!("video-{nv:02}"), ItemType::Video);
                        it.src = Some(rel_path(&root, f));
                        it
                    } else {
                        nf += 1;
                        let mut it = item(format!("foto-{nf:03}"), ItemType::Photo);
                        it.src = Some(rel_path(&root, f));
                        it
                    };
                    sec.items.push(it);
                }
            }
        }
        if !sec.items.is_empty() {
            project.sections.push(sec);
        }
    }
    probes.save();

    if let Some(end) = &recipe.ending {
        let bg = end.background.clone().or_else(|| bg_ids.first().cloned());
        let Some(bg) = bg else { bail!("tela final precisa de um fundo") };
        project.sections.push(Section {
            id: "fim".into(),
            label: end.text.clone(),
            items: vec![Item {
                id: "fim-palavra".into(),
                kind: ItemType::Word,
                src: None,
                srcs: None,
                background: Some(bg),
                text: Some(end.text.clone()),
                duration: end.duration,
                speed: None,
                fill: None,
                columns: None,
                transition_in: None,
                note: None,
            }],
        });
    }

    // música
    let music: Vec<String> = if !recipe.music.is_empty() {
        recipe.music.clone()
    } else {
        ["musica", "música", "music", "trilha"]
            .iter()
            .map(|d| root.join(d))
            .find(|d| d.is_dir())
            .map(|d| {
                let mut v: Vec<PathBuf> = std::fs::read_dir(&d)
                    .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| is_audio(p)).collect())
                    .unwrap_or_default();
                v.sort();
                v.iter().map(|p| rel_path(&root, p)).collect()
            })
            .unwrap_or_default()
    };
    if music.is_empty() {
        notes.push("nenhuma música encontrada (adicione em music.tracks)".into());
    }
    project.music.tracks = music.into_iter().map(|src| Track { src, ..Track::default() }).collect();
    Ok(BuildResult { project, notes })
}

/// Agrupa em ordem: N fotos em pé por tela (3 colunas), M deitadas (2 colunas); sobras no fim.
fn group_collages(imgs: &[&PathBuf], recipe: &Recipe) -> Result<Vec<(Vec<PathBuf>, u32)>> {
    let mut grupos = vec![];
    let (mut em_pe, mut deitadas): (Vec<PathBuf>, Vec<PathBuf>) = (vec![], vec![]);
    for f in imgs {
        let (w, h) = imaging::oriented_dims(f)?;
        let (buf, cheio, cols) = if h > w {
            (&mut em_pe, recipe.collage_portrait, 3)
        } else {
            (&mut deitadas, recipe.collage_landscape, 2)
        };
        buf.push((*f).clone());
        if buf.len() == cheio {
            grupos.push((std::mem::take(buf), cols));
        }
    }
    for (buf, cols) in [(em_pe, 3), (deitadas, 2)] {
        if !buf.is_empty() {
            grupos.push((buf, cols));
        }
    }
    Ok(grupos)
}

/// Divide parágrafos em telas para a letra não ficar pequena demais.
fn auto_split(
    paras: &[String],
    bg: &str,
    project: &Project,
    font: Option<&TextFont>,
    below: u32,
    notes: &mut Vec<String>,
    label: &str,
) -> Vec<(Vec<usize>, String)> {
    let all: Vec<usize> = (0..paras.len()).collect();
    let (Some(font), Some(b)) = (font, project.backgrounds.get(bg)) else {
        return vec![(all, bg.to_string())];
    };
    let tb = b.text_box.unwrap_or([0.2, 0.2, 0.8, 0.8]);
    let (w, h) = (project.output.width, project.output.height);
    let up = |v: &[usize]| -> Vec<String> { v.iter().map(|i| paras[*i].to_uppercase()).collect() };
    let size = |v: &[usize]| imaging::fit_text_size(font, &up(v), tb, &project.style, w, h).unwrap_or(0);
    if size(&all) >= below || paras.len() == 1 {
        return vec![(all, bg.to_string())];
    }
    let mut groups: Vec<Vec<usize>> = vec![];
    let mut cur: Vec<usize> = vec![];
    for i in 0..paras.len() {
        let mut test = cur.clone();
        test.push(i);
        if cur.is_empty() || size(&test) >= below {
            cur = test;
        } else {
            groups.push(std::mem::take(&mut cur));
            cur = vec![i];
        }
    }
    if !cur.is_empty() {
        groups.push(cur);
    }
    notes.push(format!("{label}: texto dividido em {} telas para a letra ficar grande", groups.len()));
    groups.into_iter().map(|g| (g, bg.to_string())).collect()
}
