//! Dados locais do desktop que NÃO podem sumir numa atualização:
//!
//! 1. `desktop-settings.json` (app_data_dir): tema, tema automático,
//!    fechar-para-bandeja, bloquear cofre ao ocultar e os toggles do
//!    detector/foto de jogo. Antes, os quatro primeiros viviam só no
//!    localStorage do WebView2/WebKitGTK — que o desinstalador apaga
//!    junto com `%LOCALAPPDATA%\<identifier>`. O arquivo é a fonte da
//!    verdade local; o localStorage vira só espelho/cache de abertura.
//!    Os toggles de jogo continuam executando em games.rs/game_art.rs
//!    (fila/cache próprios); aqui fica a preferência, aplicada neles
//!    na subida e a cada mudança — uma fonte só, sem divergir.
//! 2. `dashboard-cache.json` (app_data_dir): último dashboard BOM já
//!    sincronizado (dado real, com o `syncedAtMs` original), para o
//!    histórico de hoje não sumir se a leitura nova vier vazia/falhar.
//!    Amarrado à conta por hash do uid; sair da conta apaga.
//!
//! NENHUM segredo entra aqui: sessão Google, chave SteamGridDB e
//! senha do Hello seguem só no cofre do sistema; chaves da Tuya, só
//! cifradas no Firestore/memória. A sincronização das configurações
//! (`users/{uid}/desktopSettings/app`) usa whitelist de campos
//! não-secretos — ver `firestore_fields`/`parse_remote`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const SETTINGS_FILE: &str = "desktop-settings.json";
pub const DASHBOARD_CACHE_FILE: &str = "dashboard-cache.json";
const MAX_SETTINGS_BYTES: u64 = 64 * 1024;
const MAX_CACHE_BYTES: u64 = 8 * 1024 * 1024;
pub const THEME_IDS: [&str; 6] = ["verde", "claro", "ceu", "oceano", "violeta", "terra"];

/// Preferências não-secretas deste computador. `owner_uid_hash` é
/// só local (nunca sincroniza): distingue "configuração da conta A"
/// de "conta B entrou neste PC" para uma não vazar para a outra.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopSettings {
    pub theme: String,
    pub auto_theme: bool,
    pub close_to_tray: bool,
    pub vault_lock_hide: bool,
    pub game_detector_enabled: bool,
    pub game_art_enabled: bool,
    pub updated_at_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_uid_hash: Option<String>,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        DesktopSettings {
            theme: String::new(),
            auto_theme: false,
            close_to_tray: false,
            // Padrão histórico da UI: bloquear ao ocultar vem ligado.
            vault_lock_hide: true,
            game_detector_enabled: false,
            game_art_enabled: true,
            updated_at_ms: 0,
            owner_uid_hash: None,
        }
    }
}

/// Mudança parcial (toggle isolado não sobrescreve o resto).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopSettingsPatch {
    pub theme: Option<String>,
    pub auto_theme: Option<bool>,
    pub close_to_tray: Option<bool>,
    pub vault_lock_hide: Option<bool>,
    pub game_detector_enabled: Option<bool>,
    pub game_art_enabled: Option<bool>,
}

pub fn sanitize_theme(raw: &str) -> String {
    if THEME_IDS.contains(&raw) {
        raw.to_string()
    } else {
        String::new()
    }
}

impl DesktopSettings {
    pub fn sanitized(mut self) -> Self {
        self.theme = sanitize_theme(&self.theme);
        if let Some(owner) = &self.owner_uid_hash {
            if owner.len() > 64 || !owner.bytes().all(|b| b.is_ascii_hexdigit()) {
                self.owner_uid_hash = None;
            }
        }
        self
    }

    /// Aplica o patch; devolve true se algo mudou de fato. Quem
    /// chama decide o carimbo (mudança local = agora; aplicar o
    /// remoto = carimbo do remoto, sem fingir edição nova).
    pub fn apply_patch(&mut self, patch: &DesktopSettingsPatch) -> bool {
        let before = self.clone();
        if let Some(theme) = &patch.theme {
            self.theme = sanitize_theme(theme);
        }
        if let Some(v) = patch.auto_theme {
            self.auto_theme = v;
        }
        if let Some(v) = patch.close_to_tray {
            self.close_to_tray = v;
        }
        if let Some(v) = patch.vault_lock_hide {
            self.vault_lock_hide = v;
        }
        if let Some(v) = patch.game_detector_enabled {
            self.game_detector_enabled = v;
        }
        if let Some(v) = patch.game_art_enabled {
            self.game_art_enabled = v;
        }
        *self != before
    }

    /// JSON para o frontend: só os campos não-secretos (o hash da
    /// conta dona não precisa atravessar para a UI).
    pub fn to_frontend_json(&self) -> Value {
        json!({
            "theme": self.theme,
            "autoTheme": self.auto_theme,
            "closeToTray": self.close_to_tray,
            "vaultLockHide": self.vault_lock_hide,
            "gameDetectorEnabled": self.game_detector_enabled,
            "gameArtEnabled": self.game_art_enabled,
            "updatedAtMs": self.updated_at_ms,
        })
    }
}

/// Carimbo de mudança local: nunca anda para trás (relógio do PC
/// voltando não pode fazer a edição nova perder para a nuvem velha).
pub fn next_updated_at_ms(previous: u64, now_ms: u64) -> u64 {
    now_ms.max(previous.saturating_add(1))
}

/// Decisão last-write-wins entre o arquivo local e o documento da
/// nuvem. Empate com valores diferentes: fica o local (é onde a
/// pessoa está) e ele sobe com carimbo novo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeDecision {
    ApplyRemote,
    PushLocal,
    UpToDate,
}

pub fn merge_decision(local: &DesktopSettings, remote: Option<&DesktopSettings>) -> MergeDecision {
    let Some(remote) = remote else {
        return MergeDecision::PushLocal;
    };
    if remote.updated_at_ms > local.updated_at_ms {
        MergeDecision::ApplyRemote
    } else if local.updated_at_ms > remote.updated_at_ms {
        MergeDecision::PushLocal
    } else if same_preferences(local, remote) {
        MergeDecision::UpToDate
    } else {
        MergeDecision::PushLocal
    }
}

fn same_preferences(a: &DesktopSettings, b: &DesktopSettings) -> bool {
    a.theme == b.theme
        && a.auto_theme == b.auto_theme
        && a.close_to_tray == b.close_to_tray
        && a.vault_lock_hide == b.vault_lock_hide
        && a.game_detector_enabled == b.game_detector_enabled
        && a.game_art_enabled == b.game_art_enabled
}

/// Campos do Firestore (PATCH com updateMask, como gameSessions).
/// Whitelist fechada: sessão, chave SteamGridDB, senha do cofre e
/// chaves da Tuya NUNCA entram — nem o hash da conta dona.
pub fn firestore_fields(settings: &DesktopSettings) -> Value {
    json!({
        "theme": {"stringValue": settings.theme},
        "autoTheme": {"booleanValue": settings.auto_theme},
        "closeToTray": {"booleanValue": settings.close_to_tray},
        "vaultLockHide": {"booleanValue": settings.vault_lock_hide},
        "gameDetectorEnabled": {"booleanValue": settings.game_detector_enabled},
        "gameArtEnabled": {"booleanValue": settings.game_art_enabled},
        "updatedAtMs": {"integerValue": settings.updated_at_ms.to_string()},
        "schemaVersion": {"integerValue": "1"},
    })
}

pub const FIRESTORE_FIELD_PATHS: [&str; 8] = [
    "theme",
    "autoTheme",
    "closeToTray",
    "vaultLockHide",
    "gameDetectorEnabled",
    "gameArtEnabled",
    "updatedAtMs",
    "schemaVersion",
];

/// Lê o documento remoto já convertido (fs_fields). Campo ausente
/// ou de tipo errado mantém o valor local — documento parcial não
/// apaga preferência. Sem `updatedAtMs` válido, não é documento
/// nosso: devolve None (trata como inexistente).
pub fn parse_remote(
    fields: &HashMap<String, Value>,
    local: &DesktopSettings,
) -> Option<DesktopSettings> {
    let updated_at_ms = fields.get("updatedAtMs").and_then(|v| v.as_u64())?;
    let mut remote = local.clone();
    remote.updated_at_ms = updated_at_ms;
    remote.owner_uid_hash = local.owner_uid_hash.clone();
    if let Some(theme) = fields.get("theme").and_then(|v| v.as_str()) {
        remote.theme = sanitize_theme(theme);
    }
    for (key, slot) in [
        ("autoTheme", &mut remote.auto_theme),
        ("closeToTray", &mut remote.close_to_tray),
        ("vaultLockHide", &mut remote.vault_lock_hide),
        ("gameDetectorEnabled", &mut remote.game_detector_enabled),
        ("gameArtEnabled", &mut remote.game_art_enabled),
    ] {
        if let Some(v) = fields.get(key).and_then(|v| v.as_bool()) {
            *slot = v;
        }
    }
    Some(remote)
}

pub fn uid_hash(uid: &str) -> String {
    let digest = Sha256::digest(uid.as_bytes());
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// Escrita atômica só do dono (0600 no Unix), mesmo desenho de
/// games.rs/game_art.rs: tmp privado + rename.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

struct SettingsInner {
    settings: DesktopSettings,
    /// Arquivo já existia (ou foi criado pela migração). Sem ele,
    /// a migração do localStorage ainda pode acontecer.
    exists: bool,
    path: Option<PathBuf>,
    /// Mudança local ainda não confirmada na nuvem.
    dirty: bool,
    sync_error: String,
}

pub struct DesktopSettingsStore {
    inner: Mutex<SettingsInner>,
}

impl Default for DesktopSettingsStore {
    fn default() -> Self {
        DesktopSettingsStore {
            inner: Mutex::new(SettingsInner {
                settings: DesktopSettings::default(),
                exists: false,
                path: None,
                dirty: false,
                sync_error: String::new(),
            }),
        }
    }
}

impl DesktopSettingsStore {
    /// Carrega o arquivo (se houver) semeando detector/foto com o
    /// estado real já persistido por games.rs/game_art.rs. Arquivo
    /// ilegível não trava o app: vale o padrão com carimbo 0, para
    /// a nuvem restaurar por cima (e o erro fica visível).
    pub fn load(&self, dir: &Path, seed_detector: bool, seed_art: bool) {
        let path = dir.join(SETTINGS_FILE);
        let mut inner = self.inner.lock().expect("settings travado");
        inner.path = Some(path.clone());
        let small_enough = std::fs::metadata(&path)
            .map(|m| m.is_file() && m.len() <= MAX_SETTINGS_BYTES)
            .unwrap_or(false);
        if small_enough {
            match std::fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<DesktopSettings>(&raw).ok())
            {
                Some(settings) => {
                    inner.settings = settings.sanitized();
                    inner.exists = true;
                    return;
                }
                None => {
                    inner.exists = true;
                    inner.sync_error =
                        "arquivo local de configurações ilegível; tentando restaurar da nuvem"
                            .to_string();
                }
            }
        } else if path.exists() {
            inner.exists = true;
            inner.sync_error =
                "arquivo local de configurações ilegível; tentando restaurar da nuvem".to_string();
        }
        inner.settings = DesktopSettings {
            game_detector_enabled: seed_detector,
            game_art_enabled: seed_art,
            ..DesktopSettings::default()
        };
    }

    pub fn snapshot(&self) -> (DesktopSettings, bool, bool, String) {
        let inner = self.inner.lock().expect("settings travado");
        (
            inner.settings.clone(),
            inner.exists,
            inner.dirty,
            inner.sync_error.clone(),
        )
    }

    fn persist_locked(inner: &SettingsInner) -> Result<(), String> {
        let Some(path) = &inner.path else {
            return Ok(());
        };
        let raw = serde_json::to_string(&inner.settings).map_err(|e| e.to_string())?;
        write_private_atomic(path, raw.as_bytes())
            .map_err(|e| format!("não consegui salvar as configurações neste PC: {e}"))
    }

    /// Primeira carga sem arquivo: o frontend manda o que estava no
    /// localStorage. Carimbo: só vira "agora" se havia preferência
    /// explícita (chave ts-* presente ou toggle de jogo fora do
    /// padrão) — instalação limpa/reinstalação com localStorage
    /// apagado migra com carimbo 0 e a nuvem restaura por cima,
    /// em vez de o padrão vazio apagar a configuração salva.
    pub fn migrate_if_absent(
        &self,
        patch: &DesktopSettingsPatch,
        has_explicit: bool,
        now_ms: u64,
    ) -> Result<DesktopSettings, String> {
        let mut inner = self.inner.lock().expect("settings travado");
        if inner.exists {
            return Ok(inner.settings.clone());
        }
        let seed_explicit =
            inner.settings.game_detector_enabled || !inner.settings.game_art_enabled;
        inner.settings.apply_patch(patch);
        inner.settings.updated_at_ms = if has_explicit || seed_explicit {
            now_ms
        } else {
            0
        };
        inner.exists = true;
        inner.dirty = true;
        Self::persist_locked(&inner)?;
        Ok(inner.settings.clone())
    }

    /// Mudança do usuário neste PC: grava já (arquivo manda) e marca
    /// para subir. Sem mudança real, não mexe no carimbo.
    pub fn apply_local_patch(
        &self,
        patch: &DesktopSettingsPatch,
        now_ms: u64,
    ) -> Result<(DesktopSettings, bool), String> {
        let mut inner = self.inner.lock().expect("settings travado");
        let changed = inner.settings.apply_patch(patch);
        if changed || !inner.exists {
            inner.settings.updated_at_ms = next_updated_at_ms(inner.settings.updated_at_ms, now_ms);
            inner.exists = true;
            inner.dirty = true;
            Self::persist_locked(&inner)?;
        }
        Ok((inner.settings.clone(), changed))
    }

    /// Aplica o documento da nuvem (mais novo): grava sem marcar
    /// dirty e sem carimbo novo — é restauração, não edição.
    pub fn apply_remote(&self, remote: DesktopSettings) -> Result<DesktopSettings, String> {
        let mut inner = self.inner.lock().expect("settings travado");
        inner.settings = remote.sanitized();
        inner.exists = true;
        inner.dirty = false;
        inner.sync_error.clear();
        Self::persist_locked(&inner)?;
        Ok(inner.settings.clone())
    }

    /// Igual ao apply_remote, mas só se o local continua exatamente
    /// o que a rodada de sync leu antes de baixar o remoto. Edição
    /// feita durante o download é mais nova que o remoto e NÃO pode
    /// ser atropelada pela restauração: devolve false e quem chama
    /// agenda outra rodada (o local novo sobe, last-write-wins).
    pub fn apply_remote_if_unchanged(
        &self,
        remote: DesktopSettings,
        expected: &DesktopSettings,
    ) -> Result<bool, String> {
        let mut inner = self.inner.lock().expect("settings travado");
        if inner.settings != *expected {
            return Ok(false);
        }
        inner.settings = remote.sanitized();
        inner.exists = true;
        inner.dirty = false;
        inner.sync_error.clear();
        Self::persist_locked(&inner)?;
        Ok(true)
    }

    /// Troca de conta neste PC: a configuração local era de outra
    /// conta e não pode subir para a nova. Volta ao padrão (com o
    /// detector já desligado pelo logout) antes de baixar a da
    /// conta que entrou. Carimbo ZERO de propósito: o padrão de
    /// reset não é edição do dono novo — com carimbo "agora" ele
    /// vencia qualquer documento da nuvem da conta nova e o
    /// PushLocal apagava as configurações dela (Sherlock v3.3).
    /// Com zero, o remoto existente sempre aplica; sem remoto, o
    /// stamp_for_push carimba na hora de subir.
    pub fn reset_for_new_owner(
        &self,
        owner_uid_hash: String,
        seed_art: bool,
    ) -> Result<DesktopSettings, String> {
        let mut inner = self.inner.lock().expect("settings travado");
        inner.settings = DesktopSettings {
            game_art_enabled: seed_art,
            updated_at_ms: 0,
            owner_uid_hash: Some(owner_uid_hash),
            ..DesktopSettings::default()
        };
        inner.exists = true;
        inner.dirty = true;
        Self::persist_locked(&inner)?;
        Ok(inner.settings.clone())
    }

    pub fn adopt_owner(&self, owner_uid_hash: &str) {
        let mut inner = self.inner.lock().expect("settings travado");
        if inner.settings.owner_uid_hash.is_none() {
            inner.settings.owner_uid_hash = Some(owner_uid_hash.to_string());
            let _ = Self::persist_locked(&inner);
        }
    }

    /// Prepara a subida: carimbo 0 (migração sem explícito e sem
    /// nuvem) ou empate divergente ganham carimbo novo para a
    /// próxima máquina enxergar esta como a mais recente.
    pub fn stamp_for_push(&self, now_ms: u64) -> DesktopSettings {
        let mut inner = self.inner.lock().expect("settings travado");
        if inner.settings.updated_at_ms == 0 {
            inner.settings.updated_at_ms = now_ms;
            inner.dirty = true;
            let _ = Self::persist_locked(&inner);
        }
        inner.settings.clone()
    }

    pub fn bump_for_push(&self, now_ms: u64) -> DesktopSettings {
        let mut inner = self.inner.lock().expect("settings travado");
        inner.settings.updated_at_ms = next_updated_at_ms(inner.settings.updated_at_ms, now_ms);
        inner.dirty = true;
        let _ = Self::persist_locked(&inner);
        inner.settings.clone()
    }

    pub fn mark_synced(&self, pushed_updated_at_ms: u64) {
        let mut inner = self.inner.lock().expect("settings travado");
        // Edição feita durante a subida continua dirty.
        if inner.settings.updated_at_ms <= pushed_updated_at_ms {
            inner.dirty = false;
        }
        inner.sync_error.clear();
    }

    pub fn set_sync_error(&self, error: String) {
        let mut inner = self.inner.lock().expect("settings travado");
        inner.sync_error = error;
    }

    pub fn status_json(&self) -> Value {
        let (settings, exists, dirty, sync_error) = self.snapshot();
        json!({
            "settings": settings.to_frontend_json(),
            "exists": exists,
            "dirty": dirty,
            "syncError": sync_error,
        })
    }
}

// ---------- cache local do último dashboard bom ----------

/// Dashboard "bom" para cache/exibição: tem tomada com resumo ou
/// leitura. Leitura vazia (doc de hoje ausente, sync atrasado) não
/// é prova de que o histórico acabou — nunca sobrescreve o bom.
pub fn dashboard_is_good(dashboard: &Value) -> bool {
    let Some(devices) = dashboard.get("devices").and_then(|v| v.as_array()) else {
        return false;
    };
    devices.iter().any(|dev| {
        let summaries = dev
            .get("summaries")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let samples = dev
            .get("samples")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        summaries || samples
    })
}

fn pick_scalar(map: &mut Map<String, Value>, src: &Value, key: &str) {
    if let Some(v) = src.get(key) {
        if v.is_number() || v.is_string() || v.is_boolean() || v.is_null() {
            map.insert(key.to_string(), v.clone());
        }
    }
}

/// Reconstrói o dashboard só com os campos que o Rust já entrega
/// ao frontend (whitelist + tetos). O cache é dado do próprio
/// dono neste PC, mas arquivo adulterado não vira tela nem sync.
pub fn sanitize_dashboard(dashboard: &Value) -> Option<Value> {
    let devices_in = dashboard.get("devices")?.as_array()?;
    let mut settings = Map::new();
    if let Some(src) = dashboard.get("settings") {
        for key in [
            "visualTheme",
            "billingCycleDay",
            "goalMonthlyCost",
            "sessionActiveW",
            "sessionIdleEndMin",
            "sessionMinMin",
        ] {
            pick_scalar(&mut settings, src, key);
        }
    }
    let mut devices = Vec::new();
    for dev in devices_in.iter().take(50) {
        let mut summaries = Vec::new();
        if let Some(arr) = dev.get("summaries").and_then(|v| v.as_array()) {
            for item in arr.iter().take(400) {
                let mut summary = Map::new();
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
                    pick_scalar(&mut summary, item, key);
                }
                if summary.contains_key("dia") {
                    summaries.push(Value::Object(summary));
                }
            }
        }
        let mut samples = Vec::new();
        if let Some(arr) = dev.get("samples").and_then(|v| v.as_array()) {
            for item in arr.iter().take(5000) {
                let (Some(t), Some(w)) = (
                    item.get("t").and_then(|v| v.as_i64()),
                    item.get("w").and_then(|v| v.as_f64()),
                ) else {
                    continue;
                };
                if !w.is_finite() {
                    continue;
                }
                samples.push(json!({
                    "t": t,
                    "w": w,
                    "on": item.get("on").and_then(|v| v.as_bool()).unwrap_or(false),
                }));
            }
        }
        devices.push(json!({
            "hash": dev.get("hash").and_then(|v| v.as_str()).unwrap_or("").chars().take(128).collect::<String>(),
            "name": dev.get("name").and_then(|v| v.as_str()).unwrap_or("Tomada").chars().take(80).collect::<String>(),
            "icon": dev.get("icon").and_then(|v| v.as_str()).unwrap_or("🔌").chars().take(8).collect::<String>(),
            "summaries": summaries,
            "samples": samples,
        }));
    }
    // Batch: whitelist de verdade, igual à do lib.rs ao entregar
    // p/ a UI. Clonar o objeto inteiro deixava campo arbitrário
    // (arquivo de cache adulterado ou frontend comprometido)
    // persistir no cache e voltar p/ a tela — segredo nenhum
    // pode morar aqui nem por acidente.
    let batch = sanitize_batch(dashboard.get("batch"));
    let out = json!({
        "partial": false,
        "syncedAtMs": dashboard.get("syncedAtMs").and_then(|v| v.as_u64()),
        "settings": Value::Object(settings),
        "devices": devices,
        "batch": batch,
    });
    if serde_json::to_string(&out)
        .map(|s| s.len() as u64)
        .unwrap_or(u64::MAX)
        > MAX_CACHE_BYTES
    {
        return None;
    }
    Some(out)
}

fn pick_capped(map: &mut Map<String, Value>, src: &Value, key: &str, max_chars: usize) {
    if let Some(s) = src.get(key).and_then(|v| v.as_str()) {
        map.insert(
            key.to_string(),
            json!(s.chars().take(max_chars).collect::<String>()),
        );
    }
}

fn pick_bool_or_null(map: &mut Map<String, Value>, src: &Value, key: &str) {
    match src.get(key).and_then(|v| v.as_bool()) {
        Some(b) => {
            map.insert(key.to_string(), json!(b));
        }
        None => {
            map.insert(key.to_string(), Value::Null);
        }
    }
}

fn pick_num_or_null(map: &mut Map<String, Value>, src: &Value, key: &str) {
    match src.get(key) {
        Some(Value::Number(n)) => {
            map.insert(key.to_string(), Value::Number(n.clone()));
        }
        _ => {
            map.insert(key.to_string(), Value::Null);
        }
    }
}

/// Snapshot do lote só com os campos que o painel usa (mesma
/// whitelist/tetos do lib.rs). Qualquer outro campo some.
pub fn sanitize_batch(batch: Option<&Value>) -> Value {
    let Some(batch) = batch.filter(|b| b.is_object()) else {
        return Value::Null;
    };
    let empty = json!({});
    let section = |key: &str| batch.get(key).unwrap_or(&empty);
    let mut out = Map::new();
    pick_num_or_null(&mut out, batch, "updatedAtMs");
    pick_num_or_null(&mut out, batch, "unread");
    let mut dnd = Map::new();
    pick_bool_or_null(&mut dnd, section("dnd"), "enabled");
    pick_capped(&mut dnd, section("dnd"), "start", 8);
    pick_capped(&mut dnd, section("dnd"), "end", 8);
    pick_bool_or_null(&mut dnd, section("dnd"), "activeNow");
    pick_bool_or_null(&mut dnd, section("dnd"), "criticalBypass");
    out.insert("dnd".to_string(), Value::Object(dnd));
    let mut quota = Map::new();
    pick_capped(&mut quota, section("quota"), "month", 12);
    for key in ["used", "limit", "percent", "projected", "lastCallMs"] {
        pick_num_or_null(&mut quota, section("quota"), key);
    }
    pick_capped(&mut quota, section("quota"), "status", 80);
    out.insert("quota".to_string(), Value::Object(quota));
    let mut away = Map::new();
    pick_bool_or_null(&mut away, section("away"), "enabled");
    pick_num_or_null(&mut away, section("away"), "thresholdW");
    pick_num_or_null(&mut away, section("away"), "sustainedMin");
    out.insert("away".to_string(), Value::Object(away));
    let mut webhooks = Map::new();
    pick_bool_or_null(&mut webhooks, section("webhooks"), "discordEnabled");
    pick_bool_or_null(&mut webhooks, section("webhooks"), "telegramEnabled");
    out.insert("webhooks".to_string(), Value::Object(webhooks));
    let mut messages = Vec::new();
    if let Some(arr) = batch.get("messages").and_then(|v| v.as_array()) {
        for item in arr.iter().take(30) {
            let mut message = Map::new();
            pick_capped(&mut message, item, "type", 24);
            pick_capped(&mut message, item, "title", 160);
            pick_capped(&mut message, item, "body", 600);
            pick_capped(&mut message, item, "deviceName", 80);
            pick_num_or_null(&mut message, item, "timeMs");
            pick_bool_or_null(&mut message, item, "read");
            pick_bool_or_null(&mut message, item, "critical");
            messages.push(Value::Object(message));
        }
    }
    out.insert("messages".to_string(), Value::Array(messages));
    let mut timers = Vec::new();
    if let Some(arr) = batch.get("cloudTimers").and_then(|v| v.as_array()) {
        for item in arr.iter().take(60) {
            let mut timer = Map::new();
            pick_capped(&mut timer, item, "deviceName", 80);
            pick_capped(&mut timer, item, "alias", 80);
            pick_capped(&mut timer, item, "time", 8);
            pick_capped(&mut timer, item, "date", 12);
            pick_capped(&mut timer, item, "loops", 8);
            pick_bool_or_null(&mut timer, item, "enable");
            pick_capped(&mut timer, item, "action", 16);
            timers.push(Value::Object(timer));
        }
    }
    out.insert("cloudTimers".to_string(), Value::Array(timers));
    Value::Object(out)
}

fn summary_has_data(summary: &Value) -> bool {
    summary
        .get("kwh_estimado")
        .map(|v| v.is_number())
        .unwrap_or(false)
        || summary
            .get("custo_estimado_brl")
            .map(|v| v.is_number())
            .unwrap_or(false)
        || summary
            .get("leituras")
            .and_then(|v| v.as_f64())
            .map(|n| n > 0.0)
            .unwrap_or(false)
}

/// União de dois dashboards bons da mesma conta: tomada presente
/// nos dois mantém amostras (união por timestamp, a nova corrige
/// o mesmo instante) e resumos (união por dia, resumo novo sem
/// dado não apaga o que tinha). Tomada ausente no novo sai —
/// foi removida, não é falha de leitura. Leitura nova "boa" só
/// por ter resumo, mas sem as amostras de hoje, não apaga o
/// histórico que já estava no cache (Sherlock v3.3).
pub fn union_dashboards(old: &Value, new: &Value) -> Value {
    let old_devices = old
        .get("devices")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut devices = Vec::new();
    if let Some(new_devices) = new.get("devices").and_then(|v| v.as_array()) {
        for dev in new_devices {
            let hash = dev.get("hash").and_then(|v| v.as_str()).unwrap_or("");
            let previous = old_devices
                .iter()
                .find(|d| d.get("hash").and_then(|v| v.as_str()).unwrap_or("") == hash);
            let Some(previous) = previous else {
                devices.push(dev.clone());
                continue;
            };
            let mut summaries_by_day: std::collections::BTreeMap<String, Value> =
                std::collections::BTreeMap::new();
            for summary in previous
                .get("summaries")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                if let Some(day) = summary.get("dia").and_then(|v| v.as_str()) {
                    summaries_by_day.insert(day.to_string(), summary.clone());
                }
            }
            for summary in dev
                .get("summaries")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
            {
                if let Some(day) = summary.get("dia").and_then(|v| v.as_str()) {
                    let keep_old = summaries_by_day
                        .get(day)
                        .map(|old_summary| {
                            summary_has_data(old_summary) && !summary_has_data(summary)
                        })
                        .unwrap_or(false);
                    if !keep_old {
                        summaries_by_day.insert(day.to_string(), summary.clone());
                    }
                }
            }
            let mut samples_by_t: std::collections::BTreeMap<i64, Value> =
                std::collections::BTreeMap::new();
            for sample in previous
                .get("samples")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .chain(
                    dev.get("samples")
                        .and_then(|v| v.as_array())
                        .into_iter()
                        .flatten(),
                )
            {
                if let Some(t) = sample.get("t").and_then(|v| v.as_i64()) {
                    samples_by_t.insert(t, sample.clone());
                }
            }
            let mut samples: Vec<Value> = samples_by_t.into_values().collect();
            if let Some(newest) = samples
                .last()
                .and_then(|s| s.get("t"))
                .and_then(|v| v.as_i64())
            {
                let floor = newest - 7 * 86_400_000;
                samples.retain(|s| s.get("t").and_then(|v| v.as_i64()).unwrap_or(0) >= floor);
            }
            if samples.len() > 5000 {
                samples.drain(..samples.len() - 5000);
            }
            let mut merged = dev.clone();
            if let Some(obj) = merged.as_object_mut() {
                obj.insert(
                    "summaries".to_string(),
                    Value::Array(summaries_by_day.into_values().collect()),
                );
                obj.insert("samples".to_string(), Value::Array(samples));
            }
            devices.push(merged);
        }
    }
    let synced_at = [
        old.get("syncedAtMs").and_then(|v| v.as_u64()).unwrap_or(0),
        new.get("syncedAtMs").and_then(|v| v.as_u64()).unwrap_or(0),
    ]
    .into_iter()
    .max()
    .unwrap_or(0);
    let settings = match new.get("settings") {
        Some(s) if s.as_object().map(|o| !o.is_empty()).unwrap_or(false) => s.clone(),
        _ => old.get("settings").cloned().unwrap_or_else(|| json!({})),
    };
    let batch = match new.get("batch") {
        Some(b) if !b.is_null() => b.clone(),
        _ => old.get("batch").cloned().unwrap_or(Value::Null),
    };
    json!({
        "partial": false,
        "syncedAtMs": if synced_at > 0 { json!(synced_at) } else { Value::Null },
        "settings": settings,
        "devices": devices,
        "batch": batch,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DashboardCacheFile {
    owner_uid_hash: String,
    saved_at_ms: u64,
    dashboard: Value,
}

pub struct DashboardCacheStore {
    path: Mutex<Option<PathBuf>>,
}

impl Default for DashboardCacheStore {
    fn default() -> Self {
        DashboardCacheStore {
            path: Mutex::new(None),
        }
    }
}

impl DashboardCacheStore {
    pub fn load(&self, dir: &Path) {
        *self.path.lock().expect("cache travado") = Some(dir.join(DASHBOARD_CACHE_FILE));
    }

    fn read_file(&self) -> Option<DashboardCacheFile> {
        let path = self.path.lock().expect("cache travado").clone()?;
        let small_enough = std::fs::metadata(&path)
            .map(|m| m.is_file() && m.len() <= MAX_CACHE_BYTES + 64 * 1024)
            .unwrap_or(false);
        if !small_enough {
            return None;
        }
        let raw = std::fs::read_to_string(&path).ok()?;
        serde_json::from_str(&raw).ok()
    }

    /// Grava só dashboard bom e não mais velho que o cache atual da
    /// mesma conta. Com cache bom da mesma conta, grava a UNIÃO:
    /// leitura nova boa só por resumo, sem as amostras de hoje,
    /// não apaga o histórico já cacheado. Devolve true se gravou.
    pub fn save_if_good(&self, uid: &str, dashboard: &Value, now_ms: u64) -> bool {
        let Some(clean) = sanitize_dashboard(dashboard) else {
            return false;
        };
        if !dashboard_is_good(&clean) {
            return false;
        }
        let owner = uid_hash(uid);
        let mut to_save = clean.clone();
        if let Some(existing) = self.read_file() {
            if existing.owner_uid_hash == owner {
                if let Some(old_clean) = sanitize_dashboard(&existing.dashboard) {
                    if dashboard_is_good(&old_clean) {
                        let new_synced = clean
                            .get("syncedAtMs")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        let old_synced = old_clean
                            .get("syncedAtMs")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        if new_synced < old_synced {
                            return false;
                        }
                        to_save = union_dashboards(&old_clean, &clean);
                        // União que estoura o teto não grava: o
                        // cache bom anterior fica como está.
                        if serde_json::to_string(&to_save)
                            .map(|s| s.len() as u64)
                            .unwrap_or(u64::MAX)
                            > MAX_CACHE_BYTES
                        {
                            return false;
                        }
                    }
                }
            }
        }
        let Some(path) = self.path.lock().expect("cache travado").clone() else {
            return false;
        };
        let file = DashboardCacheFile {
            owner_uid_hash: owner,
            saved_at_ms: now_ms,
            dashboard: to_save,
        };
        match serde_json::to_string(&file) {
            Ok(raw) => write_private_atomic(&path, raw.as_bytes()).is_ok(),
            Err(_) => false,
        }
    }

    /// Cache da conta atual, rotulado. Cache de outra conta é
    /// apagado na hora — histórico de um dono não aparece para outro.
    pub fn read_for(&self, uid: &str) -> Option<Value> {
        let file = self.read_file()?;
        if file.owner_uid_hash != uid_hash(uid) {
            self.clear();
            return None;
        }
        let mut dashboard = sanitize_dashboard(&file.dashboard)?;
        if !dashboard_is_good(&dashboard) {
            return None;
        }
        if let Some(obj) = dashboard.as_object_mut() {
            obj.insert("fromCache".to_string(), json!(true));
            obj.insert("cachedAtMs".to_string(), json!(file.saved_at_ms));
        }
        Some(dashboard)
    }

    pub fn clear(&self) {
        if let Some(path) = self.path.lock().expect("cache travado").clone() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(updated_at_ms: u64, theme: &str) -> DesktopSettings {
        DesktopSettings {
            theme: theme.to_string(),
            updated_at_ms,
            ..DesktopSettings::default()
        }
    }

    #[test]
    fn merge_last_write_wins() {
        let local = settings(100, "verde");
        assert_eq!(merge_decision(&local, None), MergeDecision::PushLocal);
        assert_eq!(
            merge_decision(&local, Some(&settings(200, "claro"))),
            MergeDecision::ApplyRemote
        );
        assert_eq!(
            merge_decision(&local, Some(&settings(50, "claro"))),
            MergeDecision::PushLocal
        );
        assert_eq!(
            merge_decision(&local, Some(&settings(100, "verde"))),
            MergeDecision::UpToDate
        );
        // Empate divergente: o local sobe (com carimbo novo).
        assert_eq!(
            merge_decision(&local, Some(&settings(100, "claro"))),
            MergeDecision::PushLocal
        );
    }

    #[test]
    fn patch_is_partial_and_sanitizes_theme() {
        let mut s = settings(10, "oceano");
        let patch = DesktopSettingsPatch {
            close_to_tray: Some(true),
            ..Default::default()
        };
        assert!(s.apply_patch(&patch));
        assert_eq!(s.theme, "oceano");
        assert!(s.close_to_tray);
        assert!(!s.apply_patch(&patch));
        let bad = DesktopSettingsPatch {
            theme: Some("tema-inventado".to_string()),
            ..Default::default()
        };
        s.apply_patch(&bad);
        assert_eq!(s.theme, "");
    }

    #[test]
    fn firestore_fields_are_whitelist_only() {
        let mut s = settings(123, "violeta");
        s.owner_uid_hash = Some(uid_hash("uid-de-exemplo"));
        let fields = firestore_fields(&s);
        let obj = fields.as_object().expect("objeto");
        let mut keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
        keys.sort();
        let mut expected: Vec<&str> = FIRESTORE_FIELD_PATHS.to_vec();
        expected.sort();
        assert_eq!(keys, expected);
        let raw = fields.to_string().to_lowercase();
        for forbidden in [
            "owner",
            "token",
            "secret",
            "password",
            "senha",
            "steamgriddb",
            "tuya",
            "synccode",
        ] {
            assert!(!raw.contains(forbidden), "campo proibido: {forbidden}");
        }
    }

    #[test]
    fn parse_remote_keeps_local_on_missing_fields() {
        let local = settings(100, "terra");
        let mut fields = HashMap::new();
        fields.insert("updatedAtMs".to_string(), json!(200));
        fields.insert("closeToTray".to_string(), json!(true));
        fields.insert("theme".to_string(), json!("invalido"));
        let remote = parse_remote(&fields, &local).expect("remoto");
        assert_eq!(remote.updated_at_ms, 200);
        assert!(remote.close_to_tray);
        assert_eq!(remote.theme, "");
        assert_eq!(remote.vault_lock_hide, local.vault_lock_hide);
        // Sem carimbo não é documento nosso.
        assert!(parse_remote(&HashMap::new(), &local).is_none());
    }

    #[test]
    fn migration_stamp_only_with_explicit_preferences() {
        let dir =
            std::env::temp_dir().join(format!("tomadasmart-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        // Instalação limpa: migra com carimbo 0 (nuvem restaura).
        let store = DesktopSettingsStore::default();
        store.load(&dir, false, true);
        let migrated = store
            .migrate_if_absent(&DesktopSettingsPatch::default(), false, 999)
            .expect("migração");
        assert_eq!(migrated.updated_at_ms, 0);
        // Segunda chamada não sobrescreve o arquivo que já existe.
        let again = store
            .migrate_if_absent(
                &DesktopSettingsPatch {
                    theme: Some("claro".to_string()),
                    ..Default::default()
                },
                true,
                1000,
            )
            .expect("segunda");
        assert_eq!(again.theme, "");
        let _ = std::fs::remove_dir_all(&dir);

        // Com preferência explícita do localStorage: carimbo agora.
        let dir2 =
            std::env::temp_dir().join(format!("tomadasmart-settings-test2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir2);
        std::fs::create_dir_all(&dir2).expect("dir2");
        let store2 = DesktopSettingsStore::default();
        store2.load(&dir2, true, true);
        let migrated2 = store2
            .migrate_if_absent(
                &DesktopSettingsPatch {
                    theme: Some("oceano".to_string()),
                    ..Default::default()
                },
                true,
                555,
            )
            .expect("migração2");
        assert_eq!(migrated2.updated_at_ms, 555);
        assert_eq!(migrated2.theme, "oceano");
        // Detector semeado do estado real existente.
        assert!(migrated2.game_detector_enabled);
        // Arquivo persiste e recarrega igual.
        let store3 = DesktopSettingsStore::default();
        store3.load(&dir2, false, false);
        let (loaded, exists, _, _) = store3.snapshot();
        assert!(exists);
        assert_eq!(loaded.theme, "oceano");
        assert!(loaded.game_detector_enabled);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn patch_deserializes_camel_case_and_ignores_extras() {
        // O frontend manda camelCase; campo fora da whitelist
        // (ex.: um segredo por engano) não entra na estrutura.
        let patch: DesktopSettingsPatch = serde_json::from_value(json!({
            "theme": "claro",
            "closeToTray": true,
            "gameDetectorEnabled": true,
            "refreshToken": "nao-entra",
            "steamgriddbKey": "nao-entra"
        }))
        .expect("patch");
        assert_eq!(patch.theme.as_deref(), Some("claro"));
        assert_eq!(patch.close_to_tray, Some(true));
        assert_eq!(patch.game_detector_enabled, Some(true));
        assert_eq!(patch.auto_theme, None);
    }

    #[test]
    fn local_change_never_goes_backwards_in_time() {
        assert_eq!(next_updated_at_ms(1000, 500), 1001);
        assert_eq!(next_updated_at_ms(1000, 2000), 2000);
    }

    #[test]
    fn dashboard_cache_never_keeps_empty_or_other_account() {
        let dir =
            std::env::temp_dir().join(format!("tomadasmart-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let cache = DashboardCacheStore::default();
        cache.load(&dir);
        let good = json!({
            "partial": false,
            "syncedAtMs": 1000,
            "settings": {"visualTheme": "verde", "syncCode": "nao-entra"},
            "devices": [{
                "hash": "abc", "name": "PC", "icon": "x",
                "summaries": [{"dia": "2026-12-30", "kwh_estimado": 1.2}],
                "samples": [{"t": 1000, "w": 120.0, "on": true}]
            }],
            "batch": null
        });
        assert!(cache.save_if_good("uid-a", &good, 2000));
        // Leitura vazia não sobrescreve o cache bom.
        let empty = json!({"syncedAtMs": 3000, "devices": []});
        assert!(!cache.save_if_good("uid-a", &empty, 3000));
        // Leitura boa mais velha também não.
        let older = json!({
            "syncedAtMs": 500,
            "devices": [{"hash": "abc", "summaries": [], "samples": [{"t": 1, "w": 1.0, "on": true}]}]
        });
        assert!(!cache.save_if_good("uid-a", &older, 3000));
        let read = cache.read_for("uid-a").expect("cache da conta");
        assert_eq!(read["fromCache"], json!(true));
        assert_eq!(read["syncedAtMs"], json!(1000));
        // Whitelist: campo fora da lista não foi para o cache.
        assert!(read["settings"].get("syncCode").is_none());
        // Outra conta: não lê e o arquivo some.
        assert!(cache.read_for("uid-b").is_none());
        assert!(cache.read_for("uid-a").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reset_for_new_owner_never_overwrites_remote() {
        // Regressão v3.3: reset com carimbo "agora" vencia o
        // documento da conta nova e o padrão apagava a nuvem dela.
        let dir =
            std::env::temp_dir().join(format!("tomadasmart-reset-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let store = DesktopSettingsStore::default();
        store.load(&dir, false, true);
        let reset = store
            .reset_for_new_owner(uid_hash("uid-b"), true)
            .expect("reset");
        assert_eq!(reset.updated_at_ms, 0);
        assert!(!reset.game_detector_enabled);
        // Remoto antigo da conta nova ainda vence o reset.
        let remote = settings(123, "oceano");
        assert_eq!(
            merge_decision(&reset, Some(&remote)),
            MergeDecision::ApplyRemote
        );
        // Sem remoto: sobe o padrão (stamp_for_push carimba).
        assert_eq!(merge_decision(&reset, None), MergeDecision::PushLocal);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_remote_does_not_clobber_local_edit_during_download() {
        let dir =
            std::env::temp_dir().join(format!("tomadasmart-apply-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let store = DesktopSettingsStore::default();
        store.load(&dir, false, true);
        let (read_at_sync_start, _, _, _) = store.snapshot();
        // Usuário muda o tema enquanto o remoto baixa.
        store
            .apply_local_patch(
                &DesktopSettingsPatch {
                    theme: Some("terra".to_string()),
                    ..Default::default()
                },
                5000,
            )
            .expect("edição local");
        let applied = store
            .apply_remote_if_unchanged(settings(4000, "claro"), &read_at_sync_start)
            .expect("apply");
        assert!(!applied);
        assert_eq!(store.snapshot().0.theme, "terra");
        // Sem edição no meio, aplica normalmente.
        let (current, _, _, _) = store.snapshot();
        let applied = store
            .apply_remote_if_unchanged(settings(6000, "claro"), &current)
            .expect("apply2");
        assert!(applied);
        assert_eq!(store.snapshot().0.theme, "claro");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dashboard_cache_unions_samples_and_whitelists_batch() {
        let dir =
            std::env::temp_dir().join(format!("tomadasmart-union-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let cache = DashboardCacheStore::default();
        cache.load(&dir);
        let good = json!({
            "syncedAtMs": 1000,
            "settings": {"visualTheme": "verde"},
            "devices": [{
                "hash": "abc", "name": "PC", "icon": "x",
                "summaries": [{"dia": "2026-12-30", "kwh_estimado": 1.2, "leituras": 10}],
                "samples": [
                    {"t": 1000, "w": 120.0, "on": true},
                    {"t": 2000, "w": 130.0, "on": true}
                ]
            }],
            "batch": {"unread": 1, "syncCode": "nao-entra",
                      "webhooks": {"discordEnabled": true, "discordUrl": "nao-entra"}}
        });
        assert!(cache.save_if_good("uid-a", &good, 2000));
        // Leitura nova mais recente, boa só por resumo, sem
        // amostras e com resumo de hoje sem dado: união mantém.
        let newer = json!({
            "syncedAtMs": 3000,
            "settings": {"visualTheme": "verde"},
            "devices": [{
                "hash": "abc", "name": "PC", "icon": "x",
                "summaries": [{"dia": "2026-12-30"}],
                "samples": [{"t": 3000, "w": 140.0, "on": true}]
            }],
            "batch": null
        });
        assert!(cache.save_if_good("uid-a", &newer, 4000));
        let read = cache.read_for("uid-a").expect("cache");
        let samples = read["devices"][0]["samples"].as_array().expect("samples");
        assert_eq!(samples.len(), 3, "união apagou amostra de hoje");
        assert_eq!(
            read["devices"][0]["summaries"][0]["kwh_estimado"],
            json!(1.2),
            "resumo sem dado apagou o resumo bom"
        );
        // Batch whitelist: nada fora da lista persiste.
        assert!(read["batch"].get("syncCode").is_none());
        assert!(read["batch"]["webhooks"].get("discordUrl").is_none());
        assert_eq!(read["batch"]["webhooks"]["discordEnabled"], json!(true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
