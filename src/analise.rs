//! Primeira olhada em um arquivo, para sugerir como convertê-lo.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{Result, bail};
use pdfium_render::prelude::PdfDocumentMetadataTagType;

use crate::{Tipo, entrada, livro, pdf};

pub struct Analise {
    pub tipo: Tipo,
    /// Zero quando só dá para saber abrindo o pacote inteiro.
    pub paginas: usize,
    pub titulo: String,
    pub autor: Option<String>,
    /// PDF com texto gravado suficiente para o modo livro.
    pub tem_texto: bool,
}

/// Nome do arquivo como título: "Economia_Vol1.pdf" vira "Economia Vol1".
fn titulo(caminho: &Path) -> String {
    let nome = if caminho.is_dir() { caminho.file_name() } else { caminho.file_stem() };
    let nome = nome.map_or_else(|| "Livro".into(), |s| s.to_string_lossy().replace('_', " "));
    nome.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Programas costumam gravar o nome do usuário do computador como autor.
fn autor(nome: String) -> Option<String> {
    let nome = nome.trim();
    let palavras = nome.split_whitespace().count();
    let letras = nome.chars().filter(|c| c.is_alphabetic()).count();
    (palavras >= 2 && nome.chars().count() <= 200 && letras * 10 >= nome.chars().count() * 7).then(|| nome.to_owned())
}

pub fn analisar(caminho: &Path) -> Result<Analise> {
    if !caminho.exists() {
        bail!("arquivo não encontrado: {}", caminho.display());
    }
    let titulo = titulo(caminho);
    if caminho.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return pdf::com_documento(caminho, |doc| {
            let paginas = doc.pages().len() as usize;
            if paginas == 0 {
                bail!("o PDF não tem páginas");
            }
            // Uma amostra espalhada pelo documento basta para sugerir.
            let quantas = paginas.min(24);
            let mut com_texto = 0;
            for k in 0..quantas {
                let pagina = doc.pages().get((k * paginas / quantas) as i32);
                com_texto += usize::from(pagina.is_ok_and(|p| livro::tem_texto(&p)));
            }
            let tem_texto = com_texto * 2 >= quantas;
            let autor = doc.metadata().get(PdfDocumentMetadataTagType::Author).and_then(|m| autor(m.value().to_owned()));
            let tipo = if tem_texto { Tipo::Livro } else { Tipo::Estudo };
            Ok(Analise { tipo, paginas, titulo, autor, tem_texto })
        });
    }
    if !caminho.is_dir() && !entrada::suportado(caminho) {
        bail!("este formato não é suportado; use PDF, CBZ, CBR, CB7, ZIP ou uma pasta de imagens");
    }
    let (mut paginas, mut tipo) = (0, Tipo::Manga);
    if let Ok(mut z) = File::open(caminho).map_err(Into::into).and_then(zip::ZipArchive::new) {
        let nomes: Vec<String> = z.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
        paginas = nomes.iter().filter(|n| entrada::eh_imagem(n)).count();
        if let Some(info) = nomes.iter().find(|n| n.to_lowercase().ends_with("comicinfo.xml")) {
            let mut xml = String::new();
            let lido = z.by_name(info).is_ok_and(|mut f| f.read_to_string(&mut xml).is_ok());
            if lido && xml.contains("<Manga>No</Manga>") {
                tipo = Tipo::Hq;
            }
        }
        // Tiras muito compridas são webtoon.
        let meio = nomes.iter().filter(|n| entrada::eh_imagem(n)).nth(paginas / 2);
        let mut dados = Vec::new();
        if let Some(nome) = meio
            && z.by_name(nome).is_ok_and(|mut f| f.read_to_end(&mut dados).is_ok())
            && let Ok(img) = image::load_from_memory(&dados)
            && img.height() > img.width() * 3
        {
            tipo = Tipo::Webtoon;
        }
    }
    Ok(Analise { tipo, paginas, titulo, autor: None, tem_texto: false })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn titulo_vem_do_nome_do_arquivo() {
        assert_eq!(titulo(Path::new("a/Economia e Turismo_Vol1.pdf")), "Economia e Turismo Vol1");
        assert_eq!(autor("Admin".into()), None);
        assert_eq!(autor("Maria da Silva".into()).as_deref(), Some("Maria da Silva"));
    }
}
