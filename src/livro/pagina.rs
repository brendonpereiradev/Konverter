//! Entende uma página: o que é texto corrido, o que é imagem e em que ordem
//! se lê.
//!
//! O critério para imagem é a tinta: tudo o que está desenhado na página e não
//! é letra vira figura, com os rótulos que estiverem dentro ou colados nela. Na
//! dúvida entre texto e imagem, vale a imagem, que nunca perde nada.

use std::collections::HashMap;

use image::RgbImage;

use super::letras::{Area, Letra};
use crate::tela::eh_legenda;

pub const NEGRITO: u8 = 1;
pub const ITALICO: u8 = 2;
pub const ABAIXO: u8 = 4;
pub const ACIMA: u8 = 8;
/// Quebra de linha com hífen: só com o livro todo dá para saber se ele fica.
pub const HIFEN: char = '\u{ad}';
/// Espaço duvidoso: estreito demais, talvez no meio de uma palavra.
pub const TALVEZ: char = '\u{200b}';
/// Vão largo entre dois pedaços da mesma linha.
pub const VAO: char = '\u{2003}';
/// Símbolos desenhados usam esta faixa particular do Unicode.
pub const SIMBOLO: u32 = 0xf0000;

#[derive(Debug, Clone, Default)]
pub struct Paragrafo {
    pub texto: Vec<(char, u8)>,
    pub tam: f32,
    /// Inteiro em negrito.
    pub forte: bool,
    pub item: bool,
    pub legenda: bool,
    /// A última linha vai até o fim da coluna: pode continuar adiante.
    pub cheio: bool,
    /// Página do PDF em que uma pessoa deve olhar este trecho; a prévia destaca.
    pub duvida: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Especie {
    Figura,
    /// Acompanha o tamanho da letra.
    Formula,
    Pagina,
}

#[derive(Debug, Clone)]
pub enum Bloco {
    Texto(Paragrafo),
    Figura(Area, Especie),
    Quadro(Vec<Bloco>),
    /// Linhas em branco para resposta.
    Resposta,
}

/// O que o documento inteiro ensina sobre cada página.
pub struct Contexto<'a> {
    /// Tamanho da letra do texto corrido.
    pub corpo: f32,
    /// Letras da página que são cabeçalho, rodapé ou número.
    pub fora: &'a [bool],
    /// Número do símbolo no livro, por fonte e código.
    pub simbolos: &'a HashMap<(u16, char), usize>,
}

struct Trecho {
    letras: Vec<usize>,
    area: Area,
    base: f32,
    tam: f32,
    corrido: bool,
    /// Tem à esquerda um marcador de lista desenhado, e não escrito.
    bala: bool,
}

struct Mancha {
    area: Area,
    /// Quase toda de uma cor só.
    lisa: bool,
    /// Só contornos, com o miolo vazio.
    fina: bool,
    bordas: usize,
    /// Um traço em pé, com ou sem traços curtos nas pontas.
    canto: Option<Lado>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Lado {
    Esquerda,
    Direita,
}

#[derive(Clone)]
enum Item {
    Trecho(usize),
    Figura(Area, Especie),
    Quadro(Area, Vec<Item>),
    Resposta(Area),
}

fn mediana(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// Junta letras seguidas da mesma linha.
fn trechos(letras: &[Letra], fora: &[bool]) -> Vec<Trecho> {
    let mut saida: Vec<Trecho> = Vec::new();
    let mut anterior: Option<usize> = None;
    for (i, l) in letras.iter().enumerate() {
        if fora[i] || l.girada {
            anterior = None;
            continue;
        }
        let segue = anterior.is_some_and(|a| {
            let a = &letras[a];
            let maior = a.tam.max(l.tam);
            let vao = l.area.x0 - a.area.x1;
            // As letras de uma ligadura ("fi") vêm com a mesma área.
            let ligadura = (l.area.x0 - a.area.x0).abs() < 0.1;
            (a.base - l.base).abs() < maior * 0.5 && (ligadura || (vao < maior * 1.2 && vao > -maior * 0.5))
        });
        match saida.last_mut() {
            Some(t) if segue => {
                t.area = t.area.unir(l.area);
                t.letras.push(i);
            }
            _ => saida.push(Trecho { letras: vec![i], area: l.area, base: l.base, tam: l.tam, corrido: false, bala: false }),
        }
        anterior = Some(i);
    }
    for t in &mut saida {
        // O estilo é o da maioria: índices e marcadores não mandam na linha.
        let mut conta: Vec<(f32, f32, usize)> = Vec::new();
        for &i in &t.letras {
            let l = &letras[i];
            match conta.iter_mut().find(|c| (c.0 - l.tam).abs() < 0.3 && (c.1 - l.base).abs() < 0.5) {
                Some(c) => c.2 += 1,
                None => conta.push((l.tam, l.base, 1)),
            }
        }
        let m = conta.iter().max_by(|a, b| a.2.cmp(&b.2).then(a.0.total_cmp(&b.0))).expect("trecho sem letras");
        (t.tam, t.base) = (m.0, m.1);
    }
    saida
}

/// Marca as linhas que fazem parte de um parágrafo.
fn marcar_corridos(t: &mut [Trecho], largura: f32, corpo: f32) {
    let longo = |x: &Trecho| x.area.largura() > largura * 0.33 && x.letras.len() >= 30;
    let mut fila: Vec<usize> = (0..t.len()).filter(|&i| longo(&t[i])).collect();
    // Coluna estreita (ao lado de uma foto): quatro ou mais linhas seguidas,
    // alinhadas e do tamanho do texto comum.
    for i in 0..t.len() {
        let mut pilha = vec![i];
        while let Some(&u) = pilha.last()
            && let Some(j) = (0..t.len()).find(|&j| {
                let passo = t[j].base - t[u].base;
                passo > t[u].tam * 0.9
                    && passo < t[u].tam * 2.1
                    && (t[j].area.x0 - t[u].area.x0).abs() < 1.5
                    && (t[j].tam - corpo).abs() < 0.3
                    && t[j].letras.len() >= 10
            })
        {
            pilha.push(j);
        }
        if pilha.len() >= 4 && (t[i].tam - corpo).abs() < 0.3 && t[i].letras.len() >= 10 {
            fila.extend(pilha);
        }
    }
    for &i in &fila {
        t[i].corrido = true;
    }
    while let Some(i) = fila.pop() {
        for j in 0..t.len() {
            let (a, b) = (&t[i], &t[j]);
            let perto = (a.base - b.base).abs() < a.tam * 2.1 && (a.base - b.base).abs() > a.tam * 0.6;
            let alinhado = (a.area.x0 - b.area.x0).abs() < a.tam * 0.5;
            if !b.corrido && perto && alinhado && (a.tam - b.tam).abs() < 0.3 && b.letras.len() >= 4 {
                t[j].corrido = true;
                // Só vizinhas de linhas longas, para não atravessar listas.
            }
        }
    }
}

/// Tinta que não é letra, em grupos de pontos vizinhos. O segundo valor é a
/// parte das letras que aparece mesmo no desenho da página.
fn manchas(sonda: &RgbImage, ppp: f32, letras: &[Letra]) -> (Vec<Mancha>, f32, [u8; 3]) {
    const C: usize = 4;
    let (l, a) = (sonda.width() as usize, sonda.height() as usize);
    let mut conta: HashMap<[u8; 3], usize> = HashMap::new();
    for p in sonda.pixels().step_by(7) {
        *conta.entry(p.0).or_default() += 1;
    }
    let fundo = conta.into_iter().max_by_key(|(c, n)| (*n, *c)).map_or([255; 3], |(c, _)| c);
    let mut tinta: Vec<bool> =
        sonda.pixels().map(|p| p.0.iter().zip(fundo).any(|(c, f)| c.abs_diff(f) > 24)).collect();
    let mut vistas = 0;
    let caixas: Vec<[usize; 4]> = letras
        .iter()
        .map(|t| {
            let f = 1.6;
            let px = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
            [
                px((t.area.x0 * ppp - f).floor(), l),
                px((t.area.y0 * ppp - f).floor(), a),
                px((t.area.x1 * ppp + f).ceil(), l),
                px((t.area.y1 * ppp + f).ceil(), a),
            ]
        })
        .collect();
    for [x0, y0, x1, y1] in &caixas {
        vistas += usize::from((*y0..*y1).any(|y| tinta[y * l + x0..y * l + (*x1).max(*x0)].contains(&true)));
    }
    for (t, [x0, y0, x1, y1]) in letras.iter().zip(&caixas) {
        if !t.girada {
            for y in *y0..*y1 {
                tinta[y * l + x0..y * l + (*x1).max(*x0)].fill(false);
            }
        }
    }
    let (cl, ca) = (l.div_ceil(C), a.div_ceil(C));
    let mut grade = vec![0u32; cl * ca];
    for (i, _) in tinta.iter().enumerate().filter(|(_, t)| **t) {
        grade[(i / l) / C * cl + (i % l) / C] += 1;
    }
    let mut visto = vec![false; cl * ca];
    let mut saida = Vec::new();
    for ini in 0..cl * ca {
        if grade[ini] == 0 || visto[ini] {
            continue;
        }
        visto[ini] = true;
        let mut fila = vec![ini];
        let mut k = 0;
        while k < fila.len() {
            let (x, y) = (fila[k] % cl, fila[k] / cl);
            k += 1;
            for ny in y.saturating_sub(1)..(y + 2).min(ca) {
                for nx in x.saturating_sub(1)..(x + 2).min(cl) {
                    let n = ny * cl + nx;
                    if grade[n] > 0 && !visto[n] {
                        visto[n] = true;
                        fila.push(n);
                    }
                }
            }
        }
        let (mut x0, mut y0, mut x1, mut y1, mut pontos) = (l, a, 0, 0, 0usize);
        let mut cores: HashMap<[u8; 3], usize> = HashMap::new();
        for &c in &fila {
            let (cx, cy) = (c % cl * C, c / cl * C);
            for y in cy..(cy + C).min(a) {
                for x in cx..(cx + C).min(l) {
                    if tinta[y * l + x] {
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                        pontos += 1;
                        *cores.entry(sonda.get_pixel(x as u32, y as u32).0.map(|v| v / 20)).or_default() += 1;
                    }
                }
            }
        }
        // Restos do contorno suavizado das letras.
        if pontos < 5 {
            continue;
        }
        let maior = cores.values().max().copied().unwrap_or(0);
        // Só há tinta no traço em pé e nos que saem das pontas dele?
        let e = (ppp * 3.0).ceil() as usize;
        let canto = [Lado::Esquerda, Lado::Direita].into_iter().find(|lado| {
            let no_traco = |x: usize| if *lado == Lado::Esquerda { x < x0 + e } else { x + e >= x1 };
            let na_ponta = |y: usize| y < y0 + e || y + e >= y1;
            let mut alturas = vec![false; y1 - y0];
            y1 - y0 > e * 8
                && fila.iter().all(|&c| {
                    let (cx, cy) = (c % cl * C, c / cl * C);
                    (cy..(cy + C).min(a)).all(|y| {
                        (cx..(cx + C).min(l)).filter(|x| tinta[y * l + x]).all(|x| {
                            alturas[y - y0] |= no_traco(x);
                            no_traco(x) || na_ponta(y)
                        })
                    })
                })
                && alturas.iter().filter(|v| **v).count() * 10 >= alturas.len() * 9
        });
        saida.push(Mancha {
            area: Area { x0: x0 as f32 / ppp, y0: y0 as f32 / ppp, x1: x1 as f32 / ppp, y1: y1 as f32 / ppp },
            lisa: maior * 10 >= pontos * 8,
            fina: pontos * 12 < (x1 - x0) * (y1 - y0),
            bordas: [x0 <= 2, y0 <= 2, x1 + 2 >= l, y1 + 2 >= a].iter().filter(|b| **b).count(),
            canto,
        });
    }
    (saida, if letras.is_empty() { 1.0 } else { vistas as f32 / letras.len() as f32 }, fundo)
}

pub fn texto_de(letras: &[Letra], quais: &[usize]) -> String {
    let mut s = String::new();
    for &i in quais {
        if letras[i].espaco && !s.is_empty() {
            s.push(' ');
        }
        s.push(letras[i].c);
    }
    s
}

/// Os trechos formam frases em linhas inteiras, e não células ou rótulos?
fn em_frases(t: &[&Trecho]) -> bool {
    let total: usize = t.iter().map(|x| x.letras.len()).sum();
    if total < 60 {
        return false;
    }
    let mut linhas: Vec<(f32, usize, Area)> = Vec::new();
    let mut ordem: Vec<&&Trecho> = t.iter().collect();
    ordem.sort_by(|a, b| a.area.x0.total_cmp(&b.area.x0));
    for x in ordem {
        match linhas.iter_mut().find(|l| (l.0 - x.base).abs() < x.tam * 0.4) {
            Some(l) => (l.1, l.2) = (l.1 + 1, l.2.unir(x.area)),
            // Um começo muito curto é número de lista, não célula.
            None => linhas.push((x.base, usize::from(x.letras.len() > 3), x.area)),
        }
    }
    let tudo = t.iter().map(|x| x.area).reduce(Area::unir).expect("não vazio");
    let simples = linhas.iter().filter(|l| l.1 <= 1).count();
    let largura = mediana(linhas.iter().map(|l| l.2.largura()).collect());
    simples * 10 >= linhas.len() * 7 && largura > tudo.largura() * 0.5 && total >= linhas.len() * 14
}

fn area_do(i: &Item, t: &[Trecho]) -> Area {
    match i {
        Item::Trecho(k) => t[*k].area,
        Item::Figura(a, _) | Item::Quadro(a, _) | Item::Resposta(a) => *a,
    }
}

/// Uma sequência de leitura e os quadros que ficam ao lado dela.
struct Fluxo {
    itens: Vec<Item>,
    lados: Vec<(f32, Vec<Item>)>,
}

/// Coluna vazia que separa os itens em esquerda e direita, lado a lado.
fn calha(itens: &[Item], t: &[Trecho]) -> Option<f32> {
    let mut faixas: Vec<Area> = itens.iter().map(|i| area_do(i, t)).collect();
    faixas.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut fim = faixas.first()?.x1;
    for f in &faixas[1..] {
        if f.x0 - fim >= 6.0 {
            let x = (f.x0 + fim) / 2.0;
            let lado = |esquerda: bool| {
                let v: Vec<Area> = faixas.iter().copied().filter(|a| (a.x1 < x) == esquerda).collect();
                // Um quadro ou uma foto valem por várias linhas.
                let peso = |i: &Item| match i {
                    Item::Quadro(..) => 2,
                    Item::Figura(a, _) if a.altura() > 30.0 => 2,
                    _ => 1,
                };
                let n: usize = itens.iter().filter(|i| (area_do(i, t).x1 < x) == esquerda).map(peso).sum();
                (n, v.into_iter().reduce(Area::unir).expect("há itens dos dois lados"))
            };
            let ((ne, e), (nd, d)) = (lado(true), lado(false));
            let juntos = e.y1.min(d.y1) - e.y0.max(d.y0);
            // Números e marcadores de lista não são uma coluna.
            let marcas = itens.iter().filter(|i| area_do(i, t).x1 < x).all(|i| match i {
                Item::Trecho(k) => t[*k].letras.len() <= 3,
                _ => area_do(i, t).largura() < 26.0,
            });
            // Linhas curtas na mesma altura das do outro lado são células.
            let do_lado = |esquerda: bool| -> Vec<&Trecho> {
                itens
                    .iter()
                    .filter_map(|i| if let Item::Trecho(k) = i { Some(&t[*k]) } else { None })
                    .filter(|t| (t.area.x1 < x) == esquerda)
                    .collect()
            };
            let (te, td) = (do_lado(true), do_lado(false));
            let celulas = |a: &[&Trecho], b: &[&Trecho]| {
                let pares = a.iter().filter(|p| b.iter().any(|q| (p.base - q.base).abs() < 1.0)).count();
                a.len() >= 2 && pares * 10 >= a.len() * 7 && mediana(a.iter().map(|p| p.letras.len() as f32).collect()) < 16.0
            };
            let tabela = celulas(&te, &td) || celulas(&td, &te);
            if ne.min(nd) >= 2 && juntos > 16.0 && !marcas && !tabela {
                return Some(x);
            }
        }
        fim = fim.max(f.x1);
    }
    None
}

/// Ordem de leitura: de cima para baixo, resolvendo colunas e quadros laterais.
fn ordenar(mut itens: Vec<Item>, t: &[Trecho], corpo: f32) -> Vec<Fluxo> {
    itens.sort_by(|a, b| area_do(a, t).y0.total_cmp(&area_do(b, t).y0));
    // Faixas horizontais separadas por espaço vazio.
    let mut faixas: Vec<Vec<Item>> = Vec::new();
    let mut fim = f32::MIN;
    for i in itens {
        let a = area_do(&i, t);
        if faixas.is_empty() || a.y0 >= fim {
            faixas.push(Vec::new());
        }
        fim = fim.max(a.y1);
        faixas.last_mut().expect("criada acima").push(i);
    }
    let mut saida = vec![Fluxo { itens: Vec::new(), lados: Vec::new() }];
    let mut s = 0;
    while s < faixas.len() {
        let corte = (s..faixas.len()).rev().find_map(|e| {
            let juntos: Vec<Item> = faixas[s..=e].concat();
            calha(&juntos, t).map(|x| (e, x, juntos))
        });
        let Some((e, x, juntos)) = corte else {
            saida.last_mut().expect("há um fluxo").itens.append(&mut faixas[s]);
            s += 1;
            continue;
        };
        s = e + 1;
        let (esq, dir): (Vec<Item>, Vec<Item>) = juntos.into_iter().partition(|i| area_do(i, t).x1 < x);
        let medir = |v: &[Item]| {
            let largura = v.iter().map(|i| area_do(i, t)).reduce(Area::unir).map_or(0.0, |a| a.largura());
            let corridas = v
                .iter()
                .filter_map(|i| if let Item::Trecho(k) = i { Some(&t[*k]) } else { None })
                .filter(|x| x.tam > corpo - 0.6)
                .map(|x| x.letras.len())
                .sum::<usize>();
            (largura, corridas)
        };
        let ((le, ce), (ld, cd)) = (medir(&esq), medir(&dir));
        let lateral = |l: f32, c: usize, ol: f32, oc: usize| l < ol * 0.6 && c * 4 < oc;
        let (principal, lado) = if lateral(le, ce, ld, cd) {
            (dir, esq)
        } else if lateral(ld, cd, le, ce) {
            (esq, dir)
        } else {
            // Duas colunas: lê uma inteira e depois a outra.
            for c in [esq, dir] {
                saida.extend(ordenar(c, t, corpo));
            }
            saida.push(Fluxo { itens: Vec::new(), lados: Vec::new() });
            continue;
        };
        let y = lado.iter().map(|i| area_do(i, t).y0).fold(f32::MAX, f32::min);
        let mut dentro = ordenar(principal, t, corpo);
        if dentro.len() == 1 {
            let f = dentro.pop().expect("um fluxo");
            let atual = saida.last_mut().expect("há um fluxo");
            atual.itens.extend(f.itens);
            atual.lados.extend(f.lados);
        } else {
            saida.extend(dentro);
        }
        saida.last_mut().expect("há um fluxo").lados.push((y, lado));
    }
    saida.retain(|f| !f.itens.is_empty() || !f.lados.is_empty());
    saida
}

struct Linha {
    letras: Vec<usize>,
    area: Area,
    base: f32,
    tam: f32,
    /// Pedaços separados por vãos largos, sem contar um marcador inicial.
    partes: usize,
    /// Começa com um marcador de lista desenhado.
    bala: bool,
}

fn marcador(texto: &str) -> bool {
    let t = texto.trim_start();
    // Símbolo desenhado no começo da linha.
    if t.starts_with(|c: char| c as u32 >= SIMBOLO) && t.chars().nth(1) == Some(' ') {
        return true;
    }
    if t.split_once(VAO).is_some_and(|(n, _)| n.len() <= 2 && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) {
        return true;
    }
    if t.starts_with(['•', '▪', '■', '●', '○', '◦', '→', '–', '—', '✓']) || t.starts_with("- ") {
        return true;
    }
    let Some(p) = t.split_whitespace().next() else { return false };
    let miolo = p.trim_end_matches([')', '.', 'º', 'ª', '-']).trim_start_matches('(');
    let fechado = p.len() > miolo.len() && !miolo.is_empty() && (!p.starts_with('(') || p.ends_with(')'));
    // "3.", "12)" e também "3.6.", mas não "2008." nem "1.000.".
    let numero = miolo.len() <= 8
        && miolo.split('.').all(|n| (1..=2).contains(&n.len()) && n.chars().all(|c| c.is_ascii_digit()));
    // "a. Firma", mas não "p. 63".
    let seguinte = t.split_whitespace().nth(1).and_then(|w| w.chars().next());
    let ponto = p.ends_with('.') && seguinte.is_some_and(char::is_alphabetic);
    let letra = (p.ends_with(')') || ponto) && miolo.len() == 1 && miolo.chars().all(|c| c.is_ascii_lowercase());
    let romano = p.ends_with(')') && miolo.len() <= 4 && miolo.to_lowercase().chars().all(|c| "ivx".contains(c));
    fechado && (numero || letra || romano)
}

struct Montador<'a> {
    letras: &'a [Letra],
    trechos: Vec<Trecho>,
    ctx: &'a Contexto<'a>,
}

impl Montador<'_> {
    fn linhas(&self, quais: &[usize]) -> Vec<Linha> {
        let mut ordem: Vec<&Trecho> = quais.iter().map(|&k| &self.trechos[k]).collect();
        // Os trechos maiores definem as linhas; índices soltos entram neles.
        ordem.sort_by(|a, b| b.tam.total_cmp(&a.tam).then(b.letras.len().cmp(&a.letras.len())));
        let mut grupos: Vec<Vec<&Trecho>> = Vec::new();
        for t in ordem {
            let cabe = |g: &Vec<&Trecho>| {
                let m = g[0];
                let folga = if t.tam < m.tam * 0.8 { 0.55 } else { 0.25 };
                (m.base - t.base).abs() < m.tam * folga
            };
            match grupos.iter_mut().find(|g| cabe(g)) {
                Some(g) => g.push(t),
                None => grupos.push(vec![t]),
            }
        }
        let mut saida: Vec<Linha> = grupos
            .into_iter()
            .map(|mut g| {
                let (base, tam) = (g[0].base, g[0].tam);
                g.sort_by(|a, b| a.area.x0.total_cmp(&b.area.x0));
                let area = g.iter().map(|t| t.area).reduce(Area::unir).expect("grupo com trechos");
                let bala = g[0].bala;
                let mut partes = 1;
                for (k, p) in g.windows(2).enumerate() {
                    if p[1].area.x0 - p[0].area.x1 > tam * 1.2 && !(k == 0 && p[0].letras.len() <= 3) {
                        partes += 1;
                    }
                }
                // Linha justificada com espaços muito largos não é tabela.
                let vaos: Vec<f32> = g.windows(2).map(|p| p[1].area.x0 - p[0].area.x1).collect();
                let (menor, maior) = vaos.iter().fold((f32::MAX, 0.0_f32), |(a, b), v| (a.min(*v), b.max(*v)));
                let palavras = g.iter().flat_map(|t| &t.letras).filter(|&&i| self.letras[i].c.is_alphabetic()).count();
                let total: usize = g.iter().map(|t| t.letras.len()).sum();
                if vaos.len() >= 3 && maior < tam * 3.0 && maior < menor * 1.6 && palavras * 10 >= total * 8 {
                    partes = 1;
                }
                // Índices ("Q" com "x" embaixo) podem vir gravados à parte e
                // cair no meio de outro trecho.
                let mut letras: Vec<usize> = Vec::new();
                for t in &g {
                    let x = t.area.x0 - 0.3;
                    let fim = letras.iter().rposition(|&i| self.letras[i].area.x0 < x).map_or(0, |k| k + 1);
                    letras.splice(fim..fim, t.letras.iter().copied());
                }
                Linha { letras, area, base, tam, partes, bala }
            })
            .collect();
        saida.sort_by(|a, b| a.base.total_cmp(&b.base));
        saida
    }

    /// Letras da linha com estilo e com os espaços certos.
    fn compor(&self, l: &Linha) -> Vec<(char, u8)> {
        let vaos: Vec<f32> = l
            .letras
            .windows(2)
            .filter(|p| self.letras[p[1]].espaco)
            .map(|p| self.letras[p[1]].area.x0 - self.letras[p[0]].area.x1)
            .collect();
        let comum = if vaos.len() >= 3 { mediana(vaos) } else { l.tam * 0.35 };
        let mut saida: Vec<(char, u8)> = if l.bala { vec![('•', 0), (' ', 0)] } else { Vec::new() };
        for (k, &i) in l.letras.iter().enumerate() {
            let c = &self.letras[i];
            let mut estilo = u8::from(c.negrito) * NEGRITO + u8::from(c.italico) * ITALICO;
            if c.tam < l.tam * 0.85 && c.c != '•' {
                let desvio = c.base - l.base;
                if desvio > l.tam * 0.06 {
                    estilo |= ABAIXO;
                } else if desvio < -l.tam * 0.12 {
                    estilo |= ACIMA;
                }
            }
            if k > 0 {
                let a = &self.letras[l.letras[k - 1]];
                let vao = c.area.x0 - a.area.x1;
                // "Gráfi co": espaço gravado que quase não existe na página. É
                // comum depois das ligaduras fi e fl e em textos com hífens
                // apagados à mão ("res pec ti va").
                let no_meio = a.c.is_alphabetic() && c.c.is_lowercase();
                let ligadura = matches!(a.c, 'ﬁ' | 'ﬂ' | 'ﬀ' | 'ﬃ' | 'ﬄ')
                    || (matches!(a.c, 'i' | 'l') && k > 1 && self.letras[l.letras[k - 2]].c == 'f');
                let hifen_final = c.c == '-' && k + 1 == l.letras.len() && a.c.is_alphabetic();
                let estreito = if ligadura { vao < l.tam * 0.6 } else { vao < (l.tam * 0.24).min(comum * 0.65) };
                let certeza = estreito && ligadura && vao < l.tam * 0.23;
                let faltou = vao > l.tam * if a.c.is_alphabetic() && c.c.is_alphabetic() { 0.32 } else { 0.6 };
                let antes = saida.last().map_or(0, |s| s.1) & estilo & (NEGRITO | ITALICO);
                // Algarismos gigantes de abertura de capítulo ("1 8").
                let maior = a.tam.max(c.tam);
                let algarismos = a.c.is_ascii_digit() && c.c.is_ascii_digit() && a.tam.min(c.tam) > self.ctx.corpo * 2.0;
                if vao > maior * 1.2 && vao > comum * 2.0 {
                    saida.push((VAO, 0));
                } else if algarismos && vao < maior * 0.4 {
                    // Sem espaço.
                } else if c.espaco && !(no_meio && certeza) && !(hifen_final && vao < l.tam * 0.4) {
                    saida.push((if no_meio && estreito { TALVEZ } else { ' ' }, antes));
                } else if !c.espaco && faltou && estilo & (ABAIXO | ACIMA) == 0 {
                    saida.push((' ', antes));
                }
            }
            if c.desenho && let Some(n) = self.ctx.simbolos.get(&(c.fonte, c.c)) {
                saida.push((char::from_u32(SIMBOLO + *n as u32).expect("faixa válida"), estilo));
                continue;
            }
            let expandida = match c.c {
                'ﬁ' => "fi",
                'ﬂ' => "fl",
                'ﬀ' => "ff",
                'ﬃ' => "ffi",
                'ﬄ' => "ffl",
                _ => {
                    saida.push((c.c, estilo));
                    continue;
                }
            };
            saida.extend(expandida.chars().map(|x| (x, estilo)));
        }
        saida
    }

    fn forte(&self, l: &Linha) -> bool {
        let n = l.letras.iter().filter(|&&i| self.letras[i].negrito).count();
        n * 10 >= l.letras.len() * 9
    }

    /// Junta linhas em parágrafos.
    fn paragrafos(&self, linhas: &[Linha]) -> Vec<(f32, f32, Paragrafo)> {
        let parecida = |a: &Linha, b: &Linha| (a.tam - b.tam).abs() < 0.6;
        let direita = |l: &Linha| {
            linhas
                .iter()
                .filter(|o| parecida(o, l) && (o.area.x0 - l.area.x0).abs() < 45.0)
                .map(|o| o.area.x1)
                .fold(l.area.x1, f32::max)
        };
        let passo = |l: &Linha| {
            let mut v: Vec<f32> = linhas
                .windows(2)
                .filter(|p| parecida(&p[0], l) && parecida(&p[1], l))
                .map(|p| p[1].base - p[0].base)
                .collect();
            // Em listas de itens curtos, metade dos vãos já separa itens.
            v.sort_by(f32::total_cmp);
            v.get(v.len() / 5).map_or(l.tam * 1.5, |p| p.clamp(l.tam, l.tam * 2.1))
        };
        // Texto alinhado só à direita: quem varia é o começo da linha.
        let margem = |l: &Linha| {
            let grupo: Vec<&Linha> = linhas.iter().filter(|o| parecida(o, l)).collect();
            let esquerda = grupo.iter().map(|o| o.area.x0).fold(f32::MAX, f32::min);
            let juntas = grupo.iter().filter(|o| (o.area.x1 - l.area.x1).abs() < 1.5).count();
            // Num texto comum, a maioria das linhas começa no mesmo lugar.
            let iguais = |o: &&Linha| grupo.iter().filter(|u| (u.area.x0 - o.area.x0).abs() < 1.0).count();
            let maior = grupo.iter().map(iguais).max().unwrap_or(0);
            (grupo.len() >= 4 && juntas * 10 >= grupo.len() * 9 && maior * 10 <= grupo.len() * 4).then_some(esquerda)
        };
        let mut saida: Vec<(f32, f32, Paragrafo)> = Vec::new();
        let mut contadas = 0;
        for (k, l) in linhas.iter().enumerate() {
            let composta = self.compor(l);
            let texto: String = composta.iter().map(|c| c.0).collect();
            let (forte, mut item, legenda) = (self.forte(l), marcador(&texto), eh_legenda(&texto));
            let titulo = l.tam > self.ctx.corpo * 1.15;
            let nova = k == 0 || {
                let travessao = texto.starts_with(['–', '—']);
                let a = &linhas[k - 1];
                let ultimo = &saida.last().expect("k > 0").2;
                let hifen = ultimo.texto.last().is_some_and(|c| c.0 == '-') && texto.starts_with(char::is_lowercase);
                let palavra = l.letras.iter().skip(1).position(|&i| self.letras[i].espaco).unwrap_or(l.letras.len() - 1);
                let palavra = self.letras[l.letras[palavra]].area.x1 - l.area.x0;
                let margem = margem(l);
                let sobra = margem.map_or_else(|| direita(a) - a.area.x1, |x| a.area.x0 - x);
                let caberia = palavra + l.tam * 0.8 < sobra;
                let centrada = margem.is_some() || (a.area.x0 + a.area.x1 - l.area.x0 - l.area.x1).abs() < 5.0;
                let avanca = l.area.x0 > a.area.x0 + l.tam * 0.8 && !(ultimo.item && contadas == 1) && !centrada;
                let recua = l.area.x0 < a.area.x0 - l.tam * 0.8 && contadas >= 2 && !centrada;
                // Frase que segue em minúscula é a mesma frase, mesmo que a
                // linha anterior tenha sido cortada à mão antes do fim.
                let fim = ultimo.texto.last().map_or('.', |c| c.0);
                let meio = !".:;!?”\"".contains(fim);
                item &= !(travessao && meio);
                let continua = meio && (travessao || texto.starts_with(char::is_lowercase));
                let longe = l.base - a.base > passo(l) * 1.3;
                !parecida(a, l)
                    || longe
                    || (!hifen && (!continua || item) && (forte != self.forte(a) || item || legenda || if titulo { false } else { caberia || avanca || recua }))
            };
            if nova {
                contadas = 0;
                saida.push((
                    l.area.y0,
                    l.area.y1,
                    Paragrafo {
                        tam: l.tam,
                        forte,
                        item,
                        legenda,
                        ..Default::default()
                    },
                ));
            }
            contadas += 1;
            let (_, y1, p) = saida.last_mut().expect("criado acima");
            *y1 = l.area.y1;
            p.forte &= forte;
            // A última linha de um texto centralizado é mais curta dos dois lados.
            let curta = !nova && {
                let a = &linhas[k - 1];
                let desvio = a.area.x0 + a.area.x1 - l.area.x0 - l.area.x1;
                l.area.x0 > a.area.x0 + l.tam && l.area.x1 < a.area.x1 - l.tam && desvio.abs() < 5.0
            };
            p.cheio = l.area.x1 > direita(l) - l.tam * 1.5 && !curta;
            juntar(&mut p.texto, composta);
        }
        saida
    }

    fn blocos(&self, itens: Vec<Item>) -> Vec<Bloco> {
        let mut saida = Vec::new();
        for f in ordenar(itens, &self.trechos, self.ctx.corpo) {
            let quais: Vec<usize> =
                f.itens.iter().filter_map(|i| if let Item::Trecho(k) = i { Some(*k) } else { None }).collect();
            let mut prontos: Vec<(f32, f32, Bloco)> = Vec::new();
            let mut linhas = self.linhas(&quais);
            // Tabela sem fios: várias linhas seguidas com pedaços separados.
            let mut k = 0;
            while k < linhas.len() {
                let fim = (k..linhas.len()).find(|&j| linhas[j].partes < 2).unwrap_or(linhas.len());
                if fim - k >= 3 {
                    let area = linhas.drain(k..fim).map(|l| l.area).reduce(Area::unir).expect("3 ou mais");
                    prontos.push((area.y0, area.y1, Bloco::Figura(area, Especie::Figura)));
                } else {
                    k = fim + 1;
                }
            }
            // Uma figura entre duas linhas separa os parágrafos.
            let mut marcos: Vec<f32> = prontos.iter().map(|p| p.0).collect();
            for i in f.itens {
                let a = area_do(&i, &self.trechos);
                let b = match i {
                    Item::Trecho(_) => continue,
                    Item::Figura(a, e) => Bloco::Figura(a, e),
                    Item::Quadro(_, dentro) => Bloco::Quadro(self.blocos(dentro)),
                    Item::Resposta(_) => Bloco::Resposta,
                };
                marcos.push(a.y0);
                prontos.push((a.y0, a.y1, b));
            }
            marcos.sort_by(f32::total_cmp);
            let mut resto = &linhas[..];
            for m in marcos.into_iter().chain([f32::MAX]) {
                let n = resto.partition_point(|l| l.base <= m + l.tam * 0.5);
                let (antes, depois) = resto.split_at(n);
                prontos.extend(self.paragrafos(antes).into_iter().map(|(a, b, p)| (a, b, Bloco::Texto(p))));
                resto = depois;
            }
            prontos.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (y, lado) in f.lados {
                // Depois do parágrafo ao lado do qual o quadro começa.
                let onde = prontos.iter().position(|p| p.1 > y).map_or(prontos.len(), |k| k + 1);
                let pronto = !matches!(lado[..], [Item::Trecho(_)]) && lado.len() == 1;
                let blocos = self.blocos(lado);
                let blocos = if pronto { blocos } else { vec![Bloco::Quadro(blocos)] };
                prontos.splice(onde..onde, blocos.into_iter().map(|b| (y, y, b)));
            }
            saida.extend(prontos.into_iter().map(|p| p.2));
        }
        saida
    }
}

/// Emenda uma linha no parágrafo, cuidando do hífen e do espaço.
pub fn juntar(texto: &mut Vec<(char, u8)>, linha: Vec<(char, u8)>) {
    let minuscula = linha.first().is_some_and(|c| c.0.is_lowercase());
    match texto.last().copied() {
        None => {}
        Some(('-', e)) if texto.len() > 1 && texto[texto.len() - 2].0.is_alphabetic() => {
            if minuscula {
                *texto.last_mut().expect("tem o hífen") = (HIFEN, e);
            }
        }
        Some((_, e)) => texto.push((' ', e & linha.first().map_or(0, |c| c.1) & (NEGRITO | ITALICO))),
    }
    texto.extend(linha);
}

/// Letras do bloco, para conferência.
fn contar(blocos: &[Bloco], conta: &mut HashMap<char, i64>, sinal: i64) {
    for b in blocos {
        match b {
            Bloco::Texto(p) => {
                for (c, _) in p.texto.iter().filter(|c| !matches!(c.0, ' ' | '-' | HIFEN | TALVEZ | VAO)) {
                    *conta.entry(*c).or_default() += sinal;
                }
            }
            Bloco::Quadro(d) => contar(d, conta, sinal),
            _ => {}
        }
    }
}

pub fn figuras(blocos: &[Bloco]) -> Vec<Area> {
    blocos
        .iter()
        .flat_map(|b| match b {
            Bloco::Figura(a, _) => vec![*a],
            Bloco::Quadro(d) => figuras(d),
            _ => Vec::new(),
        })
        .collect()
}

pub struct Entendida {
    pub blocos: Vec<Bloco>,
    /// Desenhos de fundo deixados de fora.
    pub enfeites: Vec<Area>,
    /// Largura da coluna de texto, em pontos; zero se não houver.
    pub coluna: f32,
    /// Letras que saíram como texto; não devem aparecer também nas imagens.
    pub como_texto: Vec<usize>,
    /// Cor de fundo da página.
    pub fundo: [u8; 3],
    /// Uma linha de um parágrafo ficou dentro de uma imagem.
    pub engolida: bool,
}

/// `Err` traz o motivo para a página sair inteira como imagem.
pub fn entender(sonda: &RgbImage, ppp: f32, letras: &[Letra], ctx: &Contexto) -> Result<Entendida, String> {
    let (largura, altura) = (sonda.width() as f32 / ppp, sonda.height() as f32 / ppp);
    let (manchas, vistas, fundo) = manchas(sonda, ppp, letras);
    if letras.is_empty() {
        return if manchas.is_empty() { Ok(Entendida { blocos: Vec::new(), enfeites: Vec::new(), coluna: 0.0, como_texto: Vec::new(), fundo, engolida: false }) } else { Err("sem texto gravado".into()) };
    }
    if manchas.is_empty() && vistas < 0.1 {
        // Página em branco com texto invisível.
        return Ok(Entendida { blocos: Vec::new(), enfeites: Vec::new(), coluna: 0.0, como_texto: Vec::new(), fundo, engolida: false });
    }
    if vistas < 0.9 {
        return Err("texto gravado diferente do exibido".into());
    }
    if letras.iter().filter(|l| l.desenho).count() * 5 > letras.len() {
        return Err("letras não identificadas no PDF".into());
    }
    let mut trechos = trechos(letras, ctx.fora);
    marcar_corridos(&mut trechos, largura, ctx.corpo);
    if letras.len() > 80 && trechos.len() * 2 > letras.len() {
        return Err("letras espalhadas".into());
    }

    let so_traco = |t: &Trecho| t.letras.iter().all(|&i| letras[i].c == '_');
    let mut fios: Vec<Area> = trechos.iter().filter(|t| so_traco(t)).map(|t| t.area).collect();
    let mut quadros: Vec<Area> = Vec::new();
    let mut figuras: Vec<(Area, Especie)> = Vec::new();
    let mut enfeites = Vec::new();
    // Fundos coloridos encostados são células de uma tabela só, mesmo que cada
    // coluna, sozinha, pareça um parágrafo.
    let mut manchas = manchas;
    let cheia = |m: &Mancha| m.bordas < 2 && !m.fina && m.area.altura() > 6.0 && m.area.largura() > 12.0;
    let mut tabelas: Vec<Area> = Vec::new();
    'juntar: loop {
        for i in 0..manchas.len() {
            for j in i + 1..manchas.len() {
                let (a, b) = (&manchas[i], &manchas[j]);
                if cheia(a) && cheia(b) && a.area.crescer(4.0, 4.0).toca(&b.area) {
                    let lado = a.area.y1.min(b.area.y1) - a.area.y0.max(b.area.y0) > 6.0;
                    let com_texto = |x: Area| trechos.iter().any(|t| x.contem(&t.area));
                    if lado && com_texto(a.area) && com_texto(b.area) {
                        tabelas.push(a.area.unir(b.area));
                    }
                    let junta = Mancha { area: a.area.unir(b.area), lisa: a.lisa && b.lisa, fina: false, bordas: 0, canto: None };
                    manchas[i] = junta;
                    manchas.remove(j);
                    continue 'juntar;
                }
            }
        }
        break;
    }
    // Marcadores de lista desenhados como bolinhas, comuns em PDFs do Word e do
    // navegador. São bem menores que a letra; os quadradinhos das legendas de
    // cores, não.
    manchas.retain(|m| {
        let a = m.area;
        let (l, h) = (a.largura(), a.altura());
        let redonda = l > 1.0 && h > 1.0 && l < h * 1.7 && h < l * 1.7;
        let meio = (a.y0 + a.y1) / 2.0;
        let na_linha = |t: &Trecho| meio > t.base - t.tam * 0.75 && meio < t.base + t.tam * 0.1;
        let dono = trechos.iter().position(|t| {
            let vao = t.area.x0 - a.x1;
            l.max(h) < t.tam * 0.5 && na_linha(t) && vao > t.tam * 0.15 && vao < t.tam * 2.6 && !so_traco(t)
        });
        let Some(k) = dono.filter(|_| redonda) else { return true };
        let no_meio = trechos.iter().any(|u| na_linha(u) && u.area.x0 < a.x0 && a.x0 - u.area.x1 < 40.0);
        if no_meio || trechos[k].bala {
            return true;
        }
        trechos[k].bala = true;
        enfeites.push(a);
        false
    });
    let tamanho = |a: &Area| a.largura() * a.altura();
    let vertical = |a: &Area| letras.iter().zip(ctx.fora).any(|(l, fora)| l.girada && !fora && a.contem(&l.area));
    // Moldura aberta: o traço corre ao lado de um texto. Os eixos de um gráfico
    // têm a mesma forma, mas o que está ao lado deles é desenho e rótulo.
    let moldura = |m: &Mancha| {
        let Some(lado) = m.canto else { return false };
        let a = m.area;
        let vizinho = |t: &&Trecho| {
            let vao = if lado == Lado::Esquerda { t.area.x0 - a.x0 } else { a.x1 - t.area.x1 };
            t.base > a.y0 && t.base < a.y1 + 2.0 && vao > 0.0 && vao < 30.0
        };
        let texto: Vec<&Trecho> = trechos.iter().filter(vizinho).collect();
        let Some(area) = texto.iter().map(|t| t.area).reduce(Area::unir) else { return false };
        let desenho = manchas.iter().any(|o| {
            !std::ptr::eq(o, m) && !o.fina && o.area.largura().max(o.area.altura()) > 26.0 && area.toca(&o.area)
                || !std::ptr::eq(o, m) && o.fina && o.canto.is_none() && area.toca(&o.area)
        });
        !desenho && texto.iter().filter(|t| t.corrido).count() >= 2 && area.altura() > a.altura() * 0.5 && em_frases(&texto)
    };
    // Caixas ligadas por traços, com o texto centralizado e a legenda embaixo:
    // é um esquema, mesmo que as frases dele sejam longas.
    let esquema = |a: &Area, dentro: &[&Trecho]| {
        let com_legenda = trechos.iter().any(|t| {
            let texto = texto_de(letras, &t.letras).to_lowercase();
            let embaixo = t.area.y0 > a.y1 - 2.0 && t.area.y0 < a.y1 + 25.0 && t.area.x0 < a.x1 && t.area.x1 > a.x0;
            embaixo && eh_legenda(&texto) && !texto.starts_with("tabela") && !texto.starts_with("quadro")
        });
        let meio = (a.x0 + a.x1) / 2.0;
        let no_meio = |t: &&&Trecho| ((t.area.x0 + t.area.x1) / 2.0 - meio).abs() < 3.0 && t.area.largura() < a.largura() * 0.9;
        com_legenda && dentro.iter().filter(no_meio).count() * 10 >= dentro.len() * 8
    };
    for m in &manchas {
        let a = m.area;
        let dentro: Vec<&Trecho> = trechos.iter().filter(|t| a.contem(&t.area)).collect();
        // Uma tabela dentro de um quadro não muda o que o quadro é.
        let soltos: Vec<&Trecho> = dentro
            .iter()
            .copied()
            .filter(|t| {
                !manchas.iter().any(|o| {
                    cheia(o) && tamanho(&o.area) < tamanho(&a) * 0.7 && a.contem(&o.area) && o.area.contem(&t.area)
                })
            })
            .collect();
        let tabela = tabelas.iter().any(|t| a.contem(t));
        if m.bordas >= 2 && m.lisa && !vertical(&a) {
            enfeites.push(a);
        } else if a.largura() > largura * 0.85 && a.altura() > altura * 0.8 && !m.lisa && !m.fina {
            return Err("página escaneada".into());
        } else if (a.altura() <= 3.0 && a.largura() >= 6.0) || (a.largura() <= 5.0 && a.altura() >= 20.0) {
            fios.push(a);
        } else if a.largura() < 30.0
            && a.altura() > a.largura() * 6.0
            && dentro.iter().map(|t| t.letras.len()).sum::<usize>() <= 2
            && !vertical(&a)
        {
            // Lateral da moldura de um quadro, às vezes com um ícone.
            enfeites.push(a);
        } else if !tabela && (m.lisa || m.fina) && em_frases(&soltos) && !esquema(&a, &soltos) {
            // Uma linha do texto principal pode encostar no topo do quadro.
            let mut a = a;
            let comum = mediana(soltos.iter().map(|t| t.tam).collect());
            let topo = soltos.iter().min_by(|a, b| a.base.total_cmp(&b.base)).expect("tem frases");
            let minuscula = letras[topo.letras[0]].c.is_lowercase();
            if minuscula && (topo.tam - comum).abs() > 0.25 && (topo.tam - ctx.corpo).abs() < 0.2 {
                a.y0 = topo.area.y1 + 0.5;
            }
            quadros.push(a);
        } else if a.largura().max(a.altura()) < 26.0
            && dentro.len() == 1
            && dentro[0].letras.iter().all(|&i| letras[i].c.is_ascii_alphanumeric())
        {
            // Quadradinho atrás de um número de lista.
            enfeites.push(a);
        } else if a.largura() < 1.6 && a.altura() < 1.6 {
            continue;
        } else if moldura(m) {
            enfeites.push(a);
        } else {
            figuras.push((a, Especie::Figura));
        }
    }

    // Frações: um fio curto com letras em cima e uma linha só dele embaixo.
    let mut usados = vec![false; fios.len()];
    for (k, f) in fios.iter().enumerate() {
        if f.largura() > largura * 0.5 || f.altura() > f.largura() {
            continue;
        }
        let acima = Area { x0: f.x0, y0: f.y0 - 14.0, x1: f.x1, y1: f.y0 + 1.0 };
        let abaixo = Area { x0: f.x0 - 8.0, y0: f.y1 - 1.0, x1: f.x1 + 8.0, y1: f.y1 + 16.0 };
        let em_cima = trechos
            .iter()
            .filter(|t| !so_traco(t) && t.area.y1 <= f.y0 + 4.0)
            .find(|t| t.letras.iter().any(|&i| acima.contem(&letras[i].area)));
        let embaixo = trechos.iter().find(|t| {
            !so_traco(t) && !t.corrido && t.base > f.y1 && abaixo.contem(&t.area)
                && t.area.x0 > abaixo.x0 && t.area.x1 < abaixo.x1
        });
        if let (Some(c), Some(b)) = (em_cima, embaixo) {
            let mut a = f.unir(c.area).unir(b.area);
            // O resto da fórmula, na mesma altura.
            for t in trechos.iter().filter(|t| !t.corrido && t.tam < ctx.corpo * 1.3) {
                if t.area.y0 < a.y1 - 2.0 && t.area.y1 > a.y0 + 2.0 && a.crescer(60.0, 0.0).toca(&t.area) {
                    a = a.unir(t.area);
                }
            }
            figuras.push((a, Especie::Formula));
            usados[k] = true;
        }
    }
    // Tabela só com fios: linhas da mesma largura e, entre elas, células.
    let mut ordem: Vec<usize> = (0..fios.len()).filter(|&k| !usados[k] && fios[k].largura() > fios[k].altura()).collect();
    ordem.sort_by(|&a, &b| fios[a].y0.total_cmp(&fios[b].y0));
    let mut k = 0;
    while k < ordem.len() {
        let mut grupo = vec![ordem[k]];
        for &o in &ordem[k + 1..] {
            let (a, b) = (fios[grupo[grupo.len() - 1]], fios[o]);
            if (a.x0 - b.x0).abs() < 6.0 && (a.x1 - b.x1).abs() < 6.0 {
                grupo.push(o);
            }
        }
        let area = grupo.iter().map(|&g| fios[g]).reduce(Area::unir).expect("tem um");
        let dentro: Vec<&Trecho> = trechos.iter().filter(|t| !so_traco(t) && area.contem(&t.area)).collect();
        if grupo.len() >= 3 && dentro.len() >= 4 && !em_frases(&dentro) && !dentro.iter().any(|t| t.corrido) {
            figuras.push((area, Especie::Figura));
            grupo.iter().for_each(|&g| usados[g] = true);
        }
        k += 1;
    }

    // Legenda de cores: quadradinhos com um nome à direita. Separados, os dois
    // perdem o sentido.
    let mut amostras: Vec<Area> = Vec::new();
    figuras.retain(|(a, e)| {
        if *e != Especie::Figura || a.largura().max(a.altura()) > 26.0 {
            return true;
        }
        let nome = trechos.iter().find(|t| {
            let ao_lado = t.area.x0 > a.x1 - 1.0 && t.area.x0 < a.x1 + 14.0;
            ao_lado && t.area.y0 < a.y1 && t.area.y1 > a.y0 && t.letras.len() <= 60 && !t.corrido
        });
        if let Some(t) = nome {
            amostras.push(a.unir(t.area));
        }
        nome.is_none()
    });
    if amostras.len() >= 2 {
        let area = amostras.iter().copied().reduce(Area::unir).expect("duas ou mais");
        let atravessa = trechos.iter().any(|t| t.corrido && area.contem(&t.area));
        if atravessa {
            figuras.extend(amostras.iter().map(|a| (*a, Especie::Figura)));
        } else {
            figuras.push((area, Especie::Figura));
        }
    } else {
        figuras.extend(amostras.iter().map(|a| (*a, Especie::Figura)));
    }

    // Figuras vizinhas são uma só, e levam os rótulos colados nelas.
    let texto_do = |t: &Trecho| texto_de(letras, &t.letras);
    loop {
        let mut mudou = false;
        'pares: for i in 0..figuras.len() {
            for j in i + 1..figuras.len() {
                let (a, b) = (figuras[i], figuras[j]);
                let folga = if a.1 == Especie::Formula || b.1 == Especie::Formula { 2.0 } else { 9.0 };
                let mesmo_quadro = quadros.iter().all(|q| q.contem(&a.0) == q.contem(&b.0));
                // Uma peça pequena do mesmo gráfico pode estar mais longe, se
                // não houver nenhum texto entre as duas.
                let pequena = [a, b].iter().any(|f| f.0.largura().max(f.0.altura()) < 130.0 || amostras.iter().any(|x| f.0.cobre(x)));
                let tudo = a.0.unir(b.0);
                let livre = !trechos.iter().any(|t| tudo.toca(&t.area) && !a.0.contem(&t.area) && !b.0.contem(&t.area));
                let perto = pequena
                    && livre
                    && a.1 == Especie::Figura
                    && b.1 == Especie::Figura
                    && a.0.crescer(40.0, 40.0).toca(&b.0);
                if mesmo_quadro && (perto || a.0.crescer(folga, folga).toca(&b.0)) {
                    let especie = if a.1 == b.1 { a.1 } else { Especie::Figura };
                    figuras[i] = (a.0.unir(b.0), especie);
                    figuras.remove(j);
                    mudou = true;
                    break 'pares;
                }
            }
        }
        for f in &mut figuras {
            let grande = f.0.largura().max(f.0.altura()) > 60.0;
            for t in trechos.iter().filter(|t| !so_traco(t)) {
                let a = f.0.unir(t.area);
                if a == f.0 {
                    continue;
                }
                // Palavra de um parágrafo que passa ao lado da figura.
                let continuacao = trechos.iter().any(|u| {
                    let passo = (t.base - u.base).abs();
                    let mesma_linha = passo < 1.0 && (t.area.x0 - u.area.x1).max(u.area.x0 - t.area.x1) < t.tam * 4.0;
                    let vizinha = passo > 1.0 && passo < t.tam * 2.2 && u.area.x0 < t.area.x1 && t.area.x0 < u.area.x1;
                    (mesma_linha || vizinha)
                        && (t.tam - u.tam).abs() < 0.3
                        && (u.corrido || u.letras.len() >= 30)
                        && !f.0.contem(&u.area)
                });
                let rotulo = grande
                    && !continuacao
                    && f.1 == Especie::Figura
                    && !t.corrido
                    && t.letras.len() <= if t.tam > ctx.corpo - 0.3 { 12 } else { 40 }
                    && t.tam < ctx.corpo * 1.15
                    && f.0.crescer(11.0, if t.letras.len() <= 12 && t.tam < ctx.corpo - 0.3 { 15.0 } else { 9.0 }).toca(&t.area)
                    && !eh_legenda(&texto_do(t))
                    && !marcador(&texto_do(t));
                let engole = trechos.iter().any(|o| o.corrido && a.contem(&o.area) && !f.0.contem(&o.area));
                if (f.0.contem(&t.area) || rotulo) && !engole {
                    f.0 = a;
                    mudou = true;
                }
            }
            for (k, fio) in fios.iter().enumerate() {
                if !usados[k] && f.0.crescer(4.0, 4.0).toca(fio) && fio.largura() < f.0.largura() * 1.3 {
                    f.0 = f.0.unir(*fio);
                    usados[k] = true;
                    mudou = true;
                }
            }
        }
        if !mudou {
            break;
        }
    }

    // Um rótulo solto entre o diagrama e a legenda dele é do diagrama.
    for k in 0..figuras.len() {
        let (f, especie) = figuras[k];
        if especie != Especie::Figura || f.largura().max(f.altura()) < 60.0 {
            continue;
        }
        let embaixo = |t: &Trecho| t.area.y0 > f.y1 - 2.0 && t.area.x0 < f.x1 && t.area.x1 > f.x0;
        let legenda = trechos.iter().filter(|t| embaixo(t) && t.area.y0 - f.y1 < 60.0).find(|t| {
            let texto = texto_do(t).to_lowercase();
            eh_legenda(&texto) && !texto.starts_with("tabela") && !texto.starts_with("quadro")
        });
        let Some(legenda) = legenda else { continue };
        let entre: Vec<&Trecho> = trechos.iter().filter(|t| embaixo(t) && t.area.y1 <= legenda.area.y0 + 1.0).collect();
        let rotulos = entre.iter().all(|t| {
            let texto = texto_do(t);
            !t.corrido && !t.bala && t.letras.len() <= 40 && !eh_legenda(&texto) && !marcador(&texto) && !texto.trim_end().ends_with(['.', ':'])
        });
        if entre.is_empty() || entre.len() > 4 || !rotulos {
            continue;
        }
        let junto = entre.iter().fold(f, |a, t| a.unir(t.area));
        let sobra = trechos.iter().any(|t| junto.toca(&t.area) && !f.contem(&t.area) && !entre.iter().any(|e| std::ptr::eq(*e, t)));
        let outra = figuras.iter().enumerate().any(|(j, o)| j != k && junto.toca(&o.0));
        if !sobra && !outra {
            figuras[k].0 = junto;
        }
    }

    // Linhas de resposta: fios largos em sequência, sem texto entre eles.
    let mut respostas: Vec<Area> = Vec::new();
    let mut livres: Vec<Area> =
        fios.iter().zip(&usados).filter(|(f, u)| !**u && f.largura() > largura * 0.3).map(|(f, _)| *f).collect();
    livres.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut conta = 0;
    for f in livres {
        let segue = respostas.last().is_some_and(|r: &Area| {
            let meio = Area { x0: f.x0, y0: r.y1, x1: f.x1, y1: f.y0 };
            f.y0 - r.y1 < 34.0 && !trechos.iter().any(|t| !so_traco(t) && meio.contem(&t.area))
        });
        if segue {
            let r = respostas.last_mut().expect("testado acima");
            *r = r.unir(f);
            conta += 1;
        } else {
            if conta == 1 {
                respostas.pop();
            }
            respostas.push(f);
            conta = 1;
        }
    }
    if conta == 1 {
        respostas.pop();
    }

    let mut itens: Vec<Item> = Vec::new();
    let mut esperado: HashMap<char, i64> = HashMap::new();
    let mut nas_figuras = vec![false; trechos.len()];
    for (k, t) in trechos.iter().enumerate() {
        // Pela metade não vale: o resto ficaria cortado na borda da imagem.
        nas_figuras[k] = figuras.iter().any(|f| f.0.cobre(&t.area));
        if !nas_figuras[k] && !so_traco(t) {
            itens.push(Item::Trecho(k));
        }
    }
    itens.extend(figuras.iter().map(|f| Item::Figura(f.0, f.1)));
    itens.extend(respostas.iter().map(|r| Item::Resposta(*r)));
    quadros.sort_by(|a, b| (a.largura() * a.altura()).total_cmp(&(b.largura() * b.altura())));
    for q in quadros {
        let (dentro, resto): (Vec<Item>, Vec<Item>) =
            itens.into_iter().partition(|i| q.contem(&area_do(i, &trechos)));
        itens = resto;
        if !dentro.is_empty() {
            itens.push(Item::Quadro(q, dentro));
        }
    }

    let montador = Montador { letras, trechos, ctx };
    let blocos = montador.blocos(itens);

    // Nenhuma letra pode sumir nem se repetir. As que viraram imagem são
    // descontadas pela posição, não pelo caminho que levou até aqui.
    let imagens = self::figuras(&blocos);
    let mut como_texto = Vec::new();
    for (k, t) in montador.trechos.iter().enumerate() {
        let tabela = !nas_figuras[k] && imagens.iter().any(|a| a.cobre(&t.area));
        if nas_figuras[k] || tabela || so_traco(t) {
            continue;
        }
        como_texto.extend(&t.letras);
        let l = Linha { letras: t.letras.clone(), area: t.area, base: t.base, tam: t.tam, partes: 1, bala: t.bala };
        for (c, _) in montador.compor(&l).into_iter().filter(|c| !matches!(c.0, ' ' | '-' | TALVEZ | VAO)) {
            *esperado.entry(c).or_default() += 1;
        }
    }
    contar(&blocos, &mut esperado, -1);
    // Textos na vertical só existem dentro das imagens.
    let perdida = letras
        .iter()
        .zip(ctx.fora)
        .any(|(l, fora)| l.girada && !fora && !imagens.iter().any(|a| a.contem(&l.area)));
    if perdida || esperado.values().any(|n| *n != 0) {
        return Err("texto incompleto na conversão".into());
    }
    // A conta acima aceita a linha em qualquer lugar. Se as vizinhas de cima e
    // de baixo saíram como texto, o lugar dela não é na imagem.
    let engolida = montador.trechos.iter().enumerate().any(|(k, t)| {
        let vizinha = |sinal: f32| {
            montador.trechos.iter().enumerate().any(|(j, u)| {
                let passo = (u.base - t.base) * sinal;
                !nas_figuras[j]
                    && u.corrido
                    && passo > t.tam * 0.9
                    && passo < t.tam * 2.1
                    && (u.area.x0 - t.area.x0).abs() < 1.5
                    && (u.tam - t.tam).abs() < 0.3
            })
        };
        nas_figuras[k] && vizinha(-1.0) && vizinha(1.0)
    });
    let coluna = montador.trechos.iter().filter(|t| t.corrido).map(|t| t.area.largura()).fold(0.0, f32::max);
    Ok(Entendida { blocos, enfeites, coluna, como_texto, fundo, engolida })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn reconhece_inicio_de_item() {
        for t in ["• Se o preço", "a. Firma", "a) atrativos", "1. Quais são", "1) O custo", "ii) outro", "3.6. Aluguel", "– travessão"] {
            assert!(marcador(t), "{t}");
        }
        for t in ["A economia", "2008. Em seguida", "1.000. Depois", "(70º lugar)", "p. 63-65)", "e) assim".trim_start_matches("e) "), "Sr. Silva", "o que"] {
            assert!(!marcador(t), "{t}");
        }
    }

    #[test]
    fn emenda_linhas_com_hifen_e_espaco() {
        let l = |s: &str| s.chars().map(|c| (c, 0)).collect::<Vec<_>>();
        let mut t = l("a organi-");
        juntar(&mut t, l("zação de"));
        juntar(&mut t, l("preços"));
        assert_eq!(t.iter().map(|c| c.0).collect::<String>(), "a organi\u{ad}zação de preços");
    }
}
