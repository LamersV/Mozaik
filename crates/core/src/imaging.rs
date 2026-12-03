//! Geração das telas estáticas (porta do preparar_assets.py):
//! título, texto sobre fundo, palavra gigante, foto com fundo desfocado e colagem.

use crate::model::Style;
use crate::text::{layout, TextFont};
use anyhow::{anyhow, Result};
use image::imageops::{self, FilterType};
use image::{DynamicImage, GrayImage, ImageDecoder, ImageReader, RgbImage};
use rayon::prelude::*;
use std::path::{Path, PathBuf};

/// Abre a imagem já girada conforme o EXIF (fotos de celular).
pub fn load_oriented(path: &Path) -> Result<DynamicImage> {
    let mut decoder = ImageReader::open(path)
        .map_err(|e| anyhow!("{}: {e}", path.display()))?
        .with_guessed_format()?
        .into_decoder()
        .map_err(|e| anyhow!("{}: {e}", path.display()))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// Dimensões de exibição (EXIF aplicado) sem decodificar os pixels.
pub fn oriented_dims(path: &Path) -> Result<(u32, u32)> {
    use image::metadata::Orientation::*;
    let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let (w, h) = decoder.dimensions();
    let o = decoder.orientation().unwrap_or(NoTransforms);
    Ok(match o {
        Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH => (h, w),
        _ => (w, h),
    })
}

fn darken(img: &mut RgbImage, factor: f32) {
    for p in img.pixels_mut() {
        for c in p.0.iter_mut() {
            *c = (*c as f32 * factor).round() as u8;
        }
    }
}

/// Preenche (w, h) cortando o excesso, centralizado (ImageOps.fit).
fn cover(img: &DynamicImage, w: u32, h: u32) -> RgbImage {
    img.resize_to_fill(w, h, FilterType::Lanczos3).to_rgb8()
}

/// Cabe inteira em (w, h), mantendo a proporção (ImageOps.contain).
fn contain(img: &DynamicImage, w: u32, h: u32) -> RgbImage {
    img.resize(w, h, FilterType::Lanczos3).to_rgb8()
}

/// Reduz, desfoca, amplia e escurece (fundo das fotos).
fn soft_background(full: &RgbImage, div: u32, sigma: f32, keep: f32) -> RgbImage {
    let (w, h) = full.dimensions();
    let small = imageops::resize(full, w / div, h / div, FilterType::Triangle);
    let small = imageops::blur(&small, sigma);
    let mut big = imageops::resize(&small, w, h, FilterType::CatmullRom);
    darken(&mut big, keep);
    big
}

/// Escurece `img` conforme a máscara (desenhada em escala reduzida), desfocada.
fn apply_shadow(img: &mut RgbImage, mask_small: &GrayImage, sigma_small: f32) {
    let blurred = imageops::blur(mask_small, sigma_small);
    let big = imageops::resize(&blurred, img.width(), img.height(), FilterType::Triangle);
    for (p, m) in img.pixels_mut().zip(big.pixels()) {
        let a = m.0[0] as f32 / 255.0;
        if a > 0.0 {
            for c in p.0.iter_mut() {
                *c = (*c as f32 * (1.0 - a)).round() as u8;
            }
        }
    }
}

/// Cobertura (0..1) de um retângulo arredondado no centro do pixel (antisserrilhado).
fn rounded_coverage(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let r = r.min(hw).min(hh).max(0.0);
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    (0.5 - (outside + inside - r)).clamp(0.0, 1.0)
}

/// Pinta um retângulo arredondado (coordenadas inclusivas, como no Pillow).
fn fill_rounded_rgb(img: &mut RgbImage, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, color: [u8; 3]) {
    let (x1, y1) = (x1 + 1.0, y1 + 1.0);
    let (w, h) = (img.width() as i64, img.height() as i64);
    for y in (y0.floor() as i64).max(0)..(y1.ceil() as i64).min(h) {
        for x in (x0.floor() as i64).max(0)..(x1.ceil() as i64).min(w) {
            let c = rounded_coverage(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, r);
            if c > 0.0 {
                let p = img.get_pixel_mut(x as u32, y as u32);
                for k in 0..3 {
                    p.0[k] = (p.0[k] as f32 * (1.0 - c) + color[k] as f32 * c).round() as u8;
                }
            }
        }
    }
}

fn fill_rounded_mask(mask: &mut GrayImage, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, value: u8) {
    let (x1, y1) = (x1 + 1.0, y1 + 1.0);
    let (w, h) = (mask.width() as i64, mask.height() as i64);
    for y in (y0.floor() as i64).max(0)..(y1.ceil() as i64).min(h) {
        for x in (x0.floor() as i64).max(0)..(x1.ceil() as i64).min(w) {
            let c = rounded_coverage(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, r);
            let v = (value as f32 * c).round() as u8;
            let p = mask.get_pixel_mut(x as u32, y as u32);
            p.0[0] = p.0[0].max(v);
        }
    }
}

/// Imagem pronta esticada para a tela inteira (abertura).
pub fn render_title(src: &Path, w: u32, h: u32) -> Result<RgbImage> {
    Ok(load_oriented(src)?.resize_exact(w, h, FilterType::Lanczos3).to_rgb8())
}

/// Foto inteira, sem cortes, sobre a própria foto desfocada e escurecida.
pub fn render_photo(src: &Path, w: u32, h: u32) -> Result<(RgbImage, (u32, u32))> {
    let im = load_oriented(src)?;
    let orig = (im.width(), im.height());
    let mut bg = soft_background(&cover(&im, w, h), 8, 6.0, 0.65);
    let foto = contain(&im, w, h);
    let (fw, fh) = foto.dimensions();
    let (x, y) = ((w - fw) / 2, (h - fh) / 2);
    if fw < w {
        // sombra suave nas laterais quando a foto é em pé
        let s = 4.0;
        let mut mask = GrayImage::new(w / 4, h / 4);
        let (x0, x1) = ((x as f32 - 4.0) / s, (x as f32 + fw as f32 + 4.0) / s);
        for yy in (y / 4)..((y + fh) / 4).min(h / 4) {
            for xx in (x0.max(0.0) as u32)..(x1.ceil() as u32).min(w / 4) {
                mask.put_pixel(xx, yy, image::Luma([150]));
            }
        }
        apply_shadow(&mut bg, &mask, 18.0 / s);
    }
    imageops::replace(&mut bg, &foto, x as i64, y as i64);
    Ok((bg, orig))
}

/// Fundo da colagem: as fotos lado a lado, bem desfocadas e escurecidas.
fn blurred_strips(ims: &[DynamicImage], w: u32, h: u32) -> RgbImage {
    let mut base = RgbImage::new(w, h);
    let faixa = w / ims.len().max(1) as u32;
    for (i, im) in ims.iter().enumerate() {
        let strip = cover(im, faixa + 1, h);
        imageops::replace(&mut base, &strip, (i as u32 * faixa) as i64, 0);
    }
    soft_background(&base, 10, 5.0, 0.60)
}

/// Grade de fotos (3 colunas para fotos em pé, 2 para deitadas) com moldura branca e sombra.
pub fn render_collage(srcs: &[PathBuf], columns: u32, w: u32, h: u32) -> Result<RgbImage> {
    let (margem, espaco, borda) = (40.0f64, 28.0f64, 8i64);
    let ims: Vec<DynamicImage> = srcs.par_iter().map(|p| load_oriented(p)).collect::<Result<_>>()?;
    let columns = columns.max(1) as usize;
    let mut bg = blurred_strips(&ims[..columns.min(ims.len())], w, h);
    let rows: Vec<&[DynamicImage]> = ims.chunks(columns).collect();
    let nrows = rows.len() as f64;
    let cel_w = (w as f64 - 2.0 * margem - espaco * (columns as f64 - 1.0)) / columns as f64 - 2.0 * borda as f64;
    let cel_h = (h as f64 - 2.0 * margem - espaco * (nrows - 1.0)) / nrows - 2.0 * borda as f64;
    let rows: Vec<Vec<RgbImage>> = rows
        .iter()
        .map(|r| r.par_iter().map(|im| contain(im, cel_w as u32, cel_h as u32)).collect())
        .collect();
    let esp = espaco as i64;
    let alt: Vec<i64> = rows.iter().map(|r| r.iter().map(|f| f.height() as i64).max().unwrap_or(0) + 2 * borda).collect();
    let mut y = (h as i64 - alt.iter().sum::<i64>() - esp * (rows.len() as i64 - 1)).div_euclid(2);
    let mut caixas = vec![];
    for (r, a) in rows.iter().zip(&alt) {
        let larg: i64 = r.iter().map(|f| f.width() as i64 + 2 * borda).sum::<i64>() + esp * (r.len() as i64 - 1);
        let mut x = (w as i64 - larg).div_euclid(2);
        for f in r {
            let fy = y + (a - f.height() as i64 - 2 * borda).div_euclid(2);
            caixas.push((f, x, fy));
            x += f.width() as i64 + 2 * borda + esp;
        }
        y += a + esp;
    }
    // sombras (desenhadas a 1/4 e desfocadas)
    let s = 4.0f32;
    let mut mask = GrayImage::new(w / 4, h / 4);
    for (f, x, fy) in &caixas {
        let (x0, y0) = ((*x + 5) as f32 / s, (*fy + 8) as f32 / s);
        let x1 = (*x + f.width() as i64 + 2 * borda + 5) as f32 / s;
        let y1 = (*fy + f.height() as i64 + 2 * borda + 8) as f32 / s;
        fill_rounded_mask(&mut mask, x0, y0, x1, y1, 12.0 / s, 170);
    }
    apply_shadow(&mut bg, &mask, 12.0 / s);
    for (f, x, fy) in &caixas {
        let (x0, y0) = (*x as f32, *fy as f32);
        let x1 = (*x + f.width() as i64 + 2 * borda) as f32;
        let y1 = (*fy + f.height() as i64 + 2 * borda) as f32;
        fill_rounded_rgb(&mut bg, x0, y0, x1, y1, 12.0, [255, 255, 255]);
        imageops::replace(&mut bg, *f, x + borda, fy + borda);
    }
    Ok(bg)
}

/// Fundo redimensionado para a tela.
pub fn load_background(src: &Path, w: u32, h: u32) -> Result<RgbImage> {
    Ok(load_oriented(src)?.resize_exact(w, h, FilterType::Lanczos3).to_rgb8())
}

/// Área de texto em pixels da tela: (x0, y0, x1, y1).
pub fn box_px(text_box: [f32; 4], w: u32, h: u32) -> (f32, f32, f32, f32) {
    (text_box[0] * w as f32, text_box[1] * h as f32, text_box[2] * w as f32, text_box[3] * h as f32)
}

pub struct TextSlide {
    pub image: RgbImage,
    pub font_size: u32,
}

/// Mede o maior tamanho de fonte em que os parágrafos cabem na área (sem desenhar).
pub fn fit_text_size(font: &TextFont, paras: &[String], text_box: [f32; 4], style: &Style, w: u32, h: u32) -> Option<u32> {
    let (bx0, by0, bx1, by1) = box_px(text_box, w, h);
    let (pad_x, pad_y) = ((bx1 - bx0) * style.padding_x, (by1 - by0) * style.padding_y);
    let larg = (bx1 - bx0) - 2.0 * pad_x;
    let alt = (by1 - by0) - 2.0 * pad_y;
    layout(font, paras, larg, alt, style.max_font_size, style.min_font_size, style.line_height, style.paragraph_gap)
        .map(|l| l.size)
}

/// Parágrafos centralizados na área de texto do fundo, no maior tamanho que couber.
pub fn render_text(
    bg: &RgbImage,
    text_box: [f32; 4],
    paras: &[String],
    font: &TextFont,
    style: &Style,
) -> Result<TextSlide> {
    let (w, h) = bg.dimensions();
    let mut img = bg.clone();
    let (bx0, by0, bx1, by1) = box_px(text_box, w, h);
    let (pad_x, pad_y) = ((bx1 - bx0) * style.padding_x, (by1 - by0) * style.padding_y);
    let x0 = bx0 + pad_x;
    let larg = (bx1 - bx0) - 2.0 * pad_x;
    let alt = (by1 - by0) - 2.0 * pad_y;
    let l = layout(font, paras, larg, alt, style.max_font_size, style.min_font_size, style.line_height, style.paragraph_gap)
        .ok_or_else(|| anyhow!("o texto não coube na área do fundo nem com fonte {}px", style.min_font_size))?;
    let size = l.size as f32;
    let (asc, desc) = font.metrics(size);
    let color = crate::model::parse_color(&style.text_color);
    let mut y = by0 + pad_y + (alt - l.height as f32) / 2.0 + (l.line_height as f32 - (asc + desc)) / 2.0;
    for block in &l.blocks {
        for line in block {
            let lw = font.width(line, size);
            font.draw(&mut img, line, size, x0 + (larg - lw) / 2.0, y.trunc(), color);
            y += l.line_height as f32;
        }
        y += l.gap as f32;
    }
    Ok(TextSlide { image: img, font_size: l.size })
}

/// Uma palavra bem grande, centralizada pelo desenho real das letras na área do fundo.
pub fn render_word(bg: &RgbImage, text_box: [f32; 4], word: &str, fill: f32, font: &TextFont, style: &Style) -> Result<TextSlide> {
    let (w, h) = bg.dimensions();
    let mut img = bg.clone();
    let (bx0, by0, bx1, by1) = box_px(text_box, w, h);
    let mut size = 50u32;
    loop {
        let next = (size + 10) as f32;
        let (l, t, r, b) = font.ink_bounds(word, next).ok_or_else(|| anyhow!("palavra sem desenho: {word}"))?;
        if r - l > (bx1 - bx0) * fill || b - t > (by1 - by0) * fill || size > 2000 {
            break;
        }
        size += 10;
    }
    let s = size as f32;
    let (l, t, r, b) = font.ink_bounds(word, s).unwrap_or((0.0, 0.0, 0.0, 0.0));
    let x = (bx0 + bx1) / 2.0 - (l + r) / 2.0;
    let y = (by0 + by1) / 2.0 - (t + b) / 2.0;
    font.draw(&mut img, word, s, x, y, crate::model::parse_color(&style.text_color));
    Ok(TextSlide { image: img, font_size: size })
}

/// Detecta a área clara (quadro branco) de um fundo: maior bloco de linhas com uma
/// faixa contínua de pixels quase brancos. Retorna frações [x0, y0, x1, y1].
pub fn detect_text_box(bg: &RgbImage) -> [f32; 4] {
    let small = imageops::resize(bg, 480, 270, FilterType::Triangle);
    let (w, h) = small.dimensions();
    let white = |x: u32, y: u32| {
        let p = small.get_pixel(x, y).0;
        p[0] >= 235 && p[1] >= 235 && p[2] >= 235
    };
    let mut runs: Vec<Option<(u32, u32)>> = vec![];
    for y in 0..h {
        let (mut best, mut start) = (None::<(u32, u32)>, None::<u32>);
        for x in 0..=w {
            let on = x < w && white(x, y);
            match (on, start) {
                (true, None) => start = Some(x),
                (false, Some(s)) => {
                    if best.map(|(a, b)| b - a < x - s).unwrap_or(true) {
                        best = Some((s, x));
                    }
                    start = None;
                }
                _ => {}
            }
        }
        runs.push(best.filter(|(a, b)| (b - a) as f32 >= w as f32 * 0.2));
    }
    // maior sequência de linhas consecutivas com faixas que se sobrepõem
    let (mut best, mut cur): ((usize, usize), Option<usize>) = ((0, 0), None);
    for y in 0..=runs.len() {
        let ok = y < runs.len()
            && runs[y].is_some()
            && (y == 0 || runs[y - 1].map_or(true, |(a, b)| {
                let (c, d) = runs[y].unwrap();
                c < b && d > a
            }));
        match (ok, cur) {
            (true, None) => cur = Some(y),
            (false, Some(s)) => {
                if y - s > best.1 - best.0 {
                    best = (s, y);
                }
                cur = if y < runs.len() && runs[y].is_some() { Some(y) } else { None };
            }
            _ => {}
        }
    }
    if best.1 - best.0 < (h / 5) as usize {
        return [0.2, 0.2, 0.8, 0.8];
    }
    let mut xs: Vec<u32> = runs[best.0..best.1].iter().flatten().map(|r| r.0).collect();
    let mut xe: Vec<u32> = runs[best.0..best.1].iter().flatten().map(|r| r.1).collect();
    xs.sort_unstable();
    xe.sort_unstable();
    let (x0, x1) = (xs[xs.len() / 2], xe[xe.len() / 2]);
    [x0 as f32 / w as f32, best.0 as f32 / h as f32, x1 as f32 / w as f32, best.1 as f32 / h as f32]
}

pub fn save_png(img: &RgbImage, path: &Path) -> Result<()> {
    let tmp = path.with_extension(format!("png.{}.tmp", crate::util::unique_suffix()));
    img.save_with_format(&tmp, image::ImageFormat::Png)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn save_jpeg(img: &RgbImage, path: &Path, quality: u8) -> Result<()> {
    let tmp = path.with_extension(format!("jpg.{}.tmp", crate::util::unique_suffix()));
    {
        let f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(f, quality);
        enc.encode_image(img)?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn jpeg_bytes(img: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let mut out = vec![];
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    enc.encode_image(img)?;
    Ok(out)
}

/// Miniatura JPEG com largura máxima `max_w`.
pub fn thumbnail_jpeg(path: &Path, max_w: u32) -> Result<Vec<u8>> {
    let img = load_oriented(path)?;
    let img = if img.width() > max_w { img.resize(max_w, max_w * 4, FilterType::Triangle) } else { img };
    jpeg_bytes(&img.to_rgb8(), 82)
}
