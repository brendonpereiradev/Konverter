//! Leitura de PDF.
//!
//! A página é sempre desenhada inteira: imagens, texto, curvas, anotações e
//! campos de formulário. Extrair só as imagens embutidas é mais rápido, mas
//! apaga tudo o que foi desenhado por cima delas, como rótulos de diagramas.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow, bail};
use image::RgbImage;
use pdfium_render::prelude::*;
use rayon::prelude::*;

use crate::{Andamento, jpeg};
use crate::tela::{self, Recorte, Trecho};

/// Desenha acima da tela para sobrar nitidez depois do corte das margens.
const FOLGA: f32 = 1.5;

/// O PDFium só pode ser carregado uma vez por processo; a trava também evita
/// que duas conversões simultâneas tentem carregá-lo ao mesmo tempo.
static PDFIUM: Mutex<Option<Pdfium>> = Mutex::new(None);

fn abrir_pdfium() -> Result<Pdfium> {
    let mut pastas: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("KONVERTER_PDFIUM") {
        pastas.push(p.into());
    }
    if let Some(p) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_owned)) {
        pastas.push(p);
    }
    pastas.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/pdfium"));
    for pasta in &pastas {
        let dll = Pdfium::pdfium_platform_library_name_at_path(pasta);
        if Path::new(&dll).exists() {
            let ligacao = Pdfium::bind_to_library(&dll)
                .map_err(|e| anyhow!("PDFium incompatível em {}: {e:?}", pasta.display()))?;
            return Ok(Pdfium::new(ligacao));
        }
    }
    bail!("biblioteca PDFium não encontrada; veja o README")
}

/// Altura do desenho usado para descobrir onde está o conteúdo.
const SONDAGEM: f32 = 1500.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    /// A página como ela é; o tratamento de quadrinhos vem depois.
    Quadrinho,
    /// Telas prontas, no tamanho do aparelho.
    /// `cinza`: o aparelho não tem tela colorida.
    Estudo { pagina_inteira: bool, cinza: bool },
}

/// Página que não saiu do jeito ideal, embora completa.
#[derive(Debug, Clone)]
pub struct Aviso {
    pub pagina: usize,
    pub motivo: String,
    /// Saiu inteira em uma tela, em vez do layout ampliado.
    pub inteira: bool,
}

/// O que se sabe sobre as páginas gravadas.
#[derive(Debug, Default)]
pub struct Leitura {
    pub paginas: usize,
    /// Telas prontas gravadas; zero fora do modo estudo.
    pub telas: usize,
    pub origens: Vec<Origem>,
    pub avisos: Vec<Aviso>,
}

/// De onde veio cada pedaço de cada tela, para conferência.
#[derive(Debug, Clone)]
pub struct Origem {
    /// A partir de 1.
    pub pagina: usize,
    /// A partir de 1, contando o arquivo inteiro.
    pub tela: usize,
    pub recorte: Recorte,
    /// Pixels por ponto do PDF.
    pub escala: f32,
}

pub(crate) fn desenhar(pagina: &PdfPage, escala: f32) -> Result<RgbImage, PdfiumError> {
    let config = PdfRenderConfig::new()
        .scale_page_by_factor(escala)
        .render_annotations(true)
        .render_form_data(true);
    Ok(pagina.render_with_config(&config)?.as_image()?.into_rgb8())
}

/// Textos da página, usados só para reconhecer legendas e diagramas. Sem eles
/// (PDF escaneado, por exemplo) a página continua sendo desenhada inteira.
fn trechos(pagina: &PdfPage) -> Vec<Trecho> {
    let (pl, pa) = (pagina.width().value, pagina.height().value);
    let Ok(texto) = pagina.text() else { return Vec::new() };
    texto
        .segments()
        .iter()
        .map(|s| {
            let b = s.bounds();
            Trecho {
                x: (b.left().value + b.right().value) / 2.0 / pl,
                y: 1.0 - (b.top().value + b.bottom().value) / 2.0 / pa,
                texto: s.text(),
            }
        })
        .collect()
}

/// Grava telas (página, número da tela, imagem) já no formato final.
fn gravar_lote(
    lote: &mut Vec<(usize, usize, RgbImage)>,
    destino: &Path,
    modo: Modo,
    avisos: &mut Vec<Aviso>,
) -> Result<()> {
    let cinza = matches!(modo, Modo::Estudo { cinza: true, .. });
    let suavizadas = std::mem::take(lote)
        .into_par_iter()
        .map(|(pagina, n, img)| {
            let c = jpeg::comprimir(&img, cinza).with_context(|| format!("página {pagina}"))?;
            fs::write(destino.join(format!("{n:05}.jpg")), &c.dados)?;
            Ok(c.suavizada.then_some(pagina))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut paginas: Vec<usize> = suavizadas.into_iter().flatten().collect();
    paginas.dedup();
    avisos.extend(paginas.into_iter().map(|pagina| Aviso {
        pagina,
        motivo: "muito densa, perdeu um pouco de nitidez".into(),
        inteira: false,
    }));
    Ok(())
}

/// Abre o PDF e o entrega a `f`.
pub(crate) fn com_documento<T>(entrada: &Path, f: impl FnOnce(&PdfDocument) -> Result<T>) -> Result<T> {
    let mut trava = PDFIUM.lock().unwrap_or_else(|e| e.into_inner());
    if trava.is_none() {
        *trava = Some(abrir_pdfium()?);
    }
    let pdfium = trava.as_ref().expect("carregado acima");
    let doc = pdfium.load_pdf_from_file(entrada, None).map_err(|e| {
        // O nome do erro muda conforme a causa; só a senha interessa a quem usa.
        if format!("{e:?}").contains("Password") {
            anyhow!("este PDF tem senha; salve uma cópia sem senha e tente de novo")
        } else {
            anyhow!("não foi possível ler este PDF: ele está corrompido ou incompleto; tente baixá-lo de novo")
        }
    })?;
    f(&doc)
}

/// Grava em `destino` a página `numero` (a partir de 1) como ela é.
pub fn imagem_da_pagina(entrada: &Path, numero: usize, largura: u32, destino: &Path) -> Result<()> {
    com_documento(entrada, |doc| {
        let falha = |e| anyhow!("falha ao desenhar a página {numero}: {e:?}");
        let pagina = doc.pages().get(numero as i32 - 1).map_err(falha)?;
        desenhar(&pagina, largura as f32 / pagina.width().value).map_err(falha)?.save(destino)?;
        Ok(())
    })
}

/// Desenha o PDF em `destino`.
pub fn renderizar(
    entrada: &Path,
    destino: &Path,
    largura: u32,
    altura: u32,
    modo: Modo,
    andamento: Andamento,
) -> Result<Leitura> {
    com_documento(entrada, |doc| renderizar_documento(doc, destino, largura, altura, modo, andamento))
}

fn renderizar_documento(
    doc: &PdfDocument,
    destino: &Path,
    largura: u32,
    altura: u32,
    modo: Modo,
    andamento: Andamento,
) -> Result<Leitura> {
    let mut paginas = 0;
    let mut telas = 0;
    let mut origens = Vec::new();
    let mut avisos = Vec::new();
    let mut pendentes = Vec::new();
    let total = doc.pages().len() as usize;
    for (i, pagina) in doc.pages().iter().enumerate() {
        andamento("Lendo as páginas", i + 1, total);
        let falha = |e| anyhow!("falha ao desenhar a página {} do PDF: {e:?}", i + 1);
        let (pl, pa) = (pagina.width().value, pagina.height().value);
        match modo {
            Modo::Quadrinho => {
                let caber = (largura as f32 / pl).min(altura as f32 / pa);
                telas += 1;
                desenhar(&pagina, caber * FOLGA)
                    .map_err(falha)?
                    .save(destino.join(format!("{telas:05}.png")))
                    .with_context(|| format!("falha ao gravar a página {}", i + 1))?;
            }
            Modo::Estudo { pagina_inteira, .. } => {
                // Página muito comprida não pode ficar sem resolução na largura.
                let ppp = SONDAGEM / pl.max(pa.min(pl * 1.5));
                let sonda = desenhar(&pagina, ppp).map_err(falha)?;
                let colunas = !pagina_inteira && tela::duas_colunas(&sonda);
                if colunas {
                    avisos.push(Aviso { pagina: i + 1, motivo: "texto em duas colunas".into(), inteira: true });
                }
                let textos = trechos(&pagina);
                let planejar = |inteira| tela::planejar(&sonda, &textos, largura, altura, inteira);
                let conferir = |t: &[tela::Tela]| tela::conferir(&sonda, t, largura, altura);
                let mut plano = planejar(pagina_inteira || colunas);
                if let Err(motivo) = conferir(&plano) {
                    avisos.push(Aviso { pagina: i + 1, motivo, inteira: true });
                    plano = planejar(true);
                    if conferir(&plano).is_err() {
                        plano = tela::inteira(&sonda, largura, altura);
                    }
                }
                // Texto e diagramas podem ter escalas diferentes: um desenho
                // da página para cada uma.
                let mut desenhos: Vec<(f32, RgbImage)> = Vec::new();
                for r in plano.iter().flat_map(|t| &t.recortes) {
                    if !desenhos.iter().any(|(e, _)| *e == r.escala) {
                        desenhos.push((r.escala, desenhar(&pagina, r.escala * ppp).map_err(falha)?));
                    }
                }
                let fundo = *sonda.get_pixel(0, 0);
                for t in &plano {
                    let img = tela::montar(t, fundo, largura, altura, |e| {
                        desenhos
                            .iter()
                            .find(|(x, _)| *x == e)
                            .map(|(_, img)| img)
                            .context("escala não desenhada")
                    })?;
                    telas += 1;
                    pendentes.push((i + 1, telas, img));
                    origens.extend(t.recortes.iter().map(|&recorte| Origem {
                        pagina: i + 1,
                        tela: telas,
                        recorte,
                        escala: recorte.escala * ppp,
                    }));
                }
            }
        }
        paginas += 1;
        // Comprimir é a parte demorada: vai em lotes, usando todos os núcleos.
        if pendentes.len() >= 32 {
            gravar_lote(&mut pendentes, destino, modo, &mut avisos)?;
        }
    }
    gravar_lote(&mut pendentes, destino, modo, &mut avisos)?;
    let telas = if modo == Modo::Quadrinho { 0 } else { telas };
    Ok(Leitura { paginas, telas, origens, avisos })
}
