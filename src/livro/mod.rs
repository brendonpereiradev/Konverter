//! Modo livro: o texto do PDF vira texto de verdade, com tamanho de letra
//! ajustável, dicionário e marcações. Diagramas, tabelas e fórmulas vão como
//! imagem.

mod epub;
mod letras;
mod pagina;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use image::RgbImage;
use pdfium_render::prelude::{PdfDocument, PdfPage};
use rayon::prelude::*;

use crate::pdf::{self, Aviso};
use crate::{Formato, Pedido, Resultado, SemTexto, arquivo, jpeg};
use letras::{Area, Letra};
pub(crate) use epub::visivel;
use pagina::{Bloco, Contexto, Especie, HIFEN, Paragrafo, SIMBOLO, TALVEZ};

/// Marcas do número da página impressa usam esta faixa particular do Unicode.
const MARCA: u32 = 0x100000;
/// Largura máxima das imagens; acima da tela, para servir ao zoom do Kindle.
const LARGURA_IMAGEM: f32 = 1400.0;
const ALTURA_IMAGEM: f32 = 1900.0;

enum Peca {
    /// Nível 0 é texto comum; 1 a 3, títulos.
    Texto(Paragrafo, u8),
    Imagem { numero: usize, largura: Largura },
    Quadro(Vec<Peca>),
    Resposta,
    Marca(usize),
}

#[derive(Clone, Copy)]
enum Largura {
    /// Porcentagem da tela.
    Tela(f32),
    /// Tamanhos de letra: cresce junto com o texto.
    Letra(f32),
}

/// Símbolo desenhado no meio do texto; medidas em tamanhos de letra.
struct Simbolo {
    altura: f32,
    desce: f32,
}

struct Lida {
    letras: Vec<Letra>,
    fora: Vec<bool>,
    altura: f32,
    /// Número impresso na página.
    numero: Option<usize>,
}

/// Tamanho de letra com mais texto no documento.
fn tamanho_do_corpo(paginas: &[Lida]) -> f32 {
    let mut conta: HashMap<i32, usize> = HashMap::new();
    for l in paginas.iter().flat_map(|p| &p.letras) {
        *conta.entry((l.tam * 2.0).round() as i32).or_default() += 1;
    }
    conta.into_iter().max_by_key(|&(t, n)| (n, t)).map_or(10.0, |(t, _)| t as f32 / 2.0)
}

/// Reconhece cabeçalhos repetidos e números de página, que atrapalham a
/// leitura no meio do texto corrido.
fn marcar_bordas(paginas: &mut [Lida], corpo: f32) {
    let mut linhas: Vec<Vec<(String, Vec<usize>)>> = Vec::new();
    for p in paginas.iter() {
        let mut da_pagina: Vec<(f32, Vec<usize>)> = Vec::new();
        for (i, l) in p.letras.iter().enumerate() {
            if l.girada || !(l.area.y1 < p.altura * 0.09 || l.area.y0 > p.altura * 0.91) {
                continue;
            }
            match da_pagina.iter_mut().find(|r| (r.0 - l.base).abs() < 2.5) {
                Some(r) => r.1.push(i),
                None => da_pagina.push((l.base, vec![i])),
            }
        }
        linhas.push(da_pagina.into_iter().map(|(_, v)| (pagina::texto_de(&p.letras, &v), v)).collect());
    }
    let chave = |t: &str| t.chars().filter(|c| c.is_alphabetic()).collect::<String>();
    let numero = |t: &str| t.trim().trim_matches(['-', '–', ' ']).parse::<usize>().ok().filter(|n| *n < 10_000);
    let chaves: Vec<HashSet<String>> =
        linhas.iter().map(|p| p.iter().map(|l| chave(&l.0)).filter(|c| c.len() > 2).collect()).collect();
    // Diferença entre o número impresso e a posição no arquivo.
    let mut saltos: HashMap<i64, usize> = HashMap::new();
    for (i, p) in linhas.iter().enumerate() {
        for n in p.iter().filter_map(|l| numero(&l.0)) {
            *saltos.entry(n as i64 - i as i64).or_default() += 1;
        }
    }
    let saltos: HashSet<i64> = saltos.into_iter().filter(|s| s.1 >= 3).map(|s| s.0).collect();
    for (i, p) in linhas.into_iter().enumerate() {
        for (texto, quais) in p {
            let c = chave(&texto);
            // Um cabeçalho se repete em páginas próximas; um título, não.
            let vizinhas = (i.saturating_sub(4)..(i + 5).min(chaves.len())).filter(|&j| chaves[j].contains(&c)).count();
            let impresso = numero(&texto).filter(|n| saltos.contains(&(*n as i64 - i as i64)));
            if impresso.is_some() {
                paginas[i].numero = impresso;
            }
            // A primeira linha do texto também pode se repetir, como o enunciado
            // de uma lista de exercícios. O cabeçalho tem outra letra ou fica
            // afastado do texto.
            let l = &paginas[i].letras[quais[0]];
            let vizinha = paginas[i]
                .letras
                .iter()
                .filter(|o| (o.base - l.base).abs() > 2.5 && !o.girada)
                .map(|o| (o.base - l.base).abs())
                .fold(f32::MAX, f32::min);
            let a_parte = (l.tam - corpo).abs() > 0.4 || vizinha > l.tam * 2.2;
            if impresso.is_some() || (c.len() > 2 && vizinhas >= 2 && a_parte) {
                quais.into_iter().for_each(|k| paginas[i].fora[k] = true);
            }
        }
    }
}

/// Recorta um pedaço da página já desenhada, com uma folga em volta.
fn recortar(desenho: &RgbImage, escala: f32, a: Area, folga: f32) -> RgbImage {
    let a = a.crescer(folga, folga);
    let px = |v: f32, max: u32| ((v.max(0.0) * escala) as u32).min(max);
    let (x0, y0) = (px(a.x0, desenho.width() - 1), px(a.y0, desenho.height() - 1));
    let (x1, y1) = (px(a.x1, desenho.width()).max(x0 + 1), px(a.y1, desenho.height()).max(y0 + 1));
    let img = image::imageops::crop_imm(desenho, x0, y0, x1 - x0, y1 - y0).to_image();
    let f = (LARGURA_IMAGEM / img.width() as f32).min(ALTURA_IMAGEM / img.height() as f32);
    if f >= 1.0 {
        return img;
    }
    let (l, h) = ((img.width() as f32 * f) as u32, (img.height() as f32 * f) as u32);
    image::imageops::resize(&img, l.max(1), h.max(1), image::imageops::FilterType::CatmullRom)
}

/// Acusa textos embaralhados: a página aparece certa, mas as letras gravadas são
/// outras ("frpsud" no lugar de "compra"). Nenhuma contagem de letras pega isso.
fn estranho(letras: &[Letra], fora: &[bool]) -> Option<&'static str> {
    const COMUNS: &str = " .,;:!?()[]{}'\"“”‘’«»-–—/\\%$€£&@#*+=<>|~^_•·…ºª°§©®™→←↑↓×÷±≤≥≠≈√∑∫∞∆△´`¹²³½¼¾†";
    const VOGAIS: &str = "aeiouyàáâãäåèéêëìíîïòóôõöùúûüýæœø";
    let (mut total, mut latinas, mut vogais, mut raras) = (0usize, 0usize, 0usize, 0usize);
    for (l, _) in letras.iter().zip(fora).filter(|(l, fora)| !**fora && !l.desenho) {
        total += 1;
        if l.c.is_alphabetic() {
            if (l.c as u32) < 0x250 {
                latinas += 1;
                vogais += usize::from(l.c.to_lowercase().next().is_some_and(|c| VOGAIS.contains(c)));
            }
        } else if !l.c.is_numeric() && !COMUNS.contains(l.c) {
            raras += 1;
        }
    }
    // Em qualquer língua de alfabeto latino, de um terço à metade são vogais.
    let parte = vogais as f32 / latinas.max(1) as f32;
    let embaralhado = latinas >= 150 && !(0.24..0.68).contains(&parte);
    (embaralhado || (total >= 150 && raras * 100 > total * 12)).then_some("o texto gravado está embaralhado")
}

fn apagar_area(desenho: &mut RgbImage, escala: f32, a: Area, cor: [u8; 3]) {
    let px = |v: f32, max: u32| ((v.max(0.0) * escala) as u32).min(max);
    for y in px(a.y0, desenho.height())..px(a.y1, desenho.height()) {
        for x in px(a.x0, desenho.width())..px(a.x1, desenho.width()) {
            desenho.put_pixel(x, y, image::Rgb(cor));
        }
    }
}

/// Miniatura de um desenho pequeno, para achar ícones repetidos.
fn miniatura(img: &RgbImage) -> (u32, u32, Vec<u8>) {
    let m = image::imageops::thumbnail(&image::DynamicImage::ImageRgb8(img.clone()).into_luma8(), 16, 16);
    (img.width(), img.height(), m.into_raw())
}

fn iguais(a: &(u32, u32, Vec<u8>), b: &(u32, u32, Vec<u8>)) -> bool {
    let dif: u32 = a.2.iter().zip(&b.2).map(|(x, y)| u32::from(x.abs_diff(*y))).sum();
    a.0.abs_diff(b.0) <= 6 && a.1.abs_diff(b.1) <= 6 && dif < 256 * 14
}

struct Lido {
    paginas: usize,
    /// Peças de cada página, com o texto ainda separado por página.
    pecas: Vec<Vec<Peca>>,
    imagens: Vec<RgbImage>,
    simbolos: Vec<(Simbolo, RgbImage)>,
    capa: RgbImage,
    corpo: f32,
    numeros: Vec<Option<usize>>,
    avisos: Vec<Aviso>,
    mapa: String,
}

/// A página tem texto gravado, e não só uma foto dele.
pub(crate) fn tem_texto(p: &PdfPage) -> bool {
    letras::ler(p, &mut Vec::new()).is_ok_and(|l| l.len() > 40 && estranho(&l, &vec![false; l.len()]).is_none())
}

fn ler(doc: &PdfDocument, p: &Pedido) -> Result<Lido> {
    let total = doc.pages().len() as usize;
    let andamento = p.andamento;
    let inteiras = p.inteiras;
    let mut fontes = Vec::new();
    let mut paginas: Vec<Lida> = Vec::new();
    for (i, p) in doc.pages().iter().enumerate() {
        let letras = letras::ler(&p, &mut fontes)
            .map_err(|e| anyhow!("falha ao ler o texto da página {}: {e:?}", i + 1))?;
        paginas.push(Lida { fora: vec![false; letras.len()], letras, altura: p.height().value, numero: None });
    }
    ensure!(!paginas.is_empty(), "o PDF não tem páginas");
    let com_texto = paginas.iter().filter(|p| p.letras.len() > 40).count();
    if com_texto * 2 < paginas.len() {
        bail!(SemTexto("este PDF quase não tem texto gravado (deve ser escaneado): use o tipo \"estudo\"".into()));
    }
    let corpo = tamanho_do_corpo(&paginas);
    marcar_bordas(&mut paginas, corpo);

    let mut numeros_simbolos: HashMap<(u16, char), usize> = HashMap::new();
    let mut donos: Vec<(usize, usize)> = Vec::new();
    for (i, p) in paginas.iter().enumerate() {
        for (k, l) in p.letras.iter().enumerate().filter(|(k, l)| l.desenho && !p.fora[*k]) {
            numeros_simbolos.entry((l.fonte, l.c)).or_insert_with(|| {
                donos.push((i, k));
                donos.len() - 1
            });
        }
    }

    let mut lido = Lido {
        paginas: paginas.len(),
        pecas: Vec::new(),
        imagens: Vec::new(),
        simbolos: Vec::new(),
        capa: RgbImage::new(1, 1),
        corpo,
        numeros: paginas.iter().map(|p| p.numero).collect(),
        avisos: Vec::new(),
        mapa: String::new(),
    };
    let mut desenhos_simbolos: HashMap<usize, (Simbolo, RgbImage)> = HashMap::new();
    let mut pequenas: Vec<((u32, u32, Vec<u8>), Vec<usize>)> = Vec::new();
    let mut entendidas = Vec::new();
    for (i, p) in doc.pages().iter().enumerate() {
        let falha = |e| anyhow!("falha ao desenhar a página {}: {e:?}", i + 1);
        let (l, a) = (p.width().value, p.height().value);
        let ppp = (1500.0 / l.max(a)).max(1.5).min(4000.0 / l.max(a));
        let sonda = pdf::desenhar(&p, ppp).map_err(falha)?;
        andamento("Lendo", i + 1, total);
        let dados = &paginas[i];
        let ctx = Contexto { corpo, fora: &dados.fora, simbolos: &numeros_simbolos };
        let toda = Area { x0: 0.0, y0: 0.0, x1: l, y1: a };
        let letras_uteis = dados.fora.iter().filter(|f| !**f).count();
        let (blocos, coluna, apagar, fundo) = if i == 0 && letras_uteis < 300 {
            // A primeira página é a capa do livro.
            (Vec::new(), 0.0, Vec::new(), [255; 3])
        } else if inteiras.contains(&(i + 1)) {
            // Escolha de quem revisou.
            (vec![Bloco::Figura(toda, Especie::Pagina)], 0.0, Vec::new(), [255; 3])
        } else {
            let entendida = match estranho(&dados.letras, &dados.fora) {
                Some(motivo) => Err(motivo.to_owned()),
                None => pagina::entender(&sonda, ppp, &dados.letras, &ctx),
            };
            match entendida {
                Ok(e) => {
                    for f in &e.enfeites {
                        lido.mapa += &format!("{} enfeite {} {} {} {}\n", i + 1, f.x0, f.y0, f.x1, f.y1);
                    }
                    if e.engolida {
                        let motivo = "linha de texto em imagem".into();
                        lido.avisos.push(Aviso { pagina: i + 1, motivo, inteira: false });
                    }
                    (e.blocos, e.coluna, e.como_texto, e.fundo)
                }
                Err(motivo) => {
                    lido.avisos.push(Aviso { pagina: i + 1, motivo, inteira: true });
                    (vec![Bloco::Figura(toda, Especie::Pagina)], 0.0, Vec::new(), [255; 3])
                }
            }
        };
        let figuras = pagina::figuras(&blocos);
        let simbolos: Vec<usize> = (0..donos.len()).filter(|&s| donos[s].0 == i).collect();
        let mut imagens = Vec::new();
        if i == 0 || !figuras.is_empty() || !simbolos.is_empty() {
            let escala = 4.0_f32.min(3600.0 / l.max(a)).max(ppp);
            let mut desenho = pdf::desenhar(&p, escala).map_err(falha)?;
            if i == 0 {
                lido.capa = recortar(&desenho, escala, toda, 0.0);
            }
            for s in simbolos {
                let t = &dados.letras[donos[s].1];
                let area = t.area.crescer(0.3, 0.3);
                let medidas = Simbolo { altura: area.altura() / t.tam, desce: (area.y1 - t.base) / t.tam };
                desenhos_simbolos.insert(s, (medidas, recortar(&desenho, escala, area, 0.0)));
            }
            // Uma legenda encostada no gráfico já saiu como texto.
            for t in apagar.iter().map(|&k| &dados.letras[k].area) {
                let t = t.crescer(0.6, 0.6);
                if figuras.iter().any(|f| f.crescer(3.0, 3.0).toca(&t)) {
                    apagar_area(&mut desenho, escala, t, fundo);
                }
            }
            for f in &figuras {
                let img = recortar(&desenho, escala, *f, 2.0);
                if f.largura().max(f.altura()) < 70.0 {
                    let m = miniatura(&img);
                    match pequenas.iter_mut().find(|p| iguais(&p.0, &m)) {
                        Some(p) => p.1.push(lido.imagens.len()),
                        None => pequenas.push((m, vec![lido.imagens.len()])),
                    }
                }
                imagens.push(lido.imagens.len());
                lido.imagens.push(img);
                lido.mapa += &format!("{} figura {} {} {} {}\n", i + 1, f.x0, f.y0, f.x1, f.y1);
            }
        }
        for (t, _) in dados.letras.iter().zip(&dados.fora).filter(|(_, fora)| **fora) {
            lido.mapa += &format!("{} fora {} {} {} {}\n", i + 1, t.area.x0, t.area.y0, t.area.x1, t.area.y1);
        }
        entendidas.push((blocos, imagens, coluna));
    }
    // Quase tudo em imagem não é um livro de letra ajustável.
    let em_imagem = lido.avisos.iter().filter(|a| a.inteira).count();
    if em_imagem * 2 > lido.paginas {
        bail!(SemTexto(format!(
            "o texto gravado neste PDF não serve ({}): use o tipo \"estudo\"",
            lido.avisos[em_imagem / 2].motivo
        )));
    }
    lido.simbolos = (0..donos.len())
        .map(|s| desenhos_simbolos.remove(&s).context("símbolo não desenhado"))
        .collect::<Result<_>>()?;
    // O mesmo ícone em muitas páginas é enfeite do projeto gráfico.
    let enfeites: HashSet<usize> = pequenas.into_iter().filter(|p| p.1.len() >= 4).flat_map(|p| p.1).collect();
    let mut colunas: Vec<f32> = entendidas.iter().map(|e| e.2).filter(|c| *c > 0.0).collect();
    colunas.sort_by(f32::total_cmp);
    let coluna = colunas.get(colunas.len() / 2).copied().unwrap_or(300.0);
    for (blocos, imagens, _) in entendidas {
        let mut proximas = imagens.into_iter();
        lido.pecas.push(converter_blocos(blocos, &mut proximas, &enfeites, coluna, corpo));
    }
    Ok(lido)
}

fn converter_blocos(
    blocos: Vec<Bloco>,
    imagens: &mut impl Iterator<Item = usize>,
    enfeites: &HashSet<usize>,
    coluna: f32,
    corpo: f32,
) -> Vec<Peca> {
    let mut saida = Vec::new();
    for b in blocos {
        saida.push(match b {
            Bloco::Texto(p) => Peca::Texto(p, 0),
            Bloco::Resposta => Peca::Resposta,
            Bloco::Quadro(d) => {
                let dentro = converter_blocos(d, imagens, enfeites, coluna, corpo);
                if dentro.is_empty() {
                    continue;
                }
                Peca::Quadro(dentro)
            }
            Bloco::Figura(a, especie) => {
                let numero = imagens.next().expect("uma imagem por figura");
                if enfeites.contains(&numero) {
                    continue;
                }
                // Mais alta que a tela não cabe: a altura decide.
                let limite = (a.largura() / a.altura() * 120.0).min(100.0);
                let largura = match especie {
                    Especie::Formula => Largura::Letra(a.crescer(2.0, 2.0).largura() / corpo),
                    Especie::Pagina => Largura::Tela(limite),
                    Especie::Figura => Largura::Tela((a.largura() / coluna * 115.0).min(limite)),
                };
                Peca::Imagem { numero, largura }
            }
        });
    }
    saida
}

fn texto_puro(p: &Paragrafo) -> String {
    p.texto.iter().map(|c| c.0).filter(|c| (*c as u32) < SIMBOLO && *c != HIFEN).collect()
}

/// Define os títulos pelo tamanho da letra em relação ao texto corrido.
fn marcar_titulos(pecas: &mut [Vec<Peca>], corpo: f32) {
    let chave = |t: f32| (t * 2.0).round() as i32;
    let titulo = |p: &Paragrafo| {
        let n = p.texto.len();
        p.tam > corpo * 1.15 && (2..=200).contains(&n) && !p.legenda && p.texto.iter().any(|c| c.0.is_alphabetic())
    };
    let mut conta: HashMap<i32, usize> = HashMap::new();
    for p in pecas.iter().flatten() {
        if let Peca::Texto(p, _) = p
            && titulo(p)
        {
            *conta.entry(chave(p.tam)).or_default() += 1;
        }
    }
    let mut tamanhos: Vec<i32> = conta.iter().filter(|c| *c.1 >= 3).map(|c| *c.0).collect();
    if tamanhos.is_empty() {
        tamanhos = conta.keys().copied().collect();
    }
    tamanhos.sort_unstable_by(|a, b| b.cmp(a));
    for pagina in pecas.iter_mut() {
        for p in pagina.iter_mut() {
            if let Peca::Texto(p, nivel) = p
                && titulo(p)
            {
                let acima = tamanhos.iter().filter(|t| **t > chave(p.tam)).count();
                *nivel = (acima + 1).min(3) as u8;
            }
        }
        // "1" gigante ao lado do nome do capítulo.
        let solto = pagina.iter().position(|p| {
            matches!(p, Peca::Texto(p, 0) if p.tam > corpo * 1.5 && p.texto.len() <= 3
                && p.texto.iter().all(|c| c.0.is_ascii_digit()))
        });
        if let Some(k) = solto
            && pagina.iter().any(|p| matches!(p, Peca::Texto(_, 1)))
            && let Peca::Texto(n, _) = pagina.remove(k)
        {
            let dono = pagina.iter_mut().find_map(|p| match p {
                Peca::Texto(p, 1) => Some(p),
                _ => None,
            });
            let e = n.texto[0].1;
            dono.expect("testado acima").texto.splice(0..0, n.texto.into_iter().chain([('.', e), (' ', e)]));
        }
    }
}

/// `p` só pode ser a continuação de `o`: ficou um parêntese aberto, uma vírgula
/// ou uma palavra que nunca termina frase.
fn continua(o: &Paragrafo, p: &Paragrafo) -> bool {
    const LIGACOES: &[&str] = &[
        "de", "do", "da", "dos", "das", "em", "no", "na", "nos", "nas", "o", "os", "as", "e", "ou", "com", "por",
        "para", "pelo", "pela", "pelos", "pelas", "que", "um", "uma", "ao", "aos", "à", "às", "como", "entre", "sobre",
        "the", "of", "and", "in", "to", "for", "with",
    ];
    if (o.tam - p.tam).abs() > 0.6 || o.forte || p.forte || o.legenda || p.legenda || o.texto.len() < 40 {
        return false;
    }
    let (antes, depois) = (texto_puro(o), texto_puro(p));
    let antes = antes.trim_end();
    if let Some((_, dentro)) = antes.rsplit_once('(')
        && !dentro.contains(')')
        && dentro.chars().count() < 80
        && let Some(k) = depois.find([')', '('])
    {
        return depois[k..].starts_with(')') && depois[..k].chars().count() < 80;
    }
    if p.item {
        return false;
    }
    let ultima = antes.rsplit(char::is_whitespace).next().unwrap_or_default();
    antes.ends_with(',') && depois.starts_with(|c: char| c.is_lowercase() || c.is_ascii_digit())
        || (o.cheio && LIGACOES.contains(&ultima))
}

/// Emenda, dentro dos quadros, o que ficou partido em dois parágrafos.
fn emendar_quadros(pecas: &mut Vec<Peca>, dentro: bool) {
    let mut k = 0;
    while k < pecas.len() {
        if let Peca::Quadro(d) = &mut pecas[k] {
            emendar_quadros(d, true);
        }
        if dentro
            && let [Peca::Texto(o, 0), Peca::Texto(p, 0), ..] = &mut pecas[k..]
            && continua(o, p)
        {
            o.cheio = p.cheio;
            pagina::juntar(&mut o.texto, std::mem::take(&mut p.texto));
            pecas.remove(k + 1);
            continue;
        }
        k += 1;
    }
}

/// Emenda parágrafos partidos por figuras ou pela virada da página.
///
/// Devolve também a página do PDF em que cada peça termina.
fn emendar(paginas: Vec<Vec<Peca>>) -> (Vec<Peca>, Vec<usize>) {
    let mut saida: Vec<Peca> = Vec::new();
    let mut onde: Vec<usize> = Vec::new();
    for (i, pagina) in paginas.into_iter().enumerate() {
        let mut marca = Some(i);
        let vazia = pagina.is_empty();
        for peca in pagina {
            onde.resize(saida.len(), i);
            let mut peca = peca;
            // Um quadro que continua na página seguinte, no meio da frase.
            if marca.is_some()
                && let Peca::Quadro(d) = &mut peca
                && let Some(Peca::Texto(p, 0)) = d.first()
                && let Some(o) = ultimo_texto(&mut saida)
                && p.texto.first().is_some_and(|c| c.0.is_lowercase())
                && !p.item
                && !o.forte
                && o.cheio
                && (o.tam - p.tam).abs() < 0.6
                && o.texto.last().is_some_and(|c| c.0.is_alphabetic() || matches!(c.0, ',' | '-'))
            {
                let Peca::Texto(mut p, _) = d.remove(0) else { unreachable!("testado acima") };
                let espaco = p.texto.iter().position(|c| c.0 == ' ').unwrap_or(p.texto.len());
                p.texto.insert(espaco, (marca_de(marca.take().expect("testado acima")), 0));
                o.cheio = p.cheio;
                pagina::juntar(&mut o.texto, p.texto);
                if d.is_empty() {
                    continue;
                }
            }
            let Peca::Texto(mut p, nivel) = peca else {
                if matches!(peca, Peca::Resposta) && matches!(saida.last(), Some(Peca::Resposta)) {
                    continue;
                }
                if let Some(m) = marca.take() {
                    // A marca só sai antes da figura se nenhum texto continuar.
                    saida.push(Peca::Marca(m));
                }
                saida.push(peca);
                continue;
            };
            if nivel == 0 && !p.legenda {
                // O último texto comum, pulando figuras, quadros e legendas.
                let mut pulou = marca.is_some();
                let anterior = saida.iter_mut().enumerate().rev().find_map(|(k, o)| match o {
                    Peca::Texto(o, 0) if !o.legenda => Some(Some((k, o))),
                    Peca::Texto(_, 0) | Peca::Imagem { .. } | Peca::Quadro(_) | Peca::Marca(_) => {
                        pulou = true;
                        None
                    }
                    _ => Some(None),
                });
                if let Some(Some((k, o))) = anterior
                    && (!p.item || continua(o, &p))
                    && !p.forte
                    && !o.forte
                    && (o.tam - p.tam).abs() < 0.6
                {
                    let certo = continua(o, &p);
                    let ultimo = o.texto.last().map_or('.', |c| c.0);
                    let segue = p.texto.first().is_some_and(|c| c.0.is_lowercase() || c.0.is_ascii_digit());
                    // Um parágrafo sem ponto final, com a linha cheia, ainda não
                    // acabou, nem que a próxima palavra seja um nome próprio.
                    let aberta = !".:;!?”\"".contains(ultimo);
                    let longa = o.cheio && o.texto.len() > 90;
                    if certo || aberta && ((segue && (pulou || o.cheio)) || (pulou && longa && !o.item)) {
                        if let Some(m) = marca.take() {
                            // Depois da primeira palavra, que pode estar partida.
                            let onde = p.texto.iter().position(|c| c.0 == ' ').unwrap_or(p.texto.len());
                            p.texto.insert(onde, (marca_de(m), 0));
                        }
                        o.cheio = p.cheio;
                        onde[k] = i;
                        pagina::juntar(&mut o.texto, p.texto);
                        continue;
                    }
                }
            }
            if let Some(m) = marca.take() {
                if nivel == 0 && !p.legenda {
                    p.texto.insert(0, (marca_de(m), 0));
                } else if nivel == 1 {
                    // Antes do título, a marca ficaria no capítulo anterior.
                    saida.push(Peca::Texto(p, nivel));
                    saida.push(Peca::Marca(m));
                    continue;
                } else {
                    saida.push(Peca::Marca(m));
                }
            }
            saida.push(Peca::Texto(p, nivel));
        }
        if vazia && let Some(m) = marca {
            saida.push(Peca::Marca(m));
        }
        onde.resize(saida.len(), i);
    }
    (saida, onde)
}

/// Lugares que as contagens não acusam, mas que vale uma pessoa olhar.
fn duvidas(pecas: &mut [Peca], onde: &[usize]) -> Vec<Aviso> {
    fn visitar(pecas: &mut [Peca], pagina: &dyn Fn(usize) -> usize, avisos: &mut Vec<Aviso>) {
        let mut achadas: Vec<(usize, &str)> = Vec::new();
        let mut aberto: Option<(usize, bool)> = None;
        for (k, peca) in pecas.iter().enumerate() {
            let Peca::Texto(p, nivel) = peca else { continue };
            let texto = texto_puro(p);
            let texto = texto.trim();
            let palavra_longa = |w: &str| w.chars().count() > 28 && w.chars().all(char::is_alphabetic);
            if texto.split_whitespace().any(palavra_longa) {
                achadas.push((k, "palavras coladas"));
            }
            if *nivel > 0 || p.legenda || p.forte {
                continue;
            }
            let minuscula = texto.starts_with(char::is_lowercase) && !p.item;
            if let Some((antes, longo)) = aberto.take()
                && (longo || minuscula)
            {
                achadas.push((antes, "frase interrompida"));
            }
            let fim = texto.chars().last().unwrap_or('.');
            if fim.is_alphabetic() || matches!(fim, ',' | '-' | '(') {
                let n = texto.chars().count();
                aberto = (n > 40).then_some((k, p.cheio && n > 90 && !p.item));
            }
        }
        if let Some((antes, true)) = aberto {
            achadas.push((antes, "frase interrompida"));
        }
        for (k, motivo) in achadas {
            if let Peca::Texto(p, _) = &mut pecas[k] {
                p.duvida = Some(pagina(k) + 1);
            }
            avisos.push(Aviso { pagina: pagina(k) + 1, motivo: motivo.into(), inteira: false });
        }
        for (k, peca) in pecas.iter_mut().enumerate() {
            if let Peca::Quadro(d) = peca {
                visitar(d, &|_| pagina(k), avisos);
            }
        }
    }
    let mut avisos = Vec::new();
    visitar(pecas, &|k| onde[k], &mut avisos);
    avisos
}

/// O texto comum no fim do que já foi montado, mesmo dentro de um quadro.
fn ultimo_texto(pecas: &mut [Peca]) -> Option<&mut Paragrafo> {
    match pecas.last_mut()? {
        Peca::Texto(p, 0) if !p.legenda => Some(p),
        Peca::Quadro(d) => ultimo_texto(d),
        _ => None,
    }
}

fn marca_de(indice: usize) -> char {
    char::from_u32(MARCA + indice as u32).expect("menos de 65 mil páginas")
}

fn cada_texto<'a>(pecas: &'a mut [Peca], f: &mut impl FnMut(&'a mut Paragrafo)) {
    for p in pecas {
        match p {
            Peca::Texto(p, _) => f(p),
            Peca::Quadro(d) => cada_texto(d, f),
            _ => {}
        }
    }
}

/// Decide os espaços duvidosos ("res pec ti va"): entre todas as formas de
/// juntar os pedaços, fica a que usa mais palavras conhecidas do livro.
fn separar_palavras(texto: &mut Vec<(char, u8)>, palavras: &HashMap<String, usize>) {
    let parte = |c: char| c.is_alphabetic() || matches!(c, '-' | HIFEN);
    let mut busca = 0;
    while let Some(k) = texto[busca..].iter().position(|c| c.0 == TALVEZ).map(|k| busca + k) {
        // Pedaços em volta, ligados por um só espaço, duvidoso ou não.
        let liga = |i: usize| {
            matches!(texto[i].0, ' ' | TALVEZ) && i > 0 && i + 1 < texto.len() && parte(texto[i - 1].0) && parte(texto[i + 1].0)
        };
        let (mut ini, mut fim) = (k, k + 1);
        let mut n = 0;
        while ini > 0 && (parte(texto[ini - 1].0) || (n < 5 && liga(ini - 1))) {
            ini -= 1;
            n += usize::from(!parte(texto[ini].0));
        }
        n = 0;
        while fim < texto.len() && (parte(texto[fim].0) || (n < 9 && liga(fim))) {
            n += usize::from(!parte(texto[fim].0));
            fim += 1;
        }
        let espacos: Vec<usize> = (ini..fim).filter(|&i| !parte(texto[i].0)).collect();
        let limites: Vec<(usize, usize)> = std::iter::once(ini)
            .chain(espacos.iter().map(|e| e + 1))
            .zip(espacos.iter().copied().chain([fim]))
            .collect();
        let pedaco = |p: &(usize, usize)| -> String {
            texto[p.0..p.1].iter().map(|c| c.0).filter(|c| *c != HIFEN).collect::<String>().to_lowercase()
        };
        let custo = |w: &str, juntos: usize| match palavras.get(w).copied().unwrap_or(0) {
            _ if w.chars().count() == 1 => 1.0,
            0 => 5.0 + if juntos > 1 { 2.0 } else { 0.0 },
            1 | 2 => 2.0,
            _ => 1.0,
        };
        let n = limites.len();
        let mut melhor: Vec<(f32, usize)> = vec![(f32::MAX, 0); n + 1];
        melhor[n] = (0.0, n);
        for i in (0..n).rev() {
            let mut junto = String::new();
            for j in i..n.min(i + 7) {
                junto += &pedaco(&limites[j]);
                // Juntar por cima de um espaço normal precisa valer a pena.
                let normais = espacos[i..j].iter().filter(|e| texto[**e].0 == ' ').count();
                let c = custo(&junto, j - i + 1) + normais as f32 * 1.5 + melhor[j + 1].0;
                if c < melhor[i].0 {
                    melhor[i] = (c, j + 1);
                }
            }
        }
        let mut cortes = HashSet::new();
        let mut i = 0;
        while i < n {
            i = melhor[i].1;
            if i < n {
                cortes.insert(espacos[i - 1]);
            }
        }
        let novo: Vec<(char, u8)> = (ini..fim)
            .filter(|i| parte(texto[*i].0) || cortes.contains(i))
            .map(|i| if parte(texto[i].0) { texto[i] } else { (' ', texto[i].1) })
            .collect();
        busca = ini + novo.len();
        texto.splice(ini..fim, novo);
    }
}

/// Resolve o que uma página sozinha não decide.
///
/// O hífen do fim da linha pode ser da palavra ("bem-estar") ou só
/// da quebra ("organi-zação"); quem decide são as palavras do próprio livro.
fn acertar_palavras(pecas: &mut [Peca]) {
    const PRONOMES: &[&str] =
        &["se", "lhe", "lhes", "lo", "la", "los", "las", "nos", "me", "te", "no", "na", "o", "a", "os", "as"];
    let parte = |c: char| c.is_alphabetic() || matches!(c, '-' | HIFEN | TALVEZ);
    let mut palavras: HashMap<String, usize> = HashMap::new();
    cada_texto(pecas, &mut |p| {
        let s: String = p.texto.iter().map(|c| c.0).collect::<String>().to_lowercase();
        let inteira = |w: &&str| w.len() > 1 && !w.contains([HIFEN, TALVEZ]);
        for w in s.split(|c| !parte(c)).filter(inteira) {
            *palavras.entry(w.to_owned()).or_default() += 1;
        }
    });
    cada_texto(pecas, &mut |p| {
        separar_palavras(&mut p.texto, &palavras);
        // Pontilhados e sublinhados longos vazariam da tela.
        let mut seguidos = 0;
        p.texto.retain(|c| {
            seguidos = if c.0 == '_' { seguidos + 1 } else { 0 };
            seguidos <= 5
        });
        while let Some(k) = p.texto.iter().position(|c| c.0 == HIFEN) {
            let antes: String = p.texto[..k].iter().rev().map(|c| c.0).take_while(|c| parte(*c)).collect();
            let antes: String = antes.chars().rev().collect::<String>().to_lowercase();
            let depois: String =
                p.texto[k + 1..].iter().map(|c| c.0).take_while(|c| parte(*c) && *c != HIFEN).collect();
            let depois = depois.to_lowercase();
            let fica = !palavras.contains_key(&format!("{antes}{depois}"))
                && (palavras.contains_key(&format!("{antes}-{depois}"))
                    || (PRONOMES.contains(&depois.as_str()) && palavras.contains_key(&antes))
                    || ((antes.ends_with(['á', 'ê', 'ô'])) && ["lo", "la", "los", "las"].contains(&depois.as_str())));
            if fica {
                p.texto[k].0 = '-';
            } else {
                p.texto.remove(k);
            }
        }
    });
}

/// O idioma define o dicionário que o Kindle abre ao tocar numa palavra.
fn idioma(pecas: &mut [Peca]) -> &'static str {
    let mut conta = [("pt-BR", 0), ("en", 0), ("es", 0)];
    cada_texto(pecas, &mut |p| {
        for w in texto_puro(p).to_lowercase().split_whitespace() {
            match w {
                "não" | "uma" | "são" | "em" | "ao" | "da" | "os" => conta[0].1 += 1,
                "the" | "and" | "of" | "is" | "to" => conta[1].1 += 1,
                "el" | "los" | "una" | "en" | "del" | "y" => conta[2].1 += 1,
                _ => {}
            }
        }
    });
    conta.iter().max_by_key(|c| c.1).map_or("pt-BR", |c| c.0)
}

/// Gera o livro em cada formato pedido, já conferido.
pub(crate) fn gerar(p: &Pedido, parciais: &[(Formato, PathBuf)], cinza: bool) -> Result<Resultado> {
    ensure!(
        p.entrada.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")),
        "o tipo \"livro\" só aceita PDF"
    );
    let mut lido = pdf::com_documento(p.entrada, |doc| ler(doc, p))?;
    marcar_titulos(&mut lido.pecas, lido.corpo);
    (p.andamento)("Montando", 0, 0);
    lido.pecas.iter_mut().for_each(|p| emendar_quadros(p, false));
    let (mut pecas, onde) = emendar(std::mem::take(&mut lido.pecas));
    acertar_palavras(&mut pecas);
    lido.avisos.extend(duvidas(&mut pecas, &onde));
    // A escolha de quem revisou não é dúvida.
    lido.avisos.sort_by_key(|a| (a.pagina, !a.inteira));
    lido.avisos.dedup_by_key(|a| a.pagina);
    let lingua = idioma(&mut pecas);

    let pasta = tempfile::tempdir()?;
    let destino = pasta.path();
    fs::create_dir_all(destino.join("img"))?;
    let usadas = epub::imagens_usadas(&pecas);
    let gravar = |nome: String, img: &RgbImage| -> Result<Vec<u8>> {
        let dados = jpeg::comprimir(img, cinza)?.dados;
        fs::write(destino.join("img").join(nome), &dados)?;
        Ok(dados)
    };
    let mut gravadas: Vec<Vec<u8>> = usadas
        .par_iter()
        .map(|&n| gravar(format!("f{n:04}.jpg"), &lido.imagens[n]).with_context(|| format!("figura {n}")))
        .collect::<Result<_>>()?;
    for (n, (_, img)) in lido.simbolos.iter().enumerate() {
        gravadas.push(gravar(format!("s{n:03}.jpg"), img)?);
    }
    gravar("capa.jpg".into(), &lido.capa)?;

    let titulo = p.titulo();
    let mut livro = epub::Livro {
        titulo: &titulo,
        autor: p.autor(),
        lingua,
        pecas: &pecas,
        simbolos: &lido.simbolos,
        numeros: &lido.numeros,
        usadas: &usadas,
        previa: false,
    };
    let textos = epub::escrever(destino, &livro)?;
    if let Some(copia) = p.html {
        fs::create_dir_all(copia.join("img"))?;
        for sub in ["", "img"] {
            for f in fs::read_dir(destino.join(sub))? {
                let f = f?;
                if f.file_type()?.is_file() {
                    fs::copy(f.path(), copia.join(sub).join(f.file_name()))?;
                }
            }
        }
        fs::write(copia.join("mapa.txt"), &lido.mapa)?;
    }
    if let Some(previa) = p.previa {
        fs::create_dir_all(previa.join("img"))?;
        for f in fs::read_dir(destino.join("img"))? {
            let f = f?;
            fs::copy(f.path(), previa.join("img").join(f.file_name()))?;
        }
        livro.previa = true;
        epub::escrever_previa(previa, &livro)?;
    }
    for (formato, parcial) in parciais {
        if *formato == Formato::Epub {
            crate::epub::de_pasta(destino, parcial)?;
            continue;
        }
        kindling::mobi::build_mobi(
            &destino.join("livro.opf"),
            parcial,
            false,
            false,
            None,
            false,
            true,
            false,
            *formato == Formato::Azw3,
            None,
            false,
            true,
            false,
            false,
            false,
            false,
        )
        .map_err(|e| anyhow!("falha ao gerar o arquivo do Kindle: {e}"))?;
        (p.andamento)("Conferindo", 0, 0);
        arquivo::conferir_livro(parcial, &textos, &gravadas)?;
    }
    Ok(Resultado {
        paginas: lido.paginas,
        telas: 0,
        imagens: usadas.len(),
        origens: Vec::new(),
        avisos: lido.avisos,
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn junta_palavras_picadas_e_mantem_as_separadas() {
        let livro: HashMap<String, usize> = [
            ("pela", 9), ("respectiva", 2), ("quantidade", 9), ("manual", 1), ("de", 90), ("economia", 9),
            ("ti", 2), ("dade", 1), ("fixo", 5), ("custo", 9), ("o", 50),
        ]
        .map(|(p, n)| (p.to_owned(), n))
        .into();
        for (entra, sai) in [
            ("pela res~pecti va quan ti~dade", "pela respectiva quantidade"),
            ("custo fi~xo", "custo fixo"),
            ("Manual~de economia", "Manual de economia"),
            ("o~custo", "o custo"),
        ] {
            let mut t: Vec<(char, u8)> = entra.chars().map(|c| (if c == '~' { TALVEZ } else { c }, 0)).collect();
            separar_palavras(&mut t, &livro);
            assert_eq!(t.iter().map(|c| c.0).collect::<String>(), sai);
        }
    }
}
