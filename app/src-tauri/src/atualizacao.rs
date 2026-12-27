//! Atualização pelos Releases do GitHub.
//!
//! A versão nova é baixada em segundo plano. Ela entra na hora, se nada estiver
//! aberto, ou quando o app fecha. Só entra arquivo assinado com a chave do
//! projeto.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::json;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::{Falha, registro};

#[derive(Default)]
pub struct Baixada(Mutex<Option<(Update, Vec<u8>)>>);

impl Baixada {
    fn tirar(&self) -> Option<(Update, Vec<u8>)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
    fn guardar(&self, nova: Update, dados: Vec<u8>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((nova, dados));
    }
    fn versao(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(u, _)| u.version.clone())
    }
}

/// O instalador deixa o desinstalador ao lado do programa. Uma cópia avulsa,
/// como a do desenvolvimento, não se atualiza sozinha.
fn instalado() -> bool {
    std::env::current_exe().is_ok_and(|e| e.with_file_name("uninstall.exe").exists())
}

/// Procura e já baixa. Devolve a versão que está pronta para entrar.
#[tauri::command]
pub async fn procurar_atualizacao(app: AppHandle, baixada: State<'_, Baixada>) -> Result<Option<String>, Falha> {
    if !instalado() {
        return Ok(None);
    }
    let r = procurar(&app, &baixada).await;
    match &r {
        Ok(versao) => registro::anotar("atualizacao", json!({ "pronta": versao })),
        Err(e) => registro::anotar("atualizacao", json!({ "erro": e.to_string() })),
    }
    // Uma versão já baixada continua valendo mesmo sem internet agora.
    match r {
        Err(e) => baixada.versao().map(Some).ok_or_else(|| e.into()),
        ok => Ok(ok?),
    }
}

async fn procurar(app: &AppHandle, baixada: &Baixada) -> tauri_plugin_updater::Result<Option<String>> {
    let procura = app
        .updater_builder()
        .configure_client(|c| c.connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30)))
        .build()?;
    let Some(nova) = procura.check().await? else { return Ok(baixada.versao()) };
    let versao = nova.version.clone();
    if baixada.versao().as_ref() != Some(&versao) {
        // Confere a assinatura antes de devolver.
        let dados = nova.download(|_, _| {}, || {}).await?;
        baixada.guardar(nova, dados);
    }
    Ok(Some(versao))
}

/// Apaga os instaladores que as atualizações anteriores deixaram para trás.
pub fn limpar(app: &AppHandle) {
    let nosso = format!("{}-", app.package_info().name);
    for e in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        let nome = e.file_name().to_string_lossy().into_owned();
        if nome.starts_with(&nosso) && nome.contains("-updater-") {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Fecha o app, instala e abre de novo. Devolve `false` se esta versão já foi
/// tentada assim: um instalador que falha não pode fechar o app toda vez que ele
/// abre. Nesse caso, resta a instalação ao fechar.
#[tauri::command(async)]
pub fn atualizar(app: AppHandle) -> Result<bool, Falha> {
    let tentativa = app.path().app_local_data_dir()?.join("tentativa.txt");
    let versao = app.state::<Baixada>().versao().ok_or("nenhuma atualização baixada")?;
    if std::fs::read_to_string(&tentativa).is_ok_and(|v| v == versao) {
        registro::anotar("atualizacao", json!({ "ja_tentada": versao }));
        return Ok(false);
    }
    // Sem conseguir anotar a tentativa, também não arrisca.
    std::fs::write(&tentativa, &versao)?;
    let (nova, dados) = app.state::<Baixada>().tirar().ok_or("nenhuma atualização baixada")?;
    registro::anotar("atualizar", json!({ "versao": versao }));
    // Se der certo, o programa termina aqui dentro. As pastas de trabalho são
    // apagadas na próxima abertura.
    let Err(e) = nova.install(&dados) else { return Ok(true) };
    registro::anotar("atualizacao", json!({ "erro": e.to_string() }));
    app.state::<Baixada>().guardar(nova, dados);
    Err(format!("falha ao instalar a atualização: {e}").into())
}

/// Com a janela já fechada, instala o que foi baixado, sem abrir de novo.
pub fn ao_fechar(app: &AppHandle) {
    let Some((nova, dados)) = app.state::<Baixada>().tirar() else { return };
    // Desligar o computador no meio deixaria a instalação pela metade. A
    // versão nova será baixada outra vez na próxima abertura.
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
        // SAFETY: só consulta um número do sistema.
        if unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
            registro::anotar("atualizacao", json!({ "adiada": "o computador está desligando" }));
            return;
        }
    }
    registro::anotar("atualizar", json!({ "versao": nova.version, "ao_fechar": true }));
    if let Err(e) = nova.restart_after_install(false).install(&dados) {
        registro::anotar("atualizacao", json!({ "erro": e.to_string() }));
    }
}
