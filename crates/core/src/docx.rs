//! Extrai os parágrafos de um .docx (sem o título "ETAPA N"/"DOCUMENTO N").

use anyhow::{Context, Result};
use std::io::Read;
use std::path::Path;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

pub fn read_paragraphs(path: &Path) -> Result<Vec<String>> {
    let file = std::fs::File::open(path).with_context(|| format!("não consegui abrir {}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).with_context(|| format!("docx inválido: {}", path.display()))?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")?.read_to_string(&mut xml)?;
    parse_document_xml(&xml)
}

pub fn parse_document_xml(xml: &str) -> Result<Vec<String>> {
    let doc = roxmltree::Document::parse(xml)?;
    let mut paras = vec![];
    for p in doc.descendants().filter(|n| n.has_tag_name((W, "p"))) {
        let texto: String = p
            .descendants()
            .filter(|n| n.has_tag_name((W, "t")))
            .filter_map(|n| n.text())
            .collect();
        let texto = texto.trim();
        if !texto.is_empty() {
            paras.push(texto.to_string());
        }
    }
    let titulo = regex::Regex::new(r"(?i)^(ETAPA|DOCUMENTO)\s*\d+$").unwrap();
    if paras.first().is_some_and(|p| titulo.is_match(p)) {
        paras.remove(0);
    }
    Ok(paras)
}

#[cfg(test)]
mod tests {
    #[test]
    fn pula_titulo() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
            <w:p><w:r><w:t>ETAPA 2</w:t></w:r></w:p>
            <w:p><w:r><w:t>Olá </w:t></w:r><w:r><w:t>mundo</w:t></w:r></w:p>
            <w:p/></w:body></w:document>"#;
        assert_eq!(super::parse_document_xml(xml).unwrap(), vec!["Olá mundo".to_string()]);
    }
}
