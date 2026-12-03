//! Resolver: transforma o projeto no plano de render — duração final de cada cartão
//! (em quadros), transições, tempos absolutos e zonas de música. É a mesma função que
//! alimenta a estimativa, a régua do app e o render.

use crate::media::{ProbeCache, Tools};
use crate::model::{ItemType, Project};
use crate::util::resolve_path;
use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub index: usize,
    pub section_index: usize,
    pub section_id: String,
    pub item_id: String,
    pub kind: ItemType,
    /// Quadros na saída (a duração é frames / fps).
    pub frames: u64,
    pub duration: f64,
    /// Início (s) do cartão na linha do tempo (início da transição de entrada).
    pub start: f64,
    /// Transição de entrada (s); 0 no primeiro cartão.
    pub transition_in: f64,
    pub speed: f64,
    /// Duração original do vídeo (s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_duration: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MusicZone {
    pub start: f64,
    pub end: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Índice em music.tracks.
    pub track: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SectionSpan {
    pub id: String,
    pub label: String,
    pub start: f64,
    pub end: f64,
    pub items: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub fps: u32,
    pub items: Vec<PlanItem>,
    pub total: f64,
    pub music_zones: Vec<MusicZone>,
    pub sections: Vec<SectionSpan>,
    pub warnings: Vec<String>,
}

/// Palavras de um texto (para o tempo de leitura).
pub fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

pub fn resolve(project: &Project, root: &Path, tools: &Tools, probes: &mut ProbeCache) -> Result<Plan> {
    let fps = project.output.fps as f64;
    let r = &project.rules;
    let mut items: Vec<PlanItem> = vec![];
    let mut warnings = vec![];

    for (si, sec) in project.sections.iter().enumerate() {
        for it in &sec.items {
            let mut speed = 1.0;
            let mut source_duration = None;
            let mut words = None;
            let frames: u64 = match it.kind {
                ItemType::Video => {
                    speed = it.speed.unwrap_or(r.video_speed);
                    let src = it.src.as_deref().unwrap_or_default();
                    let info = probes
                        .video(tools, &resolve_path(root, src))
                        .with_context(|| format!("item {}: não consegui ler o vídeo {src}", it.id))?;
                    source_duration = Some(info.duration);
                    // vídeo inteiro acelerado, menos 1 quadro de folga
                    let max = ((info.duration / speed * fps).floor() as u64).saturating_sub(1).max(1);
                    match it.duration {
                        Some(d) => ((d * fps).round() as u64).clamp(1, max),
                        None => max,
                    }
                }
                kind => {
                    let d = match (it.duration, kind) {
                        (Some(d), _) => d,
                        (None, ItemType::Title) => r.title_duration,
                        (None, ItemType::Word) => r.word_duration,
                        (None, ItemType::Photo) => r.photo_duration,
                        (None, ItemType::Collage) => {
                            if it.srcs.as_ref().map_or(0, Vec::len) <= 1 {
                                r.photo_duration
                            } else {
                                r.collage_duration
                            }
                        }
                        (None, ItemType::Text) => {
                            let n = word_count(it.text.as_deref().unwrap_or(""));
                            words = Some(n);
                            let t = &r.text_duration;
                            (n as f64 / t.words_per_second + t.lead + t.transition).round_ties_even().max(t.min)
                        }
                        (None, ItemType::Video) => unreachable!(),
                    };
                    ((d * fps).round() as u64).max(1)
                }
            };
            items.push(PlanItem {
                index: items.len(),
                section_index: si,
                section_id: sec.id.clone(),
                item_id: it.id.clone(),
                kind: it.kind,
                frames,
                duration: frames as f64 / fps,
                start: 0.0,
                transition_in: 0.0,
                speed,
                source_duration,
                words,
            });
        }
    }
    probes.save();

    // transições + tempos absolutos (como no script: início = fim do anterior - transição)
    let tr = &r.transitions;
    let mut acc = 0.0;
    for i in 0..items.len() {
        let t = if i == 0 {
            0.0
        } else {
            let (a, b) = (&items[i - 1], &items[i]);
            let item = project.find_item(&b.item_id);
            let mut t = match item.and_then(|x| x.transition_in) {
                Some(t) => t,
                None if a.section_index != b.section_index || a.kind.is_textual() || b.kind.is_textual() => {
                    if a.section_index != b.section_index {
                        tr.section_change
                    } else {
                        tr.involves_text
                    }
                }
                None if a.kind == ItemType::Video && b.kind == ItemType::Video => tr.video_to_video,
                None => tr.fallback,
            };
            let limit = a.duration.min(b.duration) * 0.9;
            if t > limit {
                warnings.push(format!("{}: transição de {t:.2}s reduzida para {limit:.2}s (cartão curto)", b.item_id));
                t = limit;
            }
            t
        };
        let start = acc - t;
        items[i].transition_in = t;
        items[i].start = start;
        acc = start + items[i].duration;
    }
    let total = acc;

    // zonas de música: trechos contínuos sem vídeo
    let m = &project.music;
    let mut zones = vec![];
    if !m.tracks.is_empty() {
        let n = items.len();
        let mut i = 0;
        while i < n {
            if items[i].kind == ItemType::Video {
                i += 1;
                continue;
            }
            let mut j = i;
            while j + 1 < n && items[j + 1].kind != ItemType::Video {
                j += 1;
            }
            let start = if i == 0 { 0.0 } else { items[i].start };
            let end = if j == n - 1 { total } else { items[j + 1].start + items[j + 1].transition_in };
            if end - start >= m.min_zone {
                zones.push(MusicZone {
                    start,
                    end,
                    fade_in: if i == 0 { m.fades.start } else { m.fades.out_of_video },
                    fade_out: if j == n - 1 { m.fades.end } else { m.fades.into_video },
                    track: zones.len() % m.tracks.len(),
                });
            }
            i = j + 1;
        }
    }

    let mut sections = vec![];
    for (si, sec) in project.sections.iter().enumerate() {
        let its: Vec<&PlanItem> = items.iter().filter(|p| p.section_index == si).collect();
        if let (Some(a), Some(b)) = (its.first(), its.last()) {
            sections.push(SectionSpan {
                id: sec.id.clone(),
                label: sec.label.clone(),
                start: a.start.max(0.0),
                end: b.start + b.duration,
                items: its.len(),
            });
        }
    }

    Ok(Plan { fps: project.output.fps, items, total, music_zones: zones, sections, warnings })
}

impl Plan {
    /// Resumo legível (CLI e MCP).
    pub fn summary(&self) -> String {
        use crate::util::mmss;
        let mut s = String::new();
        s.push_str(&format!("duração total: {} ({:.3}s, {} cartões)\n", mmss(self.total), self.total, self.items.len()));
        for sec in &self.sections {
            s.push_str(&format!(
                "  {:<28} {:>7} → {:>7}  ({:>5.1}s, {} itens)\n",
                sec.label,
                mmss(sec.start),
                mmss(sec.end),
                sec.end - sec.start,
                sec.items
            ));
        }
        let videos: f64 = self.items.iter().filter(|i| i.kind == ItemType::Video).map(|i| i.duration).sum();
        s.push_str(&format!("vídeos: {} no total\n", mmss(videos)));
        if self.music_zones.is_empty() {
            s.push_str("música: nenhuma zona\n");
        }
        for z in &self.music_zones {
            s.push_str(&format!(
                "música (faixa {}): {} → {} (fade in {}s, fade out {}s)\n",
                z.track,
                mmss(z.start),
                mmss(z.end),
                z.fade_in,
                z.fade_out
            ));
        }
        for w in &self.warnings {
            s.push_str(&format!("aviso: {w}\n"));
        }
        s
    }
}
