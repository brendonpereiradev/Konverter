//! Núcleo do Konverter: entrada -> páginas -> arquivo do Kindle.

pub mod analise;
pub mod arquivo;
pub mod entrada;
pub mod epub;
pub mod jpeg;
pub mod livro;
pub mod pdf;
pub mod tela;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use kindling::comic::{ComicOptions, DeviceProfile, build_comic_with_options, get_profile, valid_device_names};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Tipo {
    /// Apostilas, slides e livros em PDF: preserva a página inteira.
    Estudo,
    /// PDF como livro comum: letra ajustável, com diagramas em imagem.
    Livro,
    /// Leitura da direita para a esquerda.
    Manga,
    /// Leitura da esquerda para a direita.
    Hq,
    /// Tira vertical contínua.
    Webtoon,
}

/// Recebe a etapa, quanto já foi e o total (zero quando não dá para saber).
pub type Andamento<'a> = &'a (dyn Fn(&str, usize, usize) + Sync);

pub struct Pedido<'a> {
    pub entrada: &'a Path,
    /// Um arquivo por formato: .mobi, .azw3 ou .epub.
    pub saidas: &'a [PathBuf],
    pub tipo: Tipo,
    pub aparelho: &'a str,
    pub titulo: Option<String>,
    pub autor: Option<String>,
    /// No modo estudo, mantém cada página do PDF em uma única tela.
    pub pagina_inteira: bool,
    /// No modo livro, páginas (a partir de 1) que vão inteiras, como imagem.
    pub inteiras: &'a [usize],
    /// No modo livro, guarda aqui uma cópia do texto em HTML.
    pub html: Option<&'a Path>,
    /// Guarda aqui o livro em um HTML só, para mostrar antes de enviar.
    pub previa: Option<&'a Path>,
    pub andamento: Andamento<'a>,
}

impl<'a> Pedido<'a> {
    pub fn novo(entrada: &'a Path, saidas: &'a [PathBuf], tipo: Tipo) -> Self {
        Pedido {
            entrada,
            saidas,
            tipo,
            aparelho: "basic",
            titulo: None,
            autor: None,
            pagina_inteira: false,
            inteiras: &[],
            html: None,
            previa: None,
            andamento: &|_, _, _| {},
        }
    }

    fn titulo(&self) -> String {
        self.titulo.clone().unwrap_or_else(|| {
            self.entrada.file_stem().map_or_else(|| "Livro".into(), |s| s.to_string_lossy().into_owned())
        })
    }

    fn autor(&self) -> &str {
        self.autor.as_deref().unwrap_or("Desconhecido")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Formato {
    /// Formato duplo, para copiar por cabo com a capa na biblioteca.
    Mobi,
    Azw3,
    /// Para o Send to Kindle.
    Epub,
}

impl Formato {
    fn de(saida: &Path) -> Result<Formato> {
        let e = saida.extension().map(|e| e.to_string_lossy().to_lowercase());
        match e.as_deref() {
            Some("mobi") => Ok(Formato::Mobi),
            Some("azw3") => Ok(Formato::Azw3),
            Some("epub") => Ok(Formato::Epub),
            _ => bail!("a saída precisa terminar em .epub, .mobi ou .azw3"),
        }
    }
}

/// O PDF não tem texto que dê para usar no modo livro.
#[derive(Debug)]
pub struct SemTexto(pub String);

impl std::fmt::Display for SemTexto {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SemTexto {}

pub struct Resultado {
    pub paginas: usize,
    /// Telas geradas a partir de um PDF de estudo; zero nos outros casos.
    pub telas: usize,
    /// Figuras, tabelas e fórmulas do modo livro.
    pub imagens: usize,
    /// Só para PDF no modo estudo.
    pub origens: Vec<pdf::Origem>,
    /// Páginas completas, mas que não saíram do jeito ideal.
    pub avisos: Vec<pdf::Aviso>,
}

fn opcoes(tipo: Tipo) -> ComicOptions {
    let mut o = ComicOptions::default();
    match tipo {
        // Nada de dividir slides, apagar rodapés ou mexer no contraste:
        // em material de estudo, tudo isso pode ser conteúdo.
        Tipo::Estudo => {
            o.split = false;
            // O corte do kindling tolera "sujeira" e come rodapés e bordas de
            // letras; o módulo `tela` já entrega o PDF no tamanho certo.
            o.crop = 0;
            o.enhance = false;
            o.panel_view = false;
            o.jpeg_quality = 90;
        }
        Tipo::Manga => o.rtl = true,
        Tipo::Hq | Tipo::Livro => {}
        Tipo::Webtoon => o.webtoon = true,
    }
    o
}

pub fn converter(p: &Pedido) -> Result<Resultado> {
    let perfil = get_profile(p.aparelho).ok_or_else(|| {
        anyhow!("aparelho desconhecido: {} (opções: {})", p.aparelho, valid_device_names())
    })?;
    if p.saidas.is_empty() {
        bail!("falta dizer onde gravar o livro");
    }
    // Só viram os arquivos finais depois de conferidos: uma falha não deixa um
    // livro incompleto nem apaga uma conversão anterior.
    let mut parciais = Vec::new();
    for saida in p.saidas {
        let formato = Formato::de(saida)?;
        if let Some(pasta) = saida.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(pasta)?;
        }
        let ext = saida.extension().unwrap_or_default().to_string_lossy();
        parciais.push((formato, saida.with_extension(format!("parcial.{ext}"))));
    }
    let feito = if p.tipo == Tipo::Livro {
        livro::gerar(p, &parciais, perfil.grayscale)
    } else {
        gerar_telas(p, &parciais, &perfil)
    };
    let feito = feito.and_then(|r| {
        for ((_, parcial), saida) in parciais.iter().zip(p.saidas) {
            fs::rename(parcial, saida)?;
        }
        Ok(r)
    });
    if feito.is_err() {
        for (_, parcial) in &parciais {
            let _ = fs::remove_file(parcial);
        }
    }
    feito
}

/// Gera arquivos de telas prontas, já conferidos.
fn gerar_telas(p: &Pedido, parciais: &[(Formato, PathBuf)], perfil: &DeviceProfile) -> Result<Resultado> {
    let paginas = tempfile::tempdir()?;
    let modo = match p.tipo {
        Tipo::Estudo => pdf::Modo::Estudo { pagina_inteira: p.pagina_inteira, cinza: perfil.grayscale },
        _ => pdf::Modo::Quadrinho,
    };
    let lido = entrada::preparar(p.entrada, paginas.path(), perfil.width, perfil.height, modo, p.andamento)?;
    if lido.paginas == 0 {
        bail!("nenhuma página encontrada em {}", p.entrada.display());
    }
    let mut o = opcoes(p.tipo);
    o.title_override = p.titulo.clone().or_else(|| {
        let sem_info = !paginas.path().join("ComicInfo.xml").exists();
        sem_info.then(|| p.titulo())
    });
    // As telas de PDF já chegam prontas: qualquer tratamento só estragaria.
    o.no_optimize = lido.telas > 0;
    o.author_override = p.autor.clone();
    // O EPUB leva as mesmas telas do arquivo do Kindle, já tratadas.
    let provisorio = tempfile::tempdir()?;
    let mut do_kindle: Vec<(bool, PathBuf)> =
        parciais.iter().filter(|f| f.0 != Formato::Epub).map(|f| (f.0 == Formato::Azw3, f.1.clone())).collect();
    if do_kindle.is_empty() {
        do_kindle.push((true, provisorio.path().join("telas.azw3")));
    }
    (p.andamento)("Montando o livro", 0, 0);
    for (so_kf8, parcial) in &do_kindle {
        o.kf8_only = *so_kf8;
        build_comic_with_options(paginas.path(), parcial, perfil, &o)
            .map_err(|e| anyhow!("falha ao gerar o arquivo do Kindle: {e}"))?;
        (p.andamento)("Conferindo o livro pronto", 0, 0);
        match (lido.telas, p.tipo) {
            (1.., _) => arquivo::conferir_telas(parcial, paginas.path(), lido.telas)?,
            // As tiras de webtoon são unidas e cortadas de novo.
            (0, Tipo::Webtoon) => {}
            (0, _) => arquivo::conferir_quantidade(parcial, lido.paginas)?,
        }
    }
    let epubs: Vec<&PathBuf> = parciais.iter().filter(|f| f.0 == Formato::Epub).map(|f| &f.1).collect();
    if !epubs.is_empty() || p.previa.is_some() {
        let telas = arquivo::telas(&do_kindle[0].1)?;
        let esperadas = if lido.telas > 0 { lido.telas } else { lido.paginas };
        let certo = match p.tipo {
            _ if lido.telas > 0 => telas.len() == esperadas,
            Tipo::Webtoon => !telas.is_empty(),
            _ => telas.len() >= esperadas,
        };
        if !certo {
            bail!("o livro ficou com {} de {esperadas} telas", telas.len());
        }
        let titulo = o.title_override.clone().unwrap_or_else(|| p.titulo());
        let invertido = p.tipo == Tipo::Manga;
        for saida in epubs {
            epub::de_telas(&epub::Telas { imagens: &telas, titulo: &titulo, autor: p.autor(), invertido }, saida)?;
        }
        if let Some(pasta) = p.previa {
            previa_de_telas(pasta, &telas, &lido.origens)?;
        }
    }
    Ok(Resultado {
        paginas: lido.paginas,
        telas: lido.telas,
        imagens: 0,
        origens: lido.origens,
        avisos: lido.avisos,
    })
}

fn previa_de_telas(pasta: &Path, telas: &[Vec<u8>], origens: &[pdf::Origem]) -> Result<()> {
    fs::create_dir_all(pasta.join("img"))?;
    let mut corpo = String::new();
    let mut ultima = 0;
    for (i, dados) in telas.iter().enumerate() {
        let n = i + 1;
        fs::write(pasta.join(format!("img/t{n:05}.jpg")), dados)?;
        // Cada página do PDF tem uma âncora na primeira tela em que aparece.
        for o in origens.iter().filter(|o| o.tela == n) {
            if o.pagina > ultima {
                ultima = o.pagina;
                corpo += &format!("<a id=\"pg{ultima}\"></a>");
            }
        }
        corpo += &format!("<img class=\"tela\" loading=\"lazy\" src=\"img/t{n:05}.jpg\" alt=\"\"/>\n");
    }
    fs::write(
        pasta.join("livro.html"),
        format!("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Prévia</title></head>\n<body class=\"telas\">\n{corpo}</body></html>\n"),
    )?;
    Ok(())
}
