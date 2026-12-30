//! TomadaSmart desktop (Windows + Linux) v3.2 — núcleo Rust (Tauri 2).
//!
//! Leitura + comando com cofre (ver vault.rs):
//! - Chaves da Tuya só chegam cifradas do celular e só abrem com a
//!   senha do cofre digitada aqui; sem conta Google e sem senha,
//!   ninguém comanda. Escritas no Firestore só na área privada do
//!   próprio usuário logado (`users/{uid}/...`, regras só-dono):
//!   sessões/foto de jogo (opt-in) e configurações não-secretas do
//!   desktop (`desktopSettings/app`, whitelist em desktop_data.rs).
//!   Configurações e o último dashboard bom também ficam em arquivo
//!   local no app_data_dir — atualizar o app não pode apagar tema,
//!   toggles nem o histórico de hoje (ver desktop_data.rs).
//! - O código de sincronização (`syncCode`) nunca é lido para a UI nem
//!   exposto: o parser de settings usa whitelist de campos.
//! - Login Google no navegador do sistema (OAuth authorization code +
//!   PKCE S256, redirect loopback 127.0.0.1) — nunca em WebView.
//! - Tokens vivem só aqui: refresh token no cofre do sistema via crate
//!   `keyring` (Windows Credential Manager; no Linux, Secret Service —
//!   GNOME Keyring/KWallet), ID token em memória. O frontend recebe apenas
//!   dados já filtrados.
//!
//! A `FIREBASE_API_KEY` abaixo é identificação pública do projeto
//! (a mesma que vai no APK Android): quem protege os dados são as
//! regras do Firestore + login do dono, não essa chave. Já o cliente
//! OAuth "Desktop app" do Google é injetado no build (CI) por variável
//! de ambiente e NÃO fica no código-fonte público — o `client_secret`
//! de cliente desktop não é confidencial por desenho do Google
//! (app instalado não guarda segredo), mas fora do repo ele não vira
//! ruído de scanner nem convite a abuso da cota do projeto.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;
use tauri_plugin_opener::OpenerExt;

mod desktop_data;
mod game_art;
mod games;
mod vault;

const PROJECT_ID: &str = "tomadasmart-17db0";
const FIREBASE_API_KEY: &str = "AIzaSyCUeurecydta751M6anW6iJmxb63S9SVok";
// Nome atual da CI é o *_WINDOWS_* (histórico); *_DESKTOP_* é o nome
// futuro e *_LINUX_* é aceito para a CI do Linux não gerar build sem
// login em silêncio. Um cliente Desktop só, nas duas plataformas.
const GOOGLE_CLIENT_ID: Option<&str> = match option_env!("TOMADAS_DESKTOP_GOOGLE_CLIENT_ID") {
    Some(v) => Some(v),
    None => match option_env!("TOMADAS_WINDOWS_GOOGLE_CLIENT_ID") {
        Some(v) => Some(v),
        None => option_env!("TOMADAS_LINUX_GOOGLE_CLIENT_ID"),
    },
};
const GOOGLE_CLIENT_SECRET: Option<&str> = match option_env!("TOMADAS_DESKTOP_GOOGLE_CLIENT_SECRET")
{
    Some(v) => Some(v),
    None => match option_env!("TOMADAS_WINDOWS_GOOGLE_CLIENT_SECRET") {
        Some(v) => Some(v),
        None => option_env!("TOMADAS_LINUX_GOOGLE_CLIENT_SECRET"),
    },
};
// Identificador mantido igual ao do Windows para não quebrar dados/
// autostart de quem já usa; no Linux ele só nomeia o item no Secret
// Service e a pasta de dados do app.
const KEYRING_SERVICE: &str = "com.nycollas.tomadasmart.windows";
pub(crate) const PLATFORM_LABEL: &str = if cfg!(target_os = "windows") {
    "Windows"
} else if cfg!(target_os = "linux") {
    "Linux"
} else if cfg!(target_os = "macos") {
    "macOS"
} else {
    "Computador"
};
pub(crate) const PLATFORM_ID: &str = if cfg!(target_os = "windows") {
    "windows"
} else if cfg!(target_os = "linux") {
    "linux"
} else if cfg!(target_os = "macos") {
    "macos"
} else {
    "desktop"
};
pub(crate) const KEYRING_LABEL: &str = if cfg!(target_os = "windows") {
    "cofre de credenciais do Windows"
} else if cfg!(target_os = "linux") {
    "Secret Service do Linux (GNOME Keyring/KWallet)"
} else {
    "cofre de credenciais do sistema"
};
const KEYRING_USER: &str = "firebase-session";
const RELEASES_URL: &str = "https://github.com/niscofer/tomadasmart-releases/releases";

#[derive(Default)]
struct AppState {
    close_to_tray: AtomicBool,
    /// Janela destruída de propósito (bandeja): o processo segue
    /// vivo sem WebView; ExitRequested não encerra nesse estado.
    in_background: AtomicBool,
    quitting: AtomicBool,
    /// Ícone da bandeja realmente criado. Sem ele (Linux sem
    /// appindicator), destruir a janela deixaria o processo
    /// invisível e inalcançável: nesse caso só esconde.
    tray_available: AtomicBool,
    /// Serializa o flush da fila de jogos: dois flushes em
    /// paralelo podiam gravar abertura DEPOIS do fechamento e
    /// ressuscitar a sessão aberta no Firestore.
    game_flush_active: AtomicBool,
    game_flush_requested: AtomicU64,
    games: std::sync::Arc<games::GamesState>,
    /// Foto do jogo (cascata/cache em game_art.rs).
    art: std::sync::Arc<game_art::GameArtState>,
    art_flush_active: AtomicBool,
    /// Presença da chave SteamGridDB em cache: a varredura não
    /// lê o cofre do sistema a cada poll só p/ saber se há foto
    /// pendente (atualizado ao salvar/remover/usar a chave).
    sgdb_key_known: AtomicBool,
    pending_update: Mutex<Option<PendingUpdate>>,
    update_installing: AtomicBool,
    login_busy: AtomicBool,
    /// Geração da conta: sobe a cada login/logout. Trabalho em
    /// andamento (flush de jogos, cascata de foto, renovação de
    /// token) captura a geração e aborta se ela mudar — evento
    /// coletado numa conta nunca grava na seguinte, e renovação
    /// não ressuscita sessão encerrada. (Caça-bugs final v3.2.)
    auth_generation: AtomicU64,
    /// Serializa gravar/limpar sessão (login, logout, fim da
    /// renovação): sem isso, conferir a geração e gravar depois
    /// ainda tinha janela p/ o logout passar no meio.
    auth_lock: Mutex<()>,
    /// Configurações não-secretas persistentes + cache do último
    /// dashboard bom (desktop_data.rs). Sobrevivem à atualização;
    /// o cache é apagado no logout e amarrado à conta por hash.
    desktop: std::sync::Arc<desktop_data::DesktopSettingsStore>,
    dashboard_cache: std::sync::Arc<desktop_data::DashboardCacheStore>,
    settings_sync_active: AtomicBool,
    settings_sync_requested: AtomicU64,
    id_token: Mutex<Option<(String, u64)>>, // (token, expira em ms)
    vault: vault::VaultState,
}

#[derive(Serialize, Deserialize, Clone)]
struct Session {
    uid: String,
    email: String,
    name: String,
    refresh_token: String,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn random_urlsafe(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| format!("aleatoriedade do sistema falhou: {e}"))?;
    Ok(base64_url(&buf))
}

fn base64_url(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

fn pct(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------- cofre do sistema (keyring: Credential Manager / Secret Service) ----------

/// Sessão guardada, distinguindo "não há sessão" de "cofre do sistema
/// indisponível/bloqueado". No Linux sem Secret Service ativo
/// (GNOME Keyring/KWallet) ou com a coleção bloqueada, fingir que é
/// só "não conectado" gera loop de login; e NUNCA há fallback para
/// arquivo em claro — sem cofre do sistema, sem sessão guardada.
fn load_session() -> Result<Option<Session>, String> {
    let entry =
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| keyring_unavailable(&e))?;
    match entry.get_password() {
        Ok(raw) => serde_json::from_str(&raw)
            .map(Some)
            .map_err(|_| "a sessão guardada está ilegível; entre com o Google de novo".to_string()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(keyring_unavailable(&e)),
    }
}

fn keyring_unavailable(e: &keyring::Error) -> String {
    if cfg!(target_os = "linux") {
        format!(
            "{KEYRING_LABEL} indisponível ou bloqueado ({e}). Instale/ative o GNOME Keyring ou o KWallet e desbloqueie a coleção; a sessão nunca é guardada em arquivo."
        )
    } else {
        format!("{KEYRING_LABEL} indisponível ({e})")
    }
}

/// Confere o cofre do sistema ANTES de abrir o navegador do login:
/// descobrir só no fim do OAuth que a sessão não pode ser guardada
/// (Linux sem Secret Service) desperdiça o login e confunde.
fn probe_keyring() -> Result<(), String> {
    // Sessão ilegível não bloqueia: o login novo sobrescreve a entrada.
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| format!("login não iniciado: {}", keyring_unavailable(&e)))?;
    match entry.get_password() {
        Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("login não iniciado: {}", keyring_unavailable(&e))),
    }
}

fn save_session(session: &Session) -> Result<(), String> {
    let entry =
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| keyring_unavailable(&e))?;
    let raw = serde_json::to_string(session).map_err(|e| e.to_string())?;
    entry
        .set_password(&raw)
        .map_err(|e| format!("não consegui guardar a sessão: {}", keyring_unavailable(&e)))
}

fn clear_session() {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
        let _ = entry.delete_credential();
    }
}

/// Chave PESSOAL do SteamGridDB do dono: mesmo cofre do sistema
/// da sessão (Credential Manager/Secret Service), entrada própria.
/// Nunca embutida no app, nunca logada, nunca sincronizada, nunca
/// devolvida ao frontend (só "configurada: sim/não").
const SGDB_KEYRING_USER: &str = "steamgriddb-api-key";

fn load_sgdb_key() -> Option<String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, SGDB_KEYRING_USER).ok()?;
    entry
        .get_password()
        .ok()
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
}

fn save_sgdb_key(key: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, SGDB_KEYRING_USER)
        .map_err(|e| keyring_unavailable(&e))?;
    entry
        .set_password(key)
        .map_err(|e| format!("não consegui guardar a chave: {}", keyring_unavailable(&e)))
}

fn clear_sgdb_key() {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, SGDB_KEYRING_USER) {
        let _ = entry.delete_credential();
    }
}

// ---------- HTTP ----------

fn http() -> Result<reqwest::Client, String> {
    http_timeout(Duration::from_secs(25))
}

fn http_timeout(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .user_agent(format!(
            "TomadaSmart-{}/{}",
            PLATFORM_LABEL,
            env!("CARGO_PKG_VERSION")
        ))
        .build()
        .map_err(|e| e.to_string())
}

async fn get_json(url: &str, bearer: Option<&str>) -> Result<Option<Value>, String> {
    let mut req = http()?.get(url);
    if let Some(token) = bearer {
        req = req.bearer_auth(token);
    }
    let resp = req.send().await.map_err(|e| format!("rede: {e}"))?;
    let status = resp.status();
    if status.as_u16() == 404 {
        return Ok(None);
    }
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        // Nunca ecoar corpo inteiro: pode conter detalhe da conta.
        return Err(format!("o servidor respondeu HTTP {}", status.as_u16()));
    }
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| e.to_string())
}

async fn post_form(url: &str, form: &[(&str, &str)]) -> Result<Value, String> {
    let resp = http()?
        .post(url)
        .form(form)
        .send()
        .await
        .map_err(|e| format!("rede: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        let detail = value
            .get("error_description")
            .or_else(|| value.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        return Err(format!("HTTP {} {}", status.as_u16(), detail)
            .trim()
            .to_string());
    }
    Ok(value)
}

async fn post_json(url: &str, body: &Value) -> Result<Value, String> {
    let resp = http()?
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|e| format!("rede: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(format!("o Firebase respondeu HTTP {}", status.as_u16()));
    }
    Ok(value)
}

// ---------- login Google (navegador do sistema + PKCE + loopback) ----------

fn oauth_configured() -> bool {
    GOOGLE_CLIENT_ID
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

#[derive(Serialize)]
struct AuthStatus {
    configured: bool,
    #[serde(rename = "signedIn")]
    signed_in: bool,
    email: String,
    name: String,
    platform: &'static str,
    #[serde(rename = "keyringLabel")]
    keyring_label: &'static str,
    #[serde(rename = "keyringError")]
    keyring_error: String,
}

#[tauri::command]
fn auth_status() -> AuthStatus {
    let base = AuthStatus {
        configured: oauth_configured(),
        signed_in: false,
        email: String::new(),
        name: String::new(),
        platform: PLATFORM_LABEL,
        keyring_label: KEYRING_LABEL,
        keyring_error: String::new(),
    };
    match load_session() {
        Ok(Some(s)) => AuthStatus {
            signed_in: true,
            email: s.email,
            name: s.name,
            ..base
        },
        Ok(None) => base,
        Err(e) => AuthStatus {
            keyring_error: e,
            ..base
        },
    }
}

/// Espera o redirect do Google em 127.0.0.1 (prazo de 5 minutos).
/// Só a requisição em /callback com o `state` exato decide o login:
/// conexão especulativa do navegador, favicon ou sonda de outro
/// processo local recebe 404 e NÃO aborta o login (antes, a primeira
/// conexão qualquer derrubava o fluxo). Teto de conexões estranhas
/// para não virar espera infinita. Roda em thread bloqueante.
fn wait_oauth_callback(listener: TcpListener, expected_state: String) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut stray = 0u32;
    loop {
        if Instant::now() > deadline {
            return Err("o login demorou demais e expirou; tente de novo".into());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                // Lê até o fim dos cabeçalhos (a linha do pedido pode
                // vir fatiada), com teto de 8 KB.
                let mut buf = Vec::new();
                let mut chunk = [0u8; 2048];
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if buf.len() >= 8192 || buf.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                let target = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("")
                    .to_string();
                let (path, query) = match target.split_once('?') {
                    Some((path, query)) => (path.to_string(), query.to_string()),
                    None => (target.clone(), String::new()),
                };
                let mut params: HashMap<String, String> = HashMap::new();
                for pair in query.split('&') {
                    if let Some((k, v)) = pair.split_once('=') {
                        params.insert(pct_decode(k), pct_decode(v));
                    }
                }
                let ok_state = path == "/callback"
                    && params
                        .get("state")
                        .map(|s| s == &expected_state)
                        .unwrap_or(false);
                if !ok_state {
                    stray += 1;
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    );
                    if stray > 32 {
                        return Err(
                            "conexões estranhas demais na escuta do login; tente de novo".into(),
                        );
                    }
                    continue;
                }
                let (title, body) = if params.contains_key("code") {
                    (
                        "Login concluído",
                        "Pode fechar esta aba e voltar ao TomadaSmart.",
                    )
                } else {
                    (
                        "Login não concluído",
                        "Volte ao TomadaSmart e tente de novo.",
                    )
                };
                let html = format!(
                    "<!doctype html><html lang=\"pt-BR\"><meta charset=\"utf-8\">\
                     <title>{title}</title><body style=\"font-family:system-ui,sans-serif;\
                     background:#0A120D;color:#F2F7F3;text-align:center;padding:48px\">\
                     <h1>⚡ {title}</h1><p>{body}</p></body></html>"
                );
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                     Content-Length: {}\r\nCache-Control: no-store\r\n\
                     Referrer-Policy: no-referrer\r\n\
                     X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{}",
                    html.len(),
                    html
                );
                let _ = stream.write_all(response.as_bytes());
                if let Some(err) = params.get("error") {
                    // Só código de erro do Google, saneado e curto:
                    // nada de ecoar texto arbitrário na tela.
                    let code: String = err
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                        .take(64)
                        .collect();
                    return Err(format!("o Google recusou o login ({code})"));
                }
                return params
                    .get("code")
                    .cloned()
                    .ok_or_else(|| "o retorno do Google veio sem código".to_string());
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(format!("escuta local do login falhou: {e}")),
        }
    }
}

#[tauri::command]
async fn login_google(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if state
        .login_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("já há um login em andamento; conclua no navegador".into());
    }
    let _guard = BusyGuard(&state.login_busy);
    let client_id = GOOGLE_CLIENT_ID
        .filter(|s| !s.trim().is_empty())
        .ok_or("cliente OAuth de desktop não configurado neste build")?;
    // Sem cofre do sistema utilizável (Linux sem Secret Service),
    // nem abre o navegador: a sessão não teria onde morar.
    probe_keyring()?;
    let verifier = random_urlsafe(64)?;
    let oauth_state = random_urlsafe(32)?;
    let challenge = base64_url(&Sha256::digest(verifier.as_bytes()));
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("não consegui abrir a escuta local do login: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}\
         &response_type=code&scope={}&code_challenge={}&code_challenge_method=S256\
         &state={}&prompt=select_account",
        pct(client_id),
        pct(&redirect_uri),
        pct("openid email profile"),
        pct(&challenge),
        pct(&oauth_state),
    );
    app.opener()
        .open_url(&auth_url, None::<&str>)
        .map_err(|e| format!("não consegui abrir o navegador: {e}"))?;
    let code =
        tauri::async_runtime::spawn_blocking(move || wait_oauth_callback(listener, oauth_state))
            .await
            .map_err(|e| e.to_string())??;

    let mut form: Vec<(&str, &str)> = vec![
        ("client_id", client_id),
        ("code", &code),
        ("code_verifier", &verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", &redirect_uri),
    ];
    if let Some(secret) = GOOGLE_CLIENT_SECRET.filter(|s| !s.trim().is_empty()) {
        form.push(("client_secret", secret));
    }
    let google = post_form("https://oauth2.googleapis.com/token", &form).await?;
    let access = google
        .get("access_token")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let id_token_google = google
        .get("id_token")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if access.is_empty() && id_token_google.is_empty() {
        return Err("o Google não devolveu token de acesso".into());
    }
    // Troca pela sessão Firebase (mesmo caminho do Android).
    let mut session: Option<Value> = None;
    let mut last_err = String::new();
    for credential in [
        format!("access_token={access}"),
        format!("id_token={id_token_google}"),
    ] {
        if credential.ends_with('=') {
            continue;
        }
        let body = json!({
            "postBody": format!("{credential}&providerId=google.com"),
            "requestUri": "http://localhost",
            "returnSecureToken": true,
            "returnIdpCredential": true,
        });
        let url = format!(
            "https://identitytoolkit.googleapis.com/v1/accounts:signInWithIdp?key={}",
            pct(FIREBASE_API_KEY)
        );
        match post_json(&url, &body).await {
            Ok(v) => {
                session = Some(v);
                break;
            }
            Err(e) => last_err = e,
        }
    }
    let session =
        session.ok_or_else(|| format!("o Firebase recusou a credencial do Google ({last_err})"))?;
    let uid = session
        .get("localId")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let refresh = session
        .get("refreshToken")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let id_token = session
        .get("idToken")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if uid.is_empty() || refresh.is_empty() || id_token.is_empty() {
        return Err("o Firebase respondeu sem sessão completa".into());
    }
    let expires_in: u64 = session
        .get("expiresIn")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(3600);
    let _auth_guard = state.auth_lock.lock().map_err(|_| "estado interno")?;
    // Troca de conta sem logout (sessão expirada → entrar com
    // outra conta, prompt=select_account): fila de jogos/foto,
    // chave SteamGridDB, senha do Hello, cache e cofre são da
    // conta anterior e não podem subir/aparecer na nova. Detecta
    // pela sessão anterior ou pelo dono do arquivo de
    // configurações (a sessão pode já ter sido limpa na expiração).
    let previous_uid = load_session().ok().flatten().map(|s| s.uid);
    let settings_owner = state.desktop.snapshot().0.owner_uid_hash;
    let account_changed = previous_uid
        .as_deref()
        .map(|previous| previous != uid)
        .unwrap_or(false)
        || settings_owner
            .as_deref()
            .map(|owner| owner != desktop_data::uid_hash(uid))
            .unwrap_or(false);
    if account_changed {
        clear_account_local_state(&state);
    }
    state.auth_generation.fetch_add(1, Ordering::SeqCst);
    save_session(&Session {
        uid: uid.to_string(),
        email: session
            .get("email")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        name: session
            .get("displayName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        refresh_token: refresh.to_string(),
    })?;
    *state.id_token.lock().map_err(|_| "estado interno")? =
        Some((id_token.to_string(), now_ms() + expires_in * 1000));
    Ok(())
}

/// Estado local que é da CONTA, não do PC: cofre desbloqueado,
/// fila/sessão do detector, marcadores/miniaturas de foto, chave
/// pessoal do SteamGridDB, senha do Hello e cache do histórico.
/// Limpar em logout E em troca de conta sem logout (sessão
/// expirada → outra conta): nada coletado numa conta sobe ou
/// aparece na seguinte neste PC.
fn clear_account_local_state(state: &AppState) {
    state.vault.lock();
    state.games.clear_for_logout();
    state.art.clear_for_logout();
    clear_sgdb_key();
    state.sgdb_key_known.store(false, Ordering::Relaxed);
    vault::hello_forget();
    state.dashboard_cache.clear();
}

#[tauri::command]
async fn logout(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // Detector desligado pelo logout sobe antes de apagar a sessão
    // (carimbo novo): sem isso, o documento da nuvem com o detector
    // ligado ressuscitaria o opt-in no próximo login neste PC.
    // Offline, o arquivo local já está desligado e mais novo que a
    // nuvem — o próximo login empurra o local em vez de aplicar o
    // remoto. Prazo curto: sair da conta não espera a rede.
    // Amarra o arquivo à conta que está saindo mesmo se ela nunca
    // sincronizou: a próxima conta neste PC não herda nem sobe a
    // configuração da anterior (ver reset_for_new_owner).
    if let Some(session) = load_session().ok().flatten() {
        state
            .desktop
            .adopt_owner(&desktop_data::uid_hash(&session.uid));
    }
    let patch = desktop_data::DesktopSettingsPatch {
        game_detector_enabled: Some(false),
        ..Default::default()
    };
    if let Ok((settings, changed)) = state.desktop.apply_local_patch(&patch, now_ms()) {
        let (_, _, dirty, _) = state.desktop.snapshot();
        if changed || dirty {
            if let Ok((uid, token)) = ensure_id_token(&state).await {
                if push_desktop_settings(&uid, &token, &settings, Duration::from_secs(4))
                    .await
                    .is_ok()
                {
                    state.desktop.mark_synced(settings.updated_at_ms);
                }
            }
        }
    }
    let _ = &app;
    let _auth_guard = state.auth_lock.lock().ok();
    state.auth_generation.fetch_add(1, Ordering::SeqCst);
    clear_account_local_state(&state);
    clear_session();
    if let Ok(mut cache) = state.id_token.lock() {
        *cache = None;
    }
    Ok(())
}

async fn ensure_id_token(state: &AppState) -> Result<(String, String), String> {
    let generation = state.auth_generation.load(Ordering::SeqCst);
    let session = load_session()?.ok_or("entre com o Google primeiro")?;
    if let Ok(cache) = state.id_token.lock() {
        if let Some((token, expiry)) = cache.as_ref() {
            if *expiry > now_ms() + 300_000 {
                return Ok((session.uid.clone(), token.clone()));
            }
        }
    }
    let url = format!(
        "https://securetoken.googleapis.com/v1/token?key={}",
        pct(FIREBASE_API_KEY)
    );
    let renewed = post_form(
        &url,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &session.refresh_token),
        ],
    )
    .await
    .map_err(|e| {
        if e.contains("TOKEN_EXPIRED")
            || e.contains("INVALID_REFRESH_TOKEN")
            || e.contains("USER_DISABLED")
            || e.contains("USER_NOT_FOUND")
        {
            // Só limpa se ainda é a mesma conta/geração.
            if state.auth_generation.load(Ordering::SeqCst) == generation {
                clear_session();
            }
            "a sessão expirou; entre com o Google de novo".to_string()
        } else {
            e
        }
    })?;
    let id_token = renewed
        .get("id_token")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if id_token.is_empty() {
        return Err("o Firebase não renovou a sessão".into());
    }
    let new_refresh = renewed
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or(&session.refresh_token)
        .to_string();
    let expires_in: u64 = renewed
        .get("expires_in")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(3600);
    // Logout/login durante a renovação: não gravar sessão
    // renovada por cima nem cachear token da conta anterior.
    // Conferência+gravação sob auth_lock (mesma trava do
    // login/logout), sem janela entre conferir e gravar.
    let _auth_guard = state.auth_lock.lock().map_err(|_| "estado interno")?;
    if state.auth_generation.load(Ordering::SeqCst) != generation {
        return Err("sessão trocou durante a renovação; tente de novo".into());
    }
    if new_refresh != session.refresh_token {
        let mut updated = session.clone();
        updated.refresh_token = new_refresh;
        save_session(&updated)?;
    }
    if let Ok(mut cache) = state.id_token.lock() {
        *cache = Some((id_token.to_string(), now_ms() + expires_in * 1000));
    }
    Ok((session.uid, id_token.to_string()))
}

// ---------- Firestore (whitelist de campos; escritas só-dono) ----------

fn firestore_base(uid: &str) -> String {
    format!(
        "https://firestore.googleapis.com/v1/projects/{PROJECT_ID}/databases/(default)/documents/users/{}",
        pct(uid)
    )
}

/// Converte um valor tipado do Firestore REST para JSON comum.
fn fs_value(v: &Value) -> Value {
    if let Some(s) = v.get("stringValue") {
        return s.clone();
    }
    if let Some(s) = v.get("integerValue").and_then(|x| x.as_str()) {
        return json!(s.parse::<i64>().unwrap_or(0));
    }
    if let Some(n) = v.get("doubleValue") {
        return n.clone();
    }
    if let Some(b) = v.get("booleanValue") {
        return b.clone();
    }
    Value::Null
}

fn fs_fields(doc: &Value) -> HashMap<String, Value> {
    let mut out = HashMap::new();
    if let Some(fields) = doc.get("fields").and_then(|f| f.as_object()) {
        for (k, v) in fields {
            out.insert(k.clone(), fs_value(v));
        }
    }
    out
}

async fn list_collection(url: &str, token: &str) -> Result<Vec<HashMap<String, Value>>, String> {
    let mut docs = Vec::new();
    let mut page_token = String::new();
    loop {
        let sep = if url.contains('?') { '&' } else { '?' };
        let page_url = if page_token.is_empty() {
            format!("{url}{sep}pageSize=100")
        } else {
            format!("{url}{sep}pageSize=100&pageToken={}", pct(&page_token))
        };
        let Some(listing) = get_json(&page_url, Some(token)).await? else {
            break;
        };
        if let Some(arr) = listing.get("documents").and_then(|d| d.as_array()) {
            for doc in arr {
                docs.push(fs_fields(doc));
            }
        }
        page_token = listing
            .get("nextPageToken")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        if page_token.is_empty() || docs.len() > 500 {
            break;
        }
    }
    Ok(docs)
}

fn num_field(fields: &HashMap<String, Value>, key: &str) -> Option<f64> {
    match fields.get(key) {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.replace('.', "").replace(',', ".").parse().ok(),
        _ => None,
    }
}

struct DeviceMeta {
    hash: String,
    name: String,
    icon: String,
}

/// `recent_days` vazio = leitura completa (abertura/manual).
/// Com dias (hoje/ontem) = leitura leve do polling de 30 s: só esses
/// documentos por tomada, para não estourar a cota gratuita do
/// Firestore relendo 35 dias a cada meia minuto.
#[tauri::command]
async fn fetch_dashboard(
    state: State<'_, AppState>,
    recent_days: Option<Vec<String>>,
) -> Result<Value, String> {
    let full_read = recent_days.as_ref().map(|d| d.is_empty()).unwrap_or(true);
    let recent_days: Vec<String> = recent_days
        .unwrap_or_default()
        .into_iter()
        .filter(|d| {
            d.len() == 10
                && d.bytes().enumerate().all(|(i, b)| {
                    if i == 4 || i == 7 {
                        b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                })
        })
        .take(3)
        .collect();
    let (uid, token) = ensure_id_token(&state).await?;
    let base = firestore_base(&uid);

    // Settings: WHITELIST. syncCode/legacyHash nunca vão para a UI;
    // legacyHash só é usado aqui dentro para achar a coleção legada.
    let settings_doc = get_json(&format!("{base}/settings/app"), Some(&token)).await?;
    let raw = settings_doc.as_ref().map(fs_fields).unwrap_or_default();
    let legacy_hash = raw
        .get("legacyHash")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut synced_at: u64 = raw.get("updatedAtMs").and_then(|v| v.as_u64()).unwrap_or(0);
    let settings = json!({
        "visualTheme": raw.get("visualTheme").cloned().unwrap_or(Value::Null),
        "billingCycleDay": raw.get("billingCycleDay").cloned().unwrap_or(json!(1)),
        "goalMonthlyCost": raw.get("goalMonthlyCost").cloned().unwrap_or(Value::Null),
        "sessionActiveW": num_field(&raw, "sessionActiveW"),
        "sessionIdleEndMin": num_field(&raw, "sessionIdleEndMin"),
        "sessionMinMin": num_field(&raw, "sessionMinMin"),
    });

    let mut devices: Vec<DeviceMeta> = Vec::new();
    if let Some(json_str) = raw.get("devicesJson").and_then(|v| v.as_str()) {
        if let Ok(arr) = serde_json::from_str::<Vec<Value>>(json_str) {
            for item in arr.into_iter().take(50) {
                let hash = item
                    .get("hash")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if hash.is_empty() {
                    continue;
                }
                devices.push(DeviceMeta {
                    hash,
                    name: item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Tomada")
                        .chars()
                        .take(80)
                        .collect(),
                    icon: item
                        .get("icon")
                        .and_then(|v| v.as_str())
                        .unwrap_or("🔌")
                        .chars()
                        .take(8)
                        .collect(),
                });
            }
        }
    }
    let legacy_only = devices.is_empty();
    if legacy_only {
        devices.push(DeviceMeta {
            hash: String::new(),
            name: raw
                .get("plugName")
                .and_then(|v| v.as_str())
                .unwrap_or("Tomada")
                .to_string(),
            icon: "🔌".to_string(),
        });
    }

    let mut out_devices = Vec::new();
    for dev in &devices {
        // Coleção pelo hash (a legada também sobe nela); fallback para a
        // coleção original só quando é a legada e a do hash está vazia.
        let suffix = if dev.hash.is_empty() {
            String::new()
        } else {
            format!("-{}", pct(&dev.hash))
        };
        let (mut summaries, mut history) = if recent_days.is_empty() {
            (
                list_collection(&format!("{base}/dailySummaries{suffix}"), &token).await?,
                list_collection(&format!("{base}/historyDays{suffix}"), &token).await?,
            )
        } else {
            let mut sums = Vec::new();
            let mut hist = Vec::new();
            for day in &recent_days {
                if let Some(doc) = get_json(
                    &format!("{base}/dailySummaries{suffix}/{day}"),
                    Some(&token),
                )
                .await?
                {
                    sums.push(fs_fields(&doc));
                }
                if let Some(doc) =
                    get_json(&format!("{base}/historyDays{suffix}/{day}"), Some(&token)).await?
                {
                    hist.push(fs_fields(&doc));
                }
            }
            (sums, hist)
        };
        if !dev.hash.is_empty()
            && dev.hash == legacy_hash
            && summaries.is_empty()
            && history.is_empty()
        {
            summaries = list_collection(&format!("{base}/dailySummaries"), &token).await?;
            history = list_collection(&format!("{base}/historyDays"), &token).await?;
        }

        let mut out_summaries = Vec::new();
        for s in &summaries {
            if let Some(u) = s.get("updatedAtMs").and_then(|v| v.as_u64()) {
                synced_at = synced_at.max(u);
            }
            // Whitelist do resumo (SummarySync.buildSummaryJson).
            let mut item = serde_json::Map::new();
            for key in [
                "dia",
                "parcial",
                "kwh_estimado",
                "custo_estimado_brl",
                "tarifa_brl_kwh",
                "bandeira",
                "potencia_media_observada_w",
                "potencia_maxima_registrada_w",
                "tempo_uso_ativo_min",
                "tempo_standby_min",
                "tempo_observado_min",
                "leituras",
                "gerado_em",
                "updatedAtMs",
            ] {
                if let Some(v) = s.get(key) {
                    item.insert(key.to_string(), v.clone());
                }
            }
            if item.contains_key("dia") {
                out_summaries.push(Value::Object(item));
            }
        }
        out_summaries.sort_by(|a, b| {
            a.get("dia")
                .and_then(|v| v.as_str())
                .cmp(&b.get("dia").and_then(|v| v.as_str()))
        });

        let mut samples: Vec<Value> = Vec::new();
        for day in &history {
            if let Some(u) = day.get("updatedAtMs").and_then(|v| v.as_u64()) {
                synced_at = synced_at.max(u);
            }
            if let Some(csv) = day.get("samplesCsv").and_then(|v| v.as_str()) {
                for line in csv.lines() {
                    let parts: Vec<&str> = line.trim().split(';').collect();
                    if parts.len() < 3 {
                        continue;
                    }
                    if let (Ok(t), Ok(w)) = (parts[0].parse::<i64>(), parts[1].parse::<f64>()) {
                        samples.push(json!({"t": t, "w": w, "on": parts[2] == "1"}));
                    }
                }
            }
        }
        samples.sort_by_key(|s| s.get("t").and_then(|v| v.as_i64()).unwrap_or(0));
        // Painel mostra 48 h; sem leitura recente, mantém as últimas 20
        // para a idade do dado continuar visível (nunca inventar "agora").
        let cutoff = now_ms() as i64 - 48 * 3600 * 1000;
        let recent: Vec<Value> = samples
            .iter()
            .filter(|s| s.get("t").and_then(|v| v.as_i64()).unwrap_or(0) >= cutoff)
            .cloned()
            .collect();
        let samples = if recent.is_empty() && samples.len() > 20 {
            samples[samples.len() - 20..].to_vec()
        } else if recent.is_empty() {
            samples
        } else {
            recent
        };

        out_devices.push(json!({
            "hash": dev.hash,
            "name": dev.name,
            "icon": dev.icon,
            "summaries": out_summaries,
            "samples": samples,
        }));
    }

    // Snapshot do lote pós-v3.0 (centro de mensagens/DND/cota/Away/
    // webhooks ligados/timers na nuvem). Whitelist rígida: mesmo que
    // o documento privado traga campo a mais, segredo/SSID/Device ID
    // nunca atravessa para a UI.
    let batch_doc = get_json(&format!("{base}/batch/app"), Some(&token))
        .await
        .ok()
        .flatten();
    let batch_raw = batch_doc.as_ref().map(fs_fields).unwrap_or_default();
    let batch_snapshot: Value = batch_raw
        .get("snapshotJson")
        .and_then(|v| v.as_str())
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or(Value::Null);
    let pick_bool = |obj: &Value, key: &str| -> Value {
        obj.get(key)
            .and_then(|v| v.as_bool())
            .map(|b| json!(b))
            .unwrap_or(Value::Null)
    };
    let pick_num = |obj: &Value, key: &str| -> Value {
        match obj.get(key) {
            Some(Value::Number(n)) => Value::Number(n.clone()),
            _ => Value::Null,
        }
    };
    let pick_str = |obj: &Value, key: &str, max: usize| -> Value {
        obj.get(key)
            .and_then(|v| v.as_str())
            .map(|s| json!(s.chars().take(max).collect::<String>()))
            .unwrap_or(Value::Null)
    };
    let mut batch_messages = Vec::new();
    if let Some(arr) = batch_snapshot.get("messages").and_then(|v| v.as_array()) {
        for item in arr.iter().take(30) {
            batch_messages.push(json!({
                "type": pick_str(item, "type", 24),
                "title": pick_str(item, "title", 160),
                "body": pick_str(item, "body", 600),
                "deviceName": pick_str(item, "deviceName", 80),
                "timeMs": pick_num(item, "timeMs"),
                "read": pick_bool(item, "read"),
                "critical": pick_bool(item, "critical"),
            }));
        }
    }
    let mut batch_timers = Vec::new();
    if let Some(arr) = batch_snapshot.get("cloudTimers").and_then(|v| v.as_array()) {
        for item in arr.iter().take(60) {
            batch_timers.push(json!({
                "deviceName": pick_str(item, "deviceName", 80),
                "alias": pick_str(item, "alias", 80),
                "time": pick_str(item, "time", 8),
                "date": pick_str(item, "date", 12),
                "loops": pick_str(item, "loops", 8),
                "enable": pick_bool(item, "enable"),
                "action": pick_str(item, "action", 16),
            }));
        }
    }
    let empty_obj = json!({});
    let dnd = batch_snapshot.get("dnd").unwrap_or(&empty_obj);
    let quota = batch_snapshot.get("quota").unwrap_or(&empty_obj);
    let away = batch_snapshot.get("away").unwrap_or(&empty_obj);
    let webhooks = batch_snapshot.get("webhooks").unwrap_or(&empty_obj);
    let batch = if batch_snapshot.is_null() {
        Value::Null
    } else {
        json!({
            "updatedAtMs": pick_num(&batch_snapshot, "updatedAtMs"),
            "unread": pick_num(&batch_snapshot, "unread"),
            "dnd": {
                "enabled": pick_bool(dnd, "enabled"),
                "start": pick_str(dnd, "start", 8),
                "end": pick_str(dnd, "end", 8),
                "activeNow": pick_bool(dnd, "activeNow"),
                "criticalBypass": pick_bool(dnd, "criticalBypass"),
            },
            "quota": {
                "month": pick_str(quota, "month", 12),
                "used": pick_num(quota, "used"),
                "limit": pick_num(quota, "limit"),
                "percent": pick_num(quota, "percent"),
                "projected": pick_num(quota, "projected"),
                "status": pick_str(quota, "status", 80),
                "lastCallMs": pick_num(quota, "lastCallMs"),
            },
            "away": {
                "enabled": pick_bool(away, "enabled"),
                "thresholdW": pick_num(away, "thresholdW"),
                "sustainedMin": pick_num(away, "sustainedMin"),
            },
            "webhooks": {
                "discordEnabled": pick_bool(webhooks, "discordEnabled"),
                "telegramEnabled": pick_bool(webhooks, "telegramEnabled"),
            },
            "messages": batch_messages,
            "cloudTimers": batch_timers,
        })
    };
    if let Some(u) = batch.get("updatedAtMs").and_then(|v| v.as_u64()) {
        synced_at = synced_at.max(u);
    }

    let dashboard = json!({
        "partial": !recent_days.is_empty(),
        "syncedAtMs": if synced_at > 0 { json!(synced_at) } else { Value::Null },
        "settings": settings,
        "devices": out_devices,
        "batch": batch,
    });
    // Cache local do último dashboard BOM (só leitura completa;
    // a leve é mesclada no frontend e cacheada já mesclada).
    // Leitura vazia não sobrescreve — ver desktop_data.rs.
    if full_read {
        state
            .dashboard_cache
            .save_if_good(&uid, &dashboard, now_ms());
    }
    Ok(dashboard)
}

// ---------- atualização dentro do app (mesma release do Android) ----------
//
// Fluxo assistido escolhido para a v3.0 (Volt + Sherlock):
// - A fonte é fixa no Rust: última release pública de
//   niscofer/tomadasmart-releases. A UI nunca fornece URL de download.
// - Só versão estritamente maior é oferecida (sem downgrade).
// - O asset da plataforma e o seu SHA256SUMS precisam ser assets da
//   MESMA release, com nomes/URLs/tamanhos exatos conferidos. Windows:
//   TomadaSmart-Windows-vX.Y-setup.exe + SHA256SUMS-windows.txt. Linux:
//   TomadaSmart-Linux-vX.Y.AppImage + SHA256SUMS-linux.txt — o Linux
//   NUNCA recebe/oferece o instalador Windows, e vice-versa.
// - Antes de abrir o instalador, o arquivo baixado é conferido por
//   tamanho e SHA-256. Isso prova integridade contra corrupção/troca do
//   asset isolado; NÃO é assinatura Authenticode nem a assinatura
//   minisign do updater oficial do Tauri. A confiança de origem continua
//   sendo HTTPS + conta/repositório oficial do GitHub, igual ao download
//   manual. O updater oficial fica como evolução quando o dono gerar o
//   par de chaves e guardar a privada só como secret da CI (perder a
//   chave impediria auto-atualizar instalações existentes).
// - Nada baixa nem instala sem confirmação explícita na UI.

const UPDATE_API_URL: &str =
    "https://api.github.com/repos/niscofer/tomadasmart-releases/releases/latest";
// Teto anti-download-gigante. 200 MB porque o AppImage Linux empacota
// o WebKitGTK junto e passa fácil dos 100 MB do instalador Windows;
// o teto continua existindo e o tamanho exato do asset é conferido.
const UPDATE_MAX_INSTALLER_BYTES: u64 = 200 * 1024 * 1024;
const UPDATE_MAX_CHECKSUM_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingUpdate {
    tag: String,
    version: String,
    notes: String,
    published_at: String,
    release_url: String,
    installer_name: String,
    installer_url: String,
    installer_size: u64,
    installer_asset_id: u64,
    installer_digest: String,
    checksum_url: String,
    checksum_size: u64,
    checksum_asset_id: u64,
    checksum_digest: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProgress {
    phase: String,
    downloaded_bytes: u64,
    total_bytes: u64,
    percent: u64,
}

fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let raw = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    if raw.is_empty() || raw.contains(['-', '+', ' ', '/']) {
        return None;
    }
    let mut parts = raw.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = match parts.next() {
        Some(v) => v.parse::<u64>().ok()?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn version_label(parts: (u64, u64, u64)) -> String {
    if parts.2 == 0 {
        format!("{}.{}", parts.0, parts.1)
    } else {
        format!("{}.{}.{}", parts.0, parts.1, parts.2)
    }
}

fn expected_asset_url(tag: &str, name: &str) -> String {
    format!("https://github.com/niscofer/tomadasmart-releases/releases/download/{tag}/{name}")
}

fn release_asset<'a>(latest: &'a Value, name: &str) -> Option<&'a Value> {
    latest
        .get("assets")?
        .as_array()?
        .iter()
        .find(|asset| asset.get("name").and_then(Value::as_str) == Some(name))
}

/// Nome do asset instalável e do arquivo de SHA-256 DESTA plataforma.
/// Fora de Windows/Linux não há update interno (erro honesto, sem
/// oferecer asset de outra plataforma).
fn update_asset_names(tag: &str) -> Option<(String, &'static str)> {
    if cfg!(target_os = "windows") {
        Some((
            format!("TomadaSmart-Windows-{tag}-setup.exe"),
            "SHA256SUMS-windows.txt",
        ))
    } else if cfg!(target_os = "linux") {
        Some((
            format!("TomadaSmart-Linux-{tag}.AppImage"),
            "SHA256SUMS-linux.txt",
        ))
    } else {
        None
    }
}

fn parse_pending_update(latest: &Value) -> Result<Option<PendingUpdate>, String> {
    if latest.get("draft").and_then(Value::as_bool) == Some(true)
        || latest.get("prerelease").and_then(Value::as_bool) == Some(true)
    {
        return Ok(None);
    }
    let tag = latest
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or("a release mais recente não informou a versão")?;
    let version_parts = parse_version(tag)
        .ok_or_else(|| format!("versão da release em formato inesperado: {tag}"))?;
    let current_parts =
        parse_version(env!("CARGO_PKG_VERSION")).ok_or("versão instalada em formato inesperado")?;
    if version_parts <= current_parts {
        return Ok(None);
    }
    let version = version_label(version_parts);
    let expected_tag = format!("v{version}");
    let expected_tag_patch = format!("v{version}.0");
    if tag != expected_tag && tag != expected_tag_patch {
        return Err(format!("tag da release fora do padrão combinado: {tag}"));
    }

    let (installer_name, checksum_name) = update_asset_names(tag).ok_or_else(|| {
        format!("a atualização dentro do app não existe para {PLATFORM_LABEL}; baixe pela página da release")
    })?;
    let installer = release_asset(latest, &installer_name).ok_or_else(|| {
        format!(
            "a v{version} já saiu, mas o pacote {PLATFORM_LABEL} ({installer_name}) ainda não está anexado à mesma release"
        )
    })?;
    let checksum = release_asset(latest, checksum_name).ok_or_else(|| {
        format!(
            "a v{version} já saiu, mas o arquivo de SHA-256 do {PLATFORM_LABEL} ainda não está anexado à mesma release"
        )
    })?;

    let installer_url = installer
        .get("browser_download_url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if installer_url != expected_asset_url(tag, &installer_name) {
        return Err("endereço do instalador fora da release oficial".into());
    }
    let checksum_url = checksum
        .get("browser_download_url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if checksum_url != expected_asset_url(tag, checksum_name) {
        return Err("endereço do SHA-256 fora da release oficial".into());
    }

    let installer_size = installer
        .get("size")
        .and_then(Value::as_u64)
        .filter(|size| *size > 0 && *size <= UPDATE_MAX_INSTALLER_BYTES)
        .ok_or("tamanho do instalador ausente ou fora do limite de segurança")?;
    let checksum_size = checksum
        .get("size")
        .and_then(Value::as_u64)
        .filter(|size| *size > 0 && *size <= UPDATE_MAX_CHECKSUM_BYTES)
        .ok_or("tamanho do arquivo de SHA-256 ausente ou fora do limite de segurança")?;
    let asset_id = |asset: &Value| {
        asset
            .get("id")
            .and_then(Value::as_u64)
            .filter(|id| *id > 0)
            .ok_or("asset da release sem identificação; atualização recusada")
    };
    let asset_digest = |asset: &Value| -> Result<String, String> {
        let digest = asset
            .get("digest")
            .and_then(Value::as_str)
            .and_then(|value| value.strip_prefix("sha256:"))
            .filter(|hash| hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or("asset da release sem digest SHA-256 da API; atualização recusada")?;
        Ok(digest.to_ascii_lowercase())
    };
    let installer_asset_id = asset_id(installer)?;
    let installer_digest = asset_digest(installer)?;
    let checksum_asset_id = asset_id(checksum)?;
    let checksum_digest = asset_digest(checksum)?;

    let release_url = latest
        .get("html_url")
        .and_then(Value::as_str)
        .filter(|url| {
            *url == format!("https://github.com/niscofer/tomadasmart-releases/releases/tag/{tag}")
        })
        .unwrap_or(RELEASES_URL)
        .to_string();
    let notes = latest
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("Sem notas publicadas nesta release.")
        .chars()
        .take(12_000)
        .collect::<String>();
    let published_at = latest
        .get("published_at")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .chars()
        .take(64)
        .collect::<String>();

    Ok(Some(PendingUpdate {
        tag: tag.to_string(),
        version,
        notes,
        published_at,
        release_url,
        installer_name,
        installer_url,
        installer_size,
        installer_asset_id,
        installer_digest,
        checksum_url,
        checksum_size,
        checksum_asset_id,
        checksum_digest,
    }))
}

fn parse_sha256sums(text: &str, installer_name: &str) -> Option<String> {
    let mut found = None;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(hash) = fields.next() else { continue };
        let Some(name) = fields.next().map(|name| name.trim_start_matches('*')) else {
            continue;
        };
        if name != installer_name {
            continue;
        }
        if hash.len() != 64
            || !hash.chars().all(|c| c.is_ascii_hexdigit())
            || fields.next().is_some()
            || found.is_some()
        {
            return None;
        }
        found = Some(hash.to_ascii_lowercase());
    }
    found
}

async fn fetch_latest_release() -> Result<Value, String> {
    // Cliente sem redirects e corpo limitado: a API é fixa, mas resposta
    // gigante/comprometida não vira OOM nem desvio de origem.
    let mut response = update_http()?
        .get(UPDATE_API_URL)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("rede ao procurar atualização: {}", e.without_url()))?;
    if !response.status().is_success() {
        return Err(format!(
            "o GitHub respondeu HTTP {} ao procurar atualização",
            response.status().as_u16()
        ));
    }
    const MAX_BYTES: u64 = 1024 * 1024;
    if response
        .content_length()
        .map(|size| size > MAX_BYTES)
        .unwrap_or(false)
    {
        return Err("resposta da release maior que o limite de segurança".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("rede ao ler a release: {}", e.without_url()))?
    {
        if bytes.len() as u64 + chunk.len() as u64 > MAX_BYTES {
            return Err("resposta da release maior que o limite de segurança".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "resposta da release em formato inesperado".into())
}

async fn fetch_pending_update() -> Result<Option<PendingUpdate>, String> {
    let latest = fetch_latest_release().await?;
    parse_pending_update(&latest)
}

#[tauri::command]
async fn check_update(state: State<'_, AppState>) -> Result<Value, String> {
    if state.update_installing.load(Ordering::SeqCst) {
        return Err("já há uma atualização em andamento".into());
    }
    let pending = fetch_pending_update().await?;
    let current = version_label(parse_version(env!("CARGO_PKG_VERSION")).unwrap_or((3, 0, 0)));
    match pending {
        Some(update) => {
            let result = json!({
                "available": true,
                "currentVersion": current,
                "version": update.version,
                "tag": update.tag,
                "notes": update.notes,
                "publishedAt": update.published_at,
                "sizeBytes": update.installer_size,
                "url": update.release_url,
                "platform": PLATFORM_LABEL,
                "assetName": update.installer_name,
                "message": format!(
                    "Nova versão v{} disponível — Android, Windows e Linux juntos, com as mesmas notas. Confira as novidades e confirme para baixar e instalar aqui pelo app (pacote {PLATFORM_LABEL}: {}).",
                    update.version, update.installer_name
                ),
            });
            *state
                .pending_update
                .lock()
                .map_err(|_| "estado da atualização indisponível")? = Some(update);
            Ok(result)
        }
        None => {
            *state
                .pending_update
                .lock()
                .map_err(|_| "estado da atualização indisponível")? = None;
            Ok(json!({
                "available": false,
                "currentVersion": current,
                "version": current,
                "notes": "",
                "publishedAt": "",
                "sizeBytes": 0,
                "url": RELEASES_URL,
                "platform": PLATFORM_LABEL,
                "assetName": "",
                "message": format!(
                    "Nenhuma versão maior que a instalada v{current} foi encontrada na release oficial."
                ),
            }))
        }
    }
}

fn update_http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(600))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!(
            "TomadaSmart-{}/{}",
            PLATFORM_LABEL,
            env!("CARGO_PKG_VERSION")
        ))
        .build()
        .map_err(|e| e.to_string())
}

fn validate_download_url(url: &reqwest::Url) -> Result<(), String> {
    let host = url.host_str().unwrap_or_default();
    let allowed_host = host == "github.com"
        || host == "objects.githubusercontent.com"
        || host == "release-assets.githubusercontent.com";
    if url.scheme() != "https"
        || !allowed_host
        || url.port().map(|port| port != 443).unwrap_or(false)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("download redirecionado para fora do GitHub oficial".into());
    }
    Ok(())
}

async fn download_response(url: &str) -> Result<reqwest::Response, String> {
    let client = update_http()?;
    let mut current = reqwest::Url::parse(url).map_err(|_| "endereço de download inválido")?;
    validate_download_url(&current)?;
    for _ in 0..=5 {
        let response = client
            .get(current.clone())
            .send()
            .await
            .map_err(|e| format!("rede ao baixar atualização: {}", e.without_url()))?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or("o GitHub redirecionou o download sem endereço")?;
            current = current
                .join(location)
                .map_err(|_| "redirecionamento de download inválido")?;
            validate_download_url(&current)?;
            continue;
        }
        if !response.status().is_success() {
            return Err(format!(
                "o GitHub respondeu HTTP {} ao baixar a atualização",
                response.status().as_u16()
            ));
        }
        validate_download_url(response.url())?;
        return Ok(response);
    }
    Err("redirecionamentos demais ao baixar a atualização".into())
}

async fn download_text_limited(url: &str, max_bytes: u64) -> Result<String, String> {
    let mut response = download_response(url).await?;
    if response
        .content_length()
        .map(|size| size > max_bytes)
        .unwrap_or(false)
    {
        return Err("arquivo de SHA-256 maior que o limite de segurança".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("rede ao baixar o SHA-256: {}", e.without_url()))?
    {
        if bytes.len() as u64 + chunk.len() as u64 > max_bytes {
            return Err("arquivo de SHA-256 maior que o limite de segurança".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|_| "arquivo de SHA-256 não é texto válido".into())
}

fn send_update_progress(
    channel: &tauri::ipc::Channel<UpdateProgress>,
    phase: &str,
    downloaded: u64,
    total: u64,
) {
    let percent = if total == 0 {
        0
    } else {
        ((downloaded.saturating_mul(100)) / total).min(100)
    };
    let _ = channel.send(UpdateProgress {
        phase: phase.to_string(),
        downloaded_bytes: downloaded,
        total_bytes: total,
        percent,
    });
}

async fn install_pending_update(
    app: AppHandle,
    state: &AppState,
    expected_version: String,
    on_progress: tauri::ipc::Channel<UpdateProgress>,
) -> Result<Value, String> {
    // Download + conferência (tamanho/SHA-256/digest da API) são os
    // mesmos no Windows e no Linux; só o passo final muda (abrir o
    // NSIS × trocar o AppImage). Fora dessas plataformas, nem começa.
    if update_asset_names("v0.0").is_none() {
        let _ = (&app, state, &expected_version, &on_progress);
        return Err(format!(
            "a instalação dentro do app não existe para {PLATFORM_LABEL}; baixe pela página da release"
        ));
    }
    {
        let expected = state
            .pending_update
            .lock()
            .map_err(|_| "estado da atualização indisponível")?
            .clone()
            .ok_or("procure a atualização primeiro e confira as novidades")?;
        if expected.version != expected_version {
            return Err(
                "a atualização exibida mudou; confira as novidades de novo antes de instalar"
                    .into(),
            );
        }

        // Reconfere a release no clique de instalar: se ela mudou desde a
        // tela de confirmação, para e pede uma nova confirmação.
        let fresh = fetch_pending_update()
            .await?
            .ok_or("a atualização não está mais disponível; procure de novo")?;
        if fresh != expected {
            *state
                .pending_update
                .lock()
                .map_err(|_| "estado da atualização indisponível")? = Some(fresh);
            return Err(
                "a release mudou desde que você viu as novidades; confira de novo antes de instalar"
                    .into(),
            );
        }

        send_update_progress(&on_progress, "checking", 0, expected.installer_size);
        let checksum_text =
            download_text_limited(&expected.checksum_url, UPDATE_MAX_CHECKSUM_BYTES).await?;
        if checksum_text.len() as u64 != expected.checksum_size {
            return Err("tamanho do arquivo de SHA-256 diferente do asset da release".into());
        }
        let checksum_hash = format!("{:x}", Sha256::digest(checksum_text.as_bytes()));
        if checksum_hash != expected.checksum_digest {
            return Err("arquivo de SHA-256 diferente do digest da API; nada foi instalado".into());
        }
        let expected_hash = parse_sha256sums(&checksum_text, &expected.installer_name)
            .ok_or("não achei o SHA-256 do pacote desta plataforma na release")?;
        if expected_hash != expected.installer_digest {
            return Err(
                "SHA-256 publicado não bate com o digest do instalador na API; nada foi instalado"
                    .into(),
            );
        }

        let update_dir = std::env::temp_dir().join(format!(
            "TomadaSmart-update-{}-{}",
            expected.version,
            random_urlsafe(9)?
        ));
        std::fs::create_dir(&update_dir)
            .map_err(|e| format!("não consegui preparar a pasta temporária: {e}"))?;
        // /tmp é compartilhado no Linux: pasta só do dono entre o
        // download, a conferência e a instalação.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&update_dir, std::fs::Permissions::from_mode(0o700));
        }
        let installer_path = update_dir.join(&expected.installer_name);
        let cleanup = |path: &std::path::Path| {
            let _ = std::fs::remove_file(path);
            if let Some(parent) = path.parent() {
                let _ = std::fs::remove_dir(parent);
            }
        };

        let download_result = async {
            let mut response = download_response(&expected.installer_url).await?;
            if response
                .content_length()
                .map(|size| size != expected.installer_size)
                .unwrap_or(false)
            {
                return Err("tamanho do download diferente do asset da release".into());
            }
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&installer_path)
                .map_err(|e| format!("não consegui gravar o instalador temporário: {e}"))?;
            let mut hasher = Sha256::new();
            let mut downloaded = 0u64;
            send_update_progress(&on_progress, "downloading", 0, expected.installer_size);
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|e| format!("rede ao baixar o instalador: {}", e.without_url()))?
            {
                downloaded = downloaded
                    .checked_add(chunk.len() as u64)
                    .ok_or("download grande demais")?;
                if downloaded > expected.installer_size || downloaded > UPDATE_MAX_INSTALLER_BYTES {
                    return Err("download maior que o instalador anunciado na release".into());
                }
                file.write_all(&chunk)
                    .map_err(|e| format!("não consegui gravar o instalador: {e}"))?;
                hasher.update(&chunk);
                send_update_progress(
                    &on_progress,
                    "downloading",
                    downloaded,
                    expected.installer_size,
                );
            }
            file.flush()
                .map_err(|e| format!("não consegui finalizar o instalador: {e}"))?;
            drop(file);
            if downloaded != expected.installer_size {
                return Err("download incompleto; nada foi instalado".into());
            }
            send_update_progress(
                &on_progress,
                "verifying",
                downloaded,
                expected.installer_size,
            );
            let actual_hash = format!("{:x}", hasher.finalize());
            if actual_hash != expected_hash {
                return Err(
                    "SHA-256 do instalador não bate com o publicado; nada foi instalado".into(),
                );
            }
            Ok::<(), String>(())
        }
        .await;

        if let Err(error) = download_result {
            cleanup(&installer_path);
            return Err(error);
        }

        // Última reconferência depois do download: asset trocado na
        // release (mesmo tamanho/hash novos) não passa daqui.
        let fresh_after = match fetch_pending_update().await {
            Ok(Some(fresh)) if fresh == expected => fresh,
            Ok(_) => {
                cleanup(&installer_path);
                return Err(
                    "a release mudou durante o download; nada foi instalado, confira de novo"
                        .into(),
                );
            }
            Err(error) => {
                cleanup(&installer_path);
                return Err(error);
            }
        };
        let _ = fresh_after;

        // Relê do disco e re-hasheia imediatamente antes de abrir: o que
        // executa é exatamente o arquivo conferido.
        let on_disk = match std::fs::read(&installer_path) {
            Ok(bytes) => bytes,
            Err(error) => {
                cleanup(&installer_path);
                return Err(format!(
                    "não consegui reler o instalador conferido: {error}"
                ));
            }
        };
        if on_disk.len() as u64 != expected.installer_size
            || format!("{:x}", Sha256::digest(&on_disk)) != expected.installer_digest
        {
            cleanup(&installer_path);
            return Err("instalador no disco diferente do conferido; nada foi instalado".into());
        }
        drop(on_disk);

        send_update_progress(
            &on_progress,
            "installing",
            expected.installer_size,
            expected.installer_size,
        );
        let message = install_verified_package(&installer_path, &expected)?;
        // No Windows o NSIS acabou de abrir a partir deste arquivo:
        // não apagar por baixo dele (cleanup_old_update_dirs recolhe
        // a pasta temporária numa abertura futura).
        #[cfg(not(target_os = "windows"))]
        cleanup(&installer_path);

        // Fecha esta instância: no Windows o NSIS substitui os
        // arquivos; no Linux o AppImage já foi trocado (ou salvo em
        // Downloads) e reabrir pega a versão nova sem brigar com a
        // instância única.
        let app_to_close = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(900));
            app_to_close.exit(0);
        });

        Ok(json!({
            "message": message,
            "version": expected.version,
        }))
    }
}

/// Argumentos do instalador NSIS na atualização interna.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) const NSIS_UPDATE_ARGS: [&str; 1] = ["/UPDATE"];

/// Passo final, já com o pacote conferido por tamanho e SHA-256.
///
/// `/UPDATE` é OBRIGATÓRIO: sem ele, o template NSIS do Tauri trata
/// a abertura como reinstalação, pede para desinstalar a versão
/// antiga e o desinstalador apaga os dados do app
/// (`%APPDATA%\<identifier>` — configurações, fila do detector,
/// cache — e `%LOCALAPPDATA%\<identifier>` — WebView/localStorage).
/// Era assim que atualizar pelo app fazia tema, toggles e o
/// histórico sumirem (a sessão no cofre do sistema sobrevivia).
/// Em modo `/UPDATE` o template preserva os dados do app e não
/// pede desinstalação. Escolha deliberada de NÃO usar `/P`
/// (passivo) nem `/S` (silencioso): o instalador visível mostra o
/// progresso e a tela final para reabrir o app, e qualquer aviso
/// do SmartScreen aparece para a pessoa decidir. E NUNCA
/// `/DELETEAPPDATA`: apagar dados é só desinstalação manual com a
/// caixa marcada pela pessoa.
#[cfg(target_os = "windows")]
fn install_verified_package(
    installer_path: &std::path::Path,
    expected: &PendingUpdate,
) -> Result<String, String> {
    std::process::Command::new(installer_path)
        .args(NSIS_UPDATE_ARGS)
        .spawn()
        .map_err(|e| format!("não consegui abrir o instalador conferido: {e}"))?;
    Ok(format!(
        "Instalador da v{} conferido por SHA-256 e aberto em modo de atualização: seus dados e configurações são mantidos. Este app vai fechar para a instalação continuar.",
        expected.version
    ))
}

/// Linux: se o app está rodando como AppImage ($APPIMAGE), troca o
/// arquivo atual pelo novo conferido (rename na mesma pasta; o
/// AppImage em execução segue no inode antigo até fechar). Se foi
/// instalado via .deb (ou a pasta não é gravável), salva o AppImage
/// conferido em ~/Downloads e diz isso na tela — nada de fingir que
/// atualizou o pacote do sistema.
///
/// Sherlock: a cópia final é escrita com create_new (nunca segue
/// symlink plantado no caminho), sincronizada e RE-conferida por
/// tamanho e SHA-256 no destino antes do rename. O que entra no
/// lugar do AppImage atual é exatamente o arquivo conferido, não
/// uma cópia não verificada dele.
#[cfg(target_os = "linux")]
fn install_verified_package(
    installer_path: &std::path::Path,
    expected: &PendingUpdate,
) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;

    // Escreve `staging` (que não pode existir) a partir do pacote já
    // conferido, deixa executável e re-hasheia o destino.
    fn write_verified_staging(
        installer_path: &std::path::Path,
        staging: &std::path::Path,
        expected: &PendingUpdate,
    ) -> Result<(), String> {
        let mut src = std::fs::File::open(installer_path).map_err(|e| e.to_string())?;
        let mut dst = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(staging)
            .map_err(|e| e.to_string())?;
        let copied = std::io::copy(&mut src, &mut dst).map_err(|e| e.to_string())?;
        dst.sync_all().map_err(|e| e.to_string())?;
        drop(dst);
        if copied != expected.installer_size {
            let _ = std::fs::remove_file(staging);
            return Err("cópia do AppImage com tamanho diferente do conferido".into());
        }
        std::fs::set_permissions(staging, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
        let on_disk = std::fs::read(staging).map_err(|e| e.to_string())?;
        if on_disk.len() as u64 != expected.installer_size
            || format!("{:x}", Sha256::digest(&on_disk)) != expected.installer_digest
        {
            let _ = std::fs::remove_file(staging);
            return Err("AppImage copiado diferente do conferido; nada foi instalado".into());
        }
        Ok(())
    }

    fn is_appimage_name(path: &std::path::Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("appimage"))
            .unwrap_or(false)
    }

    let mut replace_error = String::new();
    if let Ok(current) = std::env::var("APPIMAGE") {
        let current = std::path::PathBuf::from(current);
        // $APPIMAGE vem do runtime do AppImage, mas só trocamos um
        // arquivo .AppImage de verdade (symlink resolve para o alvo,
        // que é quem é substituído; o link continua valendo).
        let target = std::fs::canonicalize(&current)
            .ok()
            .filter(|t| t.is_file() && (is_appimage_name(t) || is_appimage_name(&current)));
        if let Some(target) = target {
            if let Some(dir) = target.parent() {
                let staging = dir.join(format!(
                    ".TomadaSmart-update-{}.AppImage.tmp",
                    random_urlsafe(9)?
                ));
                let replaced = write_verified_staging(installer_path, &staging, expected)
                    .and_then(|()| std::fs::rename(&staging, &target).map_err(|e| e.to_string()));
                match replaced {
                    Ok(()) => {
                        return Ok(format!(
                            "AppImage da v{} conferido por SHA-256 e instalado no lugar do atual ({}). Este app vai fechar; abra de novo para usar a versão nova.",
                            expected.version,
                            target.display()
                        ));
                    }
                    Err(e) => {
                        let _ = std::fs::remove_file(&staging);
                        replace_error = e;
                    }
                }
            }
        }
    }
    let home = std::env::var("HOME").map_err(|_| "pasta do usuário (HOME) não encontrada")?;
    let downloads = std::path::PathBuf::from(home).join("Downloads");
    std::fs::create_dir_all(&downloads)
        .map_err(|e| format!("não consegui preparar {}: {e}", downloads.display()))?;
    let dest = downloads.join(&expected.installer_name);
    // Staging aleatório + rename: um symlink plantado em `dest` é
    // substituído como link, nunca seguido até o alvo.
    let staging = downloads.join(format!(
        ".TomadaSmart-update-{}.AppImage.tmp",
        random_urlsafe(9)?
    ));
    write_verified_staging(installer_path, &staging, expected).map_err(|e| {
        format!(
            "não consegui salvar o AppImage conferido em {}: {e}",
            dest.display()
        )
    })?;
    std::fs::rename(&staging, &dest).map_err(|e| {
        let _ = std::fs::remove_file(&staging);
        format!(
            "não consegui salvar o AppImage conferido em {}: {e}",
            dest.display()
        )
    })?;
    let reason = if replace_error.is_empty() {
        String::new()
    } else {
        format!(" Não consegui trocar o AppImage atual ({replace_error}).")
    };
    Ok(format!(
        "AppImage da v{} conferido por SHA-256 e salvo em {}.{} Este app vai fechar; abra esse arquivo para usar a versão nova. (Instalação via .deb não é atualizada por aqui: baixe o .deb novo na página da release.)",
        expected.version,
        dest.display(),
        reason
    ))
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn install_verified_package(
    _installer_path: &std::path::Path,
    _expected: &PendingUpdate,
) -> Result<String, String> {
    Err(format!(
        "a instalação dentro do app não existe para {PLATFORM_LABEL}"
    ))
}

struct BusyGuard<'a>(&'a AtomicBool);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    state: State<'_, AppState>,
    expected_version: String,
    on_progress: tauri::ipc::Channel<UpdateProgress>,
) -> Result<Value, String> {
    if state
        .update_installing
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("já há uma atualização em andamento".into());
    }
    let _guard = BusyGuard(&state.update_installing);
    install_pending_update(app, &state, expected_version, on_progress).await
}

fn cleanup_old_update_dirs() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // Padrão estrito nosso: TomadaSmart-update-<versão>-<12 chars>.
        let Some(rest) = name.strip_prefix("TomadaSmart-update-") else {
            continue;
        };
        let Some((version, suffix)) = rest.rsplit_once('-') else {
            continue;
        };
        if parse_version(version).is_none()
            || suffix.len() != 12
            || !suffix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            continue;
        }
        let old_enough = metadata
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .map(|age| age >= Duration::from_secs(24 * 60 * 60))
            .unwrap_or(false);
        if old_enough {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn version_compare_blocks_downgrade() {
        assert!(parse_version("v3.1") > parse_version("3.0.0"));
        assert!(parse_version("v3.0") == parse_version("3.0.0"));
        assert!(parse_version("v2.9.9") < parse_version("3.0.0"));
        assert_eq!(parse_version("v3.0-beta"), None);
    }

    #[test]
    fn checksum_parser_requires_exact_asset() {
        let hash = "a".repeat(64);
        let (name, _) = update_asset_names("v3.1").expect("plataforma com update");
        let text = format!("{hash}  {name}\n");
        assert_eq!(parse_sha256sums(&text, &name), Some(hash));
        assert_eq!(parse_sha256sums(&text, "outro.exe"), None);
        let duplicated = format!("{text}{text}");
        assert_eq!(
            parse_sha256sums(&duplicated, "TomadaSmart-Windows-v3.1-setup.exe"),
            None
        );
    }

    fn release_fixture(tag: &str, installer_url: &str, installer_size: u64) -> Value {
        let hash = "a".repeat(64);
        let (installer_name, checksum_name) =
            update_asset_names(tag).expect("plataforma com update");
        json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": false,
            "html_url": format!(
                "https://github.com/niscofer/tomadasmart-releases/releases/tag/{tag}"
            ),
            "body": "notas",
            "published_at": "2026-12-26T00:00:00Z",
            "assets": [
                {
                    "id": 10,
                    "name": installer_name,
                    "browser_download_url": installer_url,
                    "size": installer_size,
                    "digest": format!("sha256:{hash}")
                },
                {
                    "id": 11,
                    "name": checksum_name,
                    "browser_download_url": expected_asset_url(tag, checksum_name),
                    "size": 100,
                    "digest": format!("sha256:{}", "b".repeat(64))
                }
            ]
        })
    }

    #[test]
    fn pending_update_requires_official_assets() {
        let tag = "v99.0";
        let (installer_name, _) = update_asset_names(tag).expect("plataforma com update");
        let good_url = expected_asset_url(tag, &installer_name);
        let good = release_fixture(tag, &good_url, 1234);
        assert!(parse_pending_update(&good).unwrap().is_some());

        let bad_url = release_fixture(tag, "https://example.com/pacote", 1234);
        assert!(parse_pending_update(&bad_url).is_err());

        let too_big = release_fixture(tag, &good_url, UPDATE_MAX_INSTALLER_BYTES + 1);
        assert!(parse_pending_update(&too_big).is_err());

        let (old_name, _) = update_asset_names("v2.0").expect("plataforma com update");
        let downgrade = release_fixture("v2.0", &expected_asset_url("v2.0", &old_name), 1234);
        assert!(parse_pending_update(&downgrade).unwrap().is_none());
    }

    #[test]
    fn other_platform_asset_is_not_offered() {
        // Release só com o pacote da OUTRA plataforma: recusar, nunca
        // oferecer instalador Windows no Linux (nem o contrário).
        let tag = "v99.0";
        let (mine, _) = update_asset_names(tag).expect("plataforma com update");
        let other = if mine.ends_with(".exe") {
            format!("TomadaSmart-Linux-{tag}.AppImage")
        } else {
            format!("TomadaSmart-Windows-{tag}-setup.exe")
        };
        let fixture = release_fixture(tag, &expected_asset_url(tag, &other), 1234);
        // Troca o nome do asset pelo da outra plataforma:
        let mut fixture = fixture;
        fixture["assets"][0]["name"] = json!(other);
        assert!(parse_pending_update(&fixture).is_err());
    }

    #[test]
    fn nsis_update_args_preserve_app_data() {
        // Sem /UPDATE o NSIS pede desinstalar e apaga os dados do
        // app; /DELETEAPPDATA, /S e /P também não entram aqui.
        assert_eq!(NSIS_UPDATE_ARGS, ["/UPDATE"]);
        for forbidden in ["/DELETEAPPDATA", "/S", "/P"] {
            assert!(!NSIS_UPDATE_ARGS.contains(&forbidden));
        }
    }

    #[test]
    fn download_url_allowlist() {
        assert!(
            validate_download_url(&reqwest::Url::parse("https://github.com/a/b").unwrap()).is_ok()
        );
        assert!(
            validate_download_url(&reqwest::Url::parse("https://example.com/a").unwrap()).is_err()
        );
        assert!(
            validate_download_url(&reqwest::Url::parse("https://github.com:8443/a").unwrap())
                .is_err()
        );
        assert!(
            validate_download_url(&reqwest::Url::parse("https://user@github.com/a").unwrap())
                .is_err()
        );
    }
}

#[tauri::command]
fn open_external(app: AppHandle, url: String) -> Result<(), String> {
    // Só a página oficial de releases ou a tag exata vX.Y/vX.Y.Z:
    // nada de URL arbitrária nem repo irmão vinda da UI.
    let base = "https://github.com/niscofer/tomadasmart-releases/releases";
    let allowed = url == "https://www.steamgriddb.com/"
        || url == base
        || url
            .strip_prefix(&format!("{base}/tag/"))
            .map(|tag| parse_version(tag).is_some() && tag.starts_with('v'))
            .unwrap_or(false);
    if !allowed {
        return Err("endereço fora da página oficial do projeto".into());
    }
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| e.to_string())
}

// ---------- bandeja / iniciar com o sistema (Windows e Linux) ----------

#[tauri::command]
fn get_autostart(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let manager = app.autolaunch();
    if enabled {
        manager.enable().map_err(|e| e.to_string())?;
    } else {
        manager.disable().map_err(|e| e.to_string())?;
    }
    manager.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_close_to_tray(app: AppHandle, state: State<'_, AppState>, enabled: bool) {
    let patch = desktop_data::DesktopSettingsPatch {
        close_to_tray: Some(enabled),
        ..Default::default()
    };
    if let Ok((settings, changed)) = state.desktop.apply_local_patch(&patch, now_ms()) {
        apply_settings_runtime(&app, &settings);
        if changed {
            schedule_desktop_settings_sync(app, 800, 0);
        }
    } else {
        state.close_to_tray.store(enabled, Ordering::Relaxed);
    }
}

/// Mostra a janela principal, recriando-a se ela foi destruída ao
/// ir para a bandeja. Recriar relê o frontend do zero (tema e
/// preferências voltam do armazenamento do WebView); o estado que
/// importa (sessão, cofre, detector) vive no Rust.
fn show_main(app: &AppHandle) {
    app.state::<AppState>()
        .in_background
        .store(false, Ordering::Relaxed);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        return;
    }
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("TomadaSmart")
        .inner_size(1120.0, 820.0)
        .min_inner_size(760.0, 560.0)
        .center()
        .build();
    if let Ok(window) = built {
        // Fechar-para-bandeja da janela recriada vem do handler
        // global em run() (vale p/ toda janela): registrar outro
        // aqui chamava go_to_tray duas vezes por fechamento.
        let _ = window.set_focus();
    }
}

/// Vai para a bandeja DESTRUINDO janela e WebView (não é hide):
/// na bandeja o processo fica só com o núcleo Rust + detector de
/// jogo opcional, sem o custo de RAM do WebView2/WebKitGTK vivo.
/// O cofre bloqueia ao destruir — janela nova nasce bloqueada e a
/// senha é pedida de novo (mais seguro que manter desbloqueado
/// escondido). Clicar na bandeja recria a janela (show_main).
fn go_to_tray(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.vault.lock();
    if !state.tray_available.load(Ordering::Relaxed) {
        // Sem ícone na bandeja não há como reabrir uma janela
        // destruída: esconde (WebView vivo, RAM maior) em vez de
        // deixar o processo invisível rodando o detector.
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.hide();
        }
        return;
    }
    state.in_background.store(true, Ordering::Relaxed);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.destroy();
    }
}

// ---------- configurações do desktop (arquivo local + nuvem) ----------
//
// Fonte da verdade local: desktop-settings.json no app_data_dir
// (desktop_data.rs). O localStorage do WebView é só espelho de
// abertura — atualizar/reinstalar não apaga mais tema e toggles.
// Sincronização: users/{uid}/desktopSettings/app, só campos
// não-secretos (whitelist), last-write-wins por updatedAtMs.
// Segredo nenhum sobe: sessão, chave SteamGridDB, senha do cofre
// e chaves da Tuya continuam fora daqui.

/// Aplica as preferências no runtime: bandeja, detector e foto de
/// jogo executam nos estados próprios (games.rs/game_art.rs); a
/// preferência mora no arquivo de configurações e é aplicada neles
/// — uma fonte só, sem divergir entre os três arquivos.
fn apply_settings_runtime(app: &AppHandle, settings: &desktop_data::DesktopSettings) {
    let state = app.state::<AppState>();
    // Configuração de outra conta (troca sem logout, sync ainda
    // não reconciliou) não executa sob a conta atual: detector/
    // foto/bandeja do dono anterior não ligam aqui. O sync reseta
    // p/ o dono novo e aplica de novo já reconciliado.
    if let (Some(owner), Some(session)) = (
        settings.owner_uid_hash.as_deref(),
        load_session().ok().flatten(),
    ) {
        if owner != desktop_data::uid_hash(&session.uid) {
            return;
        }
    }
    state
        .close_to_tray
        .store(settings.close_to_tray, Ordering::Relaxed);
    if settings.game_detector_enabled != state.games.is_enabled() {
        state.games.set_enabled(settings.game_detector_enabled);
        if settings.game_detector_enabled {
            spawn_game_detector(app.clone());
        } else {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                flush_game_events(&handle).await;
            });
        }
    }
    if settings.game_art_enabled != state.art.is_enabled() {
        state.art.set_enabled(settings.game_art_enabled);
        if settings.game_art_enabled {
            enqueue_current_game_art(&state);
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                process_game_art(&handle).await;
            });
        }
    }
}

async fn push_desktop_settings(
    uid: &str,
    token: &str,
    settings: &desktop_data::DesktopSettings,
    timeout: Duration,
) -> Result<(), String> {
    let masks = desktop_data::FIRESTORE_FIELD_PATHS
        .iter()
        .map(|f| format!("updateMask.fieldPaths={f}"))
        .collect::<Vec<_>>()
        .join("&");
    let url = format!("{}/desktopSettings/app?{masks}", firestore_base(uid));
    let resp = http_timeout(timeout)?
        .patch(&url)
        .bearer_auth(token)
        .json(&json!({"fields": desktop_data::firestore_fields(settings)}))
        .send()
        .await
        .map_err(|e| format!("rede: {}", e.without_url()))?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", resp.status().as_u16()))
    }
}

/// Uma rodada de sincronização: baixa, decide last-write-wins,
/// aplica o remoto mais novo ou sobe o local. Erro fica visível
/// no diagnóstico (game_status_merged) e no status dos Ajustes.
async fn sync_desktop_settings_once(app: &AppHandle) -> Result<Value, String> {
    let state = app.state::<AppState>();
    let generation = state.auth_generation.load(Ordering::SeqCst);
    let result = async {
        let (uid, token) = ensure_id_token(&state).await?;
        let owner = desktop_data::uid_hash(&uid);
        let (local, _, _, _) = state.desktop.snapshot();
        // Arquivo de outra conta neste PC: não sobe para a conta
        // nova nem ressuscita o detector dela. Volta ao padrão e
        // baixa o documento da conta que entrou.
        let local = match &local.owner_uid_hash {
            Some(existing) if *existing != owner => {
                // Estado local da conta anterior (fila de jogos/
                // foto, chave, cache, cofre) não passa p/ a nova,
                // mesmo se a troca não passou pelo login/logout.
                clear_account_local_state(&state);
                let reset = state.desktop.reset_for_new_owner(owner.clone(), true)?;
                apply_settings_runtime(app, &reset);
                reset
            }
            _ => {
                state.desktop.adopt_owner(&owner);
                state.desktop.snapshot().0
            }
        };
        let doc = get_json(
            &format!("{}/desktopSettings/app", firestore_base(&uid)),
            Some(&token),
        )
        .await?;
        let remote = doc
            .as_ref()
            .map(fs_fields)
            .and_then(|fields| desktop_data::parse_remote(&fields, &local));
        // Conta trocou no meio: nada desta rodada vale para a nova.
        if state.auth_generation.load(Ordering::SeqCst) != generation {
            return Err("sessão trocou durante a sincronização".to_string());
        }
        match desktop_data::merge_decision(&local, remote.as_ref()) {
            desktop_data::MergeDecision::ApplyRemote => {
                let mut remote = remote.expect("remoto presente");
                remote.owner_uid_hash = Some(owner);
                // Edição local durante o download vence o remoto:
                // não atropela; agenda outra rodada p/ ela subir.
                if state.desktop.apply_remote_if_unchanged(remote, &local)? {
                    let applied = state.desktop.snapshot().0;
                    apply_settings_runtime(app, &applied);
                } else {
                    schedule_desktop_settings_sync(app.clone(), 800, 0);
                }
            }
            desktop_data::MergeDecision::PushLocal => {
                // Empate divergente ou migração sem carimbo: carimbo
                // novo para a outra máquina enxergar esta como a
                // mais recente.
                let tie = remote
                    .as_ref()
                    .map(|r| r.updated_at_ms == local.updated_at_ms)
                    .unwrap_or(false);
                let settings = if local.updated_at_ms == 0 {
                    state.desktop.stamp_for_push(now_ms())
                } else if tie {
                    state.desktop.bump_for_push(now_ms())
                } else {
                    local.clone()
                };
                if state.auth_generation.load(Ordering::SeqCst) != generation {
                    return Err("sessão trocou durante a sincronização".to_string());
                }
                push_desktop_settings(&uid, &token, &settings, Duration::from_secs(25)).await?;
                state.desktop.mark_synced(settings.updated_at_ms);
            }
            desktop_data::MergeDecision::UpToDate => {
                state.desktop.mark_synced(local.updated_at_ms);
            }
        }
        Ok(state.desktop.status_json())
    }
    .await;
    if let Err(e) = &result {
        state
            .desktop
            .set_sync_error(format!("sincronização das configurações aguardando: {e}"));
    }
    result
}

/// Serializa rodadas (debounce/retry/login não brigam): quem chega
/// com uma rodada ativa registra o pedido e espera o resultado.
async fn sync_desktop_settings_serialized(app: &AppHandle) -> Result<Value, String> {
    let state = app.state::<AppState>();
    state
        .settings_sync_requested
        .fetch_add(1, Ordering::Relaxed);
    if state.settings_sync_active.swap(true, Ordering::Relaxed) {
        // Espera a rodada ativa (e a repetição dela) terminar.
        for _ in 0..300 {
            if !state.settings_sync_active.load(Ordering::Relaxed) {
                break;
            }
            tauri::async_runtime::spawn(async {
                tokio_sleep_ms(100).await;
            })
            .await
            .ok();
        }
        let (_, _, _, sync_error) = state.desktop.snapshot();
        if sync_error.is_empty() {
            return Ok(state.desktop.status_json());
        }
        return Err(sync_error);
    }
    let mut result;
    loop {
        let seen = state.settings_sync_requested.load(Ordering::Relaxed);
        result = sync_desktop_settings_once(app).await;
        if state.settings_sync_requested.load(Ordering::Relaxed) == seen {
            state.settings_sync_active.store(false, Ordering::Relaxed);
            if state.settings_sync_requested.load(Ordering::Relaxed) == seen
                || state.settings_sync_active.swap(true, Ordering::Relaxed)
            {
                break;
            }
        }
    }
    result
}

/// Sleep sem depender de tokio direto no crate: o runtime async
/// do Tauri roda a future; std::thread dorme fora dele.
async fn tokio_sleep_ms(ms: u64) {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        let _ = tx.send(());
    });
    let _ = tauri::async_runtime::spawn_blocking(move || rx.recv()).await;
}

/// Agenda sincronização com debounce; falha tenta de novo com
/// espera crescente (15 s, 60 s, 5 min) e depois só na próxima
/// mudança/login — sem martelar a rede nem esconder o erro.
fn schedule_desktop_settings_sync(app: AppHandle, delay_ms: u64, attempt: u32) {
    let state = app.state::<AppState>();
    let generation = state
        .settings_sync_requested
        .fetch_add(1, Ordering::Relaxed)
        + 1;
    tauri::async_runtime::spawn(async move {
        if delay_ms > 0 {
            tokio_sleep_ms(delay_ms).await;
        }
        // Mudança mais nova agendou outra rodada: ela cuida.
        let state = app.state::<AppState>();
        if state.settings_sync_requested.load(Ordering::Relaxed) != generation {
            return;
        }
        if sync_desktop_settings_serialized(&app).await.is_err() && attempt < 3 {
            let (_, _, dirty, _) = state.desktop.snapshot();
            if dirty {
                let retry_ms = [15_000, 60_000, 300_000][attempt as usize];
                schedule_desktop_settings_sync(app, retry_ms, attempt + 1);
            }
        }
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DesktopSettingsMigration {
    #[serde(flatten)]
    patch: desktop_data::DesktopSettingsPatch,
    #[serde(default)]
    has_explicit: bool,
}

/// Lê as configurações do arquivo local. Na primeira carga (sem
/// arquivo), o frontend manda o que estava no localStorage para
/// migrar; depois o arquivo manda e o localStorage é só espelho.
#[tauri::command]
fn get_desktop_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    migration: Option<DesktopSettingsMigration>,
) -> Result<Value, String> {
    if let Some(migration) = migration {
        let (_, existed, _, _) = state.desktop.snapshot();
        if !existed {
            let settings = state.desktop.migrate_if_absent(
                &migration.patch,
                migration.has_explicit,
                now_ms(),
            )?;
            apply_settings_runtime(&app, &settings);
            // Sem sessão não há para onde subir ainda; o login
            // sincroniza. (Evita erro de sync na primeira abertura.)
            if load_session().ok().flatten().is_some() {
                schedule_desktop_settings_sync(app, 800, 0);
            }
        }
    }
    Ok(state.desktop.status_json())
}

#[tauri::command]
fn set_desktop_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: desktop_data::DesktopSettingsPatch,
) -> Result<Value, String> {
    let (settings, changed) = state.desktop.apply_local_patch(&patch, now_ms())?;
    apply_settings_runtime(&app, &settings);
    if changed {
        schedule_desktop_settings_sync(app, 800, 0);
    }
    Ok(state.desktop.status_json())
}

/// Ao logar (ou restaurar a sessão): baixa e aplica o mais novo.
#[tauri::command]
async fn sync_desktop_settings(app: AppHandle) -> Result<Value, String> {
    sync_desktop_settings_serialized(&app).await
}

/// Cache local do último dashboard bom da conta atual (histórico
/// de hoje visível mesmo offline/leitura vazia, rotulado com a
/// idade original). Sem login ou cache de outra conta: nada.
#[tauri::command]
fn get_cached_dashboard(state: State<'_, AppState>) -> Option<Value> {
    let session = load_session().ok().flatten()?;
    state.dashboard_cache.read_for(&session.uid)
}

/// O frontend cacheia o dashboard já mesclado (leitura leve +
/// completa). O Rust revalida whitelist/tetos e só grava se for
/// bom e não mais velho que o cache atual da mesma conta.
#[tauri::command]
fn cache_dashboard(state: State<'_, AppState>, dashboard: Value) -> bool {
    let Some(session) = load_session().ok().flatten() else {
        return false;
    };
    state
        .dashboard_cache
        .save_if_good(&session.uid, &dashboard, now_ms())
}

// ---------- detector local de jogo (opt-in) ----------

/// Sincroniza a fila do detector: só início/fim de sessão de jogo
/// (nome ou candidatos + horários) para a área privada do dono,
/// `users/{uid}/gameSessions/{id}` — as regras só-dono atuais já
/// cobrem subcoleções de users/{uid}, nenhuma regra nova. A lista
/// de processos nunca sai do computador. Sem login/rede, a fila
/// fica no arquivo local e tenta de novo na próxima varredura.
/// O caminho do executável (contexto local p/ foto) NÃO entra:
/// os campos abaixo são whitelist. Flush serializado com
/// contador de pedidos: quem chama com um
/// flush em andamento só registra o pedido e o flush atual faz
/// outra passada ao terminar. Sem isso, abertura e fechamento em
/// flushes paralelos podiam gravar fora de ordem (abertura por
/// cima do fechamento = sessão aberta para sempre).
async fn flush_game_events(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.game_flush_requested.fetch_add(1, Ordering::Relaxed);
    if state.game_flush_active.swap(true, Ordering::Relaxed) {
        return;
    }
    loop {
        let seen = state.game_flush_requested.load(Ordering::Relaxed);
        flush_game_events_once(app).await;
        if state.game_flush_requested.load(Ordering::Relaxed) == seen {
            state.game_flush_active.store(false, Ordering::Relaxed);
            // Pedido que chegou entre a checagem e liberar a
            // trava: retoma se ninguém mais pegou.
            if state.game_flush_requested.load(Ordering::Relaxed) == seen
                || state.game_flush_active.swap(true, Ordering::Relaxed)
            {
                break;
            }
        }
    }
}

async fn flush_game_events_once(app: &AppHandle) {
    let state = app.state::<AppState>();
    let generation = state.auth_generation.load(Ordering::SeqCst);
    let pending = state.games.pending_events();
    if pending.is_empty() {
        return;
    }
    let (uid, token) = match ensure_id_token(&state).await {
        Ok(pair) => pair,
        Err(e) => {
            state
                .games
                .set_last_error(format!("sync de jogos aguardando: {e}"));
            return;
        }
    };
    let base = firestore_base(&uid);
    for event in pending {
        // Logout/login no meio do flush: evento da conta
        // anterior não grava na seguinte (a fila foi limpa no
        // logout e a geração mudou).
        if state.auth_generation.load(Ordering::SeqCst) != generation
            || !state
                .games
                .contains_pending(&event.session.id, event.closing)
        {
            return;
        }
        let s = &event.session;
        let fields = json!({
            "kind": {"stringValue": s.kind},
            "gameName": {"stringValue": s.game_name},
            "candidatesJson": {"stringValue":
                serde_json::to_string(&s.candidates).unwrap_or_else(|_| "[]".into())},
            "startMs": {"integerValue": s.start_ms.to_string()},
            "endMs": {"integerValue": s.end_ms.to_string()},
            "platform": {"stringValue": PLATFORM_ID},
            "schemaVersion": {"integerValue": "1"},
            "updatedAtMs": {"integerValue": now_ms().to_string()},
        });
        let masks = [
            "kind",
            "gameName",
            "candidatesJson",
            "startMs",
            "endMs",
            "platform",
            "schemaVersion",
            "updatedAtMs",
        ]
        .iter()
        .map(|f| format!("updateMask.fieldPaths={f}"))
        .collect::<Vec<_>>()
        .join("&");
        let url = format!("{base}/gameSessions/{}?{masks}", pct(&s.id));
        let sent = async {
            let resp = http()?
                .patch(&url)
                .bearer_auth(&token)
                .json(&json!({"fields": fields}))
                .send()
                .await
                .map_err(|e| format!("rede: {e}"))?;
            if resp.status().is_success() {
                Ok(())
            } else {
                Err(format!("HTTP {}", resp.status().as_u16()))
            }
        }
        .await;
        match sent {
            Ok(()) => {
                state.games.mark_synced(&s.id, event.closing);
                state.games.set_last_error(String::new());
            }
            // Para no primeiro erro: ordem preservada, retry
            // depois — e o motivo aparece no diagnóstico.
            Err(e) => {
                state
                    .games
                    .set_last_error(format!("sync de jogos aguardando: {e}"));
                break;
            }
        }
    }
}

// ---------- foto do jogo (cascata + sync da miniatura) ----------

/// Enfileira a foto do jogo confirmado atual (se houver). O
/// discordId/iconHash é resolvido pelo worker sob demanda
/// (leitura rara do snapshot), não na varredura.
fn enqueue_current_game_art(state: &AppState) -> bool {
    if !state.games.is_enabled() || !state.art.is_enabled() {
        return false;
    }
    let Some(open) = state.games.open_session() else {
        return false;
    };
    if open.kind != "matched" || open.game_name.is_empty() {
        return false;
    }
    let sgdb_available = load_sgdb_key().is_some();
    state
        .sgdb_key_known
        .store(sgdb_available, Ordering::Relaxed);
    state
        .art
        .enqueue(&open.game_name, &open.exe_path, None, sgdb_available)
}

/// Baixa imagem de arte com teto de bytes e redirect só p/ hosts
/// permitidos. A validação de verdade (magic/dimensões/decode)
/// é game_art::make_thumbnail.
/// Erro de arte que não melhora com retry (404, host fora da
/// lista, imagem grande demais): vira "sem foto dessa fonte",
/// não backoff eterno re-pedindo o mesmo ícone ao Discord/
/// SteamGridDB a cada 6 h para sempre.
fn art_error_is_permanent(error: &str) -> bool {
    error.starts_with("permanente:")
}

async fn download_art_image(url: &str) -> Result<Vec<u8>, String> {
    if !game_art::allowed_art_url(url) {
        return Err("permanente: endereço de arte fora da lista permitida".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(format!(
            "TomadaSmart-{}/{}",
            PLATFORM_LABEL,
            env!("CARGO_PKG_VERSION")
        ))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || !game_art::allowed_art_url(attempt.url().as_str()) {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|_| "rede ao baixar a foto do jogo".to_string())?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        // 4xx (menos 429) é definitivo p/ esta URL; 5xx/429 e
        // redirect p/ host fora da lista (status 3xx aqui, pois
        // o Policy::custom parou) tratamos: 3xx = permanente,
        // o destino não vai virar permitido no retry.
        if (400..500).contains(&status) && status != 429 || (300..400).contains(&status) {
            return Err(format!("permanente: foto do jogo: HTTP {status}"));
        }
        return Err(format!("foto do jogo: HTTP {status}"));
    }
    if let Some(len) = resp.content_length() {
        if len > game_art::SOURCE_MAX_BYTES as u64 {
            return Err("permanente: foto do jogo grande demais".into());
        }
    }
    let mut bytes: Vec<u8> = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|_| "rede ao baixar a foto do jogo".to_string())?
    {
        if bytes.len() + chunk.len() > game_art::SOURCE_MAX_BYTES {
            return Err("permanente: foto do jogo grande demais".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// GET na API do SteamGridDB com a chave pessoal: cliente SEM
/// redirect (a chave vai no Authorization e não pode ser
/// levada p/ outro host por um 3xx) e corpo com teto (resposta
/// gigante/comprometida não vira OOM na bandeja). Erros nunca
/// ecoam a chave nem a URL (que carrega o nome do jogo).
async fn sgdb_get_json(key: &str, url: &str) -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!(
            "TomadaSmart-{}/{}",
            PLATFORM_LABEL,
            env!("CARGO_PKG_VERSION")
        ))
        .build()
        .map_err(|_| "SteamGridDB indisponível agora".to_string())?;
    let mut resp = client
        .get(url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|_| "SteamGridDB indisponível agora".to_string())?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    const MAX_BYTES: usize = 1024 * 1024;
    if resp
        .content_length()
        .map(|len| len > MAX_BYTES as u64)
        .unwrap_or(false)
    {
        return Err("permanente: resposta do SteamGridDB grande demais".into());
    }
    let mut bytes: Vec<u8> = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|_| "SteamGridDB indisponível agora".to_string())?
    {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err("permanente: resposta do SteamGridDB grande demais".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| "permanente: resposta do SteamGridDB ilegível".into())
}

/// SteamGridDB com a chave pessoal do dono. `Ok(None)` = sem
/// foto dessa fonte (sem match exato, sem grade, 404, arte
/// definitiva ruim) — cai p/ o ícone do Discord. `Err` =
/// transitório (rede/5xx/429) ou chave recusada, p/ o worker
/// decidir backoff × "sem foto". Desligar detector/foto no
/// meio aborta entre as etapas ("interrompida").
async fn sgdb_thumbnail(
    state: &AppState,
    key: &str,
    game_name: &str,
) -> Result<Option<game_art::Thumbnail>, String> {
    let search_url = format!(
        "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
        pct(game_name)
    );
    let search = match sgdb_get_json(key, &search_url).await {
        Ok(value) => value,
        Err(e) if e == "HTTP 404" => return Ok(None),
        Err(e) if art_error_is_permanent(&e) => return Ok(None),
        Err(e) => return Err(sgdb_error(&e)),
    };
    let Some(game_id) = game_art::choose_sgdb_game(&search, game_name) else {
        return Ok(None);
    };
    if !state.games.is_enabled() || !state.art.is_enabled() {
        return Err("interrompida".into());
    }
    let grids_url = format!(
        "https://www.steamgriddb.com/api/v2/grids/game/{game_id}\
         ?dimensions=600x900,660x930,342x482&types=static&nsfw=false&humor=false"
    );
    let grids = match sgdb_get_json(key, &grids_url).await {
        Ok(value) => value,
        Err(e) if e == "HTTP 404" => return Ok(None),
        Err(e) if art_error_is_permanent(&e) => return Ok(None),
        Err(e) => return Err(sgdb_error(&e)),
    };
    let Some(choice) = game_art::choose_sgdb_grid(&grids) else {
        return Ok(None);
    };
    if !state.games.is_enabled() || !state.art.is_enabled() {
        return Err("interrompida".into());
    }
    let bytes = match download_art_image(&choice.url).await {
        Ok(bytes) => bytes,
        Err(e) if art_error_is_permanent(&e) => return Ok(None),
        Err(e) => return Err(e),
    };
    // Arte que não decodifica é definitiva p/ esta grade:
    // sem foto dessa fonte, não loop de re-download a cada 6 h
    // (e o Discord ainda tem a chance dele).
    Ok(game_art::make_thumbnail(&bytes).ok())
}

fn sgdb_error(error: &str) -> String {
    if error.contains("HTTP 401") || error.contains("HTTP 403") {
        "SteamGridDB recusou a chave configurada (confira em Ajustes)".into()
    } else if error.contains("HTTP 429") {
        "SteamGridDB limitou as buscas por agora".into()
    } else {
        "SteamGridDB indisponível agora".into()
    }
}

/// Sincroniza a miniatura (uma vez por jogo, deduplicado pela
/// chave) p/ `users/{uid}/gameArt/{chave}`. Documento pequeno:
/// JPEG ≤48 KiB em bytesValue, bem abaixo do teto de 1 MiB do
/// Firestore. Separado da sessão: sessão não carrega foto.
async fn sync_game_art_thumb(app: &AppHandle, work: &game_art::ArtWork) -> Result<(), String> {
    if !game_art::valid_thumb_b64(&work.thumb_b64) {
        return Err("permanente: miniatura pendente inválida".into());
    }
    let state = app.state::<AppState>();
    let generation = state.auth_generation.load(Ordering::SeqCst);
    let (uid, token) = ensure_id_token(&state)
        .await
        .map_err(|e| format!("foto do jogo aguardando sync: {e}"))?;
    // Logout/troca de conta ou desligar durante a renovação do
    // token: foto da conta anterior não sobe na seguinte.
    if state.auth_generation.load(Ordering::SeqCst) != generation
        || !state.games.is_enabled()
        || !state.art.is_enabled()
        || !state.art.contains(&work.key)
    {
        return Err("interrompida".into());
    }
    // Fonte/dimensões podem vir do arquivo local: whitelist e
    // teto, p/ documento adulterado não subir lixo nem estourar
    // o teto de 1 MiB do Firestore.
    let source = match work.source.as_str() {
        "steam-local" | "steamgriddb" | "discord" => work.source.as_str(),
        _ => "desconhecida",
    };
    let fields = json!({
        "gameName": {"stringValue": work.game_name.chars().take(512).collect::<String>()},
        "thumb": {"bytesValue": work.thumb_b64},
        "mime": {"stringValue": "image/jpeg"},
        "width": {"integerValue": work.width.min(game_art::THUMB_MAX_DIM).to_string()},
        "height": {"integerValue": work.height.min(game_art::THUMB_MAX_DIM).to_string()},
        "source": {"stringValue": source},
        "schemaVersion": {"integerValue": "1"},
        "updatedAtMs": {"integerValue": now_ms().to_string()},
    });
    let masks = [
        "gameName",
        "thumb",
        "mime",
        "width",
        "height",
        "source",
        "schemaVersion",
        "updatedAtMs",
    ]
    .iter()
    .map(|f| format!("updateMask.fieldPaths={f}"))
    .collect::<Vec<_>>()
    .join("&");
    let url = format!(
        "{}/gameArt/{}?{masks}",
        firestore_base(&uid),
        pct(&work.key)
    );
    let resp = http()?
        .patch(&url)
        .bearer_auth(&token)
        .json(&json!({ "fields": fields }))
        .send()
        .await
        .map_err(|_| "rede ao sincronizar a foto do jogo".to_string())?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!(
            "sync da foto do jogo: HTTP {}",
            resp.status().as_u16()
        ))
    }
}

/// Outro aparelho já sincronizou a foto deste jogo? (dedupe entre
/// PCs: não busca de novo). Sem login/rede devolve false e a
/// cascata local segue — a miniatura fica pendente p/ sync.
async fn game_art_already_synced(app: &AppHandle, key: &str) -> bool {
    let state = app.state::<AppState>();
    let Ok((uid, token)) = ensure_id_token(&state).await else {
        return false;
    };
    let url = format!("{}/gameArt/{}", firestore_base(&uid), pct(key));
    match get_json(&url, Some(&token)).await {
        Ok(Some(doc)) => doc
            .get("fields")
            .and_then(|fields| fields.get("thumb"))
            .and_then(|thumb| thumb.get("bytesValue"))
            .and_then(|value| value.as_str())
            // Documento com miniatura inválida (outro aparelho/
            // versão) não conta como foto resolvida: a cascata
            // roda e sobrescreve, senão o Android mostra 🎮
            // para sempre com o marcador "sincronizada" aqui.
            .map(|value| game_art::valid_thumb_b64(value))
            .unwrap_or(false),
        _ => false,
    }
}

/// Ambiguidade respondida no Android libera a foto daquele jogo
/// (antes da resposta, buscar seria chute). Conferência com
/// cadência limitada (10 min por registro, poucos por passada),
/// só com detector+foto ligados e login presente.
async fn check_awaiting_answers(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.games.is_enabled() || !state.art.is_enabled() {
        return;
    }
    let generation = state.auth_generation.load(Ordering::SeqCst);
    let now = now_ms();
    let due: Vec<games::AwaitingAnswer> = state
        .games
        .awaiting_answers()
        .into_iter()
        .filter(|item| {
            item.last_check_ms == 0
                // Relógio do PC voltando: carimbo no futuro
                // além da cadência não trava a conferência.
                || item.last_check_ms > now + 10 * 60 * 1000
                || now.saturating_sub(item.last_check_ms) >= 10 * 60 * 1000
        })
        .take(5)
        .collect();
    if due.is_empty() {
        return;
    }
    let Ok((uid, token)) = ensure_id_token(&state).await else {
        return;
    };
    let pending_ids: Vec<String> = state
        .games
        .pending_events()
        .into_iter()
        .map(|event| event.session.id)
        .collect();
    for item in due {
        if pending_ids.contains(&item.id) {
            // Abertura ainda nem subiu: pergunta não existe lá.
            // Marca a conferência p/ não repetir a cada varredura.
            state.games.note_answer_check(&item.id, false);
            continue;
        }
        let url = format!("{}/gameSessions/{}", firestore_base(&uid), pct(&item.id));
        // Desligou no meio da conferência: para (a resposta
        // continua lá p/ quando religar).
        if !state.games.is_enabled() || !state.art.is_enabled() {
            return;
        }
        match get_json(&url, Some(&token)).await {
            Ok(Some(doc)) => {
                let fields = doc.get("fields").cloned().unwrap_or(Value::Null);
                let answered_ms = fields
                    .get("answeredMs")
                    .and_then(|v| v.get("integerValue"))
                    .and_then(|v| v.as_str())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                if answered_ms == 0 {
                    state.games.note_answer_check(&item.id, false);
                    continue;
                }
                let answered_name = fields
                    .get("answeredGameName")
                    .and_then(|v| v.get("stringValue"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if state.auth_generation.load(Ordering::SeqCst) != generation {
                    return;
                }
                if !answered_name.is_empty() && item.candidates.contains(&answered_name) {
                    state.art.enqueue(
                        &answered_name,
                        &item.exe_path,
                        games::discord_art_for_name(games::SNAPSHOT_JSON, &answered_name),
                        load_sgdb_key().is_some(),
                    );
                }
                state.games.note_answer_check(&item.id, true);
            }
            Ok(None) => state.games.note_answer_check(&item.id, true),
            Err(_) => state.games.note_answer_check(&item.id, false),
        }
    }
}

/// Worker da foto: evento raro, sequencial, fora do polling.
/// Respeita os dois toggles antes de cada busca; desligar para.
async fn process_game_art(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.games.is_enabled() || !state.art.is_enabled() {
        return;
    }
    if state.art_flush_active.swap(true, Ordering::Relaxed) {
        return;
    }
    let generation = state.auth_generation.load(Ordering::SeqCst);
    check_awaiting_answers(app).await;
    let sgdb_known = load_sgdb_key().is_some();
    state.sgdb_key_known.store(sgdb_known, Ordering::Relaxed);
    let works = state.art.pending_work_limited(sgdb_known, 3);
    for work in works {
        if !state.games.is_enabled()
            || !state.art.is_enabled()
            || state.auth_generation.load(Ordering::SeqCst) != generation
            || !state.art.contains(&work.key)
        {
            break;
        }
        let mut work = work;
        // Miniatura pendente inválida (arquivo adulterado) não
        // sincroniza: descarta e volta a ser busca.
        if !work.thumb_b64.is_empty() && !game_art::valid_thumb_b64(&work.thumb_b64) {
            state.art.clear_thumb(&work.key);
            work.thumb_b64.clear();
        }
        if work.thumb_b64.is_empty() {
            if game_art_already_synced(app, &work.key).await {
                state.art.mark_synced(&work.key, "ja-sincronizada");
                continue;
            }
            let mut found: Option<(game_art::Thumbnail, &'static str)> = None;
            let mut transient_error: Option<String> = None;
            let mut tried_sgdb = false;
            let mut sgdb_rejected = false;
            let mut interrupted = false;
            // 1. Capa local do Steam (sem rede).
            if !work.exe_path.is_empty() {
                let roots = game_art::steam_roots();
                if let Some(cover) = game_art::steam_cover_for_exe(&work.exe_path, &roots) {
                    // Leitura com teto (não read() inteiro): capa
                    // trocada por arquivo gigante entre o metadata
                    // e a leitura não vira OOM na bandeja.
                    use std::io::Read;
                    let bytes = std::fs::File::open(&cover).ok().and_then(|file| {
                        let mut buf = Vec::new();
                        file.take(game_art::SOURCE_MAX_BYTES as u64 + 1)
                            .read_to_end(&mut buf)
                            .ok()
                            .map(|_| buf)
                    });
                    if let Some(bytes) = bytes {
                        if bytes.len() <= game_art::SOURCE_MAX_BYTES {
                            if let Ok(thumb) = game_art::make_thumbnail(&bytes) {
                                found = Some((thumb, "steam-local"));
                            }
                        }
                    }
                }
            }
            // 2. SteamGridDB (só com chave pessoal configurada).
            // A chave é relida a cada jogo: remover a chave (ou
            // sair da conta) no meio da fila para o uso dela já
            // no próximo jogo, sem clone velho trabalhando.
            if found.is_none() && state.games.is_enabled() && state.art.is_enabled() {
                if let Some(key) = load_sgdb_key() {
                    tried_sgdb = true;
                    match sgdb_thumbnail(&state, &key, &work.game_name).await {
                        Ok(Some(thumb)) => {
                            found = Some((thumb, "steamgriddb"));
                        }
                        Ok(None) => {}
                        Err(e) if e == "interrompida" => {
                            interrupted = true;
                        }
                        Err(e) if e.contains("recusou a chave") => {
                            // Chave errada não melhora sozinha:
                            // marca recusada (salvar chave nova
                            // invalida o "sem foto") e avisa. Sem
                            // isso, tried_sgdb travava o retry por
                            // 30 dias mesmo após corrigir a chave.
                            sgdb_rejected = true;
                            state.art.set_last_error(e);
                        }
                        Err(e) => transient_error = Some(e),
                    }
                }
            }
            // 3. Ícone público do Discord CDN (snapshot embarcado).
            if found.is_none() && !interrupted && state.games.is_enabled() && state.art.is_enabled()
            {
                let discord = work
                    .discord
                    .clone()
                    .or_else(|| games::discord_art_for_name(games::SNAPSHOT_JSON, &work.game_name));
                if let Some((id, hash)) = discord {
                    if let Some(url) = game_art::discord_icon_url(&id, &hash) {
                        match download_art_image(&url).await {
                            Ok(bytes) => {
                                if let Ok(thumb) = game_art::make_thumbnail(&bytes) {
                                    found = Some((thumb, "discord"));
                                }
                            }
                            Err(e) => {
                                // 404/redirect p/ fora da lista é
                                // definitivo: "sem foto", não
                                // re-pedido ao Discord a cada 6 h.
                                if transient_error.is_none() && !art_error_is_permanent(&e) {
                                    transient_error = Some(e);
                                }
                            }
                        }
                    }
                }
            }
            match found {
                Some((thumb, source)) => {
                    state.art.set_thumb(&work.key, &thumb, source);
                    work.thumb_b64 = {
                        use base64::Engine;
                        base64::engine::general_purpose::STANDARD.encode(&thumb.jpeg)
                    };
                    work.width = thumb.width;
                    work.height = thumb.height;
                    work.source = source.to_string();
                }
                None => {
                    if interrupted {
                        // Desligou no meio: não conclui nada
                        // sobre a foto; fica pendente p/ religar.
                        break;
                    }
                    // 4. Sem foto: 🎮. Erro transitório re-tenta
                    // depois; ausência confirmada vira "none".
                    if let Some(error) = transient_error {
                        state.art.mark_failed(&work.key, &error, 6 * 3600);
                    } else {
                        state.art.mark_none(&work.key, tried_sgdb, sgdb_rejected);
                    }
                    continue;
                }
            }
        }
        // Antes de sincronizar, os dois toggles e a fila da
        // conta atual mandam: desligar/sair da conta durante a
        // busca não sobe foto depois (fica pendente local).
        if !state.games.is_enabled() || !state.art.is_enabled() || !state.art.contains(&work.key) {
            break;
        }
        match sync_game_art_thumb(app, &work).await {
            Ok(()) => state.art.mark_synced(&work.key, &work.source),
            // Desligou/saiu da conta no meio: sem backoff nem
            // conclusão — fica pendente p/ quando religar.
            Err(e) if e == "interrompida" => break,
            Err(e) if art_error_is_permanent(&e) => {
                state.art.clear_thumb(&work.key);
                state.art.mark_failed(&work.key, &e, 6 * 3600);
            }
            Err(e) => state.art.mark_failed(&work.key, &e, 10 * 60),
        }
    }
    state.art_flush_active.store(false, Ordering::Relaxed);
}

/// Thread do detector: só existe com o opt-in ligado. Varredura
/// adaptativa (60 s sem jogo / 30 s com jogo), sync só quando há
/// início/fim na fila. Ao desligar, a thread sai e o índice do
/// snapshot já foi descartado em set_enabled.
fn spawn_game_detector(app: AppHandle) {
    let state = app.state::<AppState>();
    if state.games.running.swap(true, Ordering::Relaxed) {
        return;
    }
    let games = state.games.clone();
    std::thread::spawn(move || {
        // Contador no id: mesmo se o aleatório falhar, duas
        // sessões no mesmo milissegundo não colidem no Firestore.
        let counter = AtomicU64::new(0);
        // Foto: enfileira quando o jogo confirmado MUDA (não a
        // cada varredura — busca é evento raro fora do polling).
        let mut last_art_game = String::new();
        loop {
            while games.is_enabled() {
                let poll = games.scan_once(&|| {
                    format!(
                        "{}-{}-{}-{}",
                        now_ms(),
                        PLATFORM_ID,
                        counter.fetch_add(1, Ordering::Relaxed),
                        random_urlsafe(6).unwrap_or_default()
                    )
                });
                let state = app.state::<AppState>();
                let current_game = games
                    .open_session()
                    .filter(|open| open.kind == "matched")
                    .map(|open| open.game_name)
                    .unwrap_or_default();
                if current_game != last_art_game {
                    last_art_game = current_game.clone();
                    if !current_game.is_empty() {
                        enqueue_current_game_art(&state);
                    }
                }
                // Checagem leve: sem clonar a fila/miniaturas a
                // cada varredura só p/ saber se há foto pendente.
                let art_due = state.art.is_enabled()
                    && (state
                        .art
                        .has_pending_work(state.sgdb_key_known.load(Ordering::Relaxed))
                        || !games.awaiting_answers().is_empty());
                if !games.pending_events().is_empty() || art_due {
                    // Fora da thread de varredura: cascata de
                    // foto/rede lenta (dezenas de segundos) não
                    // pode atrasar detectar o fim do jogo.
                    // Flush e foto têm trava própria contra
                    // execução paralela duplicada.
                    let handle = app.clone();
                    tauri::async_runtime::spawn(async move {
                        flush_game_events(&handle).await;
                        process_game_art(&handle).await;
                    });
                }
                games::sleep_while_enabled(&games, poll);
            }
            last_art_game.clear();
            games.running.store(false, Ordering::Relaxed);
            // Fechamento ao desligar também tenta subir já.
            tauri::async_runtime::block_on(flush_game_events(&app));
            // Desligar→ligar durante a saída: o spawn novo viu
            // `running` ainda true e desistiu; quem retoma é esta
            // thread, senão o detector ficava ligado sem varrer.
            if !games.is_enabled() || games.running.swap(true, Ordering::Relaxed) {
                break;
            }
        }
    });
}

fn game_status_merged(state: &AppState) -> Value {
    let mut status = state.games.status_json();
    if let (Some(obj), Some(art)) = (
        status.as_object_mut(),
        state.art.status_json().as_object().cloned(),
    ) {
        obj.extend(art);
        // Só sim/não: a chave nunca volta ao frontend. E sem
        // reler o cofre do sistema a cada poll de status da
        // tela (5 s): a presença é cacheada ao salvar/remover/
        // usar a chave e na subida do app.
        obj.insert(
            "sgdbKeyConfigured".into(),
            Value::Bool(state.sgdb_key_known.load(Ordering::Relaxed)),
        );
        let (settings, _, settings_dirty, settings_sync_error) = state.desktop.snapshot();
        obj.insert(
            "desktopSettingsSyncError".into(),
            Value::String(settings_sync_error),
        );
        obj.insert("desktopSettingsDirty".into(), Value::Bool(settings_dirty));
        obj.insert(
            "desktopSettingsUpdatedAtMs".into(),
            json!(settings.updated_at_ms),
        );
    }
    status
}

#[tauri::command]
fn game_detector_status(app: AppHandle, state: State<'_, AppState>) -> Value {
    // Watchdog: detector ligado sem thread varrendo (morreu/
    // corrida de spawn) religa aqui — antes ficava "ligado"
    // sem nunca detectar, sem erro nenhum na tela.
    if state.games.is_enabled() && !state.games.running.load(Ordering::Relaxed) {
        spawn_game_detector(app);
    }
    game_status_merged(&state)
}

/// Toggle "mostrar foto do jogo": desligar para as buscas na
/// hora (o worker confere antes de cada fonte). Ligar enfileira
/// o jogo atual, se houver.
#[tauri::command]
fn set_game_art(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> Value {
    let patch = desktop_data::DesktopSettingsPatch {
        game_art_enabled: Some(enabled),
        ..Default::default()
    };
    if let Ok((settings, changed)) = state.desktop.apply_local_patch(&patch, now_ms()) {
        apply_settings_runtime(&app, &settings);
        if changed {
            schedule_desktop_settings_sync(app, 800, 0);
        }
    } else {
        state.art.set_enabled(enabled);
    }
    game_status_merged(&state)
}

/// Salva/remove a chave pessoal do SteamGridDB (vazio remove).
/// Guardada só no cofre do sistema; chave nova re-tenta jogos
/// que ficaram sem foto sem ter tentado essa fonte.
#[tauri::command]
fn set_steamgriddb_key(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
) -> Result<Value, String> {
    if key.trim().is_empty() {
        clear_sgdb_key();
        state.sgdb_key_known.store(false, Ordering::Relaxed);
        return Ok(game_status_merged(&state));
    }
    let key = game_art::validate_sgdb_key(&key)?;
    save_sgdb_key(&key)?;
    state.sgdb_key_known.store(true, Ordering::Relaxed);
    state.art.invalidate_none_without_sgdb();
    enqueue_current_game_art(&state);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        process_game_art(&handle).await;
    });
    Ok(game_status_merged(&state))
}

/// Jogo personalizado do dono (regra local nome+executável):
/// cobre repack renomeado e jogo fora da lista interna.
#[tauri::command]
fn add_custom_game(state: State<'_, AppState>, name: String, exe: String) -> Result<Value, String> {
    state.games.add_custom_game(&name, &exe)?;
    Ok(game_status_merged(&state))
}

#[tauri::command]
fn remove_custom_game(state: State<'_, AppState>, exe: String) -> Value {
    state.games.remove_custom_game(&exe);
    game_status_merged(&state)
}

#[tauri::command]
fn set_game_detector(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> Value {
    let patch = desktop_data::DesktopSettingsPatch {
        game_detector_enabled: Some(enabled),
        ..Default::default()
    };
    if let Ok((settings, changed)) = state.desktop.apply_local_patch(&patch, now_ms()) {
        // apply_settings_runtime liga/desliga o detector (spawn ou
        // flush do fechamento) a partir da preferência persistida.
        apply_settings_runtime(&app, &settings);
        if changed {
            schedule_desktop_settings_sync(app, 800, 0);
        }
    } else if enabled {
        state.games.set_enabled(true);
        spawn_game_detector(app);
    } else {
        state.games.set_enabled(false);
        let app2 = app.clone();
        tauri::async_runtime::spawn(async move {
            flush_game_events(&app2).await;
        });
    }
    game_status_merged(&state)
}

/// Sem core dump: um crash não pode gravar em disco a memória com
/// chaves do cofre desbloqueado, senha ou refresh token. No Linux,
/// RLIMIT_CORE=0 não basta quando o core_pattern é um pipe
/// (systemd-coredump); PR_SET_DUMPABLE=0 fecha essa porta também.
#[cfg(unix)]
fn harden_process() {
    unsafe {
        let no_core = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        libc::setrlimit(libc::RLIMIT_CORE, &no_core);
        #[cfg(target_os = "linux")]
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
    }
}

#[cfg(not(unix))]
fn harden_process() {}

pub fn run() {
    harden_process();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            auth_status,
            login_google,
            logout,
            fetch_dashboard,
            check_update,
            install_update,
            open_external,
            get_autostart,
            set_autostart,
            set_close_to_tray,
            get_desktop_settings,
            set_desktop_settings,
            sync_desktop_settings,
            get_cached_dashboard,
            cache_dashboard,
            game_detector_status,
            set_game_detector,
            add_custom_game,
            remove_custom_game,
            set_game_art,
            set_steamgriddb_key,
            vault::vault_status,
            vault::vault_unlock,
            vault::vault_unlock_hello,
            vault::vault_hello_status,
            vault::vault_hello_disable,
            vault::vault_lock,
            vault::plug_state,
            vault::plug_command
        ])
        .setup(|app| {
            cleanup_old_update_dirs();
            // Detector de jogo: opt-in persistido localmente
            // (desligado por padrão). Se estava ligado, a thread
            // sobe já — inclusive no autostart minimizado, sem
            // janela/WebView.
            if let Ok(dir) = app.path().app_data_dir() {
                let _ = std::fs::create_dir_all(&dir);
                app.state::<AppState>().games.load_persisted(&dir);
                app.state::<AppState>().art.load_persisted(&dir);
                // Presença da chave SteamGridDB: uma leitura do
                // cofre na subida; depois só ao salvar/remover/usar.
                app.state::<AppState>()
                    .sgdb_key_known
                    .store(load_sgdb_key().is_some(), Ordering::Relaxed);
                // Configurações persistentes + cache do dashboard:
                // detector/foto semeiam do estado real existente;
                // havendo arquivo, ele manda (bandeja/detector/foto
                // aplicados já, inclusive no autostart sem janela).
                let state = app.state::<AppState>();
                state
                    .desktop
                    .load(&dir, state.games.is_enabled(), state.art.is_enabled());
                state.dashboard_cache.load(&dir);
                let (settings, settings_exist, _, _) = state.desktop.snapshot();
                // Sessão restaurada de outra conta que a do arquivo
                // local: limpa o estado da anterior ANTES de aplicar
                // qualquer preferência ou subir o detector dela.
                let owner_mismatch = match (
                    settings.owner_uid_hash.as_deref(),
                    load_session().ok().flatten(),
                ) {
                    (Some(owner), Some(session)) => owner != desktop_data::uid_hash(&session.uid),
                    _ => false,
                };
                if owner_mismatch {
                    clear_account_local_state(&state);
                } else if settings_exist {
                    apply_settings_runtime(app.handle(), &settings);
                }
                // Sessão restaurada: reconcilia com a nuvem mesmo
                // sem janela (autostart na bandeja). O frontend
                // também sincroniza ao abrir e aplica o resultado.
                if load_session().ok().flatten().is_some() {
                    schedule_desktop_settings_sync(app.handle().clone(), 1500, 0);
                }
            }
            if app.state::<AppState>().games.is_enabled() {
                spawn_game_detector(app.handle().clone());
            } else if !app.state::<AppState>().games.pending_events().is_empty() {
                // Fila de fechamento de uma sessão anterior com o
                // detector já desligado: tenta subir mesmo assim,
                // senão o registro ficava aberto no Firestore até
                // o dono religar o detector.
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    flush_game_events(&handle).await;
                });
            }
            // Auto-lock do cofre garantido no Rust: a cada minuto,
            // mesmo com a janela oculta/minimizada ou o timer da UI
            // estrangulado pelo WebKitGTK, cofre vencido (30 min) é
            // bloqueado e zerado. Não depende do frontend. A mesma
            // cadência é o watchdog do detector: ligado sem thread
            // varrendo (morreu na bandeja, sem ninguém abrir os
            // Ajustes p/ o watchdog da tela) religa aqui.
            let lock_handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(60));
                let state = lock_handle.state::<AppState>();
                state.vault.is_unlocked_fresh();
                if state.games.is_enabled() && !state.games.running.load(Ordering::Relaxed) {
                    spawn_game_detector(lock_handle.clone());
                }
            });
            let show = MenuItem::with_id(app, "show", "Abrir o TomadaSmart", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::with_id("main")
                .tooltip("TomadaSmart")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "show" => show_main(app),
                    "quit" => {
                        app.state::<AppState>()
                            .quitting
                            .store(true, Ordering::Relaxed);
                        // Fecha a sessão de jogo aberta e tenta
                        // subir o fechamento antes de sair (a fila
                        // local guarda se não der).
                        app.state::<AppState>().games.close_open_now();
                        let handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            flush_game_events(&handle).await;
                            handle.exit(0);
                        });
                        // Rede lenta não segura a saída: em 4 s
                        // sai de qualquer jeito (a fila persiste).
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_secs(4));
                            handle.exit(0);
                        });
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            // Bandeja é conveniência: no Linux ela depende de
            // libayatana-appindicator/ambiente com indicador; sem
            // isso o app abre normal, só sem ícone na bandeja.
            match tray.build(app) {
                Ok(_) => app
                    .state::<AppState>()
                    .tray_available
                    .store(true, Ordering::Relaxed),
                Err(e) => {
                    eprintln!("TomadaSmart: bandeja indisponível neste ambiente: {e}")
                }
            }
            if std::env::args().any(|a| a == "--minimized")
                && app
                    .state::<AppState>()
                    .tray_available
                    .load(Ordering::Relaxed)
            {
                // Autostart: nasce na bandeja sem WebView vivo.
                // Sem bandeja, abre a janela — processo invisível
                // no login é pior que janela aberta.
                go_to_tray(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                // Bandeja (destruindo o WebView) quando o usuário
                // pediu fechar-para-bandeja OU o detector de jogo
                // está ligado — ele precisa do processo vivo, mas
                // não da janela.
                if state.close_to_tray.load(Ordering::Relaxed) || state.games.is_enabled() {
                    api.prevent_close();
                    go_to_tray(window.app_handle());
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("erro ao iniciar o TomadaSmart")
        .run(|app, event| {
            // Sem janela (destruída na bandeja) o processo NÃO
            // encerra sozinho; só o "Sair" da bandeja encerra.
            if let RunEvent::ExitRequested { api, .. } = event {
                let state = app.state::<AppState>();
                if state.in_background.load(Ordering::Relaxed)
                    && !state.quitting.load(Ordering::Relaxed)
                {
                    api.prevent_exit();
                }
            }
        });
}
