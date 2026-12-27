//! Janela do Konverter: fila de livros, revisão e envio.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod atualizacao;
mod operario;
mod registro;

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Instant;

use operario::{Encomenda, Feito, Olhada, RECADO, Recado};
use serde::Serialize;
use serde_json::{Value, json};
use tauri::http::{Request, Response};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, RunEvent, State};
use tauri_plugin_opener::OpenerExt;
use tempfile::TempDir;

/// Limite do Send to Kindle pelo site.
const LIMITE_DO_ENVIO: u64 = 200 * 1024 * 1024;

#[derive(Default)]
struct Livro {
    original: PathBuf,
    /// Última conversão pronta; cada uma tem a sua pasta.
    pronto: Option<Arc<TempDir>>,
    rodando: Option<Child>,
}

#[derive(Default)]
struct Estante {
    livros: Mutex<HashMap<String, Livro>>,
    pasta: Mutex<PathBuf>,
}

impl Estante {
    fn livros(&self) -> MutexGuard<'_, HashMap<String, Livro>> {
        self.livros.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn pasta(&self) -> PathBuf {
        self.pasta.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn pronto(&self, id: &str) -> Result<Arc<TempDir>, Falha> {
        self.livros().get(id).and_then(|l| l.pronto.clone()).ok_or_else(|| "converta o livro primeiro".into())
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Falha {
    mensagem: String,
    sem_texto: bool,
    cancelada: bool,
}

impl<T: ToString> From<T> for Falha {
    fn from(e: T) -> Self {
        Falha { mensagem: e.to_string(), ..Default::default() }
    }
}

/// Prepara uma chamada a este mesmo programa, sem abrir janela.
fn operario(args: &[&std::ffi::OsStr], temporarios: &Path) -> std::io::Result<Command> {
    let mut c = Command::new(std::env::current_exe()?);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Mesmo interrompido no meio, tudo o que ele criou some com a pasta.
    c.env("TMP", temporarios).env("TEMP", temporarios);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(c)
}

/// Lê os recados até o fim e devolve o último que não é andamento.
fn ouvir(saida: impl std::io::Read, mut andamento: impl FnMut(Recado)) -> Option<Recado> {
    let mut leitor = BufReader::new(saida);
    let (mut fim, mut linha) = (None, Vec::new());
    while leitor.read_until(b'\n', &mut linha).is_ok_and(|n| n > 0) {
        let texto = String::from_utf8_lossy(&linha);
        if let Some(r) = texto.trim().strip_prefix(RECADO).and_then(|r| serde_json::from_str(r).ok()) {
            match r {
                Recado::Andamento { .. } => andamento(r),
                outro => fim = Some(outro),
            }
        }
        linha.clear();
    }
    fim
}

/// Junta em paralelo o que o operário escreve sobre os próprios defeitos.
fn queixas(filho: &mut Child) -> JoinHandle<String> {
    let saida = filho.stderr.take().expect("saída redirecionada");
    std::thread::spawn(move || registro::cauda(saida))
}

/// Como o operário terminou; ajuda a separar defeito de falta de memória.
fn fim_do_operario(filho: &mut Child, queixas: JoinHandle<String>) -> Value {
    let codigo = filho.wait().ok().and_then(|s| s.code()).map(|c| format!("{c:#x}"));
    json!({ "codigo": codigo, "queixas": queixas.join().unwrap_or_default() })
}

fn chamar(args: &[&std::ffi::OsStr], temporarios: &Path) -> Result<Recado, Falha> {
    let mut filho = operario(args, temporarios)?.spawn()?;
    let saida = filho.stdout.take().expect("saída redirecionada");
    let queixas = queixas(&mut filho);
    let fim = ouvir(saida, |_| {});
    let operario = fim_do_operario(&mut filho, queixas);
    let (mensagem, sem_texto) = match fim {
        Some(Recado::Falha { mensagem, sem_texto }) => (mensagem, sem_texto),
        Some(r) => return Ok(r),
        None => ("a leitura parou de repente; o arquivo pode estar corrompido".into(), false),
    };
    let tarefa: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
    registro::anotar("falhou", json!({ "tarefa": tarefa, "mensagem": mensagem, "operario": operario }));
    Err(Falha { mensagem, sem_texto, cancelada: false })
}

#[tauri::command(async)]
fn olhar(caminho: PathBuf, estante: State<Estante>) -> Result<Olhada, Falha> {
    let r = match chamar(&["--olhar".as_ref(), caminho.as_os_str()], &estante.pasta()) {
        Ok(Recado::Olhado(o)) => Ok(o),
        Ok(_) => Err("resposta inesperada".into()),
        Err(e) => Err(e),
    };
    let tamanho = fs::metadata(&caminho).map(|m| m.len()).ok();
    registro::anotar("leu", json!({ "caminho": caminho, "tamanho": tamanho, "achou": r.as_ref().ok() }));
    r
}

#[tauri::command(async)]
fn converter(
    id: String,
    encomenda: Encomenda,
    andamento: Channel<Recado>,
    estante: State<Estante>,
) -> Result<Feito, Falha> {
    let mut dados = json!(encomenda);
    dados["id"] = json!(id);
    registro::anotar("converter", dados);
    let inicio = Instant::now();
    let mut etapas: Vec<(String, u128)> = Vec::new();
    let r = conversao(&id, encomenda, &andamento, &estante, &mut |etapa| {
        if etapas.last().is_none_or(|e| e.0 != etapa) {
            etapas.push((etapa.to_owned(), inicio.elapsed().as_millis()));
        }
    });
    let ms = inicio.elapsed().as_millis();
    match &r {
        Ok(feito) => registro::anotar("converteu", json!({ "id": id, "ms": ms, "etapas": etapas, "feito": feito })),
        Err(Queda(f, operario)) => registro::anotar(
            if f.cancelada { "cancelou" } else { "falhou" },
            json!({ "id": id, "ms": ms, "etapas": etapas, "mensagem": f.mensagem, "operario": operario }),
        ),
    }
    r.map_err(|q| q.0)
}

/// Uma falha com o que se sabe do operário.
struct Queda(Falha, Value);

impl<T: ToString> From<T> for Queda {
    fn from(e: T) -> Self {
        Queda(e.into(), Value::Null)
    }
}

fn conversao(
    id: &str,
    encomenda: Encomenda,
    andamento: &Channel<Recado>,
    estante: &Estante,
    etapa_nova: &mut dyn FnMut(&str),
) -> Result<Feito, Queda> {
    let pasta = tempfile::Builder::new().prefix("livro-").tempdir_in(estante.pasta())?;
    fs::write(pasta.path().join("encomenda.json"), serde_json::to_vec(&encomenda)?)?;
    let temporarios = pasta.path().join("tmp");
    fs::create_dir(&temporarios)?;
    let mut filho = operario(&["--converter".as_ref(), pasta.path().as_os_str()], &temporarios)?.spawn()?;
    let saida = filho.stdout.take().expect("saída redirecionada");
    let queixas = queixas(&mut filho);
    {
        let mut livros = estante.livros();
        let livro = livros.entry(id.to_owned()).or_default();
        livro.original = encomenda.caminho.clone();
        if let Some(mut antigo) = livro.rodando.replace(filho) {
            let _ = antigo.kill();
        }
    }
    let fim = ouvir(saida, |r| {
        if let Recado::Andamento { etapa, .. } = &r {
            etapa_nova(etapa);
        }
        let _ = andamento.send(r);
    });
    let mut livros = estante.livros();
    // Cancelar ou remover tira o processo daqui.
    let Some((livro, mut filho)) = livros.get_mut(id).and_then(|l| l.rodando.take().map(|f| (l, f))) else {
        let f = Falha { mensagem: "conversão cancelada".into(), cancelada: true, ..Default::default() };
        return Err(Queda(f, Value::Null));
    };
    let operario = fim_do_operario(&mut filho, queixas);
    let _ = fs::remove_dir_all(&temporarios);
    match fim {
        Some(Recado::Convertido(feito)) => {
            livro.pronto = Some(Arc::new(pasta));
            Ok(feito)
        }
        Some(Recado::Falha { mensagem, sem_texto }) => {
            Err(Queda(Falha { mensagem, sem_texto, cancelada: false }, operario))
        }
        _ => {
            let f = "a conversão parou de repente; o arquivo pode estar corrompido ou faltou memória".into();
            Err(Queda(f, operario))
        }
    }
}

fn parar(livro: &mut Livro) {
    if let Some(mut filho) = livro.rodando.take() {
        let _ = filho.kill();
        let _ = filho.wait();
    }
}

#[tauri::command(async)]
fn cancelar(id: String, estante: State<Estante>) {
    if let Some(livro) = estante.livros().get_mut(&id) {
        parar(livro);
    }
}

#[tauri::command(async)]
fn remover(id: String, estante: State<Estante>) {
    if let Some(mut livro) = estante.livros().remove(&id) {
        parar(&mut livro);
    }
}

/// Título como nome de arquivo aceito pelo Windows.
fn nome_de_arquivo(titulo: &str) -> String {
    let limpo: String =
        titulo.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let limpo = limpo.split_whitespace().collect::<Vec<_>>().join(" ");
    let limpo: String = limpo.trim_matches(['.', ' ']).chars().take(120).collect();
    let reservado = ["con", "prn", "aux", "nul"].contains(&limpo.to_lowercase().as_str());
    if limpo.is_empty() || reservado { "Livro".into() } else { limpo.trim_end().into() }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Separado {
    pasta: String,
    nome: String,
}

/// Pasta onde ficam os livros separados e os relatórios. Nos testes é outra, e
/// nenhuma janela se abre.
fn pasta_de_saida(app: &AppHandle) -> Result<(PathBuf, bool), Falha> {
    Ok(match std::env::var_os("KONVERTER_TESTE") {
        Some(p) => (p.into(), true),
        None => (app.path().document_dir()?.join("Konverter"), false),
    })
}

/// Deixa o EPUB em Documentos\Konverter, abre a página da Amazon e mostra o
/// arquivo, pronto para ser arrastado.
#[tauri::command(async)]
fn enviar(id: String, titulo: String, loja: String, app: AppHandle, estante: State<Estante>) -> Result<Separado, Falha> {
    let pronto = estante.pronto(&id)?;
    let origem = pronto.path().join("livro.epub");
    if fs::metadata(&origem)?.len() > LIMITE_DO_ENVIO {
        return Err("o livro passa de 200 MB, o limite do Send to Kindle; use a cópia por cabo".into());
    }
    let endereco = match loja.as_str() {
        "com" => "https://www.amazon.com/sendtokindle",
        _ => "https://www.amazon.com.br/sendtokindle",
    };
    let (pasta, teste) = pasta_de_saida(&app)?;
    fs::create_dir_all(&pasta)?;
    let nome = format!("{}.epub", nome_de_arquivo(&titulo));
    let destino = pasta.join(&nome);
    fs::copy(&origem, &destino)?;
    registro::anotar("separou", json!({ "id": id, "nome": nome, "loja": loja }));
    if !teste {
        app.opener().reveal_item_in_dir(&destino)?;
        app.opener().open_url(endereco, None::<&str>)?;
    }
    Ok(Separado { pasta: pasta.display().to_string(), nome })
}

#[tauri::command(async)]
fn salvar(id: String, destino: PathBuf, estante: State<Estante>) -> Result<(), Falha> {
    let epub = destino.extension().is_some_and(|e| e.eq_ignore_ascii_case("epub"));
    let origem = estante.pronto(&id)?.path().join(if epub { "livro.epub" } else { "livro.mobi" });
    fs::copy(origem, &destino)?;
    registro::anotar("salvou", json!({ "id": id, "destino": destino }));
    Ok(())
}

/// Passos e erros que só a tela conhece.
#[tauri::command(async)]
fn anotar(evento: String, dados: Value) {
    registro::anotar(&evento, dados);
}

#[tauri::command(async)]
fn recentes() -> Vec<registro::Recente> {
    registro::recentes()
}

/// Grava o relatório e mostra o arquivo na pasta.
#[tauri::command(async)]
fn relatar(caminho: Option<PathBuf>, descricao: String, com_original: bool, app: AppHandle) -> Result<Separado, Falha> {
    let (pasta, teste) = pasta_de_saida(&app)?;
    let versao = app.package_info().version.to_string();
    let pedido = registro::Pedido { versao: &versao, caminho: caminho.as_deref(), descricao: &descricao, com_original };
    let destino = registro::relatar(&pedido, &pasta).map_err(|e| format!("{e:#}"))?;
    if !teste {
        app.opener().reveal_item_in_dir(&destino)?;
    }
    let nome = destino.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok(Separado { pasta: pasta.display().to_string(), nome })
}

/// Para as conversões e apaga as pastas de trabalho.
fn encerrar(app: &AppHandle) {
    let mut livros = std::mem::take(&mut *app.state::<Estante>().livros());
    livros.values_mut().for_each(parar);
}

/// O que costuma importar para entender um defeito que só ocorre em um lugar.
fn computador() -> Value {
    #[cfg(windows)]
    let sistema = {
        let v = windows_version::OsVersion::current();
        format!("Windows {}.{}.{}", v.major, v.minor, v.build)
    };
    #[cfg(not(windows))]
    let sistema = std::env::consts::OS;
    json!({
        "sistema": sistema,
        "nucleos": std::thread::available_parallelism().map(|n| n.get()).ok(),
        "webview": tauri::webview_version().ok(),
    })
}

/// Serve a prévia e as páginas originais para a tela de revisão:
/// `/id/versão/livro.html?letra=17`, `/id/versão/img/f0001.jpg` e
/// `/id/versão/original/12.png`.
fn servir(app: &AppHandle, pedido: &Request<Vec<u8>>) -> Option<(Vec<u8>, &'static str)> {
    let partes: Vec<&str> = pedido.uri().path().trim_matches('/').split('/').collect();
    let simples = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) && !s.contains("..");
    if !partes.iter().all(|p| simples(p)) {
        return None;
    }
    let estante = app.state::<Estante>();
    let (original, pronto) = {
        let livros = estante.livros();
        let livro = livros.get(*partes.first()?)?;
        (livro.original.clone(), livro.pronto.clone()?)
    };
    let previa = pronto.path().join("previa");
    match partes[2..] {
        ["livro.html"] => {
            let letra = pedido.uri().query().and_then(|q| q.strip_prefix("letra=")).and_then(|n| n.parse::<u32>().ok());
            let letra = letra.unwrap_or(14).clamp(9, 40);
            let estilo = format!(
                "<style>html{{font-size:{letra}px;background:#fff;color:#111}}body{{font-family:Bookerly,Georgia,serif;line-height:1.45;overflow-wrap:anywhere;padding:22px 24px 60vh;margin:0}}p{{hyphens:auto}}mark{{background:#ffe766;color:inherit;scroll-margin-top:5em}}img{{filter:grayscale(1)}}img.capa{{display:block;width:100%;margin:0 0 2em}}body.telas{{padding:0 0 60vh}}img.tela{{display:block;width:100%;border-bottom:1px solid #999}}::-webkit-scrollbar{{width:8px}}::-webkit-scrollbar-thumb{{background:#b9beba;border-radius:4px}}</style></head>"
            );
            let html = fs::read_to_string(previa.join("livro.html")).ok()?;
            Some((html.replacen("</head>", &estilo, 1).into_bytes(), "text/html; charset=utf-8"))
        }
        ["img", nome] => Some((fs::read(previa.join("img").join(nome)).ok()?, "image/jpeg")),
        ["original", nome] => {
            let numero = nome.strip_suffix(".png")?;
            numero.parse::<usize>().ok()?;
            let destino = pronto.path().join(format!("original-{numero}.png"));
            if !destino.exists() {
                // Grava com outro nome: dois pedidos juntos não se atrapalham.
                let novo = tempfile::Builder::new().suffix(".png").tempfile_in(pronto.path()).ok()?.into_temp_path();
                let args = ["--desenhar".as_ref(), original.as_os_str(), numero.as_ref(), novo.as_os_str()];
                chamar(&args, pronto.path()).ok()?;
                novo.persist(&destino).ok()?;
            }
            Some((fs::read(destino).ok()?, "image/png"))
        }
        _ => None,
    }
}

fn main() {
    if operario::atender() {
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(janela) = app.get_webview_window("main") {
                let _ = janela.unminimize();
                let _ = janela.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Estante::default())
        .manage(atualizacao::Baixada::default())
        .register_asynchronous_uri_scheme_protocol("livro", |ctx, pedido, resposta| {
            let app = ctx.app_handle().clone();
            std::thread::spawn(move || {
                let r = match servir(&app, &pedido) {
                    Some((dados, tipo)) => Response::builder().header("Content-Type", tipo).body(dados),
                    None => Response::builder().status(404).body(Vec::new()),
                };
                resposta.respond(r.expect("resposta válida"));
            });
        })
        .setup(|app| {
            // Restos de uma execução que terminou mal; só há uma janela por vez.
            let dados = app.path().app_local_data_dir()?;
            let _ = registro::abrir(&dados.join("registros"));
            let versao = app.package_info().version.to_string();
            registro::anotar("abriu", json!({ "versao": versao, "computador": computador() }));
            atualizacao::limpar(app.handle());
            let pasta = dados.join("trabalhos");
            let _ = fs::remove_dir_all(&pasta);
            fs::create_dir_all(&pasta)?;
            *app.state::<Estante>().pasta.lock().unwrap_or_else(|e| e.into_inner()) = pasta;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            olhar,
            converter,
            cancelar,
            remover,
            enviar,
            salvar,
            anotar,
            recentes,
            relatar,
            atualizacao::procurar_atualizacao,
            atualizacao::atualizar,
        ])
        .build(tauri::generate_context!())
        .expect("não foi possível abrir a janela")
        .run(|app, evento| {
            if let RunEvent::Exit = evento {
                encerrar(app);
                registro::anotar("fechou", Value::Null);
                atualizacao::ao_fechar(app);
            }
        });
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn titulo_vira_nome_de_arquivo() {
        assert_eq!(nome_de_arquivo("Economia: oferta/demanda?"), "Economia oferta demanda");
        assert_eq!(nome_de_arquivo(" ... "), "Livro");
        assert_eq!(nome_de_arquivo("CON"), "Livro");
    }

    #[test]
    fn recados_no_meio_da_conversa_das_bibliotecas() {
        let conversa = format!(
            "KF8: 1 text records\n{RECADO}{{\"andamento\":{{\"etapa\":\"Lendo\",\"feito\":1,\"total\":3}}}}\nlixo \u{fffd}\n{RECADO}\"desenhado\"\n"
        );
        let mut quantos = 0;
        let fim = ouvir(conversa.as_bytes(), |_| quantos += 1);
        assert!(matches!(fim, Some(Recado::Desenhado)) && quantos == 1);
    }
}
