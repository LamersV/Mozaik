use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// `Command` que não abre janela de console no Windows (o app e o MCP não têm console).
pub fn command<S: AsRef<OsStr>>(program: S) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// Extensão dos projetos Mozaik (JSON puro; o app abre com duplo clique).
pub const PROJECT_EXT: &str = "mzk";

/// É um arquivo de projeto? Aceita `.mzk` e o formato antigo `*.mozaik.json` (qualquer `.json`).
pub fn is_project_file(p: &Path) -> bool {
    matches!(ext_lower(p).as_str(), "mzk" | "json")
}

/// Garante a extensão `.mzk` num caminho de projeto novo (mantém `.mzk`/`.json` se já houver).
pub fn with_project_ext(p: &Path) -> PathBuf {
    if is_project_file(p) {
        p.to_path_buf()
    } else {
        let mut s = p.as_os_str().to_os_string();
        s.push(".");
        s.push(PROJECT_EXT);
        PathBuf::from(s)
    }
}

/// Caminho de mídia do projeto (relativo à pasta do arquivo .mzk, ou absoluto).
pub fn resolve_path(root: &Path, p: &str) -> PathBuf {
    let pb = PathBuf::from(p);
    if pb.is_absolute() {
        pb
    } else {
        root.join(pb)
    }
}

/// Caminho absoluto sem o prefixo `\\?\` do canonicalize.
pub fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Caminho relativo a `root` com `/` (para gravar no projeto); absoluto se estiver fora.
pub fn rel_path(root: &Path, p: &Path) -> String {
    let root_s = absolute(root).to_string_lossy().replace('\\', "/");
    let p_s = absolute(p).to_string_lossy().replace('\\', "/");
    let root_s = root_s.trim_end_matches('/').to_string() + "/";
    if p_s.to_lowercase().starts_with(&root_s.to_lowercase()) {
        p_s[root_s.len()..].to_string()
    } else {
        p_s
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 754.2 -> "12:34.2"
pub fn mmss(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor() as u64;
    let s = t - (m as f64) * 60.0;
    format!("{m}:{s:04.1}")
}

/// "ETAPA 9 - MÊS DA CRIANÇA" -> "etapa-9-mes-da-crianca"
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars().flat_map(|c| c.to_lowercase()) {
        let c = match ch {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c if c.is_ascii_alphanumeric() => c,
            _ => '-',
        };
        if c == '-' && (out.is_empty() || out.ends_with('-')) {
            continue;
        }
        out.push(c);
    }
    out.trim_end_matches('-').to_string()
}

/// Número de ordem de um nome ("ETAPA 12.docx" -> 12; senão o primeiro número que aparecer).
pub fn order_number(name: &str) -> Option<u64> {
    let re = regex::Regex::new(r"(?i)(?:etapa|parte|cena|se[cç][aã]o)\s*(\d+)").unwrap();
    if let Some(c) = re.captures(name) {
        return c[1].parse().ok();
    }
    let re = regex::Regex::new(r"(\d+)").unwrap();
    re.captures(name).and_then(|c| c[1].parse().ok())
}

/// Pasta de trabalho do Mozaik ao lado do projeto (cache, jobs).
pub fn work_dir(root: &Path) -> PathBuf {
    root.join(".mozaik")
}

/// Sufixo único por processo e por chamada, para temporários de threads diferentes não colidirem.
pub fn unique_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// Escreve um arquivo de forma atômica (temporário + rename).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or(""),
        unique_suffix()
    ));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

pub fn ext_lower(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase()
}

pub fn is_image(p: &Path) -> bool {
    matches!(ext_lower(p).as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp")
}

pub fn is_video(p: &Path) -> bool {
    matches!(ext_lower(p).as_str(), "mp4" | "mov" | "m4v" | "mkv" | "avi" | "webm" | "3gp")
}

pub fn is_audio(p: &Path) -> bool {
    matches!(ext_lower(p).as_str(), "mp3" | "wav" | "m4a" | "aac" | "ogg" | "flac")
}

pub fn is_docx(p: &Path) -> bool {
    ext_lower(p) == "docx"
}

/// Últimos `n` caracteres (para mensagens de erro do ffmpeg).
pub fn tail(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        s.to_string()
    } else {
        chars[chars.len() - n..].iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_e_ordem() {
        assert_eq!(slug("ETAPA 9 - MÊS DA CRIANÇA"), "etapa-9-mes-da-crianca");
        assert_eq!(order_number("ETAPA 12.docx"), Some(12));
        assert_eq!(order_number("ETAPA 11 - VÍDEOS"), Some(11));
        assert_eq!(order_number("fotos"), None);
        assert_eq!(mmss(763.0), "12:43.0");
    }

    #[test]
    fn caminho_relativo() {
        let root = Path::new("D:/Videos/Festa");
        assert_eq!(rel_path(root, Path::new("d:/Videos/Festa/Fundos/fundo-1.png")), "Fundos/fundo-1.png");
    }
}
