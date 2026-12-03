//! Leitura/gravação do projeto com controle de revisão (app e MCP podem editar o mesmo arquivo).

use crate::model::Project;
use crate::util::{absolute, write_atomic};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

pub fn load(path: &Path) -> Result<Project> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("não consegui ler o projeto {}", path.display()))?;
    let p: Project = serde_json::from_str(&text)
        .with_context(|| format!("projeto inválido: {}", path.display()))?;
    Ok(p)
}

/// Pasta do projeto (base dos caminhos relativos).
pub fn root_of(project_path: &Path) -> PathBuf {
    absolute(project_path).parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
}

pub fn current_revision(path: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("revision").and_then(|r| r.as_u64()).or(Some(0))
}

/// Grava o projeto. Com `expected`, recusa se o arquivo já estiver em outra revisão
/// (alguém gravou no meio). Retorna a nova revisão.
pub fn save(path: &Path, project: &mut Project, expected: Option<u64>) -> Result<u64> {
    let disk = current_revision(path);
    if let (Some(exp), Some(cur)) = (expected, disk) {
        if exp != cur {
            bail!(
                "conflito: o projeto no disco está na revisão {cur}, mas a edição partiu da revisão {exp}. \
                 Recarregue o projeto e aplique a alteração de novo."
            );
        }
    }
    project.revision = disk.unwrap_or(0).max(project.revision) + 1;
    let json = serde_json::to_string_pretty(project)?;
    write_atomic(path, json.as_bytes())?;
    Ok(project.revision)
}
