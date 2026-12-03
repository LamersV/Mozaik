//! Verificação do vídeo pronto e do projeto: sincronia, silêncios, telas pretas, volume,
//! fotos de baixa resolução, letras pequenas e vídeos corrompidos.

use crate::media::Tools;
use crate::model::{ItemType, Level};
use crate::render::Renderer;
use crate::util::mmss;
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct QaReport {
    pub file: String,
    pub video_duration: Option<f64>,
    pub audio_duration: Option<f64>,
    pub av_diff_ms: Option<f64>,
    pub loudness_lufs: Option<f64>,
    /// Silêncios (início, fim) fora das pontas do vídeo.
    pub silences: Vec<(f64, f64)>,
    pub black: Vec<(f64, f64)>,
    pub issues: Vec<String>,
    pub ok: bool,
}

fn grab(line: &str, key: &str) -> Option<f64> {
    let i = line.find(key)? + key.len();
    let rest = line[i..].trim_start();
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// `deep` também procura telas pretas (decodifica o vídeo inteiro; mais lento).
pub fn check_file(tools: &Tools, file: &Path, deep: bool) -> Result<QaReport> {
    let (vd, ad) = tools.stream_durations(file)?;
    let total = vd.or(ad).unwrap_or(0.0);
    let mut issues = vec![];
    let av = match (vd, ad) {
        (Some(v), Some(a)) => Some((v - a) * 1000.0),
        _ => None,
    };
    if let Some(d) = av {
        if d.abs() > 50.0 {
            issues.push(format!("áudio e vídeo com durações diferentes ({d:+.0} ms)"));
        }
    }
    if ad.is_none() {
        issues.push("o arquivo não tem áudio".into());
    }

    let mut silences = vec![];
    let mut loudness = None;
    if ad.is_some() {
        let err = tools.ffmpeg_stderr(&[
            "-i".into(),
            file.display().to_string(),
            "-vn".into(),
            "-af".into(),
            "silencedetect=noise=-50dB:d=1.5,ebur128=framelog=quiet".into(),
            "-f".into(),
            "null".into(),
            "-".into(),
        ])?;
        let mut start = None;
        for line in err.lines() {
            if let Some(s) = grab(line, "silence_start:") {
                start = Some(s);
            }
            if let Some(e) = grab(line, "silence_end:") {
                silences.push((start.take().unwrap_or(0.0), e));
            }
            if line.trim_start().starts_with("I:") && line.contains("LUFS") {
                loudness = grab(line, "I:");
            }
        }
        if let Some(s) = start {
            silences.push((s, total));
        }
        // silêncio nas pontas (fade) é esperado
        silences.retain(|(s, e)| *s > 1.0 && *e < total - 1.0);
        for (s, e) in &silences {
            issues.push(format!("silêncio de {:.1}s em {}–{}", e - s, mmss(*s), mmss(*e)));
        }
    }

    let mut black = vec![];
    if deep && vd.is_some() {
        let err = tools.ffmpeg_stderr(&[
            "-i".into(),
            file.display().to_string(),
            "-an".into(),
            "-vf".into(),
            "blackdetect=d=0.5:pix_th=0.10".into(),
            "-f".into(),
            "null".into(),
            "-".into(),
        ])?;
        for line in err.lines() {
            if let (Some(s), Some(e)) = (grab(line, "black_start:"), grab(line, "black_end:")) {
                if s > 1.5 && e < total - 3.5 {
                    black.push((s, e));
                    issues.push(format!("tela preta em {}–{}", mmss(s), mmss(e)));
                }
            }
        }
    }
    Ok(QaReport {
        file: file.display().to_string(),
        video_duration: vd,
        audio_duration: ad,
        av_diff_ms: av,
        loudness_lufs: loudness,
        ok: issues.is_empty(),
        silences,
        black,
        issues,
    })
}

impl QaReport {
    pub fn summary(&self) -> String {
        let mut s = format!("arquivo: {}\n", self.file);
        if let Some(v) = self.video_duration {
            s.push_str(&format!("duração: {} ({v:.3}s)\n", mmss(v)));
        }
        if let Some(d) = self.av_diff_ms {
            s.push_str(&format!("diferença áudio/vídeo: {d:+.0} ms\n"));
        }
        if let Some(l) = self.loudness_lufs {
            s.push_str(&format!("volume integrado: {l:.1} LUFS\n"));
        }
        if self.issues.is_empty() {
            s.push_str("nenhum problema encontrado\n");
        }
        for i in &self.issues {
            s.push_str(&format!("problema: {i}\n"));
        }
        s
    }
}

/// Revisão do projeto antes do render: erros, letras pequenas, fotos de baixa resolução e,
/// com `deep`, vídeos corrompidos.
pub fn review_project(r: &Renderer, deep: bool) -> Result<Vec<crate::model::Issue>> {
    use crate::model::Issue;
    let mut out = r.project.validate(&r.root);
    if out.iter().any(|i| i.level == Level::Error) {
        return Ok(out);
    }
    let plan = r.plan()?;
    out.extend(plan.warnings.iter().map(|w| Issue::warning(None, w.clone())));
    let warn = r.project.style.warn_font_size;
    let stills = r.ensure_stills(&crate::render::no_progress)?;
    for (_, it) in r.project.items() {
        if let Some(s) = stills.get(&it.id) {
            if let Some(fs) = s.font_size {
                if it.kind == ItemType::Text && fs < warn {
                    out.push(Issue::warning(
                        Some(&it.id),
                        format!("letra pequena para projetor ({fs}px < {warn}px): divida o texto em mais telas ou use um fundo com área maior"),
                    ));
                }
            }
            if let Some((w, h)) = s.source_size {
                if w.max(h) < 800 {
                    out.push(Issue::warning(Some(&it.id), format!("foto de baixa resolução ({w}x{h}); vai aparecer borrada")));
                }
            }
        }
        if deep && it.kind == ItemType::Video {
            if let Some(src) = &it.src {
                let errs = r.tools.integrity_errors(&r.path(src))?;
                if !errs.is_empty() {
                    out.push(Issue::warning(
                        Some(&it.id),
                        format!("vídeo possivelmente corrompido ({} erros de decodificação): peça o arquivo de novo", errs.len()),
                    ));
                }
            }
        }
    }
    Ok(out)
}
