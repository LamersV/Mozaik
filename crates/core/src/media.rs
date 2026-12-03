//! ffmpeg/ffprobe: localização, sondagem de vídeo/áudio e execução com progresso.

use crate::util::{command, tail};
use anyhow::{anyhow, bail, Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

fn find_tool(name: &str, env: &str) -> Option<PathBuf> {
    if let Ok(p) = std::env::var(env) {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for cand in [dir.join(format!("{name}.exe")), dir.join(name)] {
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let c = Path::new(&local).join("Microsoft").join("WinGet").join("Links").join(format!("{name}.exe"));
        if c.exists() {
            return Some(c);
        }
    }
    None
}

impl Tools {
    /// Procura em MOZAIK_FFMPEG/MOZAIK_FFPROBE, no PATH e nos links do winget.
    pub fn discover() -> Result<Self> {
        let ffmpeg = find_tool("ffmpeg", "MOZAIK_FFMPEG")
            .ok_or_else(|| anyhow!("ffmpeg não encontrado (instale com: winget install Gyan.FFmpeg)"))?;
        let ffprobe = find_tool("ffprobe", "MOZAIK_FFPROBE").unwrap_or_else(|| ffmpeg.with_file_name("ffprobe.exe"));
        Ok(Self { ffmpeg, ffprobe })
    }

    /// A GPU NVIDIA consegue codificar H.264? (testado uma vez por processo)
    pub fn has_nvenc(&self) -> bool {
        static NVENC: OnceLock<bool> = OnceLock::new();
        *NVENC.get_or_init(|| {
            command(&self.ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=black:s=256x256:d=0.2"])
                .args(["-c:v", "h264_nvenc", "-f", "null", "-"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        })
    }

    /// Parâmetros do codificador de vídeo (qualidade constante).
    pub fn video_encoder(&self, quality: u32) -> Vec<String> {
        let q = quality.to_string();
        if self.has_nvenc() {
            ["-c:v", "h264_nvenc", "-preset", "p6", "-rc", "vbr", "-cq", &q, "-b:v", "0", "-pix_fmt", "yuv420p"]
                .map(String::from)
                .to_vec()
        } else {
            ["-c:v", "libx264", "-preset", "medium", "-crf", &q, "-pix_fmt", "yuv420p"].map(String::from).to_vec()
        }
    }

    /// Codificador rápido (rascunho/prévia).
    pub fn fast_encoder(&self) -> Vec<String> {
        if self.has_nvenc() {
            ["-c:v", "h264_nvenc", "-preset", "p1", "-rc", "vbr", "-cq", "28", "-b:v", "0", "-pix_fmt", "yuv420p"]
                .map(String::from)
                .to_vec()
        } else {
            ["-c:v", "libx264", "-preset", "veryfast", "-crf", "28", "-pix_fmt", "yuv420p"].map(String::from).to_vec()
        }
    }

    /// Roda o ffmpeg. Com `expected` (duração da saída em s), chama `on_progress(0..1)`.
    pub fn run_ffmpeg(&self, args: &[String], expected: Option<f64>, on_progress: &mut dyn FnMut(f64)) -> Result<()> {
        let mut cmd = command(&self.ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
        if expected.is_some() {
            cmd.args(["-progress", "pipe:1", "-nostats"]);
            cmd.stdout(Stdio::piped());
        } else {
            cmd.stdout(Stdio::null());
        }
        cmd.args(args).stderr(Stdio::piped());
        let mut child = cmd.spawn().with_context(|| format!("não consegui executar {}", self.ffmpeg.display()))?;
        let mut stderr = child.stderr.take().expect("stderr");
        let err_thread = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = stderr.read_to_string(&mut s);
            s
        });
        if let (Some(total), Some(out)) = (expected, child.stdout.take()) {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(v) = line.strip_prefix("out_time_us=") {
                    if let Ok(us) = v.trim().parse::<i64>() {
                        if total > 0.0 {
                            on_progress((us as f64 / 1e6 / total).clamp(0.0, 1.0));
                        }
                    }
                }
            }
        }
        let status = child.wait()?;
        let err = err_thread.join().unwrap_or_default();
        if !status.success() {
            bail!("ffmpeg falhou ({status}): {}", tail(err.trim(), 3000));
        }
        Ok(())
    }

    /// ffmpeg sem progresso, capturando o stderr completo (para filtros de análise).
    pub fn ffmpeg_stderr(&self, args: &[String]) -> Result<String> {
        let out = command(&self.ffmpeg)
            .args(["-hide_banner", "-nostdin", "-nostats"])
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()?;
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        if !out.status.success() {
            bail!("ffmpeg falhou: {}", tail(err.trim(), 2000));
        }
        Ok(err)
    }

    /// ffmpeg escrevendo na saída padrão (bytes), ex.: quadro JPEG ou áudio cru.
    pub fn ffmpeg_stdout(&self, args: &[String]) -> Result<Vec<u8>> {
        let out = command(&self.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()?;
        if !out.status.success() {
            bail!("ffmpeg falhou: {}", tail(String::from_utf8_lossy(&out.stderr).trim(), 2000));
        }
        Ok(out.stdout)
    }

    fn probe_json(&self, path: &Path, entries: &str) -> Result<Value> {
        let out = command(&self.ffprobe)
            .args(["-v", "error", "-show_entries", entries, "-of", "json"])
            .arg(path)
            .output()
            .with_context(|| format!("não consegui executar {}", self.ffprobe.display()))?;
        if !out.status.success() {
            bail!("ffprobe falhou em {}: {}", path.display(), String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(serde_json::from_slice(&out.stdout)?)
    }

    pub fn duration(&self, path: &Path) -> Result<f64> {
        let v = self.probe_json(path, "format=duration")?;
        parse_f64(&v["format"]["duration"]).ok_or_else(|| anyhow!("sem duração: {}", path.display()))
    }

    /// Duração de cada stream (vídeo, áudio) — para conferir sincronia.
    pub fn stream_durations(&self, path: &Path) -> Result<(Option<f64>, Option<f64>)> {
        let v = self.probe_json(path, "stream=codec_type,duration")?;
        let mut vd = None;
        let mut ad = None;
        for s in v["streams"].as_array().cloned().unwrap_or_default() {
            let d = parse_f64(&s["duration"]);
            match s["codec_type"].as_str() {
                Some("video") if vd.is_none() => vd = d,
                Some("audio") if ad.is_none() => ad = d,
                _ => {}
            }
        }
        Ok((vd, ad))
    }

    pub fn probe_video(&self, path: &Path) -> Result<VideoInfo> {
        let v = self.probe_json(
            path,
            "stream=codec_type,width,height,avg_frame_rate:stream_side_data=rotation:format=duration",
        )?;
        let duration = parse_f64(&v["format"]["duration"]).ok_or_else(|| anyhow!("sem duração: {}", path.display()))?;
        let streams = v["streams"].as_array().cloned().unwrap_or_default();
        let vs = streams
            .iter()
            .find(|s| s["codec_type"] == "video")
            .ok_or_else(|| anyhow!("sem imagem de vídeo: {}", path.display()))?;
        let has_audio = streams.iter().any(|s| s["codec_type"] == "audio");
        let mut w = vs["width"].as_u64().unwrap_or(0) as u32;
        let mut h = vs["height"].as_u64().unwrap_or(0) as u32;
        let rotation = vs["side_data_list"]
            .as_array()
            .and_then(|l| l.iter().find_map(|sd| sd["rotation"].as_i64()))
            .unwrap_or(0) as i32;
        if rotation.rem_euclid(180) == 90 {
            std::mem::swap(&mut w, &mut h);
        }
        let fps = vs["avg_frame_rate"]
            .as_str()
            .and_then(|r| {
                let (a, b) = r.split_once('/')?;
                let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
                (b > 0.0).then_some(a / b)
            })
            .unwrap_or(30.0);
        Ok(VideoInfo { duration, width: w, height: h, rotation, has_audio, fps })
    }

    /// Decodifica o arquivo inteiro e devolve os erros encontrados (vazio = íntegro).
    pub fn integrity_errors(&self, path: &Path) -> Result<Vec<String>> {
        let out = command(&self.ffmpeg)
            .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
            .arg(path)
            .args(["-f", "null", "-"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()?;
        let err = String::from_utf8_lossy(&out.stderr);
        let mut lines: Vec<String> = err.lines().filter(|l| !l.trim().is_empty()).map(String::from).collect();
        if !out.status.success() && lines.is_empty() {
            lines.push(format!("ffmpeg terminou com {}", out.status));
        }
        Ok(lines)
    }
}

fn parse_f64(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub duration: f64,
    /// Largura/altura de exibição (já considerando celular em pé).
    pub width: u32,
    pub height: u32,
    pub rotation: i32,
    pub has_audio: bool,
    pub fps: f64,
}

/// Cache persistente das sondagens de vídeo (chave: caminho + tamanho + data).
pub struct ProbeCache {
    file: PathBuf,
    map: HashMap<String, VideoInfo>,
    dirty: bool,
}

impl ProbeCache {
    pub fn load(work_dir: &Path) -> Self {
        let file = work_dir.join("cache").join("probe.json");
        let map = std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self { file, map, dirty: false }
    }

    fn key(path: &Path) -> String {
        let meta = std::fs::metadata(path).ok();
        let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("{}|{len}|{mtime}", path.display())
    }

    pub fn video(&mut self, tools: &Tools, path: &Path) -> Result<VideoInfo> {
        let k = Self::key(path);
        if let Some(v) = self.map.get(&k) {
            return Ok(v.clone());
        }
        let info = tools.probe_video(path)?;
        self.map.insert(k, info.clone());
        self.dirty = true;
        Ok(info)
    }

    pub fn save(&mut self) {
        if self.dirty {
            if let Ok(json) = serde_json::to_vec(&self.map) {
                let _ = crate::util::write_atomic(&self.file, &json);
            }
            self.dirty = false;
        }
    }
}
