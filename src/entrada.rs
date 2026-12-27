//! Lê qualquer formato de entrada e grava as páginas numeradas em uma pasta.
//!
//! Regra central: nenhuma página pode sumir em silêncio. Se uma imagem não
//! abre, a conversão falha e diz qual foi.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::Andamento;
use crate::pdf::{self, Leitura, Modo};

const IMAGENS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp"];

fn extensao(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub(crate) fn eh_imagem(nome: &str) -> bool {
    let p = Path::new(nome);
    let oculto = nome.contains("__MACOSX")
        || p.file_name()
            .is_none_or(|n| n.to_string_lossy().starts_with('.'));
    !oculto && IMAGENS.contains(&extensao(p).as_str())
}

pub(crate) fn suportado(p: &Path) -> bool {
    matches!(extensao(p).as_str(), "pdf" | "cbz" | "zip" | "cb7" | "7z" | "cbr" | "rar" | "cbt" | "tar")
}

/// Grava as páginas de `entrada` em `destino` numeradas em ordem.
///
/// `modo` só vale para PDF, o único formato que informa origens e avisos.
pub fn preparar(
    entrada: &Path,
    destino: &Path,
    largura: u32,
    altura: u32,
    modo: Modo,
    andamento: Andamento,
) -> Result<Leitura> {
    if !entrada.exists() {
        bail!("arquivo não encontrado: {}", entrada.display());
    }
    if entrada.is_dir() {
        return Ok(Leitura { paginas: de_pasta(entrada, destino)?, ..Default::default() });
    }
    let paginas = match extensao(entrada).as_str() {
        "pdf" => return pdf::renderizar(entrada, destino, largura, altura, modo, andamento),
        "cbz" | "zip" => de_zip(entrada, destino),
        "cb7" | "7z" => de_7z(entrada, destino),
        "cbr" | "rar" | "cbt" | "tar" => de_outros_pacotes(entrada, destino),
        outro => bail!("formato ainda não suportado: .{outro}"),
    }?;
    Ok(Leitura { paginas, ..Default::default() })
}

fn gravar(dados: &[u8], origem: &str, destino: &Path, indice: usize) -> Result<()> {
    let formato = image::guess_format(dados)
        .with_context(|| format!("a página {origem} não é uma imagem válida"))?;
    image::load_from_memory_with_format(dados, formato)
        .with_context(|| format!("a página {origem} está corrompida"))?;
    let ext = formato.extensions_str()[0];
    fs::write(destino.join(format!("{indice:05}.{ext}")), dados)?;
    Ok(())
}

fn de_zip(entrada: &Path, destino: &Path) -> Result<usize> {
    let mut zip = zip::ZipArchive::new(File::open(entrada)?)
        .with_context(|| format!("{} não é um CBZ/ZIP válido", entrada.display()))?;
    let mut nomes = zip
        .file_names()
        .map(|n| n.map(|n| n.into_owned()))
        .collect::<Result<Vec<String>, _>>()
        .context("o ZIP tem nomes de arquivo inválidos")?;
    if let Some(info) = nomes
        .iter()
        .find(|n| n.to_lowercase().ends_with("comicinfo.xml"))
    {
        let mut xml = Vec::new();
        zip.by_name(info)?.read_to_end(&mut xml)?;
        fs::write(destino.join("ComicInfo.xml"), xml)?;
    }
    nomes.retain(|n| eh_imagem(n));
    nomes.sort_by(|a, b| natord::compare_ignore_case(a, b));
    for (i, nome) in nomes.iter().enumerate() {
        let mut dados = Vec::new();
        zip.by_name(nome)?
            .read_to_end(&mut dados)
            .with_context(|| format!("falha ao ler {nome}"))?;
        gravar(&dados, nome, destino, i + 1)?;
    }
    Ok(nomes.len())
}

fn listar(pasta: &Path, achados: &mut Vec<PathBuf>) -> Result<()> {
    for item in fs::read_dir(pasta)? {
        let item = item?;
        let tipo = item.file_type()?;
        // Links simbólicos ficam de fora: um pacote poderia apontar para fora.
        if tipo.is_dir() {
            listar(&item.path(), achados)?;
        } else if tipo.is_file() {
            achados.push(item.path());
        }
    }
    Ok(())
}

fn de_pasta(entrada: &Path, destino: &Path) -> Result<usize> {
    let mut arquivos = Vec::new();
    listar(entrada, &mut arquivos)?;
    let mut paginas: Vec<(String, PathBuf)> = Vec::new();
    for a in arquivos {
        let nome = a.strip_prefix(entrada)?.to_string_lossy().replace('\\', "/");
        if nome.to_lowercase().ends_with("comicinfo.xml") {
            fs::copy(&a, destino.join("ComicInfo.xml"))?;
        } else if eh_imagem(&nome) {
            paginas.push((nome, a));
        }
    }
    gravar_em_ordem(paginas, destino)
}

/// O `tar.exe` do Windows não lê LZMA, a compressão padrão do 7-Zip.
///
/// Os nomes de dentro do pacote nunca viram caminhos no disco; servem só para
/// ordenar as páginas.
fn de_7z(entrada: &Path, destino: &Path) -> Result<usize> {
    let temp = tempfile::tempdir()?;
    let mut leitor =
        sevenz_rust2::ArchiveReader::open(entrada, sevenz_rust2::Password::empty())
            .with_context(|| format!("não foi possível abrir {}", entrada.display()))?;
    let mut paginas: Vec<(String, PathBuf)> = Vec::new();
    leitor
        .for_each_entries(|item, dados| {
            let nome = item.name().replace('\\', "/");
            if item.is_directory() {
                return Ok(true);
            }
            // Em pacotes sólidos, pular um item sem lê-lo desalinha os próximos.
            let mut bytes = Vec::new();
            dados.read_to_end(&mut bytes)?;
            if nome.to_lowercase().ends_with("comicinfo.xml") {
                fs::write(destino.join("ComicInfo.xml"), bytes)?;
            } else if eh_imagem(&nome) {
                let caminho = temp.path().join(paginas.len().to_string());
                fs::write(&caminho, bytes)?;
                paginas.push((nome, caminho));
            }
            Ok(true)
        })
        .with_context(|| format!("falha ao ler {}", entrada.display()))?;
    gravar_em_ordem(paginas, destino)
}

fn gravar_em_ordem(mut paginas: Vec<(String, PathBuf)>, destino: &Path) -> Result<usize> {
    paginas.sort_by(|a, b| natord::compare_ignore_case(&a.0, &b.0));
    for (i, (nome, caminho)) in paginas.iter().enumerate() {
        gravar(&fs::read(caminho)?, nome, destino, i + 1)?;
    }
    Ok(paginas.len())
}

/// RAR e tar: usa o libarchive, que já vem no Windows 10+ como `tar.exe`.
fn de_outros_pacotes(entrada: &Path, destino: &Path) -> Result<usize> {
    let programa = if cfg!(windows) {
        let raiz = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        PathBuf::from(raiz).join(r"System32\tar.exe")
    } else {
        PathBuf::from("bsdtar")
    };
    let temp = tempfile::tempdir()?;
    let saida = Command::new(&programa)
        .arg("-xf")
        .arg(fs::canonicalize(entrada)?)
        .arg("-C")
        .arg(temp.path())
        .output()
        .with_context(|| format!("não foi possível executar {}", programa.display()))?;
    if !saida.status.success() {
        bail!(
            "não foi possível abrir {}: {}",
            entrada.display(),
            String::from_utf8_lossy(&saida.stderr).trim()
        );
    }
    de_pasta(temp.path(), destino)
}
