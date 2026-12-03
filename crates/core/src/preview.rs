//! Prévias: tela de um cartão, quadro do vídeo pronto, grade de miniaturas (storyboard ou
//! vídeo) e envelope de áudio — para o app e para o Claude conferirem o resultado.

use crate::imaging::{self, jpeg_bytes, load_oriented};
use crate::media::Tools;
use crate::model::{Item, ItemType};
use crate::render::Renderer;
use crate::text::TextFont;
use crate::util::mmss;
use anyhow::{anyhow, Result};
use image::imageops::{self, FilterType};
use image::RgbImage;
use rayon::prelude::*;
use std::path::{Path, PathBuf};

/// Imagem que representa o cartão: a tela estática, ou um quadro do vídeo já composto.
pub fn item_image(r: &Renderer, item: &Item) -> Result<PathBuf> {
    if item.kind != ItemType::Video {
        return Ok(r.ensure_still(item)?.path);
    }
    let src = r.path(item.src.as_deref().ok_or_else(|| anyhow!("vídeo sem src"))?);
    let d = r.digest(&src)?;
    let dest = r.cache.join("previews").join(format!("{d}.jpg"));
    if dest.exists() {
        return Ok(dest);
    }
    let (w, h) = (r.project.output.width, r.project.output.height);
    let dur = r.tools.duration(&src).unwrap_or(2.0);
    let fc = format!(
        "[0:v]split=2[a][b];[a]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},\
         scale={}:{},boxblur=6:2,scale={w}:{h},eq=brightness=-0.12[bg];\
         [b]scale={w}:{h}:force_original_aspect_ratio=decrease[fg];[bg][fg]overlay=(W-w)/2:(H-h)/2[v]",
        w / 8,
        h / 8
    );
    let tmp = dest.with_extension(format!("tmp{}.jpg", crate::util::unique_suffix()));
    r.tools.run_ffmpeg(
        &[
            "-ss".into(),
            format!("{:.2}", (dur / 2.0).min(1.5)),
            "-i".into(),
            src.display().to_string(),
            "-filter_complex".into(),
            fc,
            "-map".into(),
            "[v]".into(),
            "-frames:v".into(),
            "1".into(),
            "-q:v".into(),
            "3".into(),
            tmp.display().to_string(),
        ],
        None,
        &mut |_| {},
    )?;
    std::fs::rename(&tmp, &dest)?;
    Ok(dest)
}

/// Quadro do arquivo de vídeo no tempo `t` (JPEG, largura máxima `max_w`).
pub fn frame_at(tools: &Tools, file: &Path, t: f64, max_w: u32) -> Result<Vec<u8>> {
    tools.ffmpeg_stdout(&[
        "-ss".into(),
        format!("{t:.3}"),
        "-i".into(),
        file.display().to_string(),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        format!("scale='min({max_w},iw)':-2"),
        "-f".into(),
        "image2pipe".into(),
        "-c:v".into(),
        "mjpeg".into(),
        "-q:v".into(),
        "4".into(),
        "-".into(),
    ])
}

/// Grade de miniaturas do vídeo pronto, uma a cada `every` segundos. Retorna (JPEG, tempos).
pub fn video_sheet(tools: &Tools, file: &Path, every: f64, from: f64, to: Option<f64>, cols: u32) -> Result<(Vec<u8>, Vec<f64>)> {
    let total = tools.duration(file)?;
    let to = to.unwrap_or(total).min(total);
    let mut times = vec![];
    let mut t = from;
    while t < to {
        times.push(t);
        t += every;
    }
    if times.is_empty() {
        return Err(anyhow!("intervalo vazio"));
    }
    let thumbs: Vec<RgbImage> = times
        .par_iter()
        .map(|t| -> Result<RgbImage> {
            let bytes = frame_at(tools, file, *t, 320)?;
            Ok(image::load_from_memory(&bytes)?.to_rgb8())
        })
        .collect::<Result<_>>()?;
    let labels: Vec<String> = times.iter().map(|t| mmss(*t)).collect();
    Ok((grid(&thumbs, &labels, cols)?, times))
}

/// Storyboard: miniatura de cada cartão (sem precisar renderizar o vídeo).
pub fn storyboard_sheet(r: &Renderer, from: usize, count: usize, cols: u32) -> Result<Vec<u8>> {
    let plan = r.plan()?;
    let items: Vec<_> = plan.items.iter().skip(from).take(count).collect();
    let thumbs: Vec<RgbImage> = items
        .par_iter()
        .map(|p| -> Result<RgbImage> {
            let it = r.project.find_item(&p.item_id).ok_or_else(|| anyhow!("item sumiu: {}", p.item_id))?;
            let path = item_image(r, it)?;
            Ok(load_oriented(&path)?.resize_exact(320, 180, FilterType::Triangle).to_rgb8())
        })
        .collect::<Result<_>>()?;
    let labels: Vec<String> = items
        .iter()
        .map(|p| format!("#{} {} {:.1}s", p.index + 1, short_kind(p.kind), p.duration))
        .collect();
    grid(&thumbs, &labels, cols)
}

fn short_kind(k: ItemType) -> &'static str {
    match k {
        ItemType::Title => "título",
        ItemType::Text => "texto",
        ItemType::Word => "palavra",
        ItemType::Photo => "foto",
        ItemType::Collage => "colagem",
        ItemType::Video => "vídeo",
    }
}

fn label_font() -> Option<TextFont> {
    ["C:/Windows/Fonts/segoeui.ttf", "C:/Windows/Fonts/arial.ttf"]
        .iter()
        .find_map(|p| TextFont::load(Path::new(p)).ok())
}

/// Monta a grade com rótulo embaixo de cada miniatura.
fn grid(thumbs: &[RgbImage], labels: &[String], cols: u32) -> Result<Vec<u8>> {
    let (tw, th, lh, gap) = (320u32, 180u32, 26u32, 6u32);
    let cols = cols.max(1).min(thumbs.len().max(1) as u32);
    let rows = (thumbs.len() as u32).div_ceil(cols);
    let mut img = RgbImage::from_pixel(cols * (tw + gap) + gap, rows * (th + lh + gap) + gap, image::Rgb([24, 24, 28]));
    let font = label_font();
    for (i, t) in thumbs.iter().enumerate() {
        let (c, r) = (i as u32 % cols, i as u32 / cols);
        let (x, y) = (gap + c * (tw + gap), gap + r * (th + lh + gap));
        let t = if t.dimensions() != (tw, th) { imageops::resize(t, tw, th, FilterType::Triangle) } else { t.clone() };
        imageops::replace(&mut img, &t, x as i64, y as i64);
        if let (Some(f), Some(l)) = (&font, labels.get(i)) {
            f.draw(&mut img, l, 18.0, x as f32 + 4.0, (y + th + 2) as f32, [230, 230, 230]);
        }
    }
    jpeg_bytes(&img, 80)
}

/// Envelope de volume (dB RMS) a cada `step` segundos.
pub fn audio_envelope(tools: &Tools, file: &Path, step: f64, from: f64, to: Option<f64>) -> Result<Vec<(f64, f64)>> {
    let sr = 8000.0;
    let mut args: Vec<String> = vec!["-ss".into(), format!("{from:.3}")];
    if let Some(t) = to {
        args.extend(["-to".into(), format!("{t:.3}")]);
    }
    args.extend(
        ["-i", &file.display().to_string(), "-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "-"].map(String::from),
    );
    let raw = tools.ffmpeg_stdout(&args)?;
    let samples: Vec<f64> = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f64 / 32768.0).collect();
    let n = ((step * sr) as usize).max(1);
    Ok(samples
        .chunks(n)
        .enumerate()
        .map(|(i, c)| {
            let rms = (c.iter().map(|x| x * x).sum::<f64>() / c.len() as f64).sqrt();
            (from + i as f64 * step, 20.0 * (rms + 1e-9).log10())
        })
        .collect())
}

/// Envelope em texto compacto: "m:ss  -18.5 ##########".
pub fn envelope_text(env: &[(f64, f64)]) -> String {
    env.iter()
        .map(|(t, db)| format!("{:>7} {:6.1} {}", mmss(*t), db, "#".repeat(((db + 60.0) / 2.0).max(0.0) as usize)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Reduz um JPEG/PNG do disco para mandar como imagem (MCP/app).
pub fn small_jpeg(path: &Path, max_w: u32) -> Result<Vec<u8>> {
    imaging::thumbnail_jpeg(path, max_w)
}
