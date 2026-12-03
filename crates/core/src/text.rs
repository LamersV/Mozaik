//! Medição, quebra de linha e desenho de texto (equivalente ao Pillow do script original:
//! tamanho de fonte em pixels por "em", âncora no topo do ascendente).

use ab_glyph::{point, Font, FontVec, GlyphId, PxScale, ScaleFont};
use anyhow::{anyhow, Result};
use image::RgbImage;
use std::path::Path;

pub struct TextFont {
    font: FontVec,
}

impl TextFont {
    pub fn load(path: &Path) -> Result<Self> {
        let data = std::fs::read(path).map_err(|e| anyhow!("fonte {}: {e}", path.display()))?;
        let font = FontVec::try_from_vec(data).map_err(|_| anyhow!("fonte inválida: {}", path.display()))?;
        Ok(Self { font })
    }

    /// Escala do ab_glyph para um tamanho em pixels por em (como o Pillow).
    fn scale(&self, size: f32) -> PxScale {
        let upem = self.font.units_per_em().unwrap_or(2048.0);
        PxScale::from(size * self.font.height_unscaled() / upem)
    }

    /// (ascendente, descendente) em pixels, positivos, arredondados para cima (como o FreeType).
    pub fn metrics(&self, size: f32) -> (f32, f32) {
        let sf = self.font.as_scaled(self.scale(size));
        (sf.ascent().ceil(), (-sf.descent()).ceil())
    }

    /// Posição de cada letra. Avanços e kerning arredondados a pixels inteiros, como o
    /// FreeType com hinting faz no Pillow — senão a quebra de linha muda em casos-limite.
    fn glyphs(&self, text: &str, size: f32) -> Vec<(GlyphId, f32)> {
        let sf = self.font.as_scaled(self.scale(size));
        let mut caret = 0.0;
        let mut prev: Option<GlyphId> = None;
        let mut out = vec![];
        for ch in text.chars() {
            let id = self.font.glyph_id(ch);
            if let Some(p) = prev {
                caret += sf.kern(p, id).round();
            }
            out.push((id, caret));
            caret += sf.h_advance(id).round();
            prev = Some(id);
        }
        out.push((GlyphId(0), caret)); // sentinela com a largura total
        out
    }

    /// Largura de avanço do texto.
    pub fn width(&self, text: &str, size: f32) -> f32 {
        self.glyphs(text, size).last().map(|g| g.1).unwrap_or(0.0)
    }

    /// Caixa do texto (x0, y0, x1, y1) com origem no topo do ascendente: vertical pela tinta,
    /// horizontal até o maior entre a tinta e o avanço (como o getbbox do Pillow).
    pub fn ink_bounds(&self, text: &str, size: f32) -> Option<(f32, f32, f32, f32)> {
        let advance = self.width(text, size);
        self.raw_ink_bounds(text, size).map(|(a, b, c, d)| (a.min(0.0), b, c.max(advance), d))
    }

    fn raw_ink_bounds(&self, text: &str, size: f32) -> Option<(f32, f32, f32, f32)> {
        let scale = self.scale(size);
        let (asc, _) = self.metrics(size);
        let gl = self.glyphs(text, size);
        let mut b: Option<(f32, f32, f32, f32)> = None;
        for (id, x) in &gl[..gl.len() - 1] {
            let g = id.with_scale_and_position(scale, point(*x, asc));
            if let Some(o) = self.font.outline_glyph(g) {
                let r = o.px_bounds();
                b = Some(match b {
                    None => (r.min.x, r.min.y, r.max.x, r.max.y),
                    Some((a, c, d, e)) => (a.min(r.min.x), c.min(r.min.y), d.max(r.max.x), e.max(r.max.y)),
                });
            }
        }
        b
    }

    /// Desenha `text` com o canto superior esquerdo (topo do ascendente) em (x, y).
    pub fn draw(&self, img: &mut RgbImage, text: &str, size: f32, x: f32, y: f32, color: [u8; 3]) {
        let scale = self.scale(size);
        let (asc, _) = self.metrics(size);
        let (w, h) = (img.width() as i32, img.height() as i32);
        let gl = self.glyphs(text, size);
        for (id, gx) in &gl[..gl.len() - 1] {
            let g = id.with_scale_and_position(scale, point(x + gx, y + asc));
            if let Some(o) = self.font.outline_glyph(g) {
                let r = o.px_bounds();
                o.draw(|px, py, c| {
                    let xx = r.min.x as i32 + px as i32;
                    let yy = r.min.y as i32 + py as i32;
                    if xx >= 0 && yy >= 0 && xx < w && yy < h {
                        let c = c.clamp(0.0, 1.0);
                        let p = img.get_pixel_mut(xx as u32, yy as u32);
                        for k in 0..3 {
                            p.0[k] = (p.0[k] as f32 * (1.0 - c) + color[k] as f32 * c).round() as u8;
                        }
                    }
                });
            }
        }
    }

    /// Quebra gulosa por palavras para caber em `width`.
    pub fn wrap(&self, text: &str, size: f32, width: f32) -> Vec<String> {
        let mut lines = vec![];
        let mut cur = String::new();
        for word in text.split_whitespace() {
            let test = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if cur.is_empty() || self.width(&test, size) <= width {
                cur = test;
            } else {
                lines.push(std::mem::take(&mut cur));
                cur = word.to_string();
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        lines
    }
}

#[derive(Debug, Clone)]
pub struct TextLayout {
    pub size: u32,
    pub line_height: i32,
    pub gap: i32,
    pub blocks: Vec<Vec<String>>,
    pub height: i32,
}

/// Maior fonte (de 2 em 2 px) em que todos os parágrafos cabem na caixa.
pub fn layout(
    font: &TextFont,
    paras: &[String],
    width: f32,
    height: f32,
    max: u32,
    min: u32,
    line_height: f32,
    gap: f32,
) -> Option<TextLayout> {
    let mut size = max;
    loop {
        let s = size as f32;
        let lh = (s * line_height) as i32;
        let g = (s * gap) as i32;
        let blocks: Vec<Vec<String>> = paras.iter().map(|p| font.wrap(p, s, width)).collect();
        let total: i32 = blocks.iter().map(|b| b.len() as i32 * lh).sum::<i32>() + g * (blocks.len() as i32 - 1).max(0);
        if total as f32 <= height {
            return Some(TextLayout { size, line_height: lh, gap: g, blocks, height: total });
        }
        if size < min + 2 {
            return None;
        }
        size -= 2;
    }
}
