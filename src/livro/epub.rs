//! Escreve o livro em XHTML, com índice, para o gerador do Kindle.

use std::fs;
use std::path::Path;

use anyhow::Result;
use image::RgbImage;

use crate::epub::{agora, escapar};
use super::pagina::{ABAIXO, ACIMA, ITALICO, NEGRITO, Paragrafo, SIMBOLO};
use super::{Largura, MARCA, Peca, Simbolo, texto_puro};

/// Só medidas relativas e nenhuma fonte: assim valem as escolhas de quem lê.
const CSS: &str = "\
body { margin: 0; padding: 0; }
p { margin: 0; text-indent: 1.3em; text-align: justify; word-wrap: break-word; }
p.seg { text-indent: 0; }
p.item { text-indent: 0; margin: 0.25em 0 0.25em 1em; }
p.sub { text-indent: 0; margin: 0.9em 0 0.3em 0; text-align: left; page-break-after: avoid; }
p.leg { text-indent: 0; margin: 0.2em 0 0.6em 0; font-size: 0.85em; text-align: center; }
p.marca { text-indent: 0; text-align: right; margin: 0.4em 0 0 0; }
p.resp { text-indent: 0; margin: 0.8em 0; text-align: center; }
h1 { font-size: 1.5em; text-align: left; margin: 1em 0 1em 0; page-break-before: always; }
h2 { font-size: 1.2em; text-align: left; margin: 1.3em 0 0.6em 0; page-break-after: avoid; }
h3 { font-size: 1.05em; text-align: left; margin: 1em 0 0.4em 0; page-break-after: avoid; }
div.fig { margin: 1em 0 0.4em 0; text-align: center; page-break-inside: avoid; }
div.for { margin: 0.5em 0; text-align: left; page-break-inside: avoid; }
div.quadro { margin: 1em 0; padding: 0.5em 0.7em; border: 1px solid #777; font-size: 0.92em; }
span.pag { font-size: 0.65em; color: #666; }
img { max-width: 100%; }
";

pub struct Livro<'a> {
    pub titulo: &'a str,
    pub autor: &'a str,
    pub lingua: &'a str,
    pub pecas: &'a [Peca],
    pub simbolos: &'a [(Simbolo, RgbImage)],
    pub numeros: &'a [Option<usize>],
    pub usadas: &'a [usize],
    /// Com uma âncora em cada página do PDF.
    pub previa: bool,
}

pub fn imagens_usadas(pecas: &[Peca]) -> Vec<usize> {
    pecas
        .iter()
        .flat_map(|p| match p {
            Peca::Imagem { numero, .. } => vec![*numero],
            Peca::Quadro(d) => imagens_usadas(d),
            _ => Vec::new(),
        })
        .collect()
}

impl Livro<'_> {
    fn marca(&self, indice: usize) -> String {
        let ancora = if self.previa { format!("<a id=\"pg{}\"></a>", indice + 1) } else { String::new() };
        ancora + &self.numeros[indice].map_or(String::new(), |n| format!("<span class=\"pag\">[{n}]</span>"))
    }

    fn letras(&self, texto: &[(char, u8)], titulo: bool) -> String {
        let mut s = String::new();
        let mut aberto = 0u8;
        let etiquetas = [(NEGRITO, "b"), (ITALICO, "i"), (ABAIXO, "sub"), (ACIMA, "sup")];
        let trocar = |s: &mut String, de: u8, para: u8| {
            for (bit, nome) in etiquetas.iter().rev().filter(|e| de & e.0 != 0) {
                let _ = bit;
                *s += &format!("</{nome}>");
            }
            for (_, nome) in etiquetas.iter().filter(|e| para & e.0 != 0) {
                *s += &format!("<{nome}>");
            }
        };
        for (k, &(c, e)) in texto.iter().enumerate() {
            let e = if titulo { e & !NEGRITO } else { e };
            let codigo = c as u32;
            if codigo >= MARCA {
                let marca = self.marca((codigo - MARCA) as usize);
                if marca.is_empty() {
                    continue;
                }
                trocar(&mut s, aberto, 0);
                aberto = 0;
                if k > 0 {
                    s.push(' ');
                }
                s += &marca;
                if k == 0 {
                    s.push(' ');
                }
                continue;
            }
            if e != aberto {
                trocar(&mut s, aberto, e);
                aberto = e;
            }
            if codigo >= SIMBOLO {
                let n = (codigo - SIMBOLO) as usize;
                let m = &self.simbolos[n].0;
                s += &format!(
                    "<img src=\"img/s{n:03}.jpg\" alt=\"\" style=\"height:{:.2}em;vertical-align:{:.2}em\"/>",
                    m.altura, -m.desce
                );
                continue;
            }
            match c {
                '&' => s += "&amp;",
                '<' => s += "&lt;",
                '>' => s += "&gt;",
                _ => s.push(c),
            }
        }
        trocar(&mut s, aberto, 0);
        s
    }

    fn paragrafo(&self, p: &Paragrafo) -> String {
        let curto = p.texto.len() < 140;
        let classe = match () {
            _ if p.legenda => " class=\"leg\"",
            _ if p.forte && curto => " class=\"sub\"",
            _ if p.item => " class=\"item\"",
            _ => "",
        };
        let texto = self.letras(&p.texto, false);
        if let Some(pagina) = p.duvida.filter(|_| self.previa) {
            return format!("<p{classe}><mark id=\"d{pagina}\">{texto}</mark></p>\n");
        }
        format!("<p{classe}>{texto}</p>\n")
    }

    fn corpo(&self, pecas: &[Peca], titulos: &mut Vec<(u8, String, String)>, arquivo: &str) -> String {
        let mut s = String::new();
        for p in pecas {
            match p {
                Peca::Texto(p, 0) => s += &self.paragrafo(p),
                Peca::Texto(p, n) => {
                    let id = format!("t{}", titulos.len());
                    s += &format!("<h{n} id=\"{id}\">{}</h{n}>\n", self.letras(&p.texto, true));
                    titulos.push((*n, texto_puro(p), format!("{arquivo}#{id}")));
                }
                Peca::Imagem { numero, largura } => {
                    let (classe, medida) = match largura {
                        Largura::Tela(v) => ("fig", format!("{v:.0}%")),
                        Largura::Letra(v) => ("for", format!("{v:.1}em")),
                    };
                    s += &format!(
                        "<div class=\"{classe}\"><img src=\"img/f{numero:04}.jpg\" alt=\"\" style=\"width:{medida}\"/></div>\n"
                    );
                }
                Peca::Quadro(d) => s += &format!("<div class=\"quadro\">\n{}</div>\n", self.corpo(d, titulos, arquivo)),
                Peca::Resposta => s += "<p class=\"resp\">_______________</p>\n",
                Peca::Marca(i) => match self.marca(*i) {
                    m if m.is_empty() => {}
                    m => s += &format!("<p class=\"marca\">{m}</p>\n"),
                },
            }
        }
        s
    }
}

/// Itens do índice como listas aninhadas (capítulo e seções).
fn indice(titulos: &[(u8, String, String)]) -> String {
    let mut s = String::from("<ol>\n");
    let mut k = 0;
    while k < titulos.len() {
        let (nivel, nome, alvo) = &titulos[k];
        s += &format!("<li><a href=\"{alvo}\">{}</a>", escapar(nome.trim()));
        k += 1;
        if *nivel == 1 {
            let fim = titulos[k..].iter().position(|t| t.0 == 1).map_or(titulos.len(), |f| k + f);
            if fim > k {
                s += "\n<ol>\n";
                for (_, nome, alvo) in &titulos[k..fim] {
                    s += &format!("<li><a href=\"{alvo}\">{}</a></li>\n", escapar(nome.trim()));
                }
                s += "</ol>\n";
            }
            k = fim;
        }
        s += "</li>\n";
    }
    s + "</ol>\n"
}

/// Texto visível de um XHTML, sem espaços.
pub fn visivel(html: &str) -> String {
    let mut s = String::with_capacity(html.len());
    let mut dentro = false;
    for c in html.chars() {
        match c {
            '<' => dentro = true,
            '>' => dentro = false,
            _ if !dentro && !c.is_whitespace() => s.push(c),
            _ => {}
        }
    }
    for (de, para) in [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#160;", ""), ("&nbsp;", ""), ("&amp;", "&")] {
        s = s.replace(de, para);
    }
    s
}

/// Grava os arquivos do livro e devolve o texto visível de cada capítulo.
pub fn escrever(pasta: &Path, l: &Livro) -> Result<Vec<String>> {
    // Um arquivo por capítulo.
    let mut cortes: Vec<usize> = vec![0];
    cortes.extend((1..l.pecas.len()).filter(|&k| matches!(l.pecas[k], Peca::Texto(_, 1))));
    cortes.push(l.pecas.len());
    let mut titulos = Vec::new();
    let mut textos = Vec::new();
    let (mut manifesto, mut ordem) = (String::new(), String::new());
    for (n, c) in cortes.windows(2).enumerate() {
        let nome = format!("c{n:03}.xhtml");
        let corpo = l.corpo(&l.pecas[c[0]..c[1]], &mut titulos, &nome);
        if corpo.is_empty() {
            continue;
        }
        fs::write(
            pasta.join(&nome),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{0}\" lang=\"{0}\">\n<head><title>{1}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"livro.css\"/></head>\n<body>\n{corpo}</body>\n</html>\n",
                l.lingua,
                escapar(l.titulo)
            ),
        )?;
        textos.push(visivel(&corpo));
        manifesto += &format!("<item id=\"c{n:03}\" href=\"{nome}\" media-type=\"application/xhtml+xml\"/>\n");
        ordem += &format!("<itemref idref=\"c{n:03}\"/>\n");
    }
    for n in l.usadas {
        manifesto += &format!("<item id=\"f{n:04}\" href=\"img/f{n:04}.jpg\" media-type=\"image/jpeg\"/>\n");
    }
    for n in 0..l.simbolos.len() {
        manifesto += &format!("<item id=\"s{n:03}\" href=\"img/s{n:03}.jpg\" media-type=\"image/jpeg\"/>\n");
    }
    // Só capítulos e seções; subtítulos menores encheriam o índice.
    titulos.retain(|t| t.0 <= 2);
    fs::write(pasta.join("livro.css"), CSS)?;
    fs::write(
        pasta.join("nav.xhtml"),
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\">\n<head><title>Índice</title></head>\n<body><nav epub:type=\"toc\"><h1>Índice</h1>\n{}</nav></body>\n</html>\n",
            if titulos.is_empty() {
                format!("<ol><li><a href=\"c000.xhtml\">{}</a></li></ol>", escapar(l.titulo))
            } else {
                indice(&titulos)
            }
        ),
    )?;
    let id = format!("konverter-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs());
    fs::write(
        pasta.join("livro.opf"),
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package version=\"3.0\" xmlns=\"http://www.idpf.org/2007/opf\" unique-identifier=\"uid\">\n<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n<dc:title>{}</dc:title>\n<dc:creator>{}</dc:creator>\n<dc:language>{}</dc:language>\n<dc:identifier id=\"uid\">{id}</dc:identifier>\n<meta property=\"dcterms:modified\">{}</meta>\n<meta name=\"cover\" content=\"capa\"/>\n</metadata>\n<manifest>\n<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n<item id=\"css\" href=\"livro.css\" media-type=\"text/css\"/>\n<item id=\"capa\" href=\"img/capa.jpg\" media-type=\"image/jpeg\" properties=\"cover-image\"/>\n{manifesto}</manifest>\n<spine>\n{ordem}</spine>\n</package>\n",
            escapar(l.titulo),
            escapar(l.autor),
            l.lingua,
            agora()
        ),
    )?;
    Ok(textos)
}

/// Grava o livro inteiro em uma página só, para ser visto antes do envio.
pub fn escrever_previa(pasta: &Path, l: &Livro) -> Result<()> {
    let corpo = l.corpo(l.pecas, &mut Vec::new(), "");
    fs::write(
        pasta.join("livro.html"),
        format!(
            "<!DOCTYPE html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\"><title>Prévia</title><style>{CSS}</style></head>\n<body>\n<a id=\"pg1\"></a><img class=\"capa\" src=\"img/capa.jpg\" alt=\"Capa\"/>\n{}</body></html>\n",
            l.lingua,
            corpo.replace("<img src", "<img loading=\"lazy\" src")
        ),
    )?;
    Ok(())
}
