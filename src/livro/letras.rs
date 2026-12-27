//! Letras de uma página do PDF, com posição e estilo.

use pdfium_render::prelude::*;

/// Retângulo em pontos do PDF, com y crescendo para baixo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Area {
    pub fn largura(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn altura(&self) -> f32 {
        self.y1 - self.y0
    }
    pub fn unir(self, o: Area) -> Area {
        Area { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
    pub fn crescer(self, x: f32, y: f32) -> Area {
        Area { x0: self.x0 - x, y0: self.y0 - y, x1: self.x1 + x, y1: self.y1 + y }
    }
    pub fn toca(&self, o: &Area) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }
    /// `o` está aqui por inteiro, a menos de uma borda mínima.
    pub fn cobre(&self, o: &Area) -> bool {
        o.x0 >= self.x0 - 1.5 && o.x1 <= self.x1 + 1.5 && o.y0 >= self.y0 - 1.5 && o.y1 <= self.y1 + 1.5
    }
    /// O centro de `o` está aqui dentro.
    pub fn contem(&self, o: &Area) -> bool {
        let (x, y) = ((o.x0 + o.x1) / 2.0, (o.y0 + o.y1) / 2.0);
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
}

#[derive(Debug, Clone)]
pub struct Letra {
    /// Hífen de fim de linha vem como `-`.
    pub c: char,
    pub area: Area,
    pub base: f32,
    pub tam: f32,
    pub negrito: bool,
    pub italico: bool,
    /// Havia um espaço gravado antes dela.
    pub espaco: bool,
    /// O PDF não diz que letra é (setas, símbolos): vale o desenho.
    pub desenho: bool,
    /// Texto na vertical ou inclinado.
    pub girada: bool,
    pub fonte: u16,
}

fn fonte_de_simbolos(nome: &str) -> bool {
    let n = nome.to_lowercase();
    ["wingdings", "webdings", "dingbats", "symbol"].iter().any(|s| n.contains(s))
}

/// `fontes` numera os nomes de fonte do documento.
pub fn ler(pagina: &PdfPage, fontes: &mut Vec<String>) -> Result<Vec<Letra>, PdfiumError> {
    let limites = pagina.boundaries();
    let caixa = limites.crop().or_else(|_| limites.media()).map(|b| b.bounds);
    let (ex, bx, dx, tx) = match caixa {
        Ok(b) => (b.left().value, b.bottom().value, b.right().value, b.top().value),
        Err(_) => (0.0, 0.0, pagina.width().value, pagina.height().value),
    };
    let giro = pagina.rotation().unwrap_or(PdfPageRenderRotation::None);
    // Coordenadas do PDF para as da página como ela aparece.
    let ponto = |x: f32, y: f32| match giro {
        PdfPageRenderRotation::None => (x - ex, tx - y),
        PdfPageRenderRotation::Degrees90 => (y - bx, x - ex),
        PdfPageRenderRotation::Degrees180 => (dx - x, y - bx),
        PdfPageRenderRotation::Degrees270 => (tx - y, dx - x),
    };
    let texto = pagina.text()?;
    let mut saida: Vec<Letra> = Vec::new();
    let mut espaco = false;
    for l in texto.chars().iter() {
        let codigo = l.unicode_value();
        // 2 é o hífen de fim de linha do PDFium; 0xad, o "hífen opcional", que
        // muitos PDFs usam no lugar do comum.
        let hifen = matches!(codigo, 2 | 0xad);
        let c = if hifen { '-' } else { char::from_u32(codigo).unwrap_or('\u{fffd}') };
        if c.is_whitespace() || c == '\u{a0}' || c == '\u{200b}' {
            espaco = true;
            continue;
        }
        if l.render_mode().is_ok_and(|m| m == PdfPageTextRenderMode::Invisible) {
            continue;
        }
        let Ok(b) = l.tight_bounds().or_else(|_| l.loose_bounds()) else { continue };
        let (xa, ya) = ponto(b.left().value, b.bottom().value);
        let (xb, yb) = ponto(b.right().value, b.top().value);
        let area = Area { x0: xa.min(xb), y0: ya.min(yb), x1: xa.max(xb), y1: ya.max(yb) };
        let base = l.origin().map_or(area.y1, |(x, y)| ponto(x.value, y.value).1);
        let nome = l.font_name();
        let fonte = fontes.iter().position(|f| *f == nome).unwrap_or_else(|| {
            fontes.push(nome.clone());
            fontes.len() - 1
        });
        let simples = nome.to_lowercase();
        let particular = matches!(codigo, 0 | 0xfffd | 0xe000..=0xf8ff) || (codigo < 32 && !hifen);
        // O itálico artificial aparece como uns 10 graus de inclinação.
        let angulo = l.angle_degrees().unwrap_or(0.0).rem_euclid(360.0);
        saida.push(Letra {
            c,
            area,
            base,
            tam: l.scaled_font_size().value.abs().max(1.0),
            negrito: ["bold", "black", "heavy"].iter().any(|s| simples.contains(s)) || l.font_is_bold_reenforced(),
            italico: ["italic", "oblique", "boldobl"].iter().any(|s| simples.contains(s)) || l.font_is_italic(),
            espaco: std::mem::take(&mut espaco),
            desenho: particular
                || (!hifen && c != '•' && fonte_de_simbolos(&nome))
                // A pdfium-render 0.9.8 devolve o contrário do que documenta:
                // `false` é que indica erro. Por isso a versão está fixada.
                || (!hifen && !l.has_unicode_map_error().unwrap_or(true)),
            girada: giro == PdfPageRenderRotation::None && (25.0..335.0).contains(&angulo),
            fonte: fonte as u16,
        });
    }
    Ok(saida)
}
