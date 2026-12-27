use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use konverter::{Pedido, Tipo, converter};

/// Converte mangás, HQs, webtoons e PDFs para o Kindle.
#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// PDF, CBZ, CBR, CB7, ZIP ou pasta de imagens
    entrada: PathBuf,
    /// Tipo de conteúdo
    #[arg(short, long, value_enum)]
    tipo: Tipo,
    /// Modelo do Kindle, por exemplo: basic (11ª geração), paperwhite, kpw5, kpw6, scribe, colorsoft
    #[arg(short, long, default_value = "basic")]
    aparelho: String,
    /// Arquivo de saída: .epub (Send to Kindle), .mobi ou .azw3 (cabo). Pode
    /// repetir; padrão: ao lado da entrada, em .epub
    #[arg(short, long)]
    saida: Vec<PathBuf>,
    #[arg(long)]
    titulo: Option<String>,
    #[arg(long)]
    autor: Option<String>,
    /// No modo estudo, uma tela por página do PDF (letra menor)
    #[arg(long)]
    pagina_inteira: bool,
    /// No modo livro, páginas que vão inteiras, como imagem (ex.: 12,57)
    #[arg(long, value_delimiter = ',')]
    inteiras: Vec<usize>,
    /// Grava de onde veio cada pedaço de tela (conferência)
    #[arg(long, hide = true)]
    mapa: Option<PathBuf>,
    /// No modo livro, guarda uma cópia em HTML nesta pasta (conferência)
    #[arg(long, hide = true)]
    html: Option<PathBuf>,
    /// Guarda o livro em um HTML só nesta pasta
    #[arg(long, hide = true)]
    previa: Option<PathBuf>,
}

fn main() -> Result<()> {
    let a = Args::parse();
    let saidas = if a.saida.is_empty() { vec![a.entrada.with_extension("epub")] } else { a.saida };
    let r = converter(&Pedido {
        entrada: &a.entrada,
        saidas: &saidas,
        tipo: a.tipo,
        aparelho: &a.aparelho,
        titulo: a.titulo,
        autor: a.autor,
        pagina_inteira: a.pagina_inteira,
        html: a.html.as_deref(),
        previa: a.previa.as_deref(),
        inteiras: &a.inteiras,
        andamento: &|_, _, _| {},
    })?;
    if let Some(caminho) = a.mapa {
        let linhas: String = r
            .origens
            .iter()
            .map(|o| {
                let ([x0, y0, x1, y1], (dx, dy)) = (o.recorte.origem, o.recorte.destino);
                format!("{} {} {} {x0} {y0} {x1} {y1} {dx} {dy}\n", o.pagina, o.tela, o.escala)
            })
            .collect();
        std::fs::write(caminho, linhas)?;
    }
    print!("Pronto: {} páginas", r.paginas);
    if r.telas > 0 {
        print!(" em {} telas", r.telas);
    }
    if r.imagens > 0 {
        print!(" com {} imagens", r.imagens);
    }
    println!();
    for s in &saidas {
        println!("  {}", s.display());
    }
    for a in &r.avisos {
        if !a.inteira {
            println!("Vale olhar, página {}: {}", a.pagina, a.motivo);
            continue;
        }
        let como = if a.inteira { "saiu inteira, como imagem: " } else { "" };
        println!("Aviso, página {}: {como}{}", a.pagina, a.motivo);
    }
    Ok(())
}
