//! Compressão das telas de estudo.
//!
//! O leitor do Kindle fecha em imagens acima de 128 KB. O gerador resolve
//! isso baixando muito a qualidade e, em páginas densas, cortando a resolução
//! pela metade. Aqui cada tela sai com a maior qualidade que couber e sempre
//! no tamanho original.

use anyhow::{Result, ensure};
use image::imageops::{FilterType, resize};
use image::{GrayImage, RgbImage};

/// Um pouco abaixo de 128 KB: o gerador ainda ajusta o cabeçalho da imagem.
const LIMITE: usize = 127 * 1024;
const QUALIDADE_MAXIMA: u8 = 92;
/// Abaixo disto a sujeira em volta das letras incomoda mais do que suavizar.
const QUALIDADE_MINIMA: u8 = 30;

pub struct Comprimida {
    pub dados: Vec<u8>,
    /// A página era densa demais e perdeu um pouco de nitidez para caber.
    pub suavizada: bool,
}

fn codificar(pixels: &[u8], l: u32, a: u32, cinza: bool, qualidade: u8) -> Result<Vec<u8>> {
    use mozjpeg::{ColorSpace, Compress};
    let mut c = Compress::new(if cinza { ColorSpace::JCS_GRAYSCALE } else { ColorSpace::JCS_RGB });
    if cinza {
        c.set_color_space(ColorSpace::JCS_GRAYSCALE);
    }
    c.set_size(l as usize, a as usize);
    c.set_quality(f32::from(qualidade));
    c.set_optimize_coding(true);
    let mut c = c.start_compress(Vec::new())?;
    c.write_scanlines(pixels)?;
    Ok(c.finish()?)
}

/// Maior qualidade que cabe no limite.
fn melhor(pixels: &[u8], l: u32, a: u32, cinza: bool) -> Result<Option<Vec<u8>>> {
    let topo = codificar(pixels, l, a, cinza, QUALIDADE_MAXIMA)?;
    if topo.len() <= LIMITE {
        return Ok(Some(topo));
    }
    let minimo = codificar(pixels, l, a, cinza, QUALIDADE_MINIMA)?;
    if minimo.len() > LIMITE {
        return Ok(None);
    }
    let mut achado = Some(minimo);
    let (mut baixo, mut alto) = (QUALIDADE_MINIMA + 1, QUALIDADE_MAXIMA - 1);
    while baixo <= alto {
        let q = (baixo + alto) / 2;
        let dados = codificar(pixels, l, a, cinza, q)?;
        if dados.len() <= LIMITE {
            // Já encostou no limite: o que falta não se percebe.
            let basta = dados.len() > LIMITE * 95 / 100;
            achado = Some(dados);
            if basta {
                break;
            }
            baixo = q + 1;
        } else {
            alto = q - 1;
        }
    }
    Ok(achado)
}

pub fn comprimir(img: &RgbImage, cinza: bool) -> Result<Comprimida> {
    let (l, a) = img.dimensions();
    let tom = cinza.then(|| image::DynamicImage::ImageRgb8(img.clone()).into_luma8());
    let suave = |fator: f32| -> Vec<u8> {
        // Reduz e amplia de volta: some o detalhe fino, fica o tamanho.
        let (rl, ra) = ((l as f32 * fator) as u32, (a as f32 * fator) as u32);
        let f = FilterType::Triangle;
        match &tom {
            Some(t) => resize::<GrayImage>(&resize(t, rl, ra, f), l, a, f).into_raw(),
            None => resize::<RgbImage>(&resize(img, rl, ra, f), l, a, f).into_raw(),
        }
    };
    let pixels = tom.as_ref().map_or(img.as_raw(), |t| t.as_raw());
    if let Some(dados) = melhor(pixels, l, a, cinza)? {
        return Ok(Comprimida { dados, suavizada: false });
    }
    for fator in [0.85, 0.7, 0.55, 0.4, 0.25] {
        if let Some(dados) = melhor(&suave(fator), l, a, cinza)? {
            return Ok(Comprimida { dados, suavizada: true });
        }
    }
    ensure!(false, "a tela não coube no limite de imagem do Kindle");
    unreachable!()
}

#[cfg(test)]
mod testes {
    use super::*;
    use image::Rgb;

    #[test]
    fn cabe_no_limite_sem_mudar_de_tamanho() {
        // Ruído puro: o pior caso possível para o JPEG.
        let mut n = 1u32;
        let img = RgbImage::from_fn(1072, 1448, |_, _| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            Rgb([(n >> 24) as u8; 3])
        });
        for cinza in [true, false] {
            let c = comprimir(&img, cinza).unwrap();
            assert!(c.dados.len() <= LIMITE && c.suavizada);
            let v = image::load_from_memory(&c.dados).unwrap();
            assert_eq!((v.width(), v.height()), (1072, 1448));
        }
    }

    #[test]
    fn pagina_simples_fica_com_qualidade_maxima() {
        let c = comprimir(&RgbImage::from_pixel(1072, 1448, Rgb([255; 3])), true).unwrap();
        assert!(!c.suavizada);
        assert!(image::load_from_memory(&c.dados).unwrap().into_luma8().pixels().all(|p| p[0] == 255));
    }
}
