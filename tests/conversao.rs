//! Testes de ponta a ponta: conferem as imagens que ficaram dentro do arquivo
//! do Kindle, não só se a conversão terminou sem erro.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use image::{DynamicImage, GenericImageView, Rgb, RgbImage};
use konverter::{Pedido, Tipo, converter};

fn fixture(nome: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(nome)
}

/// Imagens guardadas no arquivo, na ordem (registros do contêiner PalmDB).
fn imagens(arquivo: &Path) -> Vec<DynamicImage> {
    let d = fs::read(arquivo).unwrap();
    assert_eq!(&d[60..68], b"BOOKMOBI", "não é um arquivo MOBI/AZW3");
    let n = u16::from_be_bytes([d[76], d[77]]) as usize;
    let pos = |i: usize| {
        if i == n { return d.len(); }
        u32::from_be_bytes(d[78 + i * 8..82 + i * 8].try_into().unwrap()) as usize
    };
    (0..n)
        .map(|i| &d[pos(i)..pos(i + 1)])
        .filter(|r| r.starts_with(&[0xff, 0xd8, 0xff]))
        .map(|r| image::load_from_memory(r).expect("imagem corrompida no arquivo final"))
        .collect()
}

fn rodar(entrada: &Path, tipo: Tipo, nome: &str) -> (usize, Vec<DynamicImage>) {
    let dir = tempfile::tempdir().unwrap();
    let saida = dir.path().join(nome);
    let total = converter(&Pedido {
        aparelho: "kpw5",
        autor: Some("Teste".into()),
        pagina_inteira: nome.starts_with("inteira"),
        ..Pedido::novo(entrada, std::slice::from_ref(&saida), tipo)
    })
    .unwrap()
    .paginas;
    (total, imagens(&saida))
}

/// Tinta dentro das três caixas do diagrama; sem os rótulos, dá zero.
///
/// As caixas são achadas pelo fundo azul-claro, porque o corte de margens
/// muda a posição delas na página.
fn tinta_dos_rotulos(img: &DynamicImage) -> usize {
    let g = img.to_luma8();
    let (l, a) = g.dimensions();
    let fundo = |x: u32, y: u32| (205..=238).contains(&g.get_pixel(x, y)[0]);
    let mut tinta = 0;
    for y in 0..a {
        let xs: Vec<u32> = (0..l).filter(|&x| fundo(x, y)).collect();
        for par in xs.windows(2) {
            // Trecho escuro cercado de fundo dos dois lados: é letra.
            let vao = par[1] - par[0] - 1;
            if (1..40).contains(&vao) {
                tinta += (par[0] + 1..par[1]).filter(|&x| g.get_pixel(x, y)[0] < 110).count();
            }
        }
    }
    tinta
}

fn confere_diagrama(nome: &str) {
    for saida in ["d.mobi", "d.azw3"] {
        let (total, imgs) = rodar(&fixture(nome), Tipo::Estudo, saida);
        assert_eq!(total, 1);
        let tinta = tinta_dos_rotulos(&imgs[0]);
        assert!(tinta > 1000, "{nome} -> {saida}: rótulos sumiram (tinta = {tinta})");
    }
}

#[test]
fn diagrama_com_texto_sobre_imagem() {
    confere_diagrama("texto.pdf");
}

/// O caso em que o modo padrão do KCC perde os rótulos.
#[test]
fn diagrama_com_letras_em_curvas() {
    confere_diagrama("contornos.pdf");
}

#[test]
fn diagrama_com_anotacoes() {
    confere_diagrama("anotacao.pdf");
}

/// O medidor precisa acusar a perda; senão os testes acima não provam nada.
#[test]
fn medidor_acusa_diagrama_sem_rotulos() {
    let mut img = RgbImage::from_pixel(1200, 1600, Rgb([255; 3]));
    for (x0, y0) in [(120, 240), (680, 240), (400, 640)] {
        for y in y0..y0 + 160 {
            for x in x0..x0 + 400 {
                let borda = x < x0 + 6 || x >= x0 + 394 || y < y0 + 6 || y >= y0 + 154;
                img.put_pixel(x, y, if borda { Rgb([0; 3]) } else { Rgb([207, 227, 255]) });
            }
        }
    }
    assert_eq!(tinta_dos_rotulos(&img.into()), 0);
}

/// Página de quadrinho com um tom próprio, para dar para conferir a ordem.
fn pagina(l: u32, a: u32, tom: u8) -> RgbImage {
    RgbImage::from_fn(l, a, |x, y| {
        // Moldura preta e faixa branca: sem preto e branco reais, o ajuste de
        // contraste esticaria o tom do meio até virar branco.
        let d = x.min(y).min(l - 1 - x).min(a - 1 - y);
        Rgb([if d < 20 { 0 } else if d < 80 { 255 } else { tom }; 3])
    })
}

fn png(img: &RgbImage) -> Vec<u8> {
    let mut b = std::io::Cursor::new(Vec::new());
    img.write_to(&mut b, image::ImageFormat::Png).unwrap();
    b.into_inner()
}

fn cbz(dir: &Path, paginas: &[(&str, Vec<u8>)]) -> PathBuf {
    let caminho = dir.join("teste.cbz");
    let mut z = zip::ZipWriter::new(File::create(&caminho).unwrap());
    for (nome, dados) in paginas {
        z.start_file(*nome, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(dados).unwrap();
    }
    z.finish().unwrap();
    caminho
}

fn tom_central(img: &DynamicImage) -> u8 {
    img.to_luma8().get_pixel(img.width() / 2, img.height() / 2)[0]
}

#[test]
fn hq_mantem_a_ordem_natural_das_paginas() {
    let dir = tempfile::tempdir().unwrap();
    // Fora de ordem de propósito: "10" vem depois de "2".
    let e = cbz(dir.path(), &[
        ("p10.png", png(&pagina(900, 1300, 200))),
        ("p2.png", png(&pagina(900, 1300, 130))),
        ("p1.png", png(&pagina(900, 1300, 60))),
    ]);
    let (total, imgs) = rodar(&e, Tipo::Hq, "hq.azw3");
    assert_eq!(total, 3);
    let t: Vec<u8> = imgs.iter().take(3).map(tom_central).collect();
    assert!(t[0] < t[1] && t[1] < t[2], "ordem errada: {t:?}");
}

#[test]
fn manga_divide_pagina_dupla_comecando_pela_direita() {
    let dir = tempfile::tempdir().unwrap();
    let dupla = RgbImage::from_fn(1800, 1300, |x, y| {
        let meio = x % 900;
        let d = meio.min(899 - meio).min(y).min(1299 - y);
        let tom = if x < 900 { 60 } else { 200 };
        Rgb([if d < 20 { 0 } else if d < 80 { 255 } else { tom }; 3])
    });
    let e = cbz(dir.path(), &[("1.png", png(&dupla))]);
    let ordem = |tipo| {
        let (_, imgs) = rodar(&e, tipo, "m.azw3");
        (tom_central(&imgs[0]), tom_central(&imgs[1]))
    };
    let (m1, m2) = ordem(Tipo::Manga);
    assert!(m1 > m2, "mangá deveria começar pela direita: {m1} {m2}");
    let (h1, h2) = ordem(Tipo::Hq);
    assert!(h1 < h2, "HQ deveria começar pela esquerda: {h1} {h2}");
}

#[test]
fn webtoon_vira_varias_paginas_sem_perder_quadros() {
    let dir = tempfile::tempdir().unwrap();
    // 8 quadros de tons diferentes, separados por faixas brancas.
    let tira = RgbImage::from_fn(800, 8 * 700, |x, y| {
        let (q, dentro) = (y / 700, y % 700);
        let vazio = !(60..640).contains(&dentro) || !(40..760).contains(&x);
        Rgb([if vazio { 255 } else { 20 + 25 * q as u8 }; 3])
    });
    let e = cbz(dir.path(), &[("tira.png", png(&tira))]);
    let (_, imgs) = rodar(&e, Tipo::Webtoon, "w.azw3");
    // Nenhuma fatia pode ter passado da tela do aparelho.
    for i in &imgs {
        assert!(i.width() <= 1236 && i.height() <= 1648, "{:?}", i.dimensions());
    }
    // A última imagem é a miniatura da capa.
    let paginas = &imgs[..imgs.len() - 1];
    assert!(paginas.len() >= 3, "só {} páginas", paginas.len());
    // Conta quadros: trechos escuros separados por branco na coluna central.
    let mut quadros = 0;
    for p in paginas {
        let g = p.to_luma8();
        let mut dentro = false;
        for y in 0..g.height() {
            let escuro = g.get_pixel(g.width() / 2, y)[0] < 245;
            if escuro && !dentro { quadros += 1; }
            dentro = escuro;
        }
    }
    assert!(quadros >= 8, "só {quadros} de 8 quadros");
}

#[test]
fn pagina_corrompida_para_a_conversao() {
    let dir = tempfile::tempdir().unwrap();
    let mut ruim = png(&pagina(900, 1300, 90));
    ruim.truncate(ruim.len() / 2);
    let e = cbz(dir.path(), &[("1.png", png(&pagina(900, 1300, 60))), ("2.png", ruim)]);
    let erro = converter(&Pedido {
        aparelho: "kpw5",
        ..Pedido::novo(&e, &[dir.path().join("x.mobi")], Tipo::Hq)
    })
    .err()
    .expect("deveria falhar");
    assert!(format!("{erro:#}").contains("2.png"), "{erro:#}");
}

#[test]
fn cb7_com_lzma_mantem_paginas_e_ordem() {
    let dir = tempfile::tempdir().unwrap();
    let paginas = dir.path().join("paginas");
    fs::create_dir(&paginas).unwrap();
    for (nome, tom) in [("p10.png", 200), ("p2.png", 130), ("p1.png", 60)] {
        fs::write(paginas.join(nome), png(&pagina(900, 1300, tom))).unwrap();
    }
    let e = dir.path().join("teste.cb7");
    sevenz_rust2::compress_to_path(&paginas, &e).unwrap();
    let (total, imgs) = rodar(&e, Tipo::Hq, "hq.azw3");
    assert_eq!(total, 3);
    let t: Vec<u8> = imgs.iter().take(3).map(tom_central).collect();
    assert!(t[0] < t[1] && t[1] < t[2], "ordem errada: {t:?}");
}

/// Limites do conteúdo escuro: (x0, y0, x1, y1).
fn caixa(g: &image::GrayImage, y0: u32, y1: u32) -> Option<(u32, u32, u32, u32)> {
    let mut c: Option<(u32, u32, u32, u32)> = None;
    for y in y0..y1 {
        for x in 0..g.width() {
            if g.get_pixel(x, y)[0] < 200 {
                let (a, b, d, e) = c.unwrap_or((x, y, x, y));
                c = Some((a.min(x), b.min(y), d.max(x), e.max(y)));
            }
        }
    }
    c
}

/// Alturas das linhas de texto, separadas por linhas de pixels vazias.
fn linhas(g: &image::GrayImage) -> usize {
    let mut n = 0;
    let mut dentro = false;
    for y in 0..g.height() {
        let tem = (0..g.width()).any(|x| g.get_pixel(x, y)[0] < 200);
        n += usize::from(tem && !dentro);
        dentro = tem;
    }
    n
}

/// Página de livro: cabeçalho à esquerda, coluna estreita à direita, gráfico
/// e número de página. É o layout que saiu com faixas pretas no Kindle.
#[test]
fn estudo_enche_a_tela_e_centraliza_a_coluna() {
    let (total, imgs) = rodar(&fixture("coluna.pdf"), Tipo::Estudo, "c.mobi");
    assert_eq!(total, 1);
    let telas = &imgs[..imgs.len() - 1]; // a última é a miniatura
    assert_eq!(telas.len(), 2, "a página deveria ocupar duas telas");
    let mut soma = 0;
    for t in telas {
        // Tamanho exato da tela: é isso que elimina as faixas pretas.
        assert_eq!(t.dimensions(), (1236, 1648));
        let g = t.to_luma8();
        let (x0, y0, x1, y1) = caixa(&g, 0, 1648).unwrap();
        assert!(x0 > 20 && y0 > 20 && x1 < 1216 && y1 < 1628, "conteúdo na borda");
        // O meio da tela não tem cabeçalho nem rodapé: só a coluna.
        let (c0, _, c1, _) = caixa(&g, 200, 1300).unwrap();
        assert!(c1 - c0 > 1236 * 85 / 100, "coluna estreita: {}", c1 - c0);
        assert!(c0.abs_diff(1235 - c1) < 25, "fora do centro: {c0} e {}", 1235 - c1);
        soma += linhas(&g);
    }
    // Cabeçalho + 24 linhas + gráfico inteiro (uma faixa só) + rodapé.
    assert_eq!(soma, 27, "linha perdida, repetida ou cortada");
}

#[test]
fn estudo_com_pagina_inteira_usa_uma_tela() {
    let (_, imgs) = rodar(&fixture("coluna.pdf"), Tipo::Estudo, "inteira.mobi");
    assert_eq!(imgs.len() - 1, 1);
    assert_eq!(imgs[0].dimensions(), (1236, 1648));
    assert_eq!(linhas(&imgs[0].to_luma8()), 27);
}

/// Título no topo e rodapé isolado embaixo, em página em pé e em slide.
#[test]
fn estudo_nao_corta_titulo_nem_rodape() {
    let (total, imgs) = rodar(&fixture("apostila.pdf"), Tipo::Estudo, "a.mobi");
    assert_eq!(total, 2);
    let telas = &imgs[..imgs.len() - 1];
    let mut soma = 0;
    for t in telas {
        let g = t.to_luma8();
        assert_eq!(g.dimensions(), (1236, 1648));
        let (x0, y0, x1, y1) = caixa(&g, 0, 1648).unwrap();
        assert!(x0 > 20 && y0 > 20 && x1 < 1216 && y1 < 1628, "conteúdo na borda");
        soma += linhas(&g);
    }
    let esperado: usize = ["inteira.mobi"]
        .iter()
        .map(|n| rodar(&fixture("apostila.pdf"), Tipo::Estudo, n).1)
        .map(|v| v[..v.len() - 1].iter().map(|t| linhas(&t.to_luma8())).sum::<usize>())
        .sum();
    assert_eq!(soma, esperado, "linha perdida ou cortada");
}

/// As duas situações fotografadas no Kindle: diagrama que ganha uma tela só
/// para ele e diagrama depois de poucas linhas de texto.
#[test]
fn estudo_centraliza_diagramas_com_a_legenda() {
    let (total, imgs) = rodar(&fixture("diagramas.pdf"), Tipo::Estudo, "g.mobi");
    assert_eq!(total, 2);
    let telas: Vec<_> = imgs[..imgs.len() - 1].iter().map(|t| t.to_luma8()).collect();
    assert_eq!(telas.len(), 3, "diagrama + texto + (texto com diagrama)");
    let centro = |(x0, _, x1, _): (u32, u32, u32, u32)| (x0 + x1) / 2;

    // Página 1: diagrama e legenda sozinhos, no meio da tela (sem o cabeçalho).
    let d = caixa(&telas[0], 100, 1648).unwrap();
    assert!(centro(d).abs_diff(618) < 12, "fora do centro na horizontal: {d:?}");
    let (acima, abaixo) = (d.1 - 100, 1647 - d.3);
    assert!(acima.abs_diff(abaixo) < 90, "fora do centro na vertical: {acima} e {abaixo}");
    assert!(d.2 - d.0 > 800, "diagrama não cresceu: {d:?}");

    // Página 2: quatro linhas de texto em cima e o diagrama centralizado.
    let g = &telas[2];
    let texto = caixa(g, 100, 450).unwrap();
    assert!(texto.2 - texto.0 > 1236 * 85 / 100, "texto estreito: {texto:?}");
    let d = caixa(g, 520, 1500).unwrap();
    assert!(centro(d).abs_diff(618) < 12, "fora do centro na horizontal: {d:?}");

    let soma: usize = telas.iter().map(linhas).sum();
    // p1: cabeçalho, diagrama, legenda, 18 linhas, rodapé; p2: cabeçalho,
    // 4 linhas, diagrama, legenda, rodapé.
    assert_eq!(soma, 22 + 8, "linha perdida ou repetida");
}

/// Duas colunas, slide escuro, escaneado, em branco, comprida, girada,
/// recortada, tabela, anotações... Nada pode falhar nem sumir.
#[test]
fn estudo_aguenta_estruturas_variadas() {
    let dir = tempfile::tempdir().unwrap();
    let saida = dir.path().join("v.mobi");
    let r = converter(&Pedido::novo(&fixture("variados.pdf"), std::slice::from_ref(&saida), Tipo::Estudo))
    .unwrap();
    assert_eq!(r.paginas, 16);
    let imgs = imagens(&saida);
    // A última página está em branco, mas também conta.
    assert_eq!(imgs.len() - 1, r.telas);
    assert!(imgs.iter().rev().skip(1).all(|i| i.dimensions() == (1072, 1448)));
    let telas = |p: usize| r.origens.iter().filter(|o| o.pagina == p).map(|o| o.tela).max();
    // Colunas não são embaralhadas: a página sai inteira, com aviso.
    let avisadas: Vec<usize> = r.avisos.iter().filter(|a| a.inteira).map(|a| a.pagina).collect();
    assert_eq!(avisadas, [1, 2]);
    assert_eq!((telas(1), telas(2)), (Some(1), Some(2)));
    // Nenhum resto da gravação provisória.
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// Converte no modo livro e devolve o resultado, o arquivo e o HTML gerado.
fn livro(nome: &str, dir: &Path) -> (konverter::Resultado, std::path::PathBuf, String) {
    let saida = dir.join("livro.mobi");
    let html = dir.join("html");
    let r = converter(&Pedido {
        html: Some(&html),
        ..Pedido::novo(&fixture(nome), std::slice::from_ref(&saida), Tipo::Livro)
    })
    .unwrap();
    let mut partes: Vec<_> = std::fs::read_dir(&html)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with('c'))
        .collect();
    partes.sort();
    let texto = partes.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
    (r, saida, texto)
}

#[test]
fn livro_tem_texto_corrido_titulos_e_figuras() {
    let dir = tempfile::tempdir().unwrap();
    let (r, saida, html) = livro("livro.pdf", dir.path());
    assert!(r.avisos.is_empty(), "{:?}", r.avisos);
    // Palavras partidas no fim da linha voltam a ser uma só; "bem-estar" não.
    assert!(html.contains("quem quer comprar, e o preço"), "{html}");
    assert!(html.contains("bem-estar das pessoas"));
    // A frase atravessa a página, com o número impresso marcado no meio dela.
    assert!(html.contains("a frase é interrompida <span class=\"pag\">[2]</span> e retomada aqui"), "{html}");
    assert!(html.contains("<h1 id=\"t0\">1. Primeiro assunto</h1>") && html.contains("2. Segundo assunto</h1>"));
    assert!(!html.contains("Curso de Teste"), "o cabeçalho repetido não entra no texto");
    assert!(html.contains("class=\"leg\">Gráfico 1.1: Curva de demanda."));
    let quadro = html.split("class=\"quadro\"").nth(1).expect("quadro lateral");
    assert!(quadro.split("</div>").next().unwrap().contains("riqueza das nações."));
    // Diagrama, tabela e fração são imagens, com tudo o que é deles.
    assert_eq!(r.imagens, 3, "{html}");
    for dentro in ["Quantidade", "Violência", "56%", "variação da quantidade"] {
        assert!(!html.contains(dentro), "\"{dentro}\" devia estar só na imagem");
    }
    assert_eq!(html.matches("class=\"resp\"").count(), 1);
    // A conferência final acusa texto e imagem que não estão no arquivo.
    use konverter::arquivo::conferir_livro;
    assert!(conferir_livro(&saida, &["Assimtermina.".into()], &[]).is_ok());
    assert!(conferir_livro(&saida, &["Assimnãotermina.".into()], &[]).is_err());
    assert!(conferir_livro(&saida, &[], &[vec![0; 900]]).is_err());
}

#[test]
fn livro_le_duas_colunas_em_ordem_e_guarda_paginas_sem_texto() {
    let dir = tempfile::tempdir().unwrap();
    let (r, _, html) = livro("variados.pdf", dir.path());
    assert_eq!(r.paginas, 16);
    // Escaneadas (4 e 5) e deitada (8) saem inteiras, com aviso.
    assert_eq!(r.avisos.iter().filter(|a| a.inteira).map(|a| a.pagina).collect::<Vec<_>>(), [4, 5, 8]);
    let inicio = html.find("Artigo em duas colunas").expect("título");
    let esquerda = html.find("oferta turismo demanda").expect("coluna da esquerda");
    let direita = html.find("custo oferta serviço").expect("coluna da direita");
    assert!(inicio < esquerda && esquerda < direita);
}

#[test]
fn livro_recusa_o_que_nao_tem_texto() {
    let dir = tempfile::tempdir().unwrap();
    let saida = dir.path().join("x.mobi");
    let tentar = |entrada: &Path| {
        converter(&Pedido::novo(entrada, std::slice::from_ref(&saida), Tipo::Livro))
        .err()
        .expect("devia recusar")
        .to_string()
    };
    assert!(tentar(&fixture("contornos.pdf")).contains("estudo"));
    assert!(tentar(dir.path()).contains("só aceita PDF"));
    assert!(!saida.exists());
}

/// Arquivos de dentro de um EPUB.
fn dentro_do_epub(arquivo: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(fs::File::open(arquivo).unwrap()).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut dados = Vec::new();
            f.read_to_end(&mut dados).unwrap();
            (f.name().unwrap().into_owned(), dados)
        })
        .collect()
}

/// Erros que as regras de publicação do Kindle acusam no EPUB.
fn erros_do_epub(arquivo: &Path) -> Vec<String> {
    use kindling::{extracted::ExtractedEpub, validate};
    let epub = ExtractedEpub::from_epub_path(arquivo).unwrap();
    let r = validate::validate(&epub);
    r.findings.iter().filter(|f| f.level == validate::Level::Error).map(ToString::to_string).collect()
}

#[test]
fn livro_em_epub_tem_o_mesmo_conteudo_do_mobi() {
    let dir = tempfile::tempdir().unwrap();
    let saidas = [dir.path().join("l.epub"), dir.path().join("l.mobi")];
    let (html, previa) = (dir.path().join("html"), dir.path().join("previa"));
    converter(&Pedido {
        titulo: Some("Aulas & provas".into()),
        html: Some(&html),
        previa: Some(&previa),
        ..Pedido::novo(&fixture("livro.pdf"), &saidas, Tipo::Livro)
    })
    .unwrap();
    assert_eq!(erros_do_epub(&saidas[0]), Vec::<String>::new());
    let dados = fs::read(&saidas[0]).unwrap();
    assert_eq!(&dados[30..58], b"mimetypeapplication/epub+zip", "o tipo vem primeiro e sem compressão");
    let dentro = dentro_do_epub(&saidas[0]);
    assert!(String::from_utf8_lossy(&dentro["OEBPS/livro.opf"]).contains("<dc:title>Aulas &amp; provas</dc:title>"));
    for f in fs::read_dir(&html).unwrap().map(|f| f.unwrap().path()) {
        let nome = f.file_name().unwrap().to_string_lossy().into_owned();
        if nome.ends_with(".xhtml") {
            assert_eq!(dentro[&format!("OEBPS/{nome}")], fs::read(&f).unwrap());
        }
    }
    let previa = fs::read_to_string(previa.join("livro.html")).unwrap();
    assert!((1..=4).all(|n| previa.contains(&format!("id=\"pg{n}\""))), "{previa}");
}

#[test]
fn telas_em_epub_ocupam_a_tela_na_ordem_certa() {
    let dir = tempfile::tempdir().unwrap();
    let saidas = [dir.path().join("e.epub"), dir.path().join("e.mobi")];
    let r = converter(&Pedido::novo(&fixture("apostila.pdf"), &saidas, Tipo::Estudo)).unwrap();
    assert_eq!(erros_do_epub(&saidas[0]), Vec::<String>::new());
    let dentro = dentro_do_epub(&saidas[0]);
    let telas: Vec<&Vec<u8>> = dentro.iter().filter(|f| f.0.ends_with(".jpg")).map(|f| f.1).collect();
    let no_mobi = konverter::arquivo::telas(&saidas[1]).unwrap();
    assert_eq!(telas.len(), r.telas);
    assert!(telas.iter().zip(&no_mobi).all(|(a, b)| **a == *b));
    assert!(String::from_utf8_lossy(&dentro["OEBPS/t00001.xhtml"]).contains("width=1072, height=1448"));

    // Mangá: sem o arquivo do Kindle, lido da direita para a esquerda.
    let paginas = dir.path().join("paginas");
    fs::create_dir(&paginas).unwrap();
    for (i, cor) in [30u8, 120, 220].iter().enumerate() {
        image::RgbImage::from_fn(800, 1200, |x, y| image::Rgb([if (x + y) % 90 < 45 { *cor } else { 255 }; 3]))
            .save(paginas.join(format!("{i}.png")))
            .unwrap();
    }
    let manga = [dir.path().join("m.epub")];
    converter(&Pedido::novo(&paginas, &manga, Tipo::Manga)).unwrap();
    assert_eq!(erros_do_epub(&manga[0]), Vec::<String>::new());
    let dentro = dentro_do_epub(&manga[0]);
    assert_eq!(dentro.keys().filter(|n| n.ends_with(".jpg")).count(), 3);
    assert!(String::from_utf8_lossy(&dentro["OEBPS/livro.opf"]).contains("page-progression-direction=\"rtl\""));
}

#[test]
fn livro_deixa_como_imagem_a_pagina_escolhida_na_revisao() {
    let dir = tempfile::tempdir().unwrap();
    let (saidas, html) = ([dir.path().join("l.epub")], dir.path().join("html"));
    let r = converter(&Pedido {
        inteiras: &[2],
        html: Some(&html),
        ..Pedido::novo(&fixture("livro.pdf"), &saidas, Tipo::Livro)
    })
    .unwrap();
    let texto: String = fs::read_dir(&html)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.extension().is_some_and(|e| e == "xhtml"))
        .map(|f| fs::read_to_string(f).unwrap())
        .collect();
    assert!(!texto.contains("O mercado reúne") || !texto.contains("retomada aqui"), "{texto}");
    assert!(r.avisos.iter().all(|a| !a.inteira), "a escolha não é um aviso: {:?}", r.avisos);
}

#[test]
fn texto_embaralhado_nao_vira_livro() {
    let dir = tempfile::tempdir().unwrap();
    let saidas = [dir.path().join("x.epub")];
    let entrada = fixture("embaralhado.pdf");
    let erro = converter(&Pedido::novo(&entrada, &saidas, Tipo::Livro)).err().expect("devia recusar");
    assert!(erro.downcast_ref::<konverter::SemTexto>().is_some(), "{erro:#}");
    assert!(erro.to_string().contains("embaralhado"), "{erro:#}");
    let a = konverter::analise::analisar(&entrada).unwrap();
    assert_eq!((a.tipo, a.tem_texto, a.paginas), (Tipo::Estudo, false, 3));
    assert_eq!(konverter::analise::analisar(&fixture("livro.pdf")).unwrap().tipo, Tipo::Livro);
}

#[test]
fn livro_mantem_todas_as_questoes_de_uma_lista_de_exercicios() {
    // O enunciado se repete no topo de várias páginas, como um cabeçalho.
    let dir = tempfile::tempdir().unwrap();
    let (r, _, html) = livro("exercicios.pdf", dir.path());
    assert!(r.avisos.is_empty(), "{:?}", r.avisos);
    let mut resto = html.as_str();
    for n in 1..=30 {
        let onde = resto.find(&format!("<b>{n}.</b> (ENEM)")).unwrap_or_else(|| panic!("falta a questão {n}"));
        resto = &resto[onde + 1..];
    }
    assert_eq!(html.matches("Nenhuma das anteriores.").count(), 30);
}

#[test]
fn livro_reconhece_marcadores_de_lista_desenhados() {
    let dir = tempfile::tempdir().unwrap();
    let (r, _, html) = livro("listas.pdf", dir.path());
    assert!(r.avisos.is_empty(), "{:?}", r.avisos);
    // Três itens por capítulo, cada um inteiro.
    assert_eq!(html.matches("<p class=\"item\">• ").count(), 6, "{html}");
    assert!(!html.contains("class=\"quadro\""), "um marcador não é um quadro");
    // Um diagrama e uma tabela por capítulo; o rótulo de baixo vai com o diagrama.
    assert!(!html.contains("Impostos e subsídios"));
    assert_eq!(r.imagens, 4);
}

#[test]
fn pdf_corrompido_explica_o_que_fazer() {
    let dir = tempfile::tempdir().unwrap();
    let entrada = dir.path().join("ruim.pdf");
    let dados = fs::read(fixture("livro.pdf")).unwrap();
    fs::write(&entrada, &dados[..dados.len() / 3]).unwrap();
    let erro = konverter::analise::analisar(&entrada).err().expect("devia falhar").to_string();
    assert!(erro.contains("corrompido") && !erro.contains("Error"), "{erro}");
}

#[test]
fn livro_nao_deixa_molduras_partirem_as_frases() {
    let dir = tempfile::tempdir().unwrap();
    let (r, _, html) = livro("molduras.pdf", dir.path());
    assert!(r.avisos.is_empty(), "{:?}", r.avisos);
    // Moldura aberta, só com o traço de cima e o da esquerda.
    assert!(html.contains("por meio de crédito, comercial e bens.</p>"), "{html}");
    // Quadro alinhado só à direita.
    assert!(html.contains("no caso Itamaraty, há regras de embalagem e de origem; normas de saúde."), "{html}");
    // Os eixos de um gráfico têm a forma da moldura, e continuam com ele. O
    // esquema de caixas também é imagem, apesar das frases.
    assert_eq!(r.imagens, 2, "{html}");
    for dentro in ["Quantidade", "MERCADO COMUM", "Tarifa externa"] {
        assert!(!html.contains(dentro), "\"{dentro}\" devia estar só na imagem");
    }
}
