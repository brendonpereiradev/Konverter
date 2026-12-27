//! Distribui uma página de estudo em telas do tamanho exato do aparelho.
//!
//! A coluna de texto ocupa a largura da tela, centralizada. Se a página não
//! couber na altura, ela continua na tela seguinte, e o corte só acontece em
//! linhas totalmente vazias: nunca no meio de um texto ou de um gráfico.
//! Cabeçalho e rodapé podem deslizar para caber, mas nada é descartado.
//!
//! Diagramas formam um bloco único com a legenda, têm escala própria e ficam
//! centralizados; um gráfico largo não encolhe a letra do texto em volta.

use image::{Rgb, RgbImage};

/// Margem em volta da tela, em fração da largura.
const MARGEM: f32 = 0.03;
/// Uma página quase vazia não deve virar letras gigantes.
const AMPLIACAO_MAXIMA: f32 = 2.0;
/// Só vale dividir a página se a letra crescer pelo menos isto.
const GANHO_MINIMO: f32 = 1.15;
/// Quanto um diagrama sozinho na tela pode crescer em relação ao texto.
const GANHO_DIAGRAMA: f32 = 1.4;
/// Uma faixa alta com mais letras que isto é texto (um quadro lateral ao lado
/// da coluna, por exemplo), não diagrama.
const LETRAS_DE_TEXTO: usize = 300;

/// Faixa horizontal com conteúdo, em pixels da sondagem (fim exclusivo).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Faixa {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
}

impl Faixa {
    fn largura(&self) -> f32 {
        self.x1 - self.x0
    }
    fn altura(&self) -> f32 {
        self.y1 - self.y0
    }
    fn unir(self, o: Faixa) -> Faixa {
        Faixa {
            x0: self.x0.min(o.x0),
            x1: self.x1.max(o.x1),
            y0: self.y0.min(o.y0),
            y1: self.y1.max(o.y1),
        }
    }
}

/// Pedaço da página (frações de 0 a 1) e onde ele fica na tela (pixels).
#[derive(Debug, Clone, Copy)]
pub struct Recorte {
    pub origem: [f32; 4],
    pub destino: (f32, f32),
    /// Pixels de tela por pixel da sondagem.
    pub escala: f32,
}

/// Trecho de texto do PDF: posição do centro (frações da página) e conteúdo.
#[derive(Debug, Clone)]
pub struct Trecho {
    pub x: f32,
    pub y: f32,
    pub texto: String,
}

#[derive(Debug, Clone, Default)]
pub struct Tela {
    pub recortes: Vec<Recorte>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Bloco {
    faixa: Faixa,
    diagrama: bool,
}

/// Agrupa as linhas de pixels que têm qualquer coisa diferente do fundo.
///
/// Não há tolerância a "sujeira": na dúvida, o que está na página fica.
fn faixas(img: &RgbImage) -> Vec<Faixa> {
    let fundo = img.get_pixel(0, 0).0;
    let mut saida: Vec<Faixa> = Vec::new();
    for (y, linha) in img.rows().enumerate() {
        let mut limites: Option<(usize, usize)> = None;
        for (x, p) in linha.enumerate() {
            if p.0.iter().zip(fundo).any(|(c, f)| c.abs_diff(f) > 3) {
                limites = Some((limites.map_or(x, |l| l.0), x + 1));
            }
        }
        let Some((x0, x1)) = limites else { continue };
        let atual = Faixa { x0: x0 as f32, x1: x1 as f32, y0: y as f32, y1: y as f32 + 1.0 };
        match saida.last_mut() {
            // Vãos de 1 pixel não são seguros para cortar.
            Some(ultima) if atual.y0 - ultima.y1 < 2.0 => *ultima = ultima.unir(atual),
            _ => saida.push(atual),
        }
    }
    saida
}

/// "Gráfico 1.1: ..." é legenda; "Gráfico 1.2). Esta curva..." é texto corrido.
pub(crate) fn eh_legenda(texto: &str) -> bool {
    const ROTULOS: &[&str] = &[
        "gráfico", "grafico", "figura", "fig.", "tabela", "quadro", "diagrama", "esquema",
        "mapa", "imagem", "foto", "figure", "table", "chart",
    ];
    // Muitos PDFs gravam a ligadura "fi" com espaços em volta ("Gráfi co 1.1"),
    // então a comparação ignora espaços.
    let t: String = texto
        .to_lowercase()
        .replace('ﬁ', "fi")
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    if ["fonte:", "source:"].iter().any(|r| t.starts_with(r)) {
        return true;
    }
    let Some(resto) = ROTULOS.iter().find_map(|r| t.strip_prefix(r)) else {
        return false;
    };
    let numero = resto.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let lido = &resto[..resto.len() - numero.len()];
    !lido.is_empty() && (lido.ends_with('.') || numero.starts_with([':', '-', '–', '—']))
}

/// Junta cada diagrama com seus rótulos e sua legenda.
fn agrupar(corpo: &[Faixa], trechos: &[Trecho], sl: f32, sa: f32) -> Vec<Bloco> {
    let dentro = |f: &Faixa| {
        let (y0, y1) = (f.y0 / sa, f.y1 / sa);
        trechos.iter().filter(move |t| t.y >= y0 && t.y <= y1)
    };
    let letras = |f: &Faixa| dentro(f).map(|t| t.texto.chars().filter(|c| c.is_alphanumeric()).count()).sum::<usize>();
    let texto = |f: &Faixa| {
        let mut v: Vec<&Trecho> = dentro(f).collect();
        v.sort_by(|a, b| a.x.total_cmp(&b.x));
        v.iter().map(|t| t.texto.as_str()).collect::<String>()
    };
    let mut alturas: Vec<f32> = corpo.iter().map(Faixa::altura).collect();
    alturas.sort_by(f32::total_cmp);
    let comum = alturas[(alturas.len() - 1) / 2];
    let alta = |f: &Faixa| f.altura() > (sa * 0.05).max(comum * 3.0) && letras(f) < LETRAS_DE_TEXTO;

    // Margem esquerda da coluna: onde mais linhas largas começam. A média ou
    // a mediana não servem, porque legendas com muitas linhas as deslocam.
    let esquerdas: Vec<f32> =
        corpo.iter().filter(|f| !alta(f) && f.largura() > sl * 0.4).map(|f| f.x0).collect();
    let vizinhas = |x: f32| esquerdas.iter().filter(|e| (*e - x).abs() < sl * 0.01).count();
    let coluna = esquerdas.iter().copied().max_by_key(|&x| vizinhas(x));
    // Rótulo solto do diagrama: colado nele e sem começar na margem do texto.
    let rotulo = |f: &Faixa, vao: f32| {
        vao < sa * 0.02
            && f.largura() < sl * 0.6
            && !eh_legenda(&texto(f))
            && coluna.is_none_or(|c| (f.x0 - c).abs() > sl * 0.02)
    };

    let mut blocos: Vec<Bloco> = Vec::new();
    let mut i = 0;
    while i < corpo.len() {
        if !alta(&corpo[i]) {
            blocos.push(Bloco { faixa: corpo[i], diagrama: false });
            i += 1;
            continue;
        }
        let mut faixa = corpo[i];
        while let Some(b) = blocos.last()
            && !b.diagrama
            && rotulo(&b.faixa, faixa.y0 - b.faixa.y1)
        {
            faixa = faixa.unir(b.faixa);
            blocos.pop();
        }
        i += 1;
        // O ruído de imagens JPEG pode partir um gráfico em duas faixas altas.
        while i < corpo.len()
            && (rotulo(&corpo[i], corpo[i].y0 - faixa.y1)
                || (alta(&corpo[i]) && corpo[i].y0 - faixa.y1 < sa * 0.02))
        {
            faixa = faixa.unir(corpo[i]);
            i += 1;
        }
        // Legenda embaixo, com as linhas seguintes que estiverem coladas nela.
        if i < corpo.len() && corpo[i].y0 - faixa.y1 < sa * 0.08 && eh_legenda(&texto(&corpo[i])) {
            loop {
                let anterior = corpo[i];
                faixa = faixa.unir(anterior);
                i += 1;
                let colada = |f: &Faixa| {
                    let vao = f.y0 - anterior.y1;
                    vao < anterior.altura() * 0.8 || (vao < sa * 0.02 && eh_legenda(&texto(f)))
                };
                if i >= corpo.len() || alta(&corpo[i]) || !colada(&corpo[i]) {
                    break;
                }
            }
        }
        blocos.push(Bloco { faixa, diagrama: true });
    }
    blocos
}

/// Escolhe onde cortar: menos telas; depois, cortes em espaços maiores que o
/// de uma linha comum; por fim, telas iniciais mais cheias.
///
/// `alturas` e `vaos` (um a menos) em pixels de tela. Devolve o índice do
/// primeiro bloco de cada tela, ou `None` se não couber.
fn dividir(alturas: &[f32], vaos: &[f32], util: f32, topo: f32, base: f32) -> Option<Vec<usize>> {
    let n = alturas.len();
    let mut ordenados = vaos.to_vec();
    ordenados.sort_by(f32::total_cmp);
    let comum = ordenados.get(ordenados.len() / 2).copied().unwrap_or(0.0);
    // melhor[i]: (telas, cortes ruins, bloco do próximo corte) a partir de i.
    let mut melhor: Vec<Option<(usize, usize, usize)>> = vec![None; n + 1];
    melhor[n] = Some((0, 0, n));
    for i in (0..n).rev() {
        let mut soma = if i == 0 { topo } else { 0.0 };
        for j in i..n {
            soma += alturas[j] + if j > i { vaos[j - 1] } else { 0.0 };
            if soma + if j + 1 == n { base } else { 0.0 } > util + 0.01 {
                continue;
            }
            let Some((telas, ruins, _)) = melhor[j + 1] else { continue };
            // Bloco mais perto do seguinte que do anterior é título dele:
            // cortar ali deixaria o título solto no fim da tela.
            let titulo = |j: usize| j > 0 && vaos[j] < vaos[j - 1] * 0.8;
            let ruim = j + 1 < n && (vaos[j] <= comum * 1.6 || titulo(j));
            // Uma ou duas linhas sozinhas na última tela.
            let orfa = i > 0 && j + 1 == n && soma < util * 0.12;
            // Uma linha separada do parágrafo dela, antes de um espaço grande.
            let resto = j + 2 < n && vaos[j] <= comum * 1.6 && vaos[j + 1] > comum * 1.6;
            let ruins = ruins + [ruim, orfa, resto].iter().filter(|x| **x).count();
            let novo = (telas + 1, ruins, j + 1);
            let troca = melhor[i].is_none_or(|m| {
                (novo.0, novo.1) < (m.0, m.1) || ((novo.0, novo.1) == (m.0, m.1) && novo.2 > m.2)
            });
            if troca {
                melhor[i] = Some(novo);
            }
        }
    }
    let mut inicios = Vec::new();
    let mut i = 0;
    while i < n {
        inicios.push(i);
        i = melhor[i]?.2;
    }
    Some(inicios)
}

/// Planeja as telas a partir de um desenho da página em baixa resolução.
pub fn planejar(
    sonda: &RgbImage,
    trechos: &[Trecho],
    largura: u32,
    altura: u32,
    pagina_inteira: bool,
) -> Vec<Tela> {
    let (l, a) = (largura as f32, altura as f32);
    let (sl, sa) = (sonda.width() as f32, sonda.height() as f32);
    let margem = l * MARGEM;
    let (util_l, util_a) = (l - 2.0 * margem, a - 2.0 * margem);
    // Em páginas muito compridas (de site, por exemplo), a largura decide.
    let limite = ((l / sl).min(a / sa) * AMPLIACAO_MAXIMA).max(l / sl * 1.5);

    let mut corpo = faixas(sonda);
    if corpo.is_empty() {
        return vec![Tela::default()];
    }

    // Cabeçalho e rodapé: primeira e última faixa, isoladas junto às bordas.
    let isolada = |vao: f32| vao >= sa * 0.01;
    let mut cabecalho = None;
    let mut rodape = None;
    if corpo.len() >= 3 && corpo[0].y1 < sa * 0.10 && isolada(corpo[1].y0 - corpo[0].y1) {
        cabecalho = Some(corpo.remove(0));
    }
    let n = corpo.len();
    if n >= 2 && corpo[n - 1].y0 > sa * 0.90 && isolada(corpo[n - 1].y0 - corpo[n - 2].y1) {
        rodape = corpo.pop();
    }
    let caixa = |c: &[Faixa]| c.iter().copied().reduce(Faixa::unir).expect("corpo não vazio");
    // Mais largo que o conteúdo, não dá para deslizar: volta a fazer parte dele.
    if cabecalho.is_some_and(|f| f.largura() > caixa(&corpo).largura()) {
        corpo.insert(0, cabecalho.take().expect("testado acima"));
    }
    if rodape.is_some_and(|f| f.largura() > caixa(&corpo).largura()) {
        corpo.push(rodape.take().expect("testado acima"));
    }

    let blocos = if pagina_inteira {
        corpo.iter().map(|&faixa| Bloco { faixa, diagrama: false }).collect()
    } else {
        agrupar(&corpo, trechos, sl, sa)
    };
    let tudo = caixa(&corpo);
    // Só o texto define a letra e o alinhamento.
    let so_texto: Vec<Faixa> = blocos.iter().filter(|b| !b.diagrama).map(|b| b.faixa).collect();
    let coluna = if so_texto.is_empty() { tudo } else { caixa(&so_texto) };

    // Espaço que cabeçalho e rodapé tomam, em pixels da sondagem. O vazio
    // entre eles e o texto pode encolher.
    let vao_max = sa * 0.02;
    let topo = cabecalho.map_or(0.0, |f| f.altura() + (tudo.y0 - f.y1).min(vao_max));
    let base = rodape.map_or(0.0, |f| f.altura() + (f.y0 - tudo.y1).min(vao_max));

    // Largura mínima, para uma linha curta sozinha não virar letra gigante.
    let maior_borda = [cabecalho, rodape].iter().flatten().map(Faixa::largura).fold(0.0, f32::max);
    let largura_texto = coluna.largura().max(sl * 0.5).max(maior_borda);
    let mais_alta = so_texto.iter().map(Faixa::altura).fold(1.0, f32::max) + topo.max(base);
    let ampliada = (util_l / largura_texto).min(util_a / mais_alta).min(limite);

    let vao = |i: usize| blocos[i + 1].faixa.y0 - blocos[i].faixa.y1;
    let escala_de = |b: &Bloco, e: f32| {
        if b.diagrama {
            let livre = util_a - (topo + base) * e;
            e.min(util_l / b.faixa.largura()).min(livre / b.faixa.altura())
        } else {
            e
        }
    };
    let alturas = |e: f32| -> Vec<f32> {
        blocos.iter().map(|b| b.faixa.altura() * escala_de(b, e)).collect()
    };
    let total_em = |e: f32| {
        let vaos: f32 = (0..blocos.len() - 1).map(vao).sum();
        alturas(e).iter().sum::<f32>() + (vaos + topo + base) * e
    };

    // Maior escala em que tudo cabe em uma tela só.
    let (mut baixo, mut alto) = (0.0, ampliada);
    if total_em(ampliada) <= util_a {
        baixo = ampliada;
    } else {
        for _ in 0..30 {
            let meio = (baixo + alto) / 2.0;
            if total_em(meio) <= util_a { baixo = meio } else { alto = meio }
        }
    }
    let mut escala = baixo;
    let mut inicios = vec![0];
    if !pagina_inteira && ampliada >= escala * GANHO_MINIMO {
        let vaos: Vec<f32> = (0..blocos.len() - 1).map(|i| vao(i) * ampliada).collect();
        if let Some(d) = dividir(&alturas(ampliada), &vaos, util_a, topo * ampliada, base * ampliada) {
            escala = ampliada;
            inicios = d;
        }
    }

    let x_coluna = (l - coluna.largura() * escala) / 2.0;
    let recortar = |f: Faixa, cima: f32, baixo: f32, x: f32, y: f32, escala: f32| {
        // Folga para não perder o contorno suavizado das letras.
        let (x0, y0) = ((f.x0 - 2.0).max(0.0), (f.y0 - cima.min(2.0)).max(0.0));
        let (x1, y1) = ((f.x1 + 2.0).min(sl), (f.y1 + baixo.min(2.0)).min(sa));
        Recorte {
            origem: [x0 / sl, y0 / sa, x1 / sl, y1 / sa],
            destino: (x - (f.x0 - x0) * escala, y - (f.y0 - y0) * escala),
            escala,
        }
    };
    // Mantém a posição em relação ao texto, mas sem sair da tela.
    let deslizar = |f: Faixa| {
        let x = x_coluna + (f.x0 - coluna.x0) * escala;
        x.min(l - margem - f.largura() * escala).max(margem)
    };

    let total = inicios.len();
    (0..total)
        .map(|t| {
            let (i, fim) = (inicios[t], inicios.get(t + 1).copied().unwrap_or(blocos.len()));
            let mut recortes = Vec::new();
            let mut y = margem;
            let mut livre = util_a;
            if t == 0 && let Some(f) = cabecalho {
                recortes.push(recortar(f, 2.0, 2.0, deslizar(f), y, escala));
                y += topo * escala;
                livre -= topo * escala;
            }
            if t + 1 == total && let Some(f) = rodape {
                let y = a - margem - f.altura() * escala;
                recortes.push(recortar(f, 2.0, 2.0, deslizar(f), y, escala));
                livre -= base * escala;
            }
            let ultimo = blocos[fim - 1];
            let sozinho = fim - i == 1 && ultimo.diagrama;
            let escala_do = |b: &Bloco| {
                if sozinho {
                    (util_l / b.faixa.largura())
                        .min(livre / b.faixa.altura())
                        .min(escala_de(b, escala) * GANHO_DIAGRAMA)
                } else {
                    escala_de(b, escala)
                }
            };
            let usado = (i..fim).map(|k| blocos[k].faixa.altura() * escala_do(&blocos[k])).sum::<f32>()
                + (i..fim - 1).map(vao).sum::<f32>() * escala;
            let sobra = (livre - usado).max(0.0);
            // Diagrama no fim da tela: ele fica no meio do espaço que sobrou,
            // levando junto um título colado nele. `solto` é onde a sobra entra.
            let mut solto = None;
            if ultimo.diagrama {
                let perto = |k: usize| k > i && vao(k - 1) < sa * 0.025;
                let mut g = fim - 1;
                while perto(g) && fim - g <= 3 {
                    g -= 1;
                }
                // Texto corrido colado no diagrama: melhor não separar os dois.
                solto = (!perto(g)).then_some(g);
            }
            // Só texto, e sobrou altura: conserva a posição vertical da página.
            if total == 1 && !ultimo.diagrama {
                let acima = tudo.y0 - cabecalho.map_or(0.0, |f| f.y1);
                let abaixo = rodape.map_or(sa, |f| f.y0) - tudo.y1;
                y += sobra * acima / (acima + abaixo).max(1.0);
            }
            let mut k = i;
            while k < fim {
                let b = blocos[k];
                let antes = if k == 0 { 4.0 } else { vao(k - 1) };
                if solto == Some(k) {
                    y += sobra / 2.0;
                }
                if b.diagrama {
                    let e = escala_do(&b);
                    let depois = if k + 1 < blocos.len() { vao(k) } else { 4.0 };
                    let x = (l - b.faixa.largura() * e) / 2.0;
                    recortes.push(recortar(b.faixa, antes / 2.0, depois / 2.0, x, y, e));
                    y += b.faixa.altura() * e;
                    k += 1;
                } else {
                    // Linhas seguidas de texto vão em um recorte só.
                    let mut ate = k + 1;
                    while ate < fim && !blocos[ate].diagrama && solto != Some(ate) {
                        ate += 1;
                    }
                    let f = blocos[k..ate].iter().map(|b| b.faixa).reduce(Faixa::unir).expect("não vazio");
                    let depois = if ate < blocos.len() { vao(ate - 1) } else { 4.0 };
                    let f = Faixa { x0: coluna.x0, x1: coluna.x1, ..f };
                    recortes.push(recortar(f, antes / 2.0, depois / 2.0, x_coluna, y, escala));
                    y += f.altura() * escala;
                    k = ate;
                }
                if k < fim {
                    y += vao(k - 1) * escala;
                }
            }
            Tela { recortes }
        })
        .collect()
}

/// A página como ela é, em uma tela só. Não depende de reconhecer nada.
pub fn inteira(sonda: &RgbImage, largura: u32, altura: u32) -> Vec<Tela> {
    let (l, a) = (largura as f32, altura as f32);
    let (sl, sa) = (sonda.width() as f32, sonda.height() as f32);
    let escala = (l / sl).min(a / sa);
    let destino = ((l - sl * escala) / 2.0, (a - sa * escala) / 2.0);
    vec![Tela { recortes: vec![Recorte { origem: [0.0, 0.0, 1.0, 1.0], destino, escala }] }]
}

/// Confere o plano contra o desenho da página, sem usar nada do que levou a
/// ele: cada ponto de tinta tem de estar em exatamente um recorte, e nenhum
/// recorte pode sair da tela ou cobrir outro.
pub fn conferir(sonda: &RgbImage, telas: &[Tela], largura: u32, altura: u32) -> Result<(), String> {
    let (sl, sa) = (sonda.width() as usize, sonda.height() as usize);
    let (l, a) = (largura as f32, altura as f32);
    let mut vezes = vec![0u8; sl * sa];
    for (n, t) in telas.iter().enumerate() {
        let mut ocupados: Vec<[f32; 4]> = Vec::new();
        for r in &t.recortes {
            let px = |v: f32, max: usize| ((v * max as f32).round() as usize).min(max);
            let (x0, y0) = (px(r.origem[0], sl), px(r.origem[1], sa));
            let (x1, y1) = (px(r.origem[2], sl), px(r.origem[3], sa));
            for y in y0..y1 {
                for v in &mut vezes[y * sl + x0..y * sl + x1] {
                    *v = v.saturating_add(1);
                }
            }
            let (dx, dy) = r.destino;
            let fim = (dx + (x1 - x0) as f32 * r.escala, dy + (y1 - y0) as f32 * r.escala);
            if dx < -1.0 || dy < -1.0 || fim.0 > l + 1.0 || fim.1 > a + 1.0 {
                return Err(format!("conteúdo fora da tela {}", n + 1));
            }
            // As bordas de cada recorte têm até 2 pixels de folga vazia.
            let f = 2.0 * r.escala + 0.5;
            let area = [dx + f, dy + f, fim.0 - f, fim.1 - f];
            if ocupados.iter().any(|o| area[0] < o[2] && o[0] < area[2] && area[1] < o[3] && o[1] < area[3]) {
                return Err(format!("conteúdo sobreposto na tela {}", n + 1));
            }
            ocupados.push(area);
        }
    }
    let fundo = sonda.get_pixel(0, 0).0;
    let (mut faltam, mut repetem) = (0usize, 0usize);
    for (p, v) in sonda.pixels().zip(&vezes) {
        if p.0.iter().zip(fundo).any(|(c, f)| c.abs_diff(f) > 3) {
            faltam += usize::from(*v == 0);
            repetem += usize::from(*v > 1);
        }
    }
    match (faltam, repetem) {
        (0, 0) => Ok(()),
        (0, _) => Err("conteúdo repetido".into()),
        _ => Err("conteúdo fora das telas".into()),
    }
}

/// Texto em duas colunas, lado a lado, por boa parte da página. Dividir essa
/// página na horizontal embaralharia a ordem de leitura.
pub fn duas_colunas(sonda: &RgbImage) -> bool {
    let fundo = sonda.get_pixel(0, 0).0;
    let (l, a) = (sonda.width() as usize, sonda.height() as usize);
    let tinta: Vec<Vec<bool>> = sonda
        .rows()
        .map(|r| r.map(|p| p.0.iter().zip(fundo).any(|(c, f)| c.abs_diff(f) > 3)).collect())
        .collect();
    let vao = (l / 80).max(3);
    // Linhas de texto de um lado da página: quantas e com que largura mediana.
    let lado = |y0: usize, y1: usize, x0: usize, x1: usize| {
        let mut larguras: Vec<usize> = Vec::new();
        let mut atual: Option<(usize, usize)> = None;
        for linha in &tinta[y0..y1] {
            let ini = linha[x0..x1].iter().position(|t| *t);
            let fim = linha[x0..x1].iter().rposition(|t| *t);
            match (ini, fim) {
                (Some(i), Some(f)) => {
                    let (a, b) = atual.unwrap_or((i, f));
                    atual = Some((a.min(i), b.max(f)));
                }
                _ => larguras.extend(atual.take().map(|(i, f)| f - i)),
            }
        }
        larguras.extend(atual.map(|(i, f)| f - i));
        larguras.sort_unstable();
        (larguras.len(), larguras.get(larguras.len() / 2).copied().unwrap_or(0))
    };
    (l * 35 / 100..l * 65 / 100).step_by((l / 100).max(1)).any(|x| {
        // Trechos em que a faixa vertical a partir de x fica vazia.
        let mut inicio = 0;
        (0..=a).any(|y| {
            if y < a && !tinta[y][x..x + vao].contains(&true) {
                return false;
            }
            let (y0, y1) = (inicio, y);
            inicio = y + 1;
            if y1.saturating_sub(y0) < a * 35 / 100 {
                return false;
            }
            let (ne, le) = lado(y0, y1, 0, x);
            let (nd, ld) = lado(y0, y1, x + vao, l);
            ne.min(nd) >= 8 && le.min(ld) > l * 27 / 100
        })
    })
}

/// Monta uma tela. `desenho` devolve a página inteira na escala pedida.
pub fn montar<'a, E>(
    tela: &Tela,
    fundo: Rgb<u8>,
    largura: u32,
    altura: u32,
    mut desenho: impl FnMut(f32) -> Result<&'a RgbImage, E>,
) -> Result<RgbImage, E> {
    let mut saida = RgbImage::from_pixel(largura, altura, fundo);
    for r in &tela.recortes {
        let pagina = desenho(r.escala)?;
        let (pl, pa) = (pagina.width() as f32, pagina.height() as f32);
        let [x0, y0, x1, y1] = r.origem;
        let (ox, oy) = ((x0 * pl).floor() as u32, (y0 * pa).floor() as u32);
        let l = ((x1 * pl).ceil() as u32).min(pagina.width()) - ox;
        let a = ((y1 * pa).ceil() as u32).min(pagina.height()) - oy;
        let pedaco = image::imageops::crop_imm(pagina, ox, oy, l, a).to_image();
        let (dx, dy) = (r.destino.0.round() as i64, r.destino.1.round() as i64);
        image::imageops::replace(&mut saida, &pedaco, dx, dy);
    }
    Ok(saida)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn corta_no_espaco_maior() {
        let d = dividir(&[10.0; 5], &[10.0, 10.0, 40.0, 10.0], 80.0, 0.0, 0.0);
        assert_eq!(d, Some(vec![0, 3]));
    }

    #[test]
    fn sem_espaco_maior_enche_a_primeira_tela() {
        assert_eq!(dividir(&[10.0; 6], &[10.0; 5], 75.0, 0.0, 0.0), Some(vec![0, 4]));
    }

    #[test]
    fn titulo_acompanha_o_texto_seguinte() {
        // Quatro linhas, um título isolado e mais quatro linhas.
        let vaos = [10.0, 10.0, 10.0, 60.0, 30.0, 10.0, 10.0, 10.0];
        assert_eq!(dividir(&[10.0; 9], &vaos, 160.0, 0.0, 0.0), Some(vec![0, 4]));
    }

    #[test]
    fn nao_deixa_uma_linha_sozinha_na_ultima_tela() {
        // Doze linhas, com um espaço de parágrafo depois da oitava; cabem onze.
        let mut vaos = [10.0; 11];
        vaos[7] = 14.0;
        assert_eq!(dividir(&[10.0; 12], &vaos, 220.0, 0.0, 0.0), Some(vec![0, 10]));
        // Com um espaço maior, corta nele.
        vaos[7] = 30.0;
        assert_eq!(dividir(&[10.0; 12], &vaos, 235.0, 0.0, 0.0), Some(vec![0, 8]));
    }

    #[test]
    fn legenda_de_cores_fica_inteira_com_o_grafico() {
        let f = |x0: f32, x1: f32, y0: f32, y1: f32| Faixa { x0, x1, y0, y1 };
        // Gráfico, oito linhas de legenda e dez de texto em página 1000x1400.
        let mut c = vec![f(300., 800., 100., 300.)];
        c.extend((0..8).map(|i| f(280., 700., 310. + i as f32 * 25., 325. + i as f32 * 25.)));
        c.extend((0..10).map(|i| f(130., 700., 600. + i as f32 * 25., 612. + i as f32 * 25.)));
        let b = agrupar(&c, &[], 1000.0, 1400.0);
        assert!(b[0].diagrama);
        assert_eq!(b[0].faixa, f(280., 800., 100., 500.));
        assert_eq!(b.len(), 11);
    }

    fn pagina_de_linhas(colunas: &[(u32, u32)]) -> RgbImage {
        let mut img = RgbImage::from_pixel(1000, 1400, Rgb([255; 3]));
        for n in 0..45 {
            for &(x0, x1) in colunas {
                for y in 100 + n * 26..112 + n * 26 {
                    for x in x0..x1 {
                        img.put_pixel(x, y, Rgb([0; 3]));
                    }
                }
            }
        }
        img
    }

    #[test]
    fn conferencia_acusa_falta_repeticao_e_sobreposicao() {
        let img = pagina_de_linhas(&[(150, 800)]);
        let telas = planejar(&img, &[], 1072, 1448, false);
        assert!(telas.len() > 1);
        assert_eq!(conferir(&img, &telas, 1072, 1448), Ok(()));
        assert!(conferir(&img, &telas[1..], 1072, 1448).is_err(), "faltou uma tela");
        let mut t = telas.clone();
        t.push(telas[0].clone());
        assert!(conferir(&img, &t, 1072, 1448).is_err(), "tela repetida");
        let mut t = telas.clone();
        t[0].recortes[0].destino.0 += 200.0;
        assert!(conferir(&img, &t, 1072, 1448).is_err(), "saiu da tela");
        let junto = Tela { recortes: telas.iter().flat_map(|t| t.recortes.clone()).collect() };
        assert!(conferir(&img, &[junto], 1072, 1448).is_err(), "uma por cima da outra");
        assert_eq!(conferir(&img, &inteira(&img, 1072, 1448), 1072, 1448), Ok(()));
    }

    #[test]
    fn reconhece_duas_colunas() {
        assert!(duas_colunas(&pagina_de_linhas(&[(80, 470), (530, 920)])));
        assert!(!duas_colunas(&pagina_de_linhas(&[(150, 800)])));
        // Tabela de células curtas e quadro lateral estreito não contam.
        assert!(!duas_colunas(&pagina_de_linhas(&[(100, 250), (400, 480), (600, 700)])));
        assert!(!duas_colunas(&pagina_de_linhas(&[(60, 250), (300, 900)])));
    }

    #[test]
    fn nao_divide_bloco_maior_que_a_tela() {
        assert_eq!(dividir(&[200.0], &[], 100.0, 0.0, 0.0), None);
    }

    #[test]
    fn diferencia_legenda_de_texto_corrido() {
        for t in ["Gráfico 1.1: Curva de Oferta (S).", "Gráfi co 1.1: Curva", "Gráﬁco 3.4: Curva", "Figura 16.1: Fluxo", "Tabela 3 – PIB", "Fonte: IBGE (2005)."] {
            assert!(eh_legenda(t), "{t}");
        }
        for t in ["Gráfico 1.2). Esta curva, como", "O Gráfico 8.2 apresenta", "figura do empresário", "Quadro geral"] {
            assert!(!eh_legenda(t), "{t}");
        }
    }
}
