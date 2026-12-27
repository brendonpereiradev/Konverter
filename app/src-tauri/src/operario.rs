//! O trabalho pesado roda em outro processo, com este mesmo executável.
//!
//! Se um PDF defeituoso derrubar a leitura, a janela continua aberta e diz o
//! que houve. Também é assim que uma conversão pode ser cancelada na hora.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use konverter::{Pedido, SemTexto, Tipo, analise, converter, pdf};
use serde::{Deserialize, Serialize};

/// Começo das linhas que são recados, e não conversa das bibliotecas.
pub const RECADO: &str = "@konverter@";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TipoDoLivro {
    Livro,
    Estudo,
    Manga,
    Hq,
    Webtoon,
}

impl From<TipoDoLivro> for Tipo {
    fn from(t: TipoDoLivro) -> Tipo {
        match t {
            TipoDoLivro::Livro => Tipo::Livro,
            TipoDoLivro::Estudo => Tipo::Estudo,
            TipoDoLivro::Manga => Tipo::Manga,
            TipoDoLivro::Hq => Tipo::Hq,
            TipoDoLivro::Webtoon => Tipo::Webtoon,
        }
    }
}

impl From<Tipo> for TipoDoLivro {
    fn from(t: Tipo) -> TipoDoLivro {
        match t {
            Tipo::Livro => TipoDoLivro::Livro,
            Tipo::Estudo => TipoDoLivro::Estudo,
            Tipo::Manga => TipoDoLivro::Manga,
            Tipo::Hq => TipoDoLivro::Hq,
            Tipo::Webtoon => TipoDoLivro::Webtoon,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Encomenda {
    pub caminho: PathBuf,
    pub tipo: TipoDoLivro,
    pub titulo: String,
    pub autor: String,
    pub aparelho: String,
    pub inteiras: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Aviso {
    pub pagina: usize,
    pub motivo: String,
    pub inteira: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feito {
    pub paginas: usize,
    pub telas: usize,
    pub imagens: usize,
    pub avisos: Vec<Aviso>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Olhada {
    pub tipo: TipoDoLivro,
    pub paginas: usize,
    pub titulo: String,
    pub autor: String,
    pub tem_texto: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Recado {
    #[serde(rename_all = "camelCase")]
    Andamento { etapa: String, feito: usize, total: usize },
    Convertido(Feito),
    Olhado(Olhada),
    Desenhado,
    #[serde(rename_all = "camelCase")]
    Falha { mensagem: String, sem_texto: bool },
}

fn avisar(r: &Recado) {
    println!("\n{RECADO}{}", serde_json::to_string(r).expect("recado sempre vira JSON"));
}

fn trabalhar(args: &[String]) -> Result<Recado> {
    let arg = |i: usize| args.get(i).context("faltou um argumento");
    match arg(0)?.as_str() {
        "--converter" => {
            let pasta = Path::new(arg(1)?);
            let e: Encomenda = serde_json::from_slice(&std::fs::read(pasta.join("encomenda.json"))?)?;
            let saidas = [pasta.join("livro.epub"), pasta.join("livro.mobi")];
            let r = converter(&Pedido {
                aparelho: &e.aparelho,
                titulo: Some(e.titulo.trim().to_owned()).filter(|t| !t.is_empty()),
                autor: Some(e.autor.trim().to_owned()).filter(|t| !t.is_empty()),
                inteiras: &e.inteiras,
                previa: Some(&pasta.join("previa")),
                andamento: &|etapa, feito, total| {
                    avisar(&Recado::Andamento { etapa: etapa.to_owned(), feito, total });
                },
                ..Pedido::novo(&e.caminho, &saidas, e.tipo.into())
            })?;
            let avisos = r.avisos.into_iter().map(|a| Aviso { pagina: a.pagina, motivo: a.motivo, inteira: a.inteira });
            Ok(Recado::Convertido(Feito {
                paginas: r.paginas,
                telas: r.telas,
                imagens: r.imagens,
                avisos: avisos.collect(),
            }))
        }
        "--olhar" => {
            let a = analise::analisar(Path::new(arg(1)?))?;
            Ok(Recado::Olhado(Olhada {
                tipo: a.tipo.into(),
                paginas: a.paginas,
                titulo: a.titulo,
                autor: a.autor.unwrap_or_default(),
                tem_texto: a.tem_texto,
            }))
        }
        "--desenhar" => {
            pdf::imagem_da_pagina(Path::new(arg(1)?), arg(2)?.parse()?, 1100, Path::new(arg(3)?))?;
            Ok(Recado::Desenhado)
        }
        outro => bail!("tarefa desconhecida: {outro}"),
    }
}

/// Se o programa foi chamado como operário, trabalha e devolve `true`.
pub fn atender() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.first().is_some_and(|a| ["--converter", "--olhar", "--desenhar"].contains(&a.as_str())) {
        return false;
    }
    avisar(&trabalhar(&args).unwrap_or_else(|e| Recado::Falha {
        mensagem: format!("{e:#}"),
        sem_texto: e.downcast_ref::<SemTexto>().is_some(),
    }));
    true
}
