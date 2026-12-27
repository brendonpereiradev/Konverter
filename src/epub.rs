//! Empacota o livro em EPUB, o formato aceito pelo Send to Kindle.

use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const CONTEINER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/livro.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n";

pub fn escapar(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Data e hora de agora como o EPUB pede (`2026-12-26T14:03:00Z`).
pub fn agora() -> String {
    data(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

fn data(segundos: u64) -> String {
    // Dias desde 1970 para o calendário, com o ano começando em março.
    let z = segundos / 86_400 + 719_468;
    let (era, dia_era) = (z / 146_097, z % 146_097);
    let ano_era = (dia_era - dia_era / 1460 + dia_era / 36_524 - dia_era / 146_096) / 365;
    let dia_ano = dia_era - (365 * ano_era + ano_era / 4 - ano_era / 100);
    let m = (5 * dia_ano + 2) / 153;
    let dia = dia_ano - (153 * m + 2) / 5 + 1;
    let mes = if m < 10 { m + 3 } else { m - 9 };
    let ano = ano_era + era * 400 + u64::from(mes <= 2);
    let s = segundos % 86_400;
    format!("{ano:04}-{mes:02}-{dia:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// Grava o EPUB e o abre de novo para conferir cada arquivo de dentro.
fn gravar(saida: &Path, arquivos: &[(String, Vec<u8>)]) -> Result<()> {
    let mut z = ZipWriter::new(File::create(saida)?);
    // O tipo vem primeiro e sem compressão; é assim que o EPUB é reconhecido.
    let cru = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let comprimido = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    z.start_file("mimetype", cru)?;
    z.write_all(b"application/epub+zip")?;
    z.start_file("META-INF/container.xml", comprimido)?;
    z.write_all(CONTEINER.as_bytes())?;
    for (nome, dados) in arquivos {
        z.start_file(format!("OEBPS/{nome}"), if nome.ends_with(".jpg") { cru } else { comprimido })?;
        z.write_all(dados)?;
    }
    z.finish()?.sync_all()?;

    let mut z = ZipArchive::new(File::open(saida)?).context("o EPUB gerado não abre")?;
    for (nome, dados) in arquivos {
        let mut gravado = Vec::with_capacity(dados.len());
        z.by_name(&format!("OEBPS/{nome}"))
            .with_context(|| format!("{nome} não entrou no EPUB"))?
            .read_to_end(&mut gravado)?;
        ensure!(gravado == *dados, "{nome} ficou diferente no EPUB");
    }
    Ok(())
}

/// Empacota uma pasta com `livro.opf`, os capítulos e a pasta `img`.
pub fn de_pasta(pasta: &Path, saida: &Path) -> Result<()> {
    let mut arquivos = Vec::new();
    for sub in ["", "img"] {
        for f in fs::read_dir(pasta.join(sub))? {
            let f = f?;
            if f.file_type()?.is_file() {
                let nome = f.file_name().to_string_lossy().into_owned();
                let nome = if sub.is_empty() { nome } else { format!("{sub}/{nome}") };
                arquivos.push((nome, fs::read(f.path())?));
            }
        }
    }
    arquivos.sort();
    gravar(saida, &arquivos)
}

pub struct Telas<'a> {
    pub imagens: &'a [Vec<u8>],
    pub titulo: &'a str,
    pub autor: &'a str,
    /// Da direita para a esquerda, como nos mangás.
    pub invertido: bool,
}

/// Livro de telas prontas: uma imagem por página, em tela cheia.
pub fn de_telas(t: &Telas, saida: &Path) -> Result<()> {
    ensure!(!t.imagens.is_empty(), "nenhuma tela para gravar");
    let mut arquivos = Vec::new();
    let (mut manifesto, mut ordem) = (String::new(), String::new());
    let mut maior = (0, 0);
    let titulo = escapar(t.titulo);
    for (i, dados) in t.imagens.iter().enumerate() {
        let n = i + 1;
        let (l, a) = image::ImageReader::new(Cursor::new(dados))
            .with_guessed_format()?
            .into_dimensions()
            .with_context(|| format!("a tela {n} ficou ilegível"))?;
        maior = (maior.0.max(l), maior.1.max(a));
        arquivos.push((
            format!("t{n:05}.xhtml"),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\">\n<head><title>{titulo}</title><meta name=\"viewport\" content=\"width={l}, height={a}\"/><style>body{{margin:0;padding:0}}img{{display:block;width:{l}px;height:{a}px}}</style></head>\n<body><div><img src=\"img/t{n:05}.jpg\" alt=\"\"/></div></body>\n</html>\n"
            )
            .into_bytes(),
        ));
        arquivos.push((format!("img/t{n:05}.jpg"), dados.clone()));
        let capa = if i == 0 { " properties=\"cover-image\"" } else { "" };
        manifesto += &format!("<item id=\"t{n:05}\" href=\"t{n:05}.xhtml\" media-type=\"application/xhtml+xml\"/>\n<item id=\"i{n:05}\" href=\"img/t{n:05}.jpg\" media-type=\"image/jpeg\"{capa}/>\n");
        ordem += &format!("<itemref idref=\"t{n:05}\"/>\n");
    }
    arquivos.push((
        "nav.xhtml".into(),
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\">\n<head><title>{titulo}</title></head>\n<body><nav epub:type=\"toc\"><ol><li><a href=\"t00001.xhtml\">{titulo}</a></li></ol></nav></body>\n</html>\n").into_bytes(),
    ));
    let (sentido, escrita) = if t.invertido { ("rtl", "horizontal-rl") } else { ("ltr", "horizontal-lr") };
    arquivos.push((
        "livro.opf".into(),
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package version=\"3.0\" xmlns=\"http://www.idpf.org/2007/opf\" unique-identifier=\"uid\">\n<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n<dc:title>{titulo}</dc:title>\n<dc:creator>{}</dc:creator>\n<dc:language>pt-BR</dc:language>\n<dc:identifier id=\"uid\">konverter-{}</dc:identifier>\n<meta property=\"dcterms:modified\">{}</meta>\n<meta property=\"rendition:layout\">pre-paginated</meta>\n<meta property=\"rendition:orientation\">portrait</meta>\n<meta property=\"rendition:spread\">none</meta>\n<meta name=\"cover\" content=\"i00001\"/>\n<meta name=\"fixed-layout\" content=\"true\"/>\n<meta name=\"original-resolution\" content=\"{}x{}\"/>\n<meta name=\"primary-writing-mode\" content=\"{escrita}\"/>\n</metadata>\n<manifest>\n<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n{manifesto}</manifest>\n<spine page-progression-direction=\"{sentido}\">\n{ordem}</spine>\n</package>\n",
            escapar(t.autor),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
            agora(),
            maior.0,
            maior.1,
        )
        .into_bytes(),
    ));
    gravar(saida, &arquivos)
}

#[cfg(test)]
mod testes {
    #[test]
    fn data_no_formato_do_epub() {
        assert_eq!(super::data(0), "1970-01-01T00:00:00Z");
        assert_eq!(super::data(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(super::data(1_798_293_780), "2026-12-26T14:03:00Z");
    }
}
