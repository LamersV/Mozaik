//! Formato do projeto (`*.mzk`, JSON puro; o formato antigo `*.mozaik.json` continua válido). É a fonte da verdade: o app, a CLI e o MCP
//! leem e gravam este arquivo. Os valores padrão são pensados para apresentação em projetor.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    #[serde(default = "schema_version")]
    pub schema: u32,
    /// Incrementada a cada gravação; usada para detectar edição concorrente (app x MCP).
    #[serde(default)]
    pub revision: u64,
    pub name: String,
    #[serde(default)]
    pub output: Output,
    #[serde(default)]
    pub style: Style,
    #[serde(default)]
    pub rules: Rules,
    /// Fundos para telas de texto/palavra, por id (ex.: "fundo-1").
    #[serde(default)]
    pub backgrounds: BTreeMap<String, Background>,
    #[serde(default)]
    pub music: Music,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub export: Export,
}

fn schema_version() -> u32 {
    SCHEMA_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Output {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub sample_rate: u32,
}

impl Default for Output {
    fn default() -> Self {
        Self { width: 1920, height: 1080, fps: 30, sample_rate: 48000 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Style {
    /// Arquivo de fonte (TTF/OTF).
    pub font: String,
    /// Cor do texto, "#RRGGBB".
    pub text_color: String,
    /// Textos sempre em MAIÚSCULAS.
    pub uppercase: bool,
    /// Altura da linha, em múltiplos do tamanho da fonte.
    pub line_height: f32,
    /// Espaço entre parágrafos, em múltiplos do tamanho da fonte.
    pub paragraph_gap: f32,
    /// Margem interna da área de texto (fração da largura/altura da área).
    pub padding_x: f32,
    pub padding_y: f32,
    pub max_font_size: u32,
    pub min_font_size: u32,
    /// Abaixo disso a tela recebe alerta (letra pequena para projetor).
    pub warn_font_size: u32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            font: "C:/Windows/Fonts/comicbd.ttf".into(),
            text_color: "#265C1C".into(),
            uppercase: true,
            line_height: 1.32,
            paragraph_gap: 0.55,
            padding_x: 0.05,
            padding_y: 0.07,
            max_font_size: 88,
            min_font_size: 28,
            warn_font_size: 48,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Rules {
    pub photo_duration: f64,
    pub collage_duration: f64,
    pub title_duration: f64,
    pub word_duration: f64,
    pub text_duration: TextDuration,
    /// Velocidade padrão dos vídeos (1.25 = 25% mais rápido, voz no tom natural).
    pub video_speed: f64,
    /// Volume alvo dos vídeos (LUFS).
    pub video_loudness: f64,
    pub transitions: Transitions,
    /// Imagem surge do preto no início (s).
    pub fade_in: f64,
    /// Imagem escurece no final (s).
    pub fade_out: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            photo_duration: 2.0,
            collage_duration: 3.5,
            title_duration: 6.0,
            word_duration: 7.0,
            text_duration: TextDuration::default(),
            video_speed: 1.25,
            video_loudness: -16.0,
            transitions: Transitions::default(),
            fade_in: 1.0,
            fade_out: 3.0,
        }
    }
}

/// Tempo de tela do texto: max(min, palavras/wordsPerSecond + lead + transition).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TextDuration {
    /// 2.8 = leitura média (~170 palavras/min).
    pub words_per_second: f64,
    /// Tempo para olhar a tela e começar a ler.
    pub lead: f64,
    /// Parte do tempo "comida" pela transição.
    pub transition: f64,
    pub min: f64,
}

impl Default for TextDuration {
    fn default() -> Self {
        Self { words_per_second: 2.8, lead: 2.5, transition: 1.0, min: 6.0 }
    }
}

/// Duração da transição (fade cruzado) conforme a situação. A primeira regra que casar vence:
/// troca de seção, envolve texto/título/palavra, vídeo→vídeo, demais.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Transitions {
    /// Tipo de transição do xfade do ffmpeg (fade, dissolve, wipeleft, slideright...).
    #[serde(rename = "type")]
    pub kind: String,
    pub section_change: f64,
    pub involves_text: f64,
    pub video_to_video: f64,
    #[serde(rename = "default")]
    pub fallback: f64,
}

impl Default for Transitions {
    fn default() -> Self {
        Self {
            kind: "fade".into(),
            section_change: 1.0,
            involves_text: 1.0,
            video_to_video: 0.8,
            fallback: 0.5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Background {
    pub src: String,
    /// Área de texto [x0, y0, x1, y1] em frações (0..1). Ausente = detectar a área clara.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_box: Option<[f32; 4]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Music {
    /// Faixas usadas em sequência pelas zonas de música (trechos sem vídeo).
    pub tracks: Vec<Track>,
    pub fades: MusicFades,
    /// Se a música inteira couber na zona com até esta diferença, o andamento é ajustado
    /// (sem mudar o tom) para o final natural coincidir; senão a música repete com emenda.
    pub stretch_tolerance: f64,
    pub loop_crossfade: f64,
    /// Zonas mais curtas que isso ficam sem música.
    pub min_zone: f64,
}

impl Default for Music {
    fn default() -> Self {
        Self {
            tracks: vec![],
            fades: MusicFades::default(),
            stretch_tolerance: 0.08,
            loop_crossfade: 4.0,
            min_zone: 8.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Track {
    pub src: String,
    /// Corta silêncio no início e no fim do arquivo antes de encaixar.
    pub trim_silence: bool,
    /// Volume alvo (LUFS).
    pub loudness: f64,
}

impl Default for Track {
    fn default() -> Self {
        Self { src: String::new(), trim_silence: true, loudness: -17.0 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct MusicFades {
    /// Sobe no começo do vídeo.
    pub start: f64,
    /// Desce ao entrar nos vídeos (a música fica muda durante eles).
    pub into_video: f64,
    /// Sobe ao voltar para as imagens.
    pub out_of_video: f64,
    /// Desce no final.
    pub end: f64,
}

impl Default for MusicFades {
    fn default() -> Self {
        Self { start: 3.0, into_video: 3.0, out_of_video: 3.0, end: 5.0 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ItemType {
    /// Imagem pronta ocupando a tela inteira (ex.: abertura).
    Title,
    /// Parágrafos sobre um fundo, com tamanho de letra automático.
    Text,
    /// Uma palavra gigante centralizada no fundo (ex.: "FIM").
    Word,
    /// Foto inteira sobre fundo desfocado da própria foto.
    Photo,
    /// Grade de fotos com moldura branca e sombra.
    Collage,
    /// Vídeo com áudio original (a trilha fica muda).
    Video,
}

impl ItemType {
    pub fn is_textual(self) -> bool {
        matches!(self, ItemType::Title | ItemType::Text | ItemType::Word)
    }
}

/// Um cartão do storyboard. Os campos usados dependem do `type`:
/// title/photo/video: `src`; collage: `srcs`; text/word: `text` + `background`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: ItemType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub srcs: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Texto da tela; parágrafos separados por quebra de linha.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Duração fixa (s). Ausente = regra (fotos, texto por leitura, vídeo inteiro).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// Velocidade do vídeo (sobrescreve rules.videoSpeed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// Palavra: fração da área ocupada pelas letras (padrão 0.62).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<f64>,
    /// Colagem: colunas da grade (padrão: 3 em pé, 2 deitadas).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    /// Duração da transição de entrada (s), sobrescrevendo as regras.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_in: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Export {
    /// Pasta de saída (relativa ao projeto).
    pub dir: String,
    /// Nome base do arquivo (sem extensão).
    pub name: String,
}

impl Default for Export {
    fn default() -> Self {
        Self { dir: "video_final".into(), name: "video".into() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub level: Level,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    pub message: String,
}

impl Issue {
    pub fn error(item: Option<&str>, msg: impl Into<String>) -> Self {
        Self { level: Level::Error, item_id: item.map(String::from), message: msg.into() }
    }
    pub fn warning(item: Option<&str>, msg: impl Into<String>) -> Self {
        Self { level: Level::Warning, item_id: item.map(String::from), message: msg.into() }
    }
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema: SCHEMA_VERSION,
            revision: 0,
            name: name.into(),
            output: Output::default(),
            style: Style::default(),
            rules: Rules::default(),
            backgrounds: BTreeMap::new(),
            music: Music::default(),
            sections: vec![],
            export: Export::default(),
        }
    }

    pub fn items(&self) -> impl Iterator<Item = (&Section, &Item)> {
        self.sections.iter().flat_map(|s| s.items.iter().map(move |i| (s, i)))
    }

    pub fn find_item(&self, id: &str) -> Option<&Item> {
        self.items().map(|(_, i)| i).find(|i| i.id == id)
    }

    pub fn find_item_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.sections.iter_mut().flat_map(|s| s.items.iter_mut()).find(|i| i.id == id)
    }

    /// Verifica campos obrigatórios, ids e arquivos. Erros impedem o render.
    pub fn validate(&self, root: &Path) -> Vec<Issue> {
        let mut out = vec![];
        let mut ids = HashSet::new();
        let exists = |p: &str| crate::util::resolve_path(root, p).exists();
        for (id, bg) in &self.backgrounds {
            if !exists(&bg.src) {
                out.push(Issue::error(None, format!("fundo '{id}': arquivo não encontrado: {}", bg.src)));
            }
        }
        for t in &self.music.tracks {
            if !exists(&t.src) {
                out.push(Issue::error(None, format!("música não encontrada: {}", t.src)));
            }
        }
        let mut sec_ids = HashSet::new();
        for s in &self.sections {
            if !sec_ids.insert(&s.id) {
                out.push(Issue::error(None, format!("seção com id repetido: {}", s.id)));
            }
            for it in &s.items {
                let iid = Some(it.id.as_str());
                if !ids.insert(&it.id) {
                    out.push(Issue::error(iid, format!("id repetido: {}", it.id)));
                }
                let need_src = matches!(it.kind, ItemType::Title | ItemType::Photo | ItemType::Video);
                if need_src {
                    match &it.src {
                        None => out.push(Issue::error(iid, "falta o campo src")),
                        Some(p) if !exists(p) => out.push(Issue::error(iid, format!("arquivo não encontrado: {p}"))),
                        _ => {}
                    }
                }
                if it.kind == ItemType::Collage {
                    match &it.srcs {
                        None => out.push(Issue::error(iid, "falta o campo srcs")),
                        Some(v) if v.is_empty() => out.push(Issue::error(iid, "colagem sem fotos")),
                        Some(v) => {
                            for p in v.iter().filter(|p| !exists(p)) {
                                out.push(Issue::error(iid, format!("arquivo não encontrado: {p}")));
                            }
                        }
                    }
                }
                if matches!(it.kind, ItemType::Text | ItemType::Word) {
                    if it.text.as_deref().map(str::trim).unwrap_or("").is_empty() {
                        out.push(Issue::error(iid, "texto vazio"));
                    }
                    match &it.background {
                        None => out.push(Issue::error(iid, "falta o campo background")),
                        Some(b) if !self.backgrounds.contains_key(b) => {
                            out.push(Issue::error(iid, format!("fundo '{b}' não existe em backgrounds")))
                        }
                        _ => {}
                    }
                }
                if let Some(d) = it.duration {
                    if !(d > 0.0) {
                        out.push(Issue::error(iid, "duration precisa ser > 0"));
                    }
                }
                if let Some(v) = it.speed {
                    if !(0.5..=4.0).contains(&v) {
                        out.push(Issue::error(iid, "speed precisa estar entre 0.5 e 4"));
                    }
                }
            }
        }
        if self.sections.iter().all(|s| s.items.is_empty()) {
            out.push(Issue::error(None, "o projeto não tem nenhum item"));
        }
        out
    }
}

/// "#265C1C" -> [38, 92, 28]
pub fn parse_color(s: &str) -> [u8; 3] {
    let h = s.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0x265C1C);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}
