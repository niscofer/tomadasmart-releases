//! Cofre de chaves + comando pelo PC (ideia do usuário, 26/12/2026).
//!
//! Desenho: o Android guarda no Firestore do dono
//! (`users/{uid}/vault/keys`, regras só-dono) apenas o texto cifrado
//! das chaves da Tuya (PBKDF2-HMAC-SHA256 600 mil iterações +
//! AES-256-GCM, senha definida pelo usuário). Aqui, após login Google
//! na conta dele, baixamos o cofre e só descriptografamos com a senha
//! digitada localmente. Senha e chaves descriptografadas vivem só em
//! memória deste processo (nunca em disco, nunca em log, nunca para
//! o frontend) e são apagadas ao bloquear, sair da conta ou fechar.
//!
//! Limites honestos: malware rodando com o app desbloqueado, ou
//! sessão Google + senha roubadas juntas, vencem qualquer desenho
//! deste tipo. Sem a conta e sem a senha, o cofre é ilegível.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{ensure_id_token, firestore_base, fs_fields, get_json, now_ms, pct, AppState};
use tauri::State;

const VAULT_FORMAT: &str = "tomadasmart-key-vault";
const AUTO_LOCK_MS: u64 = 30 * 60 * 1000;

#[derive(Clone)]
pub struct VaultDevice {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub hash: String,
}

#[derive(Clone)]
pub struct UnlockedVault {
    access_id: String,
    access_secret: String,
    region: String,
    devices: Vec<VaultDevice>,
    unlocked_at_ms: u64,
    vault_updated_at_ms: i64,
    tuya_token: Option<(String, u64)>,
}

impl UnlockedVault {
    fn wipe(&mut self) {
        wipe_string(&mut self.access_id);
        wipe_string(&mut self.access_secret);
        if let Some((token, _)) = &mut self.tuya_token {
            wipe_string(token);
        }
        for d in &mut self.devices {
            wipe_string(&mut d.id);
        }
    }
}

fn wipe_string(s: &mut String) {
    // Melhor esforço: sobrescreve os bytes antes de liberar.
    unsafe {
        for b in s.as_mut_vec().iter_mut() {
            *b = 0;
        }
    }
    s.clear();
    s.shrink_to_fit();
}

#[derive(Default)]
pub struct VaultState {
    unlocked: Mutex<Option<UnlockedVault>>,
    failures: Mutex<(u32, Option<Instant>)>,
    command_busy: AtomicBool,
    unlock_busy: AtomicBool,
}

impl VaultState {
    pub fn lock(&self) {
        if let Ok(mut slot) = self.unlocked.lock() {
            if let Some(mut vault) = slot.take() {
                vault.wipe();
            }
        }
    }
    pub(crate) fn is_unlocked_fresh(&self) -> bool {
        if let Ok(mut slot) = self.unlocked.lock() {
            if let Some(vault) = slot.as_ref() {
                if now_ms().saturating_sub(vault.unlocked_at_ms) <= AUTO_LOCK_MS {
                    return true;
                }
            }
            if let Some(mut vault) = slot.take() {
                vault.wipe();
            }
        }
        false
    }
}

// ---------- cripto (PBKDF2-HMAC-SHA256 + AES-256-GCM) ----------

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    for b in key_block.iter() {
        inner.update([b ^ 0x36]);
    }
    inner.update(data);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    for b in key_block.iter() {
        outer.update([b ^ 0x5c]);
    }
    outer.update(inner_hash);
    outer.finalize().into()
}

fn pbkdf2_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut block = Vec::with_capacity(salt.len() + 4);
    block.extend_from_slice(salt);
    block.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &block);
    let mut out = u;
    for _ in 1..iterations {
        u = hmac_sha256(password, &u);
        for i in 0..32 {
            out[i] ^= u[i];
        }
    }
    out
}

fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(s.trim())
        .map_err(|_| "cofre inválido (base64)".to_string())
}

fn decrypt_vault(
    fields: &std::collections::HashMap<String, Value>,
    password: &str,
) -> Result<UnlockedVault, String> {
    let format = fields.get("format").and_then(|v| v.as_str()).unwrap_or("");
    if format != VAULT_FORMAT {
        return Err("cofre em formato não reconhecido; crie de novo no celular".into());
    }
    if fields.get("version").and_then(|v| v.as_i64()) != Some(1)
        || fields.get("kdf").and_then(|v| v.as_str()) != Some("PBKDF2WithHmacSHA256")
    {
        return Err("cofre em versão não reconhecida; crie de novo no celular".into());
    }
    let iterations = fields
        .get("iterations")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if !(600_000..=2_000_000).contains(&iterations) {
        return Err("cofre inválido (iterações fora do esperado)".into());
    }
    let salt = b64_decode(fields.get("salt").and_then(|v| v.as_str()).unwrap_or(""))?;
    let iv = b64_decode(fields.get("iv").and_then(|v| v.as_str()).unwrap_or(""))?;
    let data = b64_decode(fields.get("data").and_then(|v| v.as_str()).unwrap_or(""))?;
    if salt.len() != 16 || iv.len() != 12 || data.is_empty() || data.len() > 100_000 {
        return Err("cofre inválido (tamanhos)".into());
    }
    let mut key_bytes = pbkdf2_sha256(password.as_bytes(), &salt, iterations as u32);
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key_bytes));
    let plain = cipher
        .decrypt(Nonce::from_slice(&iv), data.as_ref())
        .map_err(|_| "senha do cofre incorreta (ou cofre adulterado)".to_string());
    key_bytes.fill(0);
    let mut plain = plain?;
    let payload: Value = match serde_json::from_slice(&plain) {
        Ok(payload) => payload,
        Err(_) => {
            plain.fill(0);
            return Err("cofre aberto, mas conteúdo inválido".into());
        }
    };
    // O texto claro já virou Value; zera o buffer cru (as cópias em
    // String dentro do Value são o limite honesto deste desenho).
    plain.fill(0);
    let access_id = payload
        .pointer("/keys/accessId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let access_secret = payload
        .pointer("/keys/accessSecret")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if access_id.is_empty()
        || access_secret.is_empty()
        || access_id.len() > 200
        || access_secret.len() > 200
    {
        return Err("cofre sem chaves completas; crie de novo no celular".into());
    }
    let region = payload
        .get("region")
        .and_then(|v| v.as_str())
        .unwrap_or("us")
        .to_string();
    let mut devices = Vec::new();
    if let Some(arr) = payload.get("devices").and_then(|v| v.as_array()) {
        for item in arr.iter().take(50) {
            let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
            if id.is_empty() || id.len() > 200 {
                continue;
            }
            let hash = item.get("hash").and_then(|v| v.as_str()).unwrap_or("");
            let expected: String = Sha256::digest(id.trim().as_bytes())
                .iter()
                .take(6)
                .map(|b| format!("{b:02x}"))
                .collect();
            if hash != expected || devices.iter().any(|d: &VaultDevice| d.hash == hash) {
                return Err("cofre com tomada inconsistente; crie de novo no celular".into());
            }
            devices.push(VaultDevice {
                id: id.to_string(),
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
                    .unwrap_or("⚡")
                    .chars()
                    .take(8)
                    .collect(),
                hash: item
                    .get("hash")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }
    if devices.is_empty() {
        return Err("cofre sem tomadas; crie de novo no celular".into());
    }
    Ok(UnlockedVault {
        access_id,
        access_secret,
        region,
        devices,
        unlocked_at_ms: now_ms(),
        vault_updated_at_ms: fields
            .get("updatedAtMs")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        tuya_token: None,
    })
}

// ---------- comandos Tauri do cofre ----------

#[tauri::command]
pub async fn vault_status(state: State<'_, AppState>) -> Result<Value, String> {
    let (uid, token) = ensure_id_token(&state).await?;
    let url = format!("{}/vault/keys", firestore_base(&uid));
    let doc = get_json(&url, Some(&token)).await?;
    let unlocked = state.vault.is_unlocked_fresh();
    match doc {
        None => {
            // Revogação vista pelo PC: bloqueia e apaga a senha
            // guardada do Hello — ela não pode sobreviver ao cofre.
            state.vault.lock();
            hello_forget();
            Ok(json!({
                "exists": false, "unlocked": false,
                "message": "Nenhum cofre criado ainda. No celular: Ajustes → Cofre de chaves."
            }))
        }
        Some(doc) => {
            let fields = fs_fields(&doc);
            Ok(json!({
                "exists": true,
                "unlocked": unlocked,
                "deviceCount": fields.get("deviceCount").cloned().unwrap_or(json!(0)),
                "updatedAtMs": fields.get("updatedAtMs").cloned().unwrap_or(json!(0)),
                "devices": if unlocked { vault_devices_json(&state) } else { json!([]) }
            }))
        }
    }
}

fn vault_devices_json(state: &AppState) -> Value {
    if let Ok(slot) = state.vault.unlocked.lock() {
        if let Some(vault) = slot.as_ref() {
            // Só hash/nome/ícone para a UI — id e chaves nunca saem do Rust.
            return json!(vault
                .devices
                .iter()
                .map(|d| json!({"hash": d.hash, "name": d.name, "icon": d.icon}))
                .collect::<Vec<_>>());
        }
    }
    json!([])
}

#[tauri::command]
pub async fn vault_unlock(
    state: State<'_, AppState>,
    mut password: String,
    remember_hello: Option<bool>,
) -> Result<Value, String> {
    let result = vault_unlock_checked(state, &password, remember_hello).await;
    // A cópia da senha que veio da UI não fica na memória liberada.
    wipe_string(&mut password);
    result
}

async fn vault_unlock_checked(
    state: State<'_, AppState>,
    password: &str,
    remember_hello: Option<bool>,
) -> Result<Value, String> {
    // Rate limit local: 5 erros = 30 s, 10 = 5 min (força bruta
    // offline já custa 600 mil iterações por tentativa).
    {
        let failures = state.vault.failures.lock().map_err(|_| "cofre ocupado")?;
        if let Some(until) = failures.1 {
            if Instant::now() < until {
                let secs = until.duration_since(Instant::now()).as_secs() + 1;
                return Err(format!(
                    "muitas tentativas erradas; aguarde {secs}s e tente de novo"
                ));
            }
        }
    }
    if password.chars().count() < 12 || password.chars().count() > 128 {
        return Err("a senha do cofre tem entre 12 e 128 caracteres".into());
    }
    if state
        .vault
        .unlock_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("já há uma tentativa de abrir o cofre em andamento".into());
    }
    let result = vault_unlock_inner(&state, password).await;
    state.vault.unlock_busy.store(false, Ordering::SeqCst);
    // Windows Hello (conveniência opt-in, SÓ Windows): só guarda a
    // senha no Credential Manager DEPOIS de ela abrir o cofre de
    // verdade. No Linux não há Hello: a senha digitada é o caminho,
    // e nada é guardado no Secret Service por esta opção.
    if cfg!(target_os = "windows") && result.is_ok() && remember_hello.unwrap_or(false) {
        let _ = hello_save_password(password);
    }
    result
}

async fn vault_unlock_inner(state: &AppState, password: &str) -> Result<Value, String> {
    let (uid, token) = ensure_id_token(&state).await?;
    let url = format!("{}/vault/keys", firestore_base(&uid));
    let doc = get_json(&url, Some(&token))
        .await?
        .ok_or("nenhum cofre encontrado; crie no celular em Ajustes → Cofre de chaves")?;
    let fields = fs_fields(&doc);
    match decrypt_vault(&fields, password) {
        Ok(vault) => {
            if let Ok(mut failures) = state.vault.failures.lock() {
                *failures = (0, None);
            }
            if let Ok(mut slot) = state.vault.unlocked.lock() {
                if let Some(mut old) = slot.take() {
                    old.wipe();
                }
                *slot = Some(vault);
            }
            Ok(json!({"unlocked": true, "devices": vault_devices_json(state)}))
        }
        Err(e) => {
            if e.contains("senha do cofre incorreta") {
                if let Ok(mut failures) = state.vault.failures.lock() {
                    failures.0 += 1;
                    if failures.0 >= 10 {
                        failures.1 = Some(Instant::now() + Duration::from_secs(300));
                    } else if failures.0 >= 5 {
                        failures.1 = Some(Instant::now() + Duration::from_secs(30));
                    }
                }
            }
            Err(e)
        }
    }
}

#[tauri::command]
pub fn vault_lock(state: State<'_, AppState>) {
    state.vault.lock();
}

// ---------- Tuya (assinatura igual à do Android) ----------

fn tuya_base(region: &str) -> &'static str {
    match region {
        "us-e" => "https://openapi-ueaz.tuyaus.com",
        "eu" => "https://openapi.tuyaeu.com",
        "eu-w" => "https://openapi-weaz.tuyaeu.com",
        "cn" => "https://openapi.tuyacn.com",
        "in" => "https://openapi.tuyain.com",
        _ => "https://openapi.tuyaus.com",
    }
}

fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn canonical_path(path: &str) -> String {
    let Some(q) = path.find('?') else {
        return path.to_string();
    };
    let (base, query) = path.split_at(q);
    let mut pairs: Vec<&str> = query[1..].split('&').collect();
    pairs.sort();
    format!("{}?{}", base, pairs.join("&"))
}

fn tuya_sign(
    client_id: &str,
    token: &str,
    t: u64,
    method: &str,
    body: &str,
    path: &str,
    secret: &str,
) -> String {
    let string_to_sign = format!("{method}\n{}\n\n{}", sha256_hex(body), canonical_path(path));
    let data = format!("{client_id}{token}{t}{string_to_sign}");
    hmac_sha256(secret.as_bytes(), data.as_bytes())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}

struct TuyaError {
    code: i64,
    msg: String,
}

impl TuyaError {
    fn is_offline(&self) -> bool {
        self.code == 2001 || self.code == 40000801
    }
    fn is_token(&self) -> bool {
        matches!(self.code, 1010 | 1011 | 1012 | 1400)
    }
}

async fn tuya_request(
    vault: &mut UnlockedVault,
    method: &str,
    path: &str,
    body: Option<&str>,
    with_token: bool,
) -> Result<Value, TuyaError> {
    let token = if with_token {
        ensure_tuya_token(vault).await?
    } else {
        String::new()
    };
    let result = tuya_request_once(vault, method, path, body, &token).await;
    match result {
        Err(e) if with_token && e.is_token() => {
            vault.tuya_token = None;
            let token = ensure_tuya_token(vault).await?;
            tuya_request_once(vault, method, path, body, &token).await
        }
        other => other,
    }
}

async fn ensure_tuya_token(vault: &mut UnlockedVault) -> Result<String, TuyaError> {
    if let Some((token, expiry)) = &vault.tuya_token {
        if *expiry > now_ms() + 60_000 {
            return Ok(token.clone());
        }
    }
    let json = tuya_request_once(vault, "GET", "/v1.0/token?grant_type=1", None, "").await?;
    let token = json
        .pointer("/result/access_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if token.is_empty() {
        return Err(TuyaError {
            code: 0,
            msg: "Tuya não devolveu token".into(),
        });
    }
    let expire_sec = json
        .pointer("/result/expire_time")
        .and_then(|v| v.as_u64())
        .unwrap_or(7200);
    vault.tuya_token = Some((token.clone(), now_ms() + expire_sec * 1000));
    Ok(token)
}

async fn tuya_request_once(
    vault: &UnlockedVault,
    method: &str,
    path: &str,
    body: Option<&str>,
    token: &str,
) -> Result<Value, TuyaError> {
    let t = now_ms();
    let body_str = body.unwrap_or("");
    let sign = tuya_sign(
        &vault.access_id,
        token,
        t,
        method,
        body_str,
        path,
        &vault.access_secret,
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| TuyaError {
            code: 0,
            msg: e.to_string(),
        })?;
    let url = format!("{}{}", tuya_base(&vault.region), canonical_path(path));
    let mut req = match method {
        "POST" => client.post(&url),
        _ => client.get(&url),
    }
    .header("client_id", &vault.access_id)
    .header("sign", sign)
    .header("t", t.to_string())
    .header("sign_method", "HMAC-SHA256")
    .header("Content-Type", "application/json");
    if !token.is_empty() {
        req = req.header("access_token", token);
    }
    if let Some(b) = body {
        req = req.body(b.to_string());
    }
    let resp = req.send().await.map_err(|e| TuyaError {
        code: 0,
        msg: format!("falha de rede ao falar com a Tuya: {e}"),
    })?;
    let json: Value = resp.json().await.map_err(|_| TuyaError {
        code: 0,
        msg: "resposta inválida da Tuya".into(),
    })?;
    if json.get("success").and_then(|v| v.as_bool()) != Some(true) {
        return Err(TuyaError {
            code: json.get("code").and_then(|v| v.as_i64()).unwrap_or(0),
            msg: json
                .get("msg")
                .and_then(|v| v.as_str())
                .unwrap_or("erro desconhecido")
                .to_string(),
        });
    }
    Ok(json)
}

fn find_device<'a>(vault: &'a UnlockedVault, hash: &str) -> Result<&'a VaultDevice, String> {
    vault
        .devices
        .iter()
        .find(|d| d.hash == hash)
        .ok_or_else(|| "tomada não está no cofre; atualize o cofre no celular".to_string())
}

// O MutexGuard do cofre não pode atravessar .await (future !Send no
// Tauri): clona o cofre sob a trava, opera na cópia e devolve só o
// token Tuya renovado. A cópia é apagada (wipe) depois do uso.
fn clone_unlocked(state: &AppState) -> Result<UnlockedVault, String> {
    let slot = state.vault.unlocked.lock().map_err(|_| "cofre ocupado")?;
    slot.as_ref()
        .cloned()
        .ok_or_else(|| "cofre bloqueado".to_string())
}

fn store_tuya_token(state: &AppState, vault: &UnlockedVault) {
    if let Ok(mut slot) = state.vault.unlocked.lock() {
        if let Some(current) = slot.as_mut() {
            if current.vault_updated_at_ms == vault.vault_updated_at_ms {
                current.tuya_token = vault.tuya_token.clone();
            }
        }
    }
}

async fn read_plug_state(vault: &mut UnlockedVault, device_id: &str) -> Result<Value, TuyaError> {
    // Online é consultivo (pode atrasar após o Wi-Fi voltar); quem
    // decide é o status/comando, igual ao Android.
    let detail = tuya_request(
        vault,
        "GET",
        &format!("/v1.1/iot-03/devices/{}", pct(device_id)),
        None,
        true,
    )
    .await;
    let online = match &detail {
        Ok(json) => json.pointer("/result/online").and_then(|v| v.as_bool()),
        Err(e) if e.is_offline() => Some(false),
        Err(_) => None,
    };
    let status = tuya_request(
        vault,
        "GET",
        &format!("/v1.0/iot-03/devices/{}/status", pct(device_id)),
        None,
        true,
    )
    .await?;
    let mut on: Option<bool> = None;
    let mut switch_code = String::new();
    let mut power_w: Option<f64> = None;
    if let Some(arr) = status.get("result").and_then(|v| v.as_array()) {
        for item in arr {
            let code = item.get("code").and_then(|v| v.as_str()).unwrap_or("");
            let value = item.get("value").cloned().unwrap_or(Value::Null);
            if code == "switch_1" || code == "switch" || code == "switch_2" {
                if switch_code.is_empty() || code == "switch_1" {
                    switch_code = code.to_string();
                    on = value.as_bool();
                }
            } else if code == "cur_power" {
                power_w = value.as_f64().map(|v| v / 10.0);
            }
        }
    }
    Ok(json!({
        "on": on,
        "switchCode": switch_code,
        "powerW": power_w,
        "online": online,
        "readAtMs": now_ms()
    }))
}

#[tauri::command]
pub async fn plug_state(state: State<'_, AppState>, hash: String) -> Result<Value, String> {
    if !state.vault.is_unlocked_fresh() {
        return Err("cofre bloqueado; digite a senha do cofre".into());
    }
    let mut vault = clone_unlocked(&state)?;
    let device_id = match find_device(&vault, &hash) {
        Ok(d) => d.id.clone(),
        Err(e) => {
            vault.wipe();
            return Err(e);
        }
    };
    let result = read_plug_state(&mut vault, &device_id).await;
    store_tuya_token(&state, &vault);
    vault.wipe();
    result.map_err(|e| format!("Tuya ({}): {}", e.code, e.msg))
}

fn ledger(app: &tauri::AppHandle, hash: &str, stage: &str, target: &str, detail: &str) {
    // Livro de comandos local, sem id/chave: só hash, etapa e desfecho.
    use tauri::Manager;
    if let Ok(dir) = app.path().app_data_dir() {
        let _ = std::fs::create_dir_all(&dir);
        // No Linux a pasta de dados nasce com o umask (geralmente
        // legível por outros usuários locais): fecha para o dono.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let line = json!({
            "atMs": now_ms(), "hash": hash, "stage": stage,
            "target": target, "detail": detail
        })
        .to_string();
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("command-ledger.jsonl"))
        {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
            }
            let _ = writeln!(file, "{line}");
        }
    }
}

#[tauri::command]
pub async fn plug_command(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    hash: String,
    on: bool,
    confirmed: bool,
) -> Result<Value, String> {
    if !on && !confirmed {
        return Err("desligar exige confirmação na tela".into());
    }
    if !state.vault.is_unlocked_fresh() {
        return Err("cofre bloqueado; digite a senha do cofre".into());
    }
    if state
        .vault
        .command_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("já há um comando em andamento".into());
    }
    // Revogação efetiva: sessão válida e cofre ainda existente na
    // mesma versão desbloqueada; apagado/trocado no celular bloqueia.
    let revalidate = async {
        let (uid, token) = ensure_id_token(&state).await?;
        let url = format!("{}/vault/keys", firestore_base(&uid));
        let doc = get_json(&url, Some(&token)).await?;
        let Some(doc) = doc else {
            state.vault.lock();
            hello_forget();
            return Err("cofre apagado no celular; comando bloqueado".to_string());
        };
        let fields = fs_fields(&doc);
        let remote_updated = fields
            .get("updatedAtMs")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let local_updated = state
            .vault
            .unlocked
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().map(|v| v.vault_updated_at_ms))
            .unwrap_or(0);
        if remote_updated != local_updated {
            // Cofre trocado (senha pode ter mudado): a senha do
            // Hello é da versão antiga — apaga para não reter
            // segredo velho nem queimar tentativas do rate limit.
            state.vault.lock();
            hello_forget();
            return Err(
                "cofre foi atualizado no celular; desbloqueie de novo com a senha atual"
                    .to_string(),
            );
        }
        Ok::<(), String>(())
    }
    .await;
    if let Err(e) = revalidate {
        state.vault.command_busy.store(false, Ordering::SeqCst);
        return Err(e);
    }
    let result = plug_command_inner(&app, &state, &hash, on).await;
    state.vault.command_busy.store(false, Ordering::SeqCst);
    result
}

async fn plug_command_inner(
    app: &tauri::AppHandle,
    state: &AppState,
    hash: &str,
    on: bool,
) -> Result<Value, String> {
    let mut vault = clone_unlocked(state)?;
    let result = plug_command_body(app, hash, on, &mut vault).await;
    store_tuya_token(state, &vault);
    vault.wipe();
    result
}

async fn plug_command_body(
    app: &tauri::AppHandle,
    hash: &str,
    on: bool,
    vault: &mut UnlockedVault,
) -> Result<Value, String> {
    let target = if on { "on" } else { "off" };
    ledger(app, hash, "intent", target, crate::PLATFORM_ID);
    let device = find_device(vault, hash)?.clone();
    // Estado fresco antes: offline/desconhecido não finge sucesso.
    let before = match read_plug_state(vault, &device.id).await {
        Ok(s) => s,
        Err(e) => {
            ledger(app, hash, "failed", target, &format!("leitura: {}", e.code));
            return Err(format!(
                "não consegui ler a tomada antes do comando (Tuya {}: {}). Nada foi enviado.",
                e.code, e.msg
            ));
        }
    };
    if before.get("online").and_then(|v| v.as_bool()) == Some(false) {
        ledger(app, hash, "failed", target, "offline");
        return Err("tomada offline na Tuya (provável Wi-Fi). Comando não enviado.".into());
    }
    // Descoberta do DP nas functions; fallback só para o code do status.
    let mut switch_code = before
        .get("switchCode")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if let Ok(functions) = tuya_request(
        vault,
        "GET",
        &format!("/v1.0/iot-03/devices/{}/functions", pct(&device.id)),
        None,
        true,
    )
    .await
    {
        if let Some(arr) = functions
            .pointer("/result/functions")
            .and_then(|v| v.as_array())
        {
            let codes: Vec<String> = arr
                .iter()
                .filter_map(|f| f.get("code").and_then(|v| v.as_str()).map(String::from))
                .collect();
            if !codes.iter().any(|c| c == &switch_code) {
                for candidate in ["switch_1", "switch", "switch_2"] {
                    if codes.iter().any(|c| c == candidate) {
                        switch_code = candidate.to_string();
                        break;
                    }
                }
            }
        }
    }
    if switch_code.is_empty() {
        ledger(app, hash, "failed", target, "sem DP de interruptor");
        return Err(
            "não achei o interruptor desta tomada nas functions da Tuya. Nada foi enviado.".into(),
        );
    }
    let body = json!({"commands": [{"code": switch_code, "value": on}]}).to_string();
    ledger(app, hash, "sent", target, &switch_code);
    if let Err(e) = tuya_request(
        vault,
        "POST",
        &format!("/v1.0/iot-03/devices/{}/commands", pct(&device.id)),
        Some(&body),
        true,
    )
    .await
    {
        ledger(app, hash, "failed", target, &format!("envio: {}", e.code));
        return Err(format!(
            "o envio do comando falhou (Tuya {}: {}). Se foi timeout de rede, a tomada pode ter executado mesmo assim — confira o estado antes de repetir.",
            e.code, e.msg
        ));
    }
    ledger(app, hash, "ack", target, "nuvem aceitou");
    // Confirmação robusta: relê em 1,5/2,5/4/6 s, igual ao Android.
    for wait_ms in [1500u64, 1000, 1500, 2000] {
        tokio_sleep(wait_ms).await;
        if let Ok(s) = read_plug_state(vault, &device.id).await {
            if s.get("on").and_then(|v| v.as_bool()) == Some(on) {
                ledger(app, hash, "confirmed", target, &switch_code);
                return Ok(json!({
                    "confirmed": true, "on": on,
                    "powerW": s.get("powerW").cloned().unwrap_or(Value::Null),
                    "readAtMs": now_ms(),
                    "message": if on { "Tomada ligada e confirmada." } else { "Tomada desligada e confirmada." }
                }));
            }
        }
    }
    ledger(app, hash, "unconfirmed", target, &switch_code);
    Ok(json!({
        "confirmed": false, "on": on, "readAtMs": now_ms(),
        "message": "Comando enviado e aceito pela nuvem, mas a tomada ainda não confirmou o novo estado. Confira no app do celular antes de tentar de novo."
    }))
}

async fn tokio_sleep(ms: u64) {
    // Sem depender de tokio direto: future de espera via std em thread
    // bloquearia o runtime; usa o timer do tauri/async-runtime.
    tauri::async_runtime::spawn(async move {
        std::thread::sleep(Duration::from_millis(ms));
    })
    .await
    .ok();
}

// ---------- Windows Hello (conveniência opt-in) ----------
//
// Honestidade (auditoria do Sherlock): isto NÃO é passkey nem
// WebAuthn, e o UserConsentVerifier é só um "sim/não" do sistema —
// ele não cifra nada. Guardar a senha do cofre no Credential
// Manager rebaixa a fronteira para a conta/sessão do Windows:
// qualquer processo rodando como o mesmo usuário pode ler a
// credencial sem prompt. Por isso é opt-in explícito, com aviso
// na tela, e a senha digitada continua sendo o caminho forte e
// a recuperação. Sem Hello configurado, nada muda.

const HELLO_KEYRING_USER: &str = "vault-password-hello";

fn hello_save_password(password: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(crate::KEYRING_SERVICE, HELLO_KEYRING_USER)
        .map_err(|e| format!("{} indisponível: {e}", crate::KEYRING_LABEL))?;
    entry
        .set_password(password)
        .map_err(|e| format!("não consegui guardar no {}: {e}", crate::KEYRING_LABEL))
}

fn hello_saved_password() -> Option<String> {
    keyring::Entry::new(crate::KEYRING_SERVICE, HELLO_KEYRING_USER)
        .ok()?
        .get_password()
        .ok()
}

#[cfg(target_os = "windows")]
fn hello_verify(hwnd_isize: isize) -> Result<(), String> {
    use windows::core::{factory, HSTRING};
    use windows::Security::Credentials::UI::{
        UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
    };
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::{
        IUserConsentVerifierInterop, RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED,
    };
    use windows_future::IAsyncOperation;

    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let result = (|| -> Result<(), String> {
        let availability = UserConsentVerifier::CheckAvailabilityAsync()
            .map_err(|e| format!("Windows Hello indisponível: {e}"))?
            .join()
            .map_err(|e| format!("Windows Hello indisponível: {e}"))?;
        if availability != UserConsentVerifierAvailability::Available {
            return Err(
                "Windows Hello não está configurado neste PC. Configure em Ajustes do Windows → Contas → Opções de entrada, ou use a senha do cofre."
                    .into(),
            );
        }
        let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()
            .map_err(|e| format!("Windows Hello indisponível: {e}"))?;
        let message = HSTRING::from("Desbloquear o cofre do TomadaSmart");
        let op: IAsyncOperation<UserConsentVerificationResult> = unsafe {
            interop.RequestVerificationForWindowAsync(
                HWND(hwnd_isize as *mut core::ffi::c_void),
                &message,
            )
        }
        .map_err(|e| format!("Windows Hello indisponível: {e}"))?;
        let verified = op
            .join()
            .map_err(|e| format!("Windows Hello não confirmou: {e}"))?;
        if verified == UserConsentVerificationResult::Verified {
            Ok(())
        } else {
            Err("Windows Hello não confirmou. Use a senha do cofre.".into())
        }
    })();
    unsafe {
        RoUninitialize();
    }
    result
}

#[cfg(not(target_os = "windows"))]
fn hello_verify(_hwnd_isize: isize) -> Result<(), String> {
    Err("Windows Hello só existe no Windows; no Linux, desbloqueie com a senha do cofre.".into())
}

#[tauri::command]
pub fn vault_hello_status() -> Value {
    json!({
        // Hello só existe no Windows; no Linux "saved" fica falso
        // para a UI esconder a opção em vez de prometer o que não há.
        "saved": cfg!(target_os = "windows") && hello_saved_password().is_some(),
        "platform": cfg!(target_os = "windows"),
        "platformName": crate::PLATFORM_LABEL
    })
}

#[tauri::command]
pub async fn vault_unlock_hello(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Value, String> {
    // Fora do Windows nem lê a senha guardada: se algum build antigo
    // deixou uma no Secret Service, apaga em vez de mantê-la viva sem
    // caminho de uso (Hello não existe no Linux).
    if !cfg!(target_os = "windows") {
        hello_forget();
        return Err(
            "Windows Hello só existe no Windows; neste sistema o cofre abre com a senha digitada"
                .into(),
        );
    }
    let password = hello_saved_password().ok_or(
        "nenhuma senha guardada para o Windows Hello neste PC; desbloqueie com a senha marcando a opção de lembrar",
    )?;
    #[cfg(target_os = "windows")]
    let hwnd_isize = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    #[cfg(not(target_os = "windows"))]
    let hwnd_isize = 0isize;
    let _ = &window;
    // O prompt do Hello roda fora do runtime async (WinRT exige
    // thread inicializada); só Verified libera a senha guardada.
    tauri::async_runtime::spawn_blocking(move || hello_verify(hwnd_isize))
        .await
        .map_err(|_| "Windows Hello indisponível".to_string())??;
    vault_unlock(state, password, Some(false)).await
}

pub(crate) fn hello_forget() {
    if let Ok(entry) = keyring::Entry::new(crate::KEYRING_SERVICE, HELLO_KEYRING_USER) {
        let _ = entry.delete_credential();
    }
}

#[tauri::command]
pub fn vault_hello_disable() {
    hello_forget();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_known_vector() {
        // Vetor público PBKDF2-HMAC-SHA256, 1 iteração.
        let key = pbkdf2_sha256(b"password", b"salt", 1);
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
    }

    #[test]
    fn canonical_sorts_query() {
        assert_eq!(canonical_path("/x?b=2&a=1"), "/x?a=1&b=2");
    }
}
