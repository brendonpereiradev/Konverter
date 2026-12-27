//! Confere o arquivo do Kindle já pronto contra as telas que entraram nele.
//!
//! O gerador pula páginas que não consegue processar com só um aviso no
//! terminal; aqui isso vira erro.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use image::GrayImage;
use rayon::prelude::*;

/// Registros do PalmDB, na ordem.
fn registros(d: &[u8]) -> Result<Vec<&[u8]>> {
    ensure!(d.len() > 78 && &d[60..68] == b"BOOKMOBI", "o arquivo gerado não é um MOBI válido");
    let n = u16::from_be_bytes([d[76], d[77]]) as usize;
    let mut inicios = Vec::with_capacity(n + 1);
    for i in 0..n {
        let b = d.get(78 + i * 8..82 + i * 8).context("índice do arquivo incompleto")?;
        inicios.push(u32::from_be_bytes(b.try_into()?) as usize);
    }
    inicios.push(d.len());
    inicios.windows(2).map(|p| d.get(p[0]..p[1]).context("arquivo gerado incompleto")).collect()
}

/// Imagens JPEG guardadas no arquivo, na ordem.
fn imagens(d: &[u8]) -> Result<Vec<&[u8]>> {
    Ok(registros(d)?.into_iter().filter(|r| r.starts_with(&[0xff, 0xd8, 0xff])).collect())
}

fn diferenca(a: &GrayImage, b: &GrayImage) -> f32 {
    let (mut soma, mut n) = (0u64, 0u64);
    for (x, y) in a.as_raw().iter().zip(b.as_raw()).step_by(7) {
        soma += u64::from(x.abs_diff(*y));
        n += 1;
    }
    soma as f32 / n.max(1) as f32
}

/// Cada tela preparada tem de estar no arquivo, na mesma posição e igual.
pub fn conferir_telas(arquivo: &Path, pasta: &Path, telas: usize) -> Result<()> {
    let dados = fs::read(arquivo)?;
    let dentro = imagens(&dados)?;
    ensure!(dentro.len() >= telas, "o arquivo ficou com {} de {telas} telas", dentro.len());
    (0..telas).into_par_iter().try_for_each(|i| {
        let original = image::open(pasta.join(format!("{:05}.jpg", i + 1)))?.into_luma8();
        let gravada = image::load_from_memory(dentro[i])
            .with_context(|| format!("a tela {} ficou ilegível", i + 1))?
            .into_luma8();
        if original.dimensions() != gravada.dimensions() {
            bail!("a tela {} mudou de tamanho: {:?}", i + 1, gravada.dimensions());
        }
        let d = diferenca(&original, &gravada);
        if d > 1.0 {
            bail!("a tela {} ficou diferente do original (diferença {d:.1})", i + 1);
        }
        Ok(())
    })
}

/// Para quadrinhos: páginas podem ser divididas, mas nunca sumir.
pub fn conferir_quantidade(arquivo: &Path, paginas: usize) -> Result<()> {
    let dados = fs::read(arquivo)?;
    let n = imagens(&dados)?.len();
    // Além das páginas, há sempre a miniatura da capa.
    ensure!(n > paginas, "o arquivo ficou com {} de {paginas} páginas", n.saturating_sub(1));
    Ok(())
}

/// Desfaz a compressão PalmDOC de um registro de texto.
fn descomprimir(d: &[u8], saida: &mut Vec<u8>) -> Result<()> {
    let mut i = 0;
    while i < d.len() {
        let b = d[i];
        i += 1;
        match b {
            1..=8 => {
                saida.extend(d.get(i..i + b as usize).context("texto comprimido incompleto")?);
                i += b as usize;
            }
            0x80..=0xbf => {
                let par = u16::from_be_bytes([b, *d.get(i).context("texto comprimido incompleto")?]);
                i += 1;
                let (volta, n) = (((par >> 3) & 0x7ff) as usize, (par & 7) as usize + 3);
                let inicio = saida.len().checked_sub(volta).filter(|_| volta > 0).context("texto comprimido inválido")?;
                for k in 0..n {
                    saida.push(saida[inicio + k]);
                }
            }
            0xc0.. => saida.extend([b' ', b ^ 0x80]),
            _ => saida.push(b),
        }
    }
    Ok(())
}

/// Texto da versão KF8, a que o Kindle mostra.
fn texto_kf8(d: &[u8]) -> Result<String> {
    let r = registros(d)?;
    // No arquivo duplo, ela começa depois do marcador BOUNDARY.
    let ini = r.iter().position(|x| x.starts_with(b"BOUNDARY")).map_or(0, |p| p + 1);
    let cab = r.get(ini).filter(|c| c.len() > 244).context("arquivo gerado sem cabeçalho")?;
    let u16_em = |i: usize| u16::from_be_bytes([cab[i], cab[i + 1]]);
    let (compressao, quantos, extras) = (u16_em(0), u16_em(8) as usize, u16_em(242));
    let mut bruto = Vec::new();
    for reg in r.get(ini + 1..=ini + quantos).context("texto incompleto no arquivo")? {
        // Cada registro pode terminar com dados que não são texto.
        let mut fim = reg.len();
        for _ in 0..(extras >> 1).count_ones() {
            let mut n = 0usize;
            for (k, b) in reg[..fim].iter().rev().take(4).enumerate() {
                n |= ((b & 0x7f) as usize) << (7 * k);
                if b & 0x80 != 0 {
                    break;
                }
            }
            fim = fim.checked_sub(n).context("registro de texto inválido")?;
        }
        if extras & 1 != 0 && fim > 0 {
            fim = fim.saturating_sub((reg[fim - 1] & 3) as usize + 1);
        }
        match compressao {
            1 => bruto.extend(&reg[..fim]),
            2 => {
                let mut parte = Vec::new();
                descomprimir(&reg[..fim], &mut parte)?;
                bruto.extend(parte);
            }
            c => bail!("compressão de texto desconhecida: {c}"),
        }
    }
    Ok(String::from_utf8_lossy(&bruto).into_owned())
}

/// Imagens na ordem em que o livro as mostra. A miniatura da capa, que também
/// fica no arquivo, não aparece em página nenhuma e não vem.
pub fn telas(arquivo: &Path) -> Result<Vec<Vec<u8>>> {
    let dados = fs::read(arquivo)?;
    let r = registros(&dados)?;
    let texto = texto_kf8(&dados)?;
    let cab = r.first().filter(|c| c.len() > 112).context("arquivo gerado sem cabeçalho")?;
    let primeira = u32::from_be_bytes(cab[108..112].try_into()?) as usize;
    let mut saida = Vec::new();
    for pedaco in texto.split("<img").skip(1) {
        let etiqueta = pedaco.split('>').next().unwrap_or_default();
        let Some(numero) = etiqueta.split("kindle:embed:").nth(1).and_then(|n| n.get(..4)) else { continue };
        let numero = usize::from_str_radix(numero, 32).context("referência de imagem inválida")?;
        let dados = r
            .get(primeira + numero - 1)
            .filter(|d| d.starts_with(&[0xff, 0xd8, 0xff]))
            .context("o livro aponta para uma imagem que não existe")?;
        saida.push(dados.to_vec());
    }
    Ok(saida)
}

/// O texto de cada capítulo e todas as imagens têm de estar no arquivo pronto.
pub fn conferir_livro(arquivo: &Path, textos: &[String], figuras: &[Vec<u8>]) -> Result<()> {
    let dados = fs::read(arquivo)?;
    let texto = crate::livro::visivel(&texto_kf8(&dados)?);
    let mut resto = texto.as_str();
    for (i, t) in textos.iter().enumerate() {
        let onde = resto.find(t.as_str()).with_context(|| format!("o texto da parte {} ficou diferente", i + 1))?;
        resto = &resto[onde + t.len()..];
    }
    let dentro = imagens(&dados)?;
    // O gerador só mexe no começo do cabeçalho do JPEG.
    for (i, f) in figuras.iter().enumerate() {
        ensure!(
            dentro.iter().any(|d| d.len() == f.len() && d[20..] == f[20..]),
            "a figura {} não está no arquivo ou ficou diferente",
            i + 1
        );
    }
    Ok(())
}
