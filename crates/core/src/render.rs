//! Motor de render (porta do montar_video.py): telas → clipes normalizados (quadros e
//! amostras exatos) → blocos com transições → final com trilha (zonas, fades, mudo nos
//! vídeos) → presets de exportação. Tudo com cache por hash do conteúdo.

use crate::imaging::{self, TextSlide};
use crate::media::{ProbeCache, Tools};
use crate::model::{Item, ItemType, Project};
use crate::resolve::{resolve, Plan, PlanItem};
use crate::text::TextFont;
use crate::util::{resolve_path, work_dir};
use crate::ENGINE_VERSION;
use anyhow::{anyhow, bail, Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// Clipes por bloco intermediário.
const CHUNK: usize = 20;

/// Versão do desenho de texto (entra só na chave das telas de texto/palavra).
const TEXT_ENGINE_VERSION: u32 = 4;

pub const PRESETS: &[(&str, &str)] = &[
    ("projetor-1080p", "Projetor/TV 1080p, alta qualidade"),
    ("whatsapp-100mb", "WhatsApp 720p (lado menor, mantém a proporção), menos de 100 MB (enviar como Documento)"),
    ("rascunho-540p", "Rascunho 540p rápido (lado menor, mantém a proporção), para conferir"),
];

/// Callback de progresso: (etapa, fração geral 0..1, mensagem).
pub type ProgressFn<'a> = &'a (dyn Fn(&str, f64, &str) + Sync);

pub fn no_progress(_: &str, _: f64, _: &str) {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StillInfo {
    pub path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_size: Option<(u32, u32)>,
}

pub struct Renderer {
    pub project: Project,
    pub project_path: PathBuf,
    pub root: PathBuf,
    pub tools: Tools,
    pub cache: PathBuf,
    digests: Mutex<HashMap<PathBuf, String>>,
    font: OnceLock<std::result::Result<TextFont, String>>,
    backgrounds: Mutex<HashMap<String, (image::RgbImage, [f32; 4])>>,
}

fn hash_hex(s: &str) -> String {
    blake3::hash(s.as_bytes()).to_hex()[..20].to_string()
}

impl Renderer {
    pub fn open(project_path: &Path) -> Result<Self> {
        let project = crate::store::load(project_path)?;
        Self::new(project, project_path)
    }

    pub fn new(project: Project, project_path: &Path) -> Result<Self> {
        let root = crate::store::root_of(project_path);
        let cache = work_dir(&root).join("cache");
        for d in ["stills", "clips", "blocks", "music", "masters", "previews", "boxes"] {
            std::fs::create_dir_all(cache.join(d))?;
        }
        Ok(Self {
            project,
            project_path: crate::util::absolute(project_path),
            root,
            tools: Tools::discover()?,
            cache,
            digests: Mutex::new(HashMap::new()),
            font: OnceLock::new(),
            backgrounds: Mutex::new(HashMap::new()),
        })
    }

    pub fn plan(&self) -> Result<Plan> {
        let mut probes = ProbeCache::load(&work_dir(&self.root));
        resolve(&self.project, &self.root, &self.tools, &mut probes)
    }

    pub fn path(&self, p: &str) -> PathBuf {
        resolve_path(&self.root, p)
    }

    fn font(&self) -> Result<&TextFont> {
        self.font
            .get_or_init(|| TextFont::load(&self.path(&self.project.style.font)).map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|e| anyhow!("{e}"))
    }

    /// Hash do conteúdo do arquivo (detecta arquivo trocado mesmo com mesmo nome/duração).
    pub fn digest(&self, path: &Path) -> Result<String> {
        if let Some(d) = self.digests.lock().unwrap().get(path) {
            return Ok(d.clone());
        }
        let mut h = blake3::Hasher::new();
        h.update_reader(std::fs::File::open(path).with_context(|| format!("arquivo não encontrado: {}", path.display()))?)?;
        let d = h.finalize().to_hex()[..20].to_string();
        self.digests.lock().unwrap().insert(path.to_path_buf(), d.clone());
        Ok(d)
    }

    /// Fundo redimensionado + área de texto (do projeto ou detectada).
    fn background(&self, id: &str) -> Result<(image::RgbImage, [f32; 4])> {
        if let Some(b) = self.backgrounds.lock().unwrap().get(id) {
            return Ok(b.clone());
        }
        let bg = self.project.backgrounds.get(id).ok_or_else(|| anyhow!("fundo '{id}' não existe"))?;
        let (w, h) = (self.project.output.width, self.project.output.height);
        let img = imaging::load_background(&self.path(&bg.src), w, h)?;
        let tb = match bg.text_box {
            Some(b) => b,
            None => imaging::detect_text_box(&img),
        };
        self.backgrounds.lock().unwrap().insert(id.to_string(), (img.clone(), tb));
        Ok((img, tb))
    }

    pub fn text_box(&self, background: &str) -> Result<[f32; 4]> {
        Ok(self.background(background)?.1)
    }

    fn paragraphs(&self, item: &Item) -> Vec<String> {
        let up = self.project.style.uppercase;
        item.text
            .as_deref()
            .unwrap_or("")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| if up { l.to_uppercase() } else { l.to_string() })
            .collect()
    }

    /// Chave da tela estática do item (None para vídeo).
    pub fn still_key(&self, item: &Item) -> Result<Option<String>> {
        if item.kind == ItemType::Video {
            return Ok(None);
        }
        let mut srcs = vec![];
        if let Some(s) = &item.src {
            srcs.push(self.digest(&self.path(s))?);
        }
        for s in item.srcs.iter().flatten() {
            srcs.push(self.digest(&self.path(s))?);
        }
        let bg = match &item.background {
            Some(b) if matches!(item.kind, ItemType::Text | ItemType::Word) => {
                let def = self.project.backgrounds.get(b).ok_or_else(|| anyhow!("fundo '{b}' não existe"))?;
                serde_json::json!({ "src": self.digest(&self.path(&def.src))?, "box": def.text_box })
            }
            _ => serde_json::Value::Null,
        };
        let (style, text_v) = if matches!(item.kind, ItemType::Text | ItemType::Word) {
            (serde_json::to_value(&self.project.style)?, TEXT_ENGINE_VERSION)
        } else {
            (serde_json::Value::Null, 0)
        };
        let key = serde_json::json!({
            "v": ENGINE_VERSION, "tv": text_v, "kind": item.kind, "text": item.text, "fill": item.fill,
            "columns": item.columns, "srcs": srcs, "bg": bg, "style": style,
            "w": self.project.output.width, "h": self.project.output.height,
        });
        Ok(Some(hash_hex(&key.to_string())))
    }

    /// Gera (ou reaproveita) a tela estática do item.
    pub fn ensure_still(&self, item: &Item) -> Result<StillInfo> {
        let key = self.still_key(item)?.ok_or_else(|| anyhow!("vídeo não tem tela estática"))?;
        let ext = if matches!(item.kind, ItemType::Photo | ItemType::Collage) { "jpg" } else { "png" };
        let path = self.cache.join("stills").join(format!("{key}.{ext}"));
        let meta = self.cache.join("stills").join(format!("{key}.json"));
        if path.exists() && meta.exists() {
            if let Ok(info) = serde_json::from_str::<StillInfo>(&std::fs::read_to_string(&meta)?) {
                return Ok(StillInfo { path, ..info });
            }
        }
        let (w, h) = (self.project.output.width, self.project.output.height);
        let mut info = StillInfo { path: path.clone(), font_size: None, source_size: None };
        match item.kind {
            ItemType::Title => {
                let img = imaging::render_title(&self.path(item.src.as_deref().unwrap_or("")), w, h)?;
                imaging::save_png(&img, &path)?;
            }
            ItemType::Photo => {
                let (img, orig) = imaging::render_photo(&self.path(item.src.as_deref().unwrap_or("")), w, h)?;
                info.source_size = Some(orig);
                imaging::save_jpeg(&img, &path, 92)?;
            }
            ItemType::Collage => {
                let srcs: Vec<PathBuf> = item.srcs.iter().flatten().map(|s| self.path(s)).collect();
                if srcs.len() == 1 {
                    let (img, orig) = imaging::render_photo(&srcs[0], w, h)?;
                    info.source_size = Some(orig);
                    imaging::save_jpeg(&img, &path, 92)?;
                } else {
                    let cols = match item.columns {
                        Some(c) => c,
                        None => {
                            let (pw, ph) = imaging::oriented_dims(&srcs[0])?;
                            if ph > pw { 3 } else { 2 }
                        }
                    };
                    let img = imaging::render_collage(&srcs, cols, w, h)?;
                    imaging::save_jpeg(&img, &path, 92)?;
                }
            }
            ItemType::Text | ItemType::Word => {
                let bgid = item.background.as_deref().ok_or_else(|| anyhow!("{}: sem background", item.id))?;
                let (bg, tb) = self.background(bgid)?;
                let font = self.font()?;
                let TextSlide { image, font_size } = if item.kind == ItemType::Text {
                    imaging::render_text(&bg, tb, &self.paragraphs(item), font, &self.project.style)
                } else {
                    let word = self.paragraphs(item).join(" ");
                    imaging::render_word(&bg, tb, &word, item.fill.unwrap_or(0.62) as f32, font, &self.project.style)
                }
                .with_context(|| format!("item {}", item.id))?;
                info.font_size = Some(font_size);
                imaging::save_png(&image, &path)?;
            }
            ItemType::Video => unreachable!(),
        }
        crate::util::write_atomic(&meta, serde_json::to_string(&info)?.as_bytes())?;
        Ok(info)
    }

    /// Gera todas as telas em paralelo. Retorna id do item → tela.
    pub fn ensure_stills(&self, progress: ProgressFn) -> Result<HashMap<String, StillInfo>> {
        let items: Vec<&Item> = self.project.items().map(|(_, i)| i).filter(|i| i.kind != ItemType::Video).collect();
        let done = AtomicUsize::new(0);
        let n = items.len().max(1);
        let res: Vec<(String, StillInfo)> = items
            .par_iter()
            .map(|it| {
                let s = self.ensure_still(it)?;
                let k = done.fetch_add(1, Ordering::Relaxed) + 1;
                progress("telas", k as f64 / n as f64, &format!("tela {k}/{n}"));
                Ok((it.id.clone(), s))
            })
            .collect::<Result<_>>()?;
        Ok(res.into_iter().collect())
    }

    fn clip_path(&self, item: &Item, p: &PlanItem, stills: &HashMap<String, StillInfo>) -> Result<PathBuf> {
        let o = &self.project.output;
        let key = if item.kind == ItemType::Video {
            let d = self.digest(&self.path(item.src.as_deref().unwrap_or("")))?;
            format!(
                "video|{ENGINE_VERSION}|{d}|{}|{}|{}|{}x{}|{}|{}",
                p.frames, p.speed, self.project.rules.video_loudness, o.width, o.height, o.fps, o.sample_rate
            )
        } else {
            let s = stills.get(&item.id).ok_or_else(|| anyhow!("tela ausente: {}", item.id))?;
            format!("still|{ENGINE_VERSION}|{}|{}|{}x{}|{}|{}", s.path.display(), p.frames, o.width, o.height, o.fps, o.sample_rate)
        };
        Ok(self.cache.join("clips").join(format!("{}.mkv", hash_hex(&key))))
    }

    fn make_still_clip(&self, img: &Path, frames: u64, dest: &Path) -> Result<()> {
        let o = &self.project.output;
        let dur = format!("{:.4}", frames as f64 / o.fps as f64);
        let mut a: Vec<String> = vec![];
        a.extend(["-loop", "1", "-framerate"].map(String::from));
        a.push(o.fps.to_string());
        a.extend(["-t".into(), dur.clone(), "-i".into(), img.display().to_string()]);
        a.extend(["-f".into(), "lavfi".into(), "-t".into(), dur.clone(), "-i".into()]);
        a.push(format!("anullsrc=r={}:cl=stereo", o.sample_rate));
        a.push("-vf".into());
        a.push(format!("scale={}:{},setsar=1,format=yuv420p,fps={}", o.width, o.height, o.fps));
        a.extend(self.tools.video_encoder(16));
        a.extend(["-c:a".into(), "pcm_s16le".into(), "-t".into(), dur]);
        self.encode_to(a, dest)
    }

    fn make_video_clip(&self, src: &Path, frames: u64, speed: f64, has_audio: bool, dest: &Path) -> Result<()> {
        let o = &self.project.output;
        let (w, h, fps, sr) = (o.width, o.height, o.fps, o.sample_rate);
        let amostras = frames * sr as u64 / fps as u64;
        let loud = self.project.rules.video_loudness;
        // vídeo em pé: imagem inteira no centro + a própria imagem desfocada nas laterais
        let mut fc = format!(
            "[0:v]setpts=(PTS-STARTPTS)/{speed},fps={fps},split=2[a][b];\
             [a]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},\
             scale={}:{},boxblur=6:2,scale={w}:{h},eq=brightness=-0.12[bg];\
             [b]scale={w}:{h}:force_original_aspect_ratio=decrease[fg];\
             [bg][fg]overlay=(W-w)/2:(H-h)/2,setsar=1,format=yuv420p,\
             tpad=stop_mode=clone:stop_duration=2,trim=end_frame={frames},setpts=PTS-STARTPTS[v];",
            w / 8,
            h / 8
        );
        let mut a: Vec<String> = vec!["-i".into(), src.display().to_string()];
        if has_audio {
            fc.push_str(&format!(
                "[0:a]aresample={sr},aformat=channel_layouts=stereo,atempo={speed},\
                 loudnorm=I={loud}:TP=-1.5:LRA=11,aresample={sr},asetpts=PTS-STARTPTS,\
                 apad=whole_len={amostras},atrim=end_sample={amostras}[au]"
            ));
        } else {
            a.extend(["-f".into(), "lavfi".into(), "-i".into(), format!("anullsrc=r={sr}:cl=stereo")]);
            fc.push_str(&format!("[1:a]apad=whole_len={amostras},atrim=end_sample={amostras}[au]"));
        }
        a.extend(["-filter_complex".into(), fc, "-map".into(), "[v]".into(), "-map".into(), "[au]".into()]);
        a.extend(self.tools.video_encoder(16));
        a.extend(["-c:a".into(), "pcm_s16le".into(), "-ar".into(), sr.to_string()]);
        self.encode_to(a, dest)
    }

    /// Roda o ffmpeg gravando num temporário e renomeia no fim (cache nunca fica pela metade).
    fn encode_to(&self, mut args: Vec<String>, dest: &Path) -> Result<()> {
        let tmp = tmp_path(dest);
        args.push(tmp.display().to_string());
        self.tools.run_ffmpeg(&args, None, &mut |_| {})?;
        std::fs::rename(&tmp, dest)?;
        Ok(())
    }

    /// filter_complex encadeando entradas com xfade/acrossfade. `trans[i]` = transição entre i e i+1.
    fn xfade_chain(&self, durs: &[f64], trans: &[f64], extra_v: &str) -> (String, f64) {
        let o = &self.project.output;
        let (fps, sr) = (o.fps as f64, o.sample_rate as u64);
        let kind = &self.project.rules.transitions.kind;
        let mut parts = vec![];
        for (i, d) in durs.iter().enumerate() {
            let q = (d * fps).round() as u64;
            let am = q * sr / o.fps as u64;
            parts.push(format!(
                "[{i}:v]fps={},settb=1/{},setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop_duration=1,trim=end_frame={q}[v{i}];\
                 [{i}:a]aresample={sr},aformat=sample_fmts=fltp:channel_layouts=stereo,asetpts=PTS-STARTPTS,\
                 apad=whole_len={am},atrim=end_sample={am}[a{i}]",
                o.fps, o.fps
            ));
        }
        let (mut v, mut a, mut acc) = ("v0".to_string(), "a0".to_string(), durs[0]);
        for i in 1..durs.len() {
            let t = trans[i - 1];
            let off = acc - t;
            parts.push(format!(
                "[{v}][v{i}]xfade=transition={kind}:duration={t}:offset={off:.4}[vx{i}];\
                 [{a}][a{i}]acrossfade=d={t}:c1=tri:c2=tri[ax{i}]"
            ));
            v = format!("vx{i}");
            a = format!("ax{i}");
            acc += durs[i] - t;
        }
        parts.push(format!("[{v}]null{extra_v}[vout];[{a}]anull[aout]"));
        (parts.join(";"), acc)
    }

    /// Música normalizada (sem silêncio nas pontas), em cache. Retorna (wav, duração).
    fn ensure_music(&self, idx: usize) -> Result<(PathBuf, f64)> {
        let t = &self.project.music.tracks[idx];
        let src = self.path(&t.src);
        let sr = self.project.output.sample_rate;
        let key = format!("music|{ENGINE_VERSION}|{}|{}|{}|{sr}", self.digest(&src)?, t.trim_silence, t.loudness);
        let dest = self.cache.join("music").join(format!("{}.wav", hash_hex(&key)));
        if !dest.exists() {
            let mut af = String::new();
            if t.trim_silence {
                af.push_str(
                    "silenceremove=start_periods=1:start_threshold=-50dB,areverse,\
                     silenceremove=start_periods=1:start_threshold=-50dB,areverse,",
                );
            }
            af.push_str(&format!("loudnorm=I={}:TP=-1.5:LRA=11,aresample={sr}", t.loudness));
            let args: Vec<String> = vec![
                "-i".into(),
                src.display().to_string(),
                "-af".into(),
                af,
                "-ac".into(),
                "2".into(),
                "-c:a".into(),
                "pcm_s16le".into(),
            ];
            self.encode_to(args, &dest)?;
        }
        Ok((dest.clone(), self.tools.duration(&dest)?))
    }

    /// Trecho de trilha com `len` segundos, fades e atraso. Se a música inteira for só um pouco
    /// mais curta/longa que o trecho, ajusta o andamento (sem mudar o tom); senão repete com emenda.
    fn music_segment(&self, input: usize, name: &str, dur_music: f64, len: f64, delay: f64, fin: f64, fout: f64) -> String {
        let m = &self.project.music;
        let x = m.loop_crossfade;
        let fator = dur_music / len;
        let ajuste = if (1.0 - m.stretch_tolerance..=1.0 + m.stretch_tolerance).contains(&fator) {
            format!("atempo={fator:.5},")
        } else {
            String::new()
        };
        let copias = if !ajuste.is_empty() { 1 } else { (((len + x) / (dur_music - x)).ceil() as usize).max(1) };
        let mut p = vec![format!(
            "[{input}:a]aformat=sample_fmts=fltp:channel_layouts=stereo,{ajuste}asplit={copias}{}",
            (0..copias).map(|c| format!("[{name}c{c}]")).collect::<String>()
        )];
        let mut cur = format!("{name}c0");
        for c in 1..copias {
            p.push(format!("[{cur}][{name}c{c}]acrossfade=d={x}:c1=qsin:c2=qsin[{name}l{c}]"));
            cur = format!("{name}l{c}");
        }
        p.push(format!(
            "[{cur}]apad,atrim=0:{len:.3},asetpts=PTS-STARTPTS,afade=t=in:d={fin},\
             afade=t=out:st={:.3}:d={fout},adelay={}:all=1[{name}]",
            (len - fout).max(0.0),
            (delay * 1000.0) as u64
        ));
        p.join(";")
    }

    /// Render completo. Retorna o arquivo publicado na pasta de exportação.
    pub fn render(&self, preset: &str, progress: ProgressFn) -> Result<PathBuf> {
        if !PRESETS.iter().any(|(p, _)| *p == preset) {
            bail!("preset desconhecido: {preset} (use {})", PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", "));
        }
        let errors: Vec<String> = self
            .project
            .validate(&self.root)
            .into_iter()
            .filter(|i| i.level == crate::model::Level::Error)
            .map(|i| format!("{}{}", i.item_id.map(|x| format!("{x}: ")).unwrap_or_default(), i.message))
            .collect();
        if !errors.is_empty() {
            bail!("o projeto tem erros:\n- {}", errors.join("\n- "));
        }
        progress("plano", 0.0, "calculando tempos");
        let plan = self.plan()?;
        let items: HashMap<&str, &Item> = self.project.items().map(|(_, i)| (i.id.as_str(), i)).collect();

        // 1. telas (0..10%)
        let stills = self.ensure_stills(&|_, f, m| progress("telas", 0.10 * f, m))?;

        // 2. clipes normalizados (10..45%)
        let mut clips = vec![];
        let mut todo = vec![];
        let mut probes = ProbeCache::load(&work_dir(&self.root));
        for p in &plan.items {
            let it = items[p.item_id.as_str()];
            let path = self.clip_path(it, p, &stills)?;
            if !path.exists() {
                let has_audio = if it.kind == ItemType::Video {
                    probes.video(&self.tools, &self.path(it.src.as_deref().unwrap_or("")))?.has_audio
                } else {
                    false
                };
                todo.push((p, it, path.clone(), has_audio));
            }
            clips.push(path);
        }
        let n_todo = todo.len().max(1);
        let done = AtomicUsize::new(0);
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build()?;
        pool.install(|| {
            todo.par_iter().try_for_each(|(p, it, path, has_audio)| -> Result<()> {
                if it.kind == ItemType::Video {
                    self.make_video_clip(&self.path(it.src.as_deref().unwrap_or("")), p.frames, p.speed, *has_audio, path)
                } else {
                    self.make_still_clip(&stills[&it.id].path, p.frames, path)
                }
                .with_context(|| format!("clipe do item {}", it.id))?;
                let k = done.fetch_add(1, Ordering::Relaxed) + 1;
                progress("clipes", 0.10 + 0.35 * k as f64 / n_todo as f64, &format!("clipe {k}/{}", todo.len()));
                Ok(())
            })
        })?;

        // 3. blocos de ~20 clipes com as transições internas (45..70%)
        let trans: Vec<f64> = plan.items.iter().skip(1).map(|p| p.transition_in).collect();
        let mut blocks = vec![];
        let n_blocks = plan.items.len().div_ceil(CHUNK);
        for (b, k) in (0..plan.items.len()).step_by(CHUNK).enumerate() {
            let group = &plan.items[k..(k + CHUNK).min(plan.items.len())];
            let durs: Vec<f64> = group.iter().map(|p| p.duration).collect();
            let tr = &trans[k..k + group.len() - 1];
            let (fc, dur) = self.xfade_chain(&durs, tr, "");
            let inputs: Vec<String> = clips[k..k + group.len()].iter().flat_map(|c| ["-i".into(), c.display().to_string()]).collect();
            let key = hash_hex(&format!("block|{fc}|{}", inputs.join("|")));
            let dest = self.cache.join("blocks").join(format!("{key}.mkv"));
            if !dest.exists() {
                let mut a = inputs.clone();
                a.extend(["-filter_complex".into(), fc, "-map".into(), "[vout]".into(), "-map".into(), "[aout]".into()]);
                a.extend(self.tools.video_encoder(16));
                a.extend(["-c:a".into(), "pcm_s16le".into()]);
                let tmp = tmp_path(&dest);
                a.push(tmp.display().to_string());
                let base = 0.45 + 0.25 * b as f64 / n_blocks as f64;
                self.tools.run_ffmpeg(&a, Some(dur), &mut |f| {
                    progress("blocos", base + 0.25 * f / n_blocks as f64, &format!("bloco {}/{n_blocks}", b + 1))
                })?;
                std::fs::rename(&tmp, &dest)?;
            }
            blocks.push((dest, dur, k));
        }
        progress("blocos", 0.70, "blocos prontos");

        // 4. final: blocos + trilha (70..100%)
        let draft = preset == "rascunho-540p";
        let total = plan.total;
        let r = &self.project.rules;
        let mut extra_v = format!(
            ",fade=t=in:d={},fade=t=out:st={:.3}:d={}",
            r.fade_in,
            (total - r.fade_out).max(0.0),
            r.fade_out
        );
        if draft {
            let (w, h) = self.scaled_output(540);
            extra_v.push_str(&format!(",scale={w}:{h}"));
        }
        let block_durs: Vec<f64> = blocks.iter().map(|b| b.1).collect();
        let block_trans: Vec<f64> = blocks.iter().skip(1).map(|b| trans[b.2 - 1]).collect();
        let (mut fc, _) = self.xfade_chain(&block_durs, &block_trans, &extra_v);
        let mut inputs: Vec<String> = blocks.iter().flat_map(|b| ["-i".into(), b.0.display().to_string()]).collect();
        let mut mus = String::new();
        for (z, zone) in plan.music_zones.iter().enumerate() {
            let (wav, dur_music) = self.ensure_music(zone.track)?;
            inputs.extend(["-i".into(), wav.display().to_string()]);
            let name = format!("m{z}");
            fc.push(';');
            fc.push_str(&self.music_segment(
                blocks.len() + z,
                &name,
                dur_music,
                zone.end - zone.start,
                zone.start,
                zone.fade_in,
                zone.fade_out,
            ));
            mus.push_str(&format!("[{name}]"));
        }
        fc.push_str(&format!(
            ";[aout]{mus}amix=inputs={}:normalize=0:duration=first,alimiter=limit=0.95[amix]",
            1 + plan.music_zones.len()
        ));
        let mut enc: Vec<String> = if draft { self.tools.fast_encoder() } else { self.tools.video_encoder(19) };
        enc.extend(["-c:a".into(), "aac".into(), "-b:a".into(), if draft { "128k".into() } else { "192k".into() }]);
        enc.extend(["-movflags".into(), "+faststart".into()]);
        let key = hash_hex(&format!("master|{fc}|{}|{}", inputs.join("|"), enc.join(" ")));
        let master = self.cache.join("masters").join(format!("{key}.mp4"));
        let span = if preset == "whatsapp-100mb" { 0.15 } else { 0.30 };
        if !master.exists() {
            let mut a = inputs;
            a.extend(["-filter_complex".into(), fc, "-map".into(), "[vout]".into(), "-map".into(), "[amix]".into()]);
            a.extend(enc);
            let tmp = tmp_path(&master);
            a.push(tmp.display().to_string());
            self.tools.run_ffmpeg(&a, Some(total), &mut |f| progress("final", 0.70 + span * f, "montando o vídeo final"))?;
            std::fs::rename(&tmp, &master)?;
        }

        let out_dir = self.path(&self.project.export.dir);
        std::fs::create_dir_all(&out_dir)?;
        let name = &self.project.export.name;
        let out = match preset {
            "whatsapp-100mb" => {
                let wa = self.whatsapp(&master, total, &|f| progress("whatsapp", 0.85 + 0.15 * f, "versão WhatsApp"))?;
                publish(&wa, &out_dir.join(format!("{name}_WhatsApp.mp4")))?
            }
            "rascunho-540p" => publish(&master, &out_dir.join(format!("{name}_rascunho.mp4")))?,
            _ => publish(&master, &out_dir.join(format!("{name}.mp4")))?,
        };
        progress("pronto", 1.0, &out.display().to_string());
        Ok(out)
    }

    /// Dimensões da saída reduzidas para o lado menor ter `short` px, mantendo a proporção
    /// (deitado 1920x1080 → 1280x720; em pé 1080x1440 → 720x960). Nunca amplia; lados pares.
    fn scaled_output(&self, short: u32) -> (u32, u32) {
        scale_to_short_side(self.project.output.width, self.project.output.height, short)
    }

    /// 720p (lado menor), x264 em 2 passadas, com bitrate calculado para ficar abaixo de 100 MB.
    fn whatsapp(&self, master: &Path, total: f64, progress: &(dyn Fn(f64) + Sync)) -> Result<PathBuf> {
        let alvo_bytes = 97_500_000.0;
        let audio = 128_000.0;
        let video_kbps = (((alvo_bytes * 8.0 / total) - audio) * 0.985 / 1000.0).floor().max(300.0) as u64;
        let (w, h) = self.scaled_output(720);
        let vf = format!("scale={w}:{h}:flags=lanczos");
        let key = hash_hex(&format!("wa|{}|{video_kbps}|{vf}", master.display()));
        let dest = self.cache.join("masters").join(format!("{key}_wa.mp4"));
        if dest.exists() {
            return Ok(dest);
        }
        let passlog = self.cache.join("masters").join(format!("{key}_2pass"));
        let common = |pass: &str| -> Vec<String> {
            vec![
                "-i".into(),
                master.display().to_string(),
                "-vf".into(),
                vf.clone(),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "slow".into(),
                "-b:v".into(),
                format!("{video_kbps}k"),
                "-pass".into(),
                pass.into(),
                "-passlogfile".into(),
                passlog.display().to_string(),
            ]
        };
        let mut a1 = common("1");
        a1.extend(["-an".into(), "-f".into(), "null".into(), "-".into()]);
        self.tools.run_ffmpeg(&a1, Some(total), &mut |f| progress(f * 0.5))?;
        let mut a2 = common("2");
        a2.extend(
            ["-maxrate", "2500k", "-bufsize", "3000k", "-pix_fmt", "yuv420p", "-profile:v", "high", "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart"]
                .map(String::from),
        );
        let tmp = tmp_path(&dest);
        a2.push(tmp.display().to_string());
        self.tools.run_ffmpeg(&a2, Some(total), &mut |f| progress(0.5 + f * 0.5))?;
        std::fs::rename(&tmp, &dest)?;
        for e in ["log", "log.mbtree"] {
            let _ = std::fs::remove_file(passlog.with_extension(e));
            let _ = std::fs::remove_file(PathBuf::from(format!("{}-0.{e}", passlog.display())));
        }
        Ok(dest)
    }
}

fn scale_to_short_side(w: u32, h: u32, short: u32) -> (u32, u32) {
    let menor = w.min(h).max(1);
    if menor <= short {
        return (w & !1, h & !1);
    }
    let f = short as f64 / menor as f64;
    let par = |x: u32| (((x as f64 * f) / 2.0).round() as u32 * 2).max(2);
    (par(w), par(h))
}

#[cfg(test)]
mod tests {
    use super::scale_to_short_side;

    #[test]
    fn escala_mantem_proporcao() {
        assert_eq!(scale_to_short_side(1920, 1080, 720), (1280, 720));
        assert_eq!(scale_to_short_side(1080, 1440, 720), (720, 960));
        assert_eq!(scale_to_short_side(1080, 1920, 720), (720, 1280));
        assert_eq!(scale_to_short_side(1920, 1080, 540), (960, 540));
        assert_eq!(scale_to_short_side(640, 480, 720), (640, 480));
    }
}

fn tmp_path(dest: &Path) -> PathBuf {
    let ext = dest.extension().and_then(|e| e.to_str()).unwrap_or("bin");
    dest.with_extension(format!("tmp.{}.{ext}", crate::util::unique_suffix()))
}

/// Coloca o resultado na pasta de exportação (hard link quando possível; senão cópia).
fn publish(src: &Path, dest: &Path) -> Result<PathBuf> {
    if dest.exists() {
        std::fs::remove_file(dest).with_context(|| {
            format!("não consegui substituir {} (o vídeo está aberto em algum player?)", dest.display())
        })?;
    }
    if std::fs::hard_link(src, dest).is_err() {
        std::fs::copy(src, dest).with_context(|| format!("não consegui copiar para {}", dest.display()))?;
    }
    Ok(dest.to_path_buf())
}
