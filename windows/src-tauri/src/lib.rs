//! TomadaSmart desktop (Windows + Linux) v3.1 — núcleo Rust (Tauri 2).
//!
//! Leitura + comando com cofre (ver vault.rs):
//! - Chaves da Tuya só chegam cifradas do celular e só abrem com a
//!   senha do cofre digitada aqui; sem conta Google e sem senha,
//!   ninguém comanda. Sem escrever no Firestore: só GETs na área
//!   privada do próprio usuário logado
//!   (`users/{uid}/...`), protegida pelas regras só-dono atuais.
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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, State, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;
use tauri_plugin_opener::OpenerExt;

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
const GOOGLE_CLIENT_SECRET: Option<&str> =
    match option_env!("TOMADAS_DESKTOP_GOOGLE_CLIENT_SECRET") {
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
    pending_update: Mutex<Option<PendingUpdate>>,
    update_installing: AtomicBool,
    login_busy: AtomicBool,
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
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| keyring_unavailable(&e))?;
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
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| keyring_unavailable(&e))?;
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

// ---------- HTTP ----------

fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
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
    serde_json::from_str(&text).map(Some).map_err(|e| e.to_string())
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
        return Err(format!("HTTP {} {}", status.as_u16(), detail).trim().to_string());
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
    GOOGLE_CLIENT_ID.map(|s| !s.trim().is_empty()).unwrap_or(false)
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
    listener
        .set_nonblocking(true)
        .map_err(|e| e.to_string())?;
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
                            if buf.len() >= 8192
                                || buf.windows(4).any(|w| w == b"\r\n\r\n")
                            {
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
                            "conexões estranhas demais na escuta do login; tente de novo"
                                .into(),
                        );
                    }
                    continue;
                }
                let (title, body) = if params.contains_key("code") {
                    ("Login concluído", "Pode fechar esta aba e voltar ao TomadaSmart.")
                } else {
                    ("Login não concluído", "Volte ao TomadaSmart e tente de novo.")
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
    let code = tauri::async_runtime::spawn_blocking(move || {
        wait_oauth_callback(listener, oauth_state)
    })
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
    let access = google.get("access_token").and_then(|v| v.as_str()).unwrap_or("");
    let id_token_google = google.get("id_token").and_then(|v| v.as_str()).unwrap_or("");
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
    let session = session.ok_or_else(|| format!("o Firebase recusou a credencial do Google ({last_err})"))?;
    let uid = session.get("localId").and_then(|v| v.as_str()).unwrap_or("");
    let refresh = session.get("refreshToken").and_then(|v| v.as_str()).unwrap_or("");
    let id_token = session.get("idToken").and_then(|v| v.as_str()).unwrap_or("");
    if uid.is_empty() || refresh.is_empty() || id_token.is_empty() {
        return Err("o Firebase respondeu sem sessão completa".into());
    }
    let expires_in: u64 = session
        .get("expiresIn")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(3600);
    save_session(&Session {
        uid: uid.to_string(),
        email: session.get("email").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        name: session.get("displayName").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        refresh_token: refresh.to_string(),
    })?;
    *state.id_token.lock().map_err(|_| "estado interno")? =
        Some((id_token.to_string(), now_ms() + expires_in * 1000));
    Ok(())
}

#[tauri::command]
fn logout(state: State<'_, AppState>) {
    state.vault.lock();
    // Sair da conta também esquece a senha do Hello neste PC:
    // outra conta não herda o segredo da anterior.
    vault::hello_forget();
    clear_session();
    if let Ok(mut cache) = state.id_token.lock() {
        *cache = None;
    }
}

async fn ensure_id_token(state: &AppState) -> Result<(String, String), String> {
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
        if e.contains("TOKEN_EXPIRED") || e.contains("INVALID_REFRESH_TOKEN")
            || e.contains("USER_DISABLED") || e.contains("USER_NOT_FOUND")
        {
            clear_session();
            "a sessão expirou; entre com o Google de novo".to_string()
        } else {
            e
        }
    })?;
    let id_token = renewed.get("id_token").and_then(|v| v.as_str()).unwrap_or("");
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

// ---------- Firestore (somente GET, whitelist de campos) ----------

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
    let recent_days: Vec<String> = recent_days
        .unwrap_or_default()
        .into_iter()
        .filter(|d| {
            d.len() == 10
                && d.bytes().enumerate().all(|(i, b)| {
                    if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() }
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
    let mut synced_at: u64 = raw
        .get("updatedAtMs")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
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
                let hash = item.get("hash").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if hash.is_empty() {
                    continue;
                }
                devices.push(DeviceMeta {
                    hash,
                    name: item.get("name").and_then(|v| v.as_str()).unwrap_or("Tomada").chars().take(80).collect(),
                    icon: item.get("icon").and_then(|v| v.as_str()).unwrap_or("🔌").chars().take(8).collect(),
                });
            }
        }
    }
    let legacy_only = devices.is_empty();
    if legacy_only {
        devices.push(DeviceMeta {
            hash: String::new(),
            name: raw.get("plugName").and_then(|v| v.as_str()).unwrap_or("Tomada").to_string(),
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
                if let Some(doc) =
                    get_json(&format!("{base}/dailySummaries{suffix}/{day}"), Some(&token)).await?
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
        if !dev.hash.is_empty() && dev.hash == legacy_hash && summaries.is_empty() && history.is_empty() {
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
                "dia", "parcial", "kwh_estimado", "custo_estimado_brl", "tarifa_brl_kwh",
                "bandeira", "potencia_media_observada_w", "potencia_maxima_registrada_w",
                "tempo_uso_ativo_min", "tempo_standby_min", "tempo_observado_min",
                "leituras", "gerado_em", "updatedAtMs",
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
            a.get("dia").and_then(|v| v.as_str()).cmp(&b.get("dia").and_then(|v| v.as_str()))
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
        obj.get(key).and_then(|v| v.as_bool()).map(|b| json!(b)).unwrap_or(Value::Null)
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

    Ok(json!({
        "partial": !recent_days.is_empty(),
        "syncedAtMs": if synced_at > 0 { json!(synced_at) } else { Value::Null },
        "settings": settings,
        "devices": out_devices,
        "batch": batch,
    }))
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
    format!(
        "https://github.com/niscofer/tomadasmart-releases/releases/download/{tag}/{name}"
    )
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
    let current_parts = parse_version(env!("CARGO_PKG_VERSION"))
        .ok_or("versão instalada em formato inesperado")?;
    if version_parts <= current_parts {
        return Ok(None);
    }
    let version = version_label(version_parts);
    let expected_tag = format!("v{version}");
    let expected_tag_patch = format!("v{version}.0");
    if tag != expected_tag && tag != expected_tag_patch {
        return Err(format!(
            "tag da release fora do padrão combinado: {tag}"
        ));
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
            .filter(|hash| {
                hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())
            })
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
            *url == format!(
                "https://github.com/niscofer/tomadasmart-releases/releases/tag/{tag}"
            )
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
    serde_json::from_slice(&bytes)
        .map_err(|_| "resposta da release em formato inesperado".into())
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
    let current = version_label(
        parse_version(env!("CARGO_PKG_VERSION")).unwrap_or((3, 0, 0)),
    );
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
        let fresh = fetch_pending_update().await?.ok_or(
            "a atualização não está mais disponível; procure de novo",
        )?;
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
            let _ =
                std::fs::set_permissions(&update_dir, std::fs::Permissions::from_mode(0o700));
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
                if downloaded > expected.installer_size
                    || downloaded > UPDATE_MAX_INSTALLER_BYTES
                {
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
            send_update_progress(&on_progress, "verifying", downloaded, expected.installer_size);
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
                return Err(format!("não consegui reler o instalador conferido: {error}"));
            }
        };
        if on_disk.len() as u64 != expected.installer_size
            || format!("{:x}", Sha256::digest(&on_disk)) != expected.installer_digest
        {
            cleanup(&installer_path);
            return Err(
                "instalador no disco diferente do conferido; nada foi instalado".into(),
            );
        }
        drop(on_disk);

        send_update_progress(
            &on_progress,
            "installing",
            expected.installer_size,
            expected.installer_size,
        );
        let message = install_verified_package(&installer_path, &expected)?;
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

/// Passo final, já com o pacote conferido por tamanho e SHA-256.
#[cfg(target_os = "windows")]
fn install_verified_package(
    installer_path: &std::path::Path,
    expected: &PendingUpdate,
) -> Result<String, String> {
    std::process::Command::new(installer_path)
        .spawn()
        .map_err(|e| format!("não consegui abrir o instalador conferido: {e}"))?;
    Ok(format!(
        "Instalador da v{} conferido por SHA-256 e aberto. Este app vai fechar para a instalação continuar.",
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
                    .and_then(|()| {
                        std::fs::rename(&staging, &target).map_err(|e| e.to_string())
                    });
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
        format!("não consegui salvar o AppImage conferido em {}: {e}", dest.display())
    })?;
    std::fs::rename(&staging, &dest).map_err(|e| {
        let _ = std::fs::remove_file(&staging);
        format!("não consegui salvar o AppImage conferido em {}: {e}", dest.display())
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
        assert_eq!(
            parse_sha256sums(&text, "outro.exe"),
            None
        );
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
        let downgrade =
            release_fixture("v2.0", &expected_asset_url("v2.0", &old_name), 1234);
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
    fn download_url_allowlist() {
        assert!(validate_download_url(
            &reqwest::Url::parse("https://github.com/a/b").unwrap()
        ).is_ok());
        assert!(validate_download_url(
            &reqwest::Url::parse("https://example.com/a").unwrap()
        ).is_err());
        assert!(validate_download_url(
            &reqwest::Url::parse("https://github.com:8443/a").unwrap()
        ).is_err());
        assert!(validate_download_url(
            &reqwest::Url::parse("https://user@github.com/a").unwrap()
        ).is_err());
    }
}


#[tauri::command]
fn open_external(app: AppHandle, url: String) -> Result<(), String> {
    // Só a página oficial de releases ou a tag exata vX.Y/vX.Y.Z:
    // nada de URL arbitrária nem repo irmão vinda da UI.
    let base = "https://github.com/niscofer/tomadasmart-releases/releases";
    let allowed = url == base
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
fn set_close_to_tray(state: State<'_, AppState>, enabled: bool) {
    state.close_to_tray.store(enabled, Ordering::Relaxed);
}

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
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
            // Auto-lock do cofre garantido no Rust: a cada minuto,
            // mesmo com a janela oculta/minimizada ou o timer da UI
            // estrangulado pelo WebKitGTK, cofre vencido (30 min) é
            // bloqueado e zerado. Não depende do frontend.
            let lock_handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(60));
                lock_handle.state::<AppState>().vault.is_unlocked_fresh();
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
                    "quit" => app.exit(0),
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
            if let Err(e) = tray.build(app) {
                eprintln!("TomadaSmart: bandeja indisponível neste ambiente: {e}");
            }
            if std::env::args().any(|a| a == "--minimized") {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if state.close_to_tray.load(Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("erro ao iniciar o TomadaSmart");
}
