//! Diário do que aconteceu no app e relatório para investigar um erro.
//!
//! Cada vez que o app abre, um arquivo novo recebe uma linha de JSON por
//! acontecimento. Nada sai do computador: o relatório é um ZIP que a pessoa
//! grava e envia por conta própria.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::macros::format_description;
use zip::write::SimpleFileOptions;

/// Quantas aberturas do app ficam guardadas.
const GUARDADOS: usize = 40;
/// Um erro que se repete sem parar não pode encher o disco.
const LIMITE: u64 = 2 * 1024 * 1024;

struct Diario {
    pasta: PathBuf,
    arquivo: Mutex<(File, u64)>,
}

static DIARIO: OnceLock<Diario> = OnceLock::new();

fn agora() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

/// Os diários guardados, do mais antigo para o mais novo.
fn diarios(pasta: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(pasta)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    v.sort();
    v
}

/// Começa o diário desta abertura. Sem ele o app funciona do mesmo jeito.
pub fn abrir(pasta: &Path) -> Result<()> {
    fs::create_dir_all(pasta)?;
    let antigos = diarios(pasta);
    for velho in &antigos[..antigos.len().saturating_sub(GUARDADOS - 1)] {
        let _ = fs::remove_file(velho);
    }
    let nome = agora().format(format_description!("[year]-[month]-[day] [hour]h[minute]m[second]"))?;
    let arquivo = File::options().create(true).append(true).open(pasta.join(format!("{nome}.jsonl")))?;
    let _ = DIARIO.set(Diario { pasta: pasta.to_owned(), arquivo: Mutex::new((arquivo, 0)) });

    let padrao = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        anotar("defeito", json!({ "mensagem": p.to_string() }));
        padrao(p);
    }));
    Ok(())
}

pub fn anotar(evento: &str, dados: Value) {
    let Some(d) = DIARIO.get() else { return };
    let quando = agora().format(format_description!("[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3]"));
    let linha = format!("{}\n", json!({ "quando": quando.unwrap_or_default(), "evento": evento, "dados": dados }));
    let mut a = d.arquivo.lock().unwrap_or_else(|e| e.into_inner());
    if a.1 < LIMITE && a.0.write_all(linha.as_bytes()).is_ok() {
        a.1 += linha.len() as u64;
    }
}

fn acontecimentos(pasta: &Path) -> Vec<Value> {
    let ler = |p: PathBuf| String::from_utf8_lossy(&fs::read(p).unwrap_or_default()).into_owned();
    let linhas = |t: String| t.lines().filter_map(|l| serde_json::from_str(l).ok()).collect::<Vec<Value>>();
    diarios(pasta).into_iter().map(ler).flat_map(linhas).collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recente {
    caminho: String,
    titulo: String,
    quando: String,
    /// Tamanho do original; nada se ele não está mais no lugar.
    tamanho: Option<u64>,
}

/// Arquivos passados pelo app há pouco tempo, do mais novo para o mais antigo.
/// O erro pode aparecer só na leitura, dias depois da conversão.
pub fn recentes() -> Vec<Recente> {
    DIARIO.get().map(|d| recentes_de(&d.pasta)).unwrap_or_default()
}

fn recentes_de(pasta: &Path) -> Vec<Recente> {
    let mut vistos: HashMap<String, (usize, Recente)> = HashMap::new();
    for (i, a) in acontecimentos(pasta).into_iter().enumerate() {
        let dados = &a["dados"];
        let (Some("leu" | "converter"), Some(caminho)) = (a["evento"].as_str(), dados["caminho"].as_str()) else { continue };
        let nome = || Path::new(caminho).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let titulo = dados["titulo"].as_str().filter(|t| !t.is_empty()).map_or_else(nome, str::to_owned);
        let quando = a["quando"].as_str().unwrap_or_default().chars().take(16).collect();
        let r = Recente { caminho: caminho.to_owned(), titulo, quando, tamanho: None };
        vistos.insert(caminho.to_owned(), (i, r));
    }
    let mut v: Vec<_> = vistos.into_values().collect();
    v.sort_by_key(|(i, _)| std::cmp::Reverse(*i));
    v.truncate(15);
    v.into_iter().map(|(_, r)| Recente { tamanho: tamanho(Path::new(&r.caminho)), ..r }).collect()
}

fn arquivos(caminho: &Path) -> Vec<PathBuf> {
    if !caminho.is_dir() {
        return vec![caminho.to_owned()];
    }
    let mut v: Vec<PathBuf> = fs::read_dir(caminho).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())).collect();
    v.sort();
    v.iter().flat_map(|p| arquivos(p)).collect()
}

fn tamanho(caminho: &Path) -> Option<u64> {
    caminho.exists().then(|| arquivos(caminho).iter().filter_map(|a| fs::metadata(a).ok()).map(|m| m.len()).sum())
}

/// Tira o nome da conta do Windows dos caminhos.
fn sem_conta(texto: &str, casa: &str) -> String {
    if casa.len() < 4 {
        return texto.to_owned();
    }
    texto.replace(&casa.replace('\\', "\\\\"), "~").replace(casa, "~")
}

pub struct Pedido<'a> {
    pub versao: &'a str,
    pub caminho: Option<&'a Path>,
    pub descricao: &'a str,
    pub com_original: bool,
}

/// Grava o relatório em `destino` e devolve o nome do arquivo.
pub fn relatar(p: &Pedido, destino: &Path) -> Result<PathBuf> {
    let d = DIARIO.get().context("o registro não pôde ser aberto neste computador")?;
    let casa = std::env::var("USERPROFILE").unwrap_or_default();
    relatar_de(&d.pasta, p, destino, &casa)
}

fn relatar_de(pasta: &Path, p: &Pedido, destino: &Path, casa: &str) -> Result<PathBuf> {
    let todos = acontecimentos(pasta);
    let campo = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let linha = |a: &Value| format!("{}  {:<12} {}\n", campo(&a["quando"]), campo(&a["evento"]), a["dados"]);

    let descricao = Some(p.descricao.trim()).filter(|d| !d.is_empty()).unwrap_or("(não descrito)");
    let livro = p.caminho.map_or("(nenhum em especial)".into(), |c| c.display().to_string());
    let mut texto = format!("Konverter {}\n\nO que aconteceu\n{descricao}\n\nLivro\n{livro}\n", p.versao);
    if let Some(c) = p.caminho {
        // Conversões têm um número; os passos seguintes só citam esse número.
        let c = c.to_string_lossy();
        let ids: Vec<&Value> = todos.iter().filter(|a| a["dados"]["caminho"] == *c).map(|a| &a["dados"]["id"]).filter(|i| i.is_string()).collect();
        let dele = |a: &&Value| a["dados"]["caminho"] == *c || ids.contains(&&a["dados"]["id"]);
        texto += "\nO que foi feito com este livro\n";
        texto.extend(todos.iter().filter(dele).map(linha));
    }
    texto += "\nTudo o que está guardado\n";
    texto.extend(todos.iter().map(linha));

    fs::create_dir_all(destino)?;
    let nome = agora().format(format_description!("Relatório do Konverter [year]-[month]-[day] [hour]h[minute]m[second].zip"))?;
    // Só ganha o nome definitivo depois de completo.
    let mut saida = tempfile::NamedTempFile::new_in(destino)?;
    let mut zip = zip::ZipWriter::new(saida.as_file_mut());
    let opcoes = SimpleFileOptions::default();
    zip.start_file("relatorio.txt", opcoes)?;
    zip.write_all(sem_conta(&texto, casa).as_bytes())?;
    for diario in diarios(pasta) {
        zip.start_file(format!("registros/{}", diario.file_name().unwrap_or_default().to_string_lossy()), opcoes)?;
        zip.write_all(sem_conta(&String::from_utf8_lossy(&fs::read(&diario)?), casa).as_bytes())?;
    }
    if let Some(c) = p.caminho.filter(|_| p.com_original) {
        let raiz = c.parent().unwrap_or(c);
        for a in arquivos(c) {
            let dentro = a.strip_prefix(raiz).unwrap_or(&a).to_string_lossy().replace('\\', "/");
            let mut origem = File::open(&a).with_context(|| format!("não foi possível abrir {}", a.display()))?;
            let grande = origem.metadata()?.len() > u64::from(u32::MAX) / 2;
            zip.start_file(format!("original/{dentro}"), opcoes.large_file(grande))?;
            std::io::copy(&mut origem, &mut zip)?;
        }
    }
    zip.finish()?;
    let destino = destino.join(nome);
    saida.persist(&destino)?;
    Ok(destino)
}

/// Guarda só o fim do que um processo escreveu.
pub fn cauda(mut saida: impl Read) -> String {
    let (mut fim, mut pedaco) = (Vec::new(), [0; 4096]);
    while let Ok(n @ 1..) = saida.read(&mut pedaco) {
        fim.extend_from_slice(&pedaco[..n]);
        if fim.len() > 16_384 {
            fim.drain(..fim.len() - 4096);
        }
    }
    let inicio = fim.len().saturating_sub(4096);
    String::from_utf8_lossy(&fim[inicio..]).trim().to_owned()
}

#[cfg(test)]
mod testes {
    use super::*;

    fn exemplo(pasta: &Path) {
        let casa = "C:\\Users\\Fulana";
        let linha = |quando: &str, evento: &str, dados: Value| format!("{}\n", json!({"quando": quando, "evento": evento, "dados": dados}));
        let caminho = format!("{casa}\\aula.pdf");
        fs::write(
            pasta.join("2026-12-01 10h00m00.jsonl"),
            linha("2026-12-01 10:00:00.000", "leu", json!({"caminho": caminho}))
                + &linha("2026-12-01 10:00:05.000", "converter", json!({"id": "a1", "caminho": caminho, "titulo": "Aula 1"}))
                + "linha cortada por uma queda de ener",
        )
        .unwrap();
        fs::write(
            pasta.join("2026-12-02 10h00m00.jsonl"),
            linha("2026-12-02 10:00:00.000", "falhou", json!({"id": "a1", "mensagem": "parou"}))
                + &linha("2026-12-02 11:00:00.000", "leu", json!({"caminho": "D:\\outro.pdf"})),
        )
        .unwrap();
    }

    #[test]
    fn recentes_vem_do_mais_novo_e_sem_repetir() {
        let dir = tempfile::tempdir().unwrap();
        exemplo(dir.path());
        let r = recentes_de(dir.path());
        assert_eq!(r.iter().map(|r| r.titulo.as_str()).collect::<Vec<_>>(), ["outro.pdf", "Aula 1"]);
        assert_eq!((r[1].quando.as_str(), r[1].tamanho), ("2026-12-01 10:00", None));
    }

    #[test]
    fn relatorio_traz_o_fluxo_e_o_original_sem_o_nome_da_conta() {
        let dir = tempfile::tempdir().unwrap();
        exemplo(dir.path());
        let casa = "C:\\Users\\Fulana";
        let sobre = PathBuf::from(format!("{casa}\\aula.pdf"));
        let saida = dir.path().join("saida");
        let p = Pedido { versao: "1.2.3", caminho: Some(&sobre), descricao: "gráfico cortado", com_original: false };
        let zip = relatar_de(dir.path(), &p, &saida, casa).unwrap();
        let mut z = zip::ZipArchive::new(File::open(zip).unwrap()).unwrap();
        assert_eq!(z.len(), 3);
        for i in 0..z.len() {
            let mut t = String::new();
            z.by_index(i).unwrap().read_to_string(&mut t).unwrap();
            assert!(!t.contains("Fulana"), "{t}");
        }
        let mut t = String::new();
        z.by_name("relatorio.txt").unwrap().read_to_string(&mut t).unwrap();
        let dele = t.split("O que foi feito com este livro").nth(1).unwrap().split("Tudo o que").next().unwrap();
        assert!(t.contains("gráfico cortado") && t.contains("Konverter 1.2.3"));
        assert!(dele.contains("parou") && !dele.contains("outro.pdf"), "{dele}");
    }

    #[test]
    fn relatorio_leva_pasta_de_imagens_inteira() {
        let dir = tempfile::tempdir().unwrap();
        let hq = dir.path().join("HQ");
        fs::create_dir_all(hq.join("cap 1")).unwrap();
        fs::write(hq.join("cap 1/01.png"), b"um").unwrap();
        fs::write(hq.join("capa.png"), b"capa").unwrap();
        assert_eq!(tamanho(&hq), Some(6));
        let p = Pedido { versao: "1", caminho: Some(&hq), descricao: "", com_original: true };
        let zip = relatar_de(dir.path(), &p, &dir.path().join("s"), "").unwrap();
        let mut z = zip::ZipArchive::new(File::open(zip).unwrap()).unwrap();
        let mut dados = Vec::new();
        z.by_name("original/HQ/cap 1/01.png").unwrap().read_to_end(&mut dados).unwrap();
        assert_eq!(dados, b"um");
    }

    #[test]
    fn cauda_guarda_so_o_fim() {
        let longo = format!("{}fim", "x".repeat(100_000));
        let c = cauda(longo.as_bytes());
        assert!(c.ends_with("fim") && c.len() == 4096);
    }
}
