//! Núcleo do Mozaik.
//!
//! Tudo que o app (Tauri), a CLI e o servidor MCP fazem passa por aqui:
//! modelo do projeto ([`model`]), regras de tempo/transição ([`resolve`]),
//! geração das telas ([`imaging`]), render com ffmpeg ([`render`]),
//! jobs em processo separado ([`jobs`]) e verificação ([`qa`]).

pub mod docx;
pub mod imaging;
pub mod importer;
pub mod jobs;
pub mod media;
pub mod model;
pub mod preview;
pub mod qa;
pub mod render;
pub mod resolve;
pub mod store;
pub mod text;
pub mod util;

pub use model::*;

/// Entra nas chaves de cache: mudar quando o resultado visual/sonoro do motor mudar.
pub const ENGINE_VERSION: &str = "mozaik-engine-1";

/// JSON Schema do projeto, sem `$ref` (bom para gerar Zod e para as tools MCP).
pub fn project_json_schema() -> serde_json::Value {
    let settings = schemars::generate::SchemaSettings::draft2020_12().with(|s| {
        s.inline_subschemas = true;
    });
    let schema = settings.into_generator().into_root_schema_for::<Project>();
    serde_json::to_value(schema).expect("schema serializável")
}
