//! Detector local de jogo em execução (opt-in, desligado por padrão).
//!
//! Privacidade por desenho:
//! - A lista de processos NUNCA sai do computador. Só o resultado do
//!   cruzamento local (nome do jogo, ou candidatos quando ambíguo, +
//!   início/fim) é sincronizado para a área privada do dono no
//!   Firestore (`users/{uid}/gameSessions/...`, regras só-dono atuais).
//! - Não lê Discord, status nem Rich Presence. O cruzamento usa um
//!   snapshot enxuto (nome + executáveis) da lista pública de jogos
//!   detectáveis do Discord, gerado em desenvolvimento e embarcado no
//!   app (`data/games-snapshot.json`, ver docs/JOGOS-DETECTAVEIS.md).
//!   O app não chama a fonte em runtime.
//! - Ambíguo ou não achado nunca vira chute: ambíguo registra os
//!   candidatos para pergunta de 1 toque no Android; não achado é
//!   simplesmente sem etiqueta. Executável genérico (game.exe etc.)
//!   só casa com contexto de caminho forte.
//! - Foto do jogo (game_art.rs): o snapshot v2 também guarda, quando
//!   a fonte tem exatamente um par, discordId+iconHash do jogo. O
//!   índice em RAM NÃO retém esses campos (o parse os descarta): a
//!   busca da foto é evento raro e relê o snapshot embarcado só
//!   então, fora do polling. Caminho do executável confirmado fica
//!   só no arquivo local (contexto p/ achar a capa local do Steam)
//!   e nunca é sincronizado — o flush grava whitelist de campos.
//!
//! RAM: o índice do snapshot só é montado com o detector ligado e é
//! descartado ao desligar. A varredura é espaçada e adaptativa
//! (60 s sem jogo, 30 s com jogo/candidato) e só olha nome/caminho
//! de executável — sem WebView envolvido (a janela é destruída na
//! bandeja, ver lib.rs).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SNAPSHOT_JSON: &str = include_str!("../data/games-snapshot.json");
pub const POLL_IDLE_SECS: u64 = 60;
pub const POLL_ACTIVE_SECS: u64 = 30;
/// Mudança aguardando a 2ª varredura confirma rápido: esperar
/// 30 s fazia o jogo "não aparecer" por até ~90 s (60 idle + 30).
pub const POLL_CONFIRM_SECS: u64 = 10;
/// Mudança (começou/terminou/trocou) só confirma com 2 varreduras
/// seguidas iguais: splash de launcher e reinício rápido de helper
/// não viram sessão. Início/fim registrados são a 1ª varredura da
/// mudança, então a resolução é a do intervalo de varredura.
pub const CONFIRM_SCANS: u32 = 2;
const MAX_CANDIDATES: usize = 6;
const MAX_PENDING: usize = 200;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Nomes que não dizem qual é o jogo. Pelados nunca casam; com
/// caminho casam só se o fim do caminho bater com a entrada inteira
/// do snapshot (contexto forte). Espelha o gerador do snapshot.
const GENERIC: &[&str] = &[
    "game.exe",
    "client.exe",
    "launcher.exe",
    "start.exe",
    "play.exe",
    "run.exe",
    "main.exe",
    "app.exe",
    "engine.exe",
    "autorun.exe",
    "setup.exe",
    "install.exe",
    "update.exe",
    "updater.exe",
    "javaw.exe",
    "java.exe",
    "java",
    "python.exe",
    "pythonw.exe",
    "python",
    "node.exe",
    "node",
    "electron.exe",
    "electron",
    "nw.exe",
    "nw",
    "love.exe",
    "love",
    "dosbox.exe",
    "dosbox",
    "scummvm.exe",
    "scummvm",
    "mono",
    "wine",
    "explorer.exe",
    "cmd.exe",
    "conhost.exe",
    "steam.exe",
    "unitycrashhandler64.exe",
    "unitycrashhandler32.exe",
    "crashreportclient.exe",
    "crashpad_handler.exe",
    "supporttool.exe",
    "configurator.exe",
    "easyanticheat.exe",
    "easyanticheat_eos.exe",
    "beservice.exe",
    "battleye.exe",
    "start_protected_game.exe",
    "shipping.exe",
    "win64-shipping.exe",
    "win32-shipping.exe",
    "ue4game.exe",
    "ue5game.exe",
    "unrealgame.exe",
    "cefsubprocess.exe",
];

fn is_generic(basename: &str) -> bool {
    GENERIC.contains(&basename)
}

/// Sufixos/prefixos de variante que NÃO mudam qual é o jogo:
/// trial/demo de loja, shipping da Unreal, arquitetura, launcher
/// e repack. Lista curada e fechada — sufixo fora dela não casa
/// tolerante (vira sugestão de jogo personalizado, nunca chute).
/// "remastered/definitive/complete" ficam FORA de propósito:
/// podem ser outro lançamento com etiqueta própria.
const VARIANT_SUFFIXES: &[&str] = &[
    "win64shipping",
    "win32shipping",
    "shipping",
    "win64",
    "win32",
    "x64",
    "x86",
    "trial",
    "demo",
    "beta",
    "alpha",
    "launcher",
    "repack",
    "cracked",
    "crack",
    "goldberg",
    "steam",
    "epic",
    "gog",
    "origin",
    "eaapp",
    "ubisoft",
    "gamepass",
    "pc",
];
const VARIANT_PREFIXES: &[&str] = &["play", "launch", "start"];

/// Forma canônica p/ casamento tolerante: só letras/dígitos,
/// sem extensão e sem sufixo/prefixo de variante conhecido.
/// `SplitFiction_Trial.exe`, `split-fiction-win64-shipping.exe`
/// e `PlaySplitFiction.exe` viram todos `splitfiction`.
/// Genérico continua genérico: `game_trial.exe` -> `game`.
pub fn canonical_stem(raw: &str) -> String {
    let normalized = normalize_path(raw);
    let base = basename_of(&normalized);
    let stem = base.strip_suffix(".exe").unwrap_or(base);
    let mut canon: String = stem.chars().filter(|c| c.is_alphanumeric()).collect();
    loop {
        let mut changed = false;
        for suffix in VARIANT_SUFFIXES {
            // Exige sobra com tamanho de nome de jogo: tirar
            // "pc" de "pc.exe" ou "demo" de "demo.exe" não cria
            // identidade nenhuma.
            if canon.len() >= suffix.len() + 4 && canon.ends_with(suffix) {
                canon.truncate(canon.len() - suffix.len());
                changed = true;
            }
        }
        for prefix in VARIANT_PREFIXES {
            if canon.len() >= prefix.len() + 4 && canon.starts_with(prefix) {
                canon = canon[prefix.len()..].to_string();
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    canon
}

/// Nome do jogo na mesma forma canônica (pasta/título):
/// "Split Fiction" -> "splitfiction", "Back 4 Blood" ->
/// "back4blood". Sem tirar sufixo: nome é nome.
pub fn canonical_name(raw: &str) -> String {
    raw.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn canonical_is_specific(canon: &str) -> bool {
    canon.len() >= 5
        && !canon.bytes().all(|b| b.is_ascii_digit())
        && !is_generic(&format!("{canon}.exe"))
        && !GENERIC.contains(&canon)
}

/// Jogo personalizado do dono: regra local nome + executável.
/// Cobre o que a lista não conhece (repack renomeado, jogo fora
/// do snapshot). Fica só neste computador — sincronizar o nome
/// do executável não ajuda o celular e expõe hábito local;
/// a sessão etiquetada sobe como qualquer outra (nome+início/fim).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomGame {
    pub name: String,
    pub exe: String,
}

pub fn validate_custom_game(name: &str, exe: &str) -> Result<CustomGame, String> {
    let name = name.trim();
    // 120: a sugestão de 1 toque usa o nome do snapshot, e há
    // jogo com 85 caracteres lá — recusar quebrava justamente a
    // confirmação que a tela ofereceu.
    if name.is_empty() || name.chars().count() > 120 {
        return Err("nome do jogo vazio ou longo demais".into());
    }
    let exe = basename_of(&normalize_path(exe.trim())).to_string();
    if exe.is_empty() || exe.len() > 120 || exe.contains('/') {
        return Err("executável inválido".into());
    }
    // Genérico como regra manual etiquetaria qualquer programa
    // com esse arquivo: recusar é proteger o dono do próprio erro.
    if is_generic(&exe) {
        return Err("esse executável é genérico demais (game.exe, launcher.exe...) e casaria com qualquer programa".into());
    }
    Ok(CustomGame {
        name: name.to_string(),
        exe,
    })
}

/// Pastas que não identificam jogo nenhum. Entrada genérica só com
/// pastas assim (`windows/game.exe`, `bin/nw.exe`) é contexto fraco
/// demais: qualquer instalação casa. Genérico exige pelo menos uma
/// pasta com nome próprio do jogo no fim do caminho.
const GENERIC_FOLDERS: &[&str] = &[
    "bin",
    "bin32",
    "bin64",
    "win32",
    "win64",
    "windows",
    "x64",
    "x86",
    "game",
    "games",
    "data",
    "content",
    "release",
    "debug",
    "build",
    "dist",
    "app",
    "client",
    "launcher",
    "engine",
    "system",
    "system32",
    "program files",
    "steamapps",
    "common",
    "binaries",
    "shipping",
    "pc",
    "desktop",
    "linux",
    "macos",
    "www",
    "html5",
    "nwjs",
    "electron",
    "resources",
    "dosbox",
];

fn has_specific_folder(entry: &str) -> bool {
    entry
        .split('/')
        .rev()
        .skip(1)
        .any(|part| !part.is_empty() && !GENERIC_FOLDERS.contains(&part))
}

pub fn normalize_path(raw: &str) -> String {
    raw.trim().replace('\\', "/").to_lowercase()
}

pub fn basename_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Índice basename -> [(jogo, entrada)] montado do snapshot.
/// Entrada é como o Discord escreve: `jogo.exe`, `pasta/jogo.exe`
/// ou `>jogo.exe` (o `>` casa pelo nome pelado, com os argumentos
/// que não temos — por isso ele é o nível mais fraco e, se mais de
/// um jogo o reivindica, vira ambíguo em vez de chute).
pub struct Index {
    pub game_count: usize,
    pub generated: String,
    /// Nomes internados: o índice guarda só o número do jogo, não
    /// uma cópia do nome por executável (RAM na bandeja).
    names: Vec<String>,
    by_basename: HashMap<String, Vec<(u32, String)>>,
    /// Forma canônica do executável -> jogos (variante tolerante).
    by_canonical: HashMap<String, Vec<u32>>,
    /// Forma canônica do NOME do jogo -> jogos (pasta/título).
    by_name_canonical: HashMap<String, Vec<u32>>,
}

struct SnapshotFile {
    generated: String,
    games: Vec<SnapshotEntry>,
}

/// Entrada do snapshot: `[nome, executáveis]` ou, quando a fonte
/// tem exatamente um par, `[nome, executáveis, discordId,
/// iconHash]`. Parse manual de sequência porque o tamanho varia.
struct SnapshotEntry {
    name: String,
    exes: Vec<String>,
    discord: Option<(String, String)>,
}

impl<'de> Deserialize<'de> for SnapshotEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct EntryVisitor;
        impl<'de> serde::de::Visitor<'de> for EntryVisitor {
            type Value = SnapshotEntry;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("[nome, executáveis, discordId?, iconHash?]")
            }
            fn visit_seq<A>(self, mut seq: A) -> Result<SnapshotEntry, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let name: String = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
                let exes: Vec<String> = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
                let discord_id: Option<String> = seq.next_element()?.flatten();
                let icon_hash: Option<String> = seq.next_element()?.flatten();
                // Qualquer item extra futuro é ignorado, não quebra.
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                let discord = match (discord_id, icon_hash) {
                    (Some(id), Some(hash))
                        if !id.is_empty()
                            && id.len() <= 20
                            && id.bytes().all(|b| b.is_ascii_digit())
                            && hash.len() == 32
                            && hash.bytes().all(|b| b.is_ascii_hexdigit()) =>
                    {
                        Some((id, hash))
                    }
                    _ => None,
                };
                Ok(SnapshotEntry {
                    name,
                    exes,
                    discord,
                })
            }
        }
        deserializer.deserialize_seq(EntryVisitor)
    }
}

impl<'de> Deserialize<'de> for SnapshotFile {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Raw {
            generated: String,
            games: Vec<SnapshotEntry>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(SnapshotFile {
            generated: raw.generated,
            games: raw.games,
        })
    }
}

/// discordId+iconHash de um jogo pelo nome exato do snapshot,
/// relendo o JSON embarcado. Evento raro (foto de jogo novo ou
/// resposta do ambíguo), fora do polling: nada fica retido depois.
/// Nome fora do snapshot ou sem par único na fonte = None (sem
/// foto dessa fonte, nunca chute).
pub fn discord_art_for_name(json: &str, game_name: &str) -> Option<(String, String)> {
    let snapshot: SnapshotFile = serde_json::from_str(json).ok()?;
    // Nome repetido no snapshot (regeneração defeituosa) com
    // pares diferentes — ou um com ícone e outro sem — é
    // ambíguo: sem foto dessa fonte, nunca a do homônimo.
    let mut found: Option<Option<(String, String)>> = None;
    for entry in snapshot.games {
        if entry.name != game_name {
            continue;
        }
        match &found {
            None => found = Some(entry.discord),
            Some(previous) if *previous == entry.discord => {}
            Some(_) => return None,
        }
    }
    found.flatten()
}

impl Index {
    pub fn from_snapshot(json: &str) -> Result<Index, String> {
        // Parse tipado direto (sem árvore Value intermediária):
        // pico de RAM menor ao montar o índice.
        let snapshot: SnapshotFile = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let mut by_basename: HashMap<String, Vec<(u32, String)>> = HashMap::new();
        let mut by_canonical: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_name_canonical: HashMap<String, Vec<u32>> = HashMap::new();
        let mut names: Vec<String> = Vec::new();
        for entry in snapshot.games {
            // discordId/iconHash são descartados aqui de propósito:
            // o índice residente não paga RAM por foto (ver
            // discord_art_for_name, leitura rara sob demanda).
            let SnapshotEntry { name, exes, .. } = entry;
            if name.trim().is_empty() {
                continue;
            }
            let game_id = names.len() as u32;
            let mut added = false;
            for exe in exes {
                let entry = normalize_path(&exe);
                if entry.is_empty() {
                    continue;
                }
                let base = basename_of(entry.trim_start_matches('>')).to_string();
                by_basename.entry(base).or_default().push((game_id, entry));
                added = true;
            }
            if added {
                names.push(name);
            }
        }
        // Índices tolerantes montados dos nomes/executáveis já
        // internados. Só forma específica entra: canônico curto
        // ou genérico casaria com meio mundo.
        for (game_id, name) in names.iter().enumerate() {
            let canon_name = canonical_name(name);
            if canonical_is_specific(&canon_name) {
                by_name_canonical
                    .entry(canon_name)
                    .or_default()
                    .push(game_id as u32);
            }
        }
        for (base, entries) in &by_basename {
            if is_generic(base) {
                continue;
            }
            let canon = canonical_stem(base);
            if !canonical_is_specific(&canon) {
                continue;
            }
            let slot = by_canonical.entry(canon).or_default();
            for (game_id, _) in entries {
                if !slot.contains(game_id) {
                    slot.push(*game_id);
                }
            }
        }
        Ok(Index {
            game_count: names.len(),
            generated: snapshot.generated,
            names,
            by_basename,
            by_canonical,
            by_name_canonical,
        })
    }

    pub fn load() -> Result<Index, String> {
        Index::from_snapshot(SNAPSHOT_JSON)
    }

    pub fn knows_basename(&self, basename: &str) -> bool {
        self.by_basename.contains_key(basename)
    }

    /// Jogos candidatos de um basename parecido sem casar
    /// (variante fora da lista de sufixos, nome contido):
    /// diagnóstico + sugestão de 1 toque "é o jogo X?".
    /// Só local, nunca sincroniza. Vazio = nada parecido.
    pub fn near_miss_candidates(&self, basename: &str) -> Vec<String> {
        if self.knows_basename(basename) || is_generic(basename) {
            return Vec::new();
        }
        let canon = canonical_stem(basename);
        if canon.len() < 6 {
            return Vec::new();
        }
        let mut ids: Vec<u32> = Vec::new();
        // Contido nos dois sentidos sobre a forma canônica:
        // "splitfictionrepackfitgirl" contém "splitfiction";
        // executável curto contido no nome também sugere.
        // Prefixo de 4 letras filtra antes do contains p/ a
        // varredura não virar 200 processos × 11 mil chaves.
        let prefix: String = canon.chars().take(4).collect();
        for (known, owners) in &self.by_canonical {
            if known.len() < 6 {
                continue;
            }
            let known_prefix: String = known.chars().take(4).collect();
            if !(known.starts_with(&prefix) || canon.starts_with(&known_prefix)) {
                continue;
            }
            if canon.contains(known.as_str()) || known.contains(canon.as_str()) {
                for id in owners {
                    if !ids.contains(id) {
                        ids.push(*id);
                    }
                }
            }
        }
        let mut names: Vec<String> = ids
            .iter()
            .map(|id| self.names[*id as usize].clone())
            .collect();
        names.sort();
        names.dedup();
        names.truncate(MAX_CANDIDATES);
        names
    }

    pub fn near_miss(&self, basename: &str) -> bool {
        !self.near_miss_candidates(basename).is_empty()
    }

    /// Este processo pode casar em algum nível (exato, tolerante,
    /// pasta, título ou regra do dono)? A varredura só devolve
    /// esses — o resto da lista de processos nem é olhado além
    /// do nome, e nada sai do computador.
    pub fn could_match(&self, proc: &ProcInfo, custom: &[CustomGame]) -> bool {
        if self.knows_basename(&proc.basename) {
            return true;
        }
        if custom.iter().any(|c| c.exe == proc.basename) {
            return true;
        }
        let canon = canonical_stem(&proc.basename);
        if canonical_is_specific(&canon) && self.by_canonical.contains_key(&canon) {
            return true;
        }
        if let Some(path) = &proc.path {
            if folder_game_ids(self, path).is_some() {
                return true;
            }
        }
        if let Some(title) = &proc.title {
            if title_game_ids(self, title).is_some() {
                return true;
            }
        }
        false
    }
}

/// Pasta do caminho cujo nome é exatamente o nome de um jogo
/// (forma canônica): `D:/Jogos/Split Fiction/Win64/qualquer.exe`.
/// Repack costuma manter a pasta com o nome do jogo mesmo
/// renomeando o executável. Só nome específico e único decide
/// no cruzamento; aqui devolve os donos da pasta.
fn folder_game_ids(index: &Index, path: &str) -> Option<Vec<u32>> {
    let normalized = normalize_path(path);
    let mut parts: Vec<&str> = normalized.split('/').collect();
    parts.pop(); // o executável
                 // Só as 4 pastas mais próximas: "split fiction" na raiz de
                 // um backup antigo não etiqueta o que roda dentro dele.
    for part in parts.iter().rev().take(4) {
        let canon = canonical_name(part);
        if canonical_is_specific(&canon) {
            if let Some(ids) = index.by_name_canonical.get(&canon) {
                return Some(ids.clone());
            }
        }
    }
    None
}

/// Processos cujo título de janela NÃO é evidência: navegador
/// com aba do jogo, Discord, Steam, explorador, editor. Título
/// só vale vindo do próprio executável do jogo.
const TITLE_BLOCKED: &[&str] = &[
    "chrome.exe",
    "firefox.exe",
    "msedge.exe",
    "opera.exe",
    "brave.exe",
    "discord.exe",
    "steam.exe",
    "explorer.exe",
    "code.exe",
    "notepad.exe",
    "notepad++.exe",
    "obs64.exe",
    "obs32.exe",
    "spotify.exe",
    "whatsapp.exe",
    "telegram.exe",
];

/// Título da janela como evidência auxiliar LOCAL: título que
/// é o nome do jogo ou começa por ele ("Split Fiction",
/// "Split Fiction - ..."). O título bruto nunca sincroniza —
/// só o nome do jogo casado, como nos outros níveis.
fn title_game_ids(index: &Index, title: &str) -> Option<Vec<u32>> {
    let canon_title = canonical_name(title);
    if canon_title.len() < 6 {
        return None;
    }
    // Exato primeiro; prefixo só com nome longo o bastante p/
    // não casar "Doom" dentro de qualquer título.
    if let Some(ids) = index.by_name_canonical.get(&canon_title) {
        return Some(ids.clone());
    }
    let mut found: Vec<u32> = Vec::new();
    for (canon_name, ids) in &index.by_name_canonical {
        if canon_name.len() >= 8 && canon_title.starts_with(canon_name.as_str()) {
            for id in ids {
                if !found.contains(id) {
                    found.push(*id);
                }
            }
        }
    }
    if found.is_empty() {
        None
    } else {
        Some(found)
    }
}

/// Um processo visto na varredura (só nome e, quando a plataforma
/// dá sem custo alto, o caminho do executável). Nunca sai daqui.
#[derive(Clone, Debug)]
pub struct ProcInfo {
    pub basename: String,
    pub path: Option<String>,
    /// Título da janela (só Windows por ora; só local, nunca
    /// sincroniza). Evidência auxiliar p/ executável renomeado.
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detection {
    None,
    Matched(String),
    Ambiguous(Vec<String>),
}

impl Detection {
    /// Chave estável para a máquina de estados comparar varreduras.
    pub fn key(&self) -> String {
        match self {
            Detection::None => String::new(),
            Detection::Matched(name) => format!("m:{name}"),
            Detection::Ambiguous(names) => format!("a:{}", names.join("|")),
        }
    }
}

/// Cruza os processos com o índice. Níveis de evidência (menor =
/// mais forte): 1 = fim do caminho bate com a entrada com pasta;
/// 2 = nome pelado único no snapshot; 3 = nome pelado que é o fim
/// de uma entrada com pasta (caminho não conferido/indisponível);
/// 4 = entrada `>nome`. Só o melhor nível presente conta; mais de
/// um jogo nesse nível = ambíguo com os candidatos, nunca chute.
/// Resultado do cruzamento + caminho do executável que casou
/// (quando conhecido). O caminho é contexto LOCAL para a foto do
/// jogo (achar a capa na biblioteca Steam); nunca sai do PC.
#[derive(Clone, Debug)]
pub struct MatchDetail {
    pub detection: Detection,
    pub exe_path: Option<String>,
}

pub fn match_processes(index: &Index, procs: &[ProcInfo]) -> Detection {
    match_processes_detailed(index, procs, &[]).detection
}

/// Níveis, do mais forte ao mais fraco:
/// 1 caminho bate com a entrada · 2 nome pelado único ·
/// 3 nome fraco/compartilhado · 4 entrada `>nome` ·
/// 5 variante tolerante (sufixo curado: trial/shipping/repack…)
///   ou regra personalizada do dono ·
/// 6 pasta com o nome exato do jogo · 7 título da janela.
/// Só o melhor nível presente conta; empate = ambíguo.
pub fn match_processes_detailed(
    index: &Index,
    procs: &[ProcInfo],
    custom: &[CustomGame],
) -> MatchDetail {
    // jogo -> (melhor nível, caminho do processo nesse nível)
    let mut best: HashMap<u32, (u8, Option<String>)> = HashMap::new();
    for proc in procs {
        let base = proc.basename.as_str();
        if base.is_empty() || base.starts_with("tomadasmart") {
            continue;
        }
        let Some(entries) = index.by_basename.get(base) else {
            continue;
        };
        let path = proc.path.as_deref().map(normalize_path);
        // Nome de arquivo reivindicado por mais de um jogo
        // (hl2.exe, fm.exe...): caminho conhecido que não bate
        // com a entrada veta aquela entrada. Nome único no
        // snapshot com pasta renomeada continua casando fraco.
        let shared_basename = {
            let mut owners: Vec<u32> = entries.iter().map(|(id, _)| *id).collect();
            owners.sort_unstable();
            owners.dedup();
            owners.len() > 1
        };
        for (game_id, entry) in entries {
            let tier = if let Some(rest) = entry.strip_prefix('>') {
                if rest == base && !is_generic(base) {
                    Some(4)
                } else {
                    None
                }
            } else if entry.contains('/') {
                match &path {
                    // Caminho conhecido e batendo com a entrada:
                    // forte — mas genérico (`game.exe`) só com
                    // pasta específica do jogo, nunca `bin/game.exe`.
                    Some(p) if p == entry || p.ends_with(&format!("/{entry}")) => {
                        if is_generic(base) && !has_specific_folder(entry) {
                            None
                        } else {
                            Some(1)
                        }
                    }
                    // Caminho conhecido e NÃO batendo: com nome
                    // compartilhado/genérico é outro lugar/programa
                    // com o mesmo arquivo — veta, não casa fraco.
                    // (No Wine o candidato pelo `comm` vem sem
                    // caminho, ver scan Linux.)
                    Some(_) if is_generic(base) || shared_basename => None,
                    Some(_) => Some(3),
                    // Sem caminho conferido: nome pelado genérico
                    // não casa; o resto casa fraco (nível 3) e a
                    // ambiguidade entre jogos decide.
                    None if is_generic(base) => None,
                    None => Some(3),
                }
            } else if entry == base && !is_generic(base) {
                // Nome pelado único no snapshot é forte; mas se
                // outros jogos reivindicam o mesmo arquivo com
                // caminho (hl2.exe pelado do Garry's Mod × 35
                // jogos Source), o pelado não vence os outros:
                // vira nível fraco e a ambiguidade decide.
                if shared_basename {
                    Some(3)
                } else {
                    Some(2)
                }
            } else {
                None
            };
            if let Some(tier) = tier {
                let slot = best.entry(*game_id).or_insert((tier, path.clone()));
                if tier < slot.0 || (tier == slot.0 && slot.1.is_none()) {
                    *slot = (tier, path.clone());
                }
            }
        }
    }
    // Níveis tolerantes e regra do dono. Nome personalizado não
    // tem id no índice: entra como id sintético no fim de uma
    // lista de nomes estendida só desta chamada.
    let mut extra_names: Vec<String> = Vec::new();
    let note = |best: &mut HashMap<u32, (u8, Option<String>)>,
                extra_names: &mut Vec<String>,
                name: String,
                tier: u8,
                path: Option<String>| {
        let id = match extra_names.iter().position(|n| *n == name) {
            Some(pos) => (index.names.len() + pos) as u32,
            None => {
                extra_names.push(name);
                (index.names.len() + extra_names.len() - 1) as u32
            }
        };
        let slot = best.entry(id).or_insert((tier, path.clone()));
        if tier < slot.0 || (tier == slot.0 && slot.1.is_none()) {
            *slot = (tier, path);
        }
    };
    for proc in procs {
        let base = proc.basename.as_str();
        if base.is_empty() || base.starts_with("tomadasmart") {
            continue;
        }
        let path = proc.path.as_deref().map(normalize_path);
        // Regra do dono: evidência declarada por ele, nível 5.
        // Genérico já foi recusado ao cadastrar.
        for rule in custom {
            if rule.exe == base {
                note(
                    &mut best,
                    &mut extra_names,
                    rule.name.clone(),
                    5,
                    path.clone(),
                );
            }
        }
        // Variante tolerante do executável conhecido. Só quando
        // o nome NÃO é o exato (exato já pontuou nos níveis 1-4)
        // e a forma canônica é específica — genérico nunca.
        if !index.knows_basename(base) && !is_generic(base) {
            let canon = canonical_stem(base);
            if canonical_is_specific(&canon) {
                if let Some(ids) = index.by_canonical.get(&canon) {
                    for id in ids {
                        let slot = best.entry(*id).or_insert((5, path.clone()));
                        if 5 < slot.0 || (5 == slot.0 && slot.1.is_none()) {
                            *slot = (5, path.clone());
                        }
                    }
                }
            }
        }
        // Pasta com o nome exato do jogo. Executável de sistema/
        // instalador dentro da pasta não etiqueta; genérico de
        // jogo (game.exe/launcher.exe) dentro da pasta certa, sim.
        const FOLDER_BLOCKED: &[&str] = &[
            "explorer.exe",
            "cmd.exe",
            "conhost.exe",
            "steam.exe",
            "setup.exe",
            "install.exe",
            "unins000.exe",
            "update.exe",
            "updater.exe",
            "autorun.exe",
            "configurator.exe",
            "unitycrashhandler64.exe",
            "unitycrashhandler32.exe",
            "crashreportclient.exe",
            "crashpad_handler.exe",
            "easyanticheat.exe",
            "easyanticheat_eos.exe",
            "beservice.exe",
            "battleye.exe",
        ];
        if !FOLDER_BLOCKED.contains(&base)
            && !TITLE_BLOCKED.contains(&base)
            && !base.starts_with("unins")
            && !base.starts_with("vcredist")
            && !base.starts_with("dxsetup")
            && !base.contains("crashhandler")
            && !base.contains("crashpad")
        {
            if let Some(p) = &path {
                if let Some(ids) = folder_game_ids(index, p) {
                    for id in ids {
                        let slot = best.entry(id).or_insert((6, path.clone()));
                        if 6 < slot.0 || (6 == slot.0 && slot.1.is_none()) {
                            *slot = (6, path.clone());
                        }
                    }
                }
            }
        }
        // Título da janela: evidência mais fraca, só local.
        if !TITLE_BLOCKED.contains(&base) && !is_generic(base) {
            if let Some(title) = &proc.title {
                if let Some(ids) = title_game_ids(index, title) {
                    for id in ids {
                        let slot = best.entry(id).or_insert((7, path.clone()));
                        if 7 < slot.0 || (7 == slot.0 && slot.1.is_none()) {
                            *slot = (7, path.clone());
                        }
                    }
                }
            }
        }
    }
    if best.is_empty() {
        return MatchDetail {
            detection: Detection::None,
            exe_path: None,
        };
    }
    let best_tier = best.values().map(|(tier, _)| *tier).min().unwrap();
    let mut winners: Vec<(String, Option<String>)> = best
        .into_iter()
        .filter(|(_, (tier, _))| *tier == best_tier)
        .map(|(game_id, (_, path))| {
            let name = if (game_id as usize) < index.names.len() {
                index.names[game_id as usize].clone()
            } else {
                extra_names[game_id as usize - index.names.len()].clone()
            };
            (name, path)
        })
        .collect();
    // Nome repetido no snapshot (entradas distintas): fica a
    // que tem caminho conhecido — ordenar só por nome mantinha
    // a sem caminho (None < Some) e a capa do Steam se perdia.
    winners.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.is_some().cmp(&a.1.is_some()))
    });
    winners.dedup_by(|a, b| a.0 == b.0);
    // Caminho do executável: o mesmo arquivo gerou os candidatos,
    // então o primeiro caminho conhecido serve de contexto local
    // tanto p/ o jogo confirmado quanto p/ o ambíguo respondido
    // depois no Android.
    let exe_path = winners.iter().find_map(|(_, path)| path.clone());
    let mut names: Vec<String> = winners.into_iter().map(|(name, _)| name).collect();
    let detection = if names.len() == 1 {
        Detection::Matched(names.remove(0))
    } else if names.len() > MAX_CANDIDATES {
        // Candidatos demais (ex.: hl2.exe/fm.exe sem caminho
        // conferido reivindicado por dezenas de jogos): truncar a
        // lista esconderia o jogo certo da pergunta e o "nenhum"
        // fecharia errado. Sem etiqueta é o honesto aqui.
        Detection::None
    } else {
        Detection::Ambiguous(names)
    };
    MatchDetail {
        exe_path: if detection == Detection::None {
            None
        } else {
            exe_path
        },
        detection,
    }
}

// ---------- sessão de jogo + fila de sincronização ----------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GameSession {
    pub id: String,
    /// "matched" ou "ambiguous".
    pub kind: String,
    /// Nome do jogo (vazio quando ambíguo — nunca inventado).
    pub game_name: String,
    /// Candidatos quando ambíguo (só nomes do snapshot).
    pub candidates: Vec<String>,
    pub start_ms: u64,
    /// 0 = em andamento.
    pub end_ms: u64,
    pub last_seen_ms: u64,
    /// Caminho do executável que casou — SÓ local (arquivo do
    /// detector), contexto para achar a capa do Steam. O flush
    /// sincroniza whitelist de campos e nunca inclui este.
    #[serde(default)]
    pub exe_path: String,
}

impl GameSession {
    fn from_detection(
        id: String,
        detection: &Detection,
        start_ms: u64,
        exe_path: Option<&str>,
    ) -> Self {
        let exe_path = exe_path.unwrap_or_default().to_string();
        match detection {
            Detection::Matched(name) => GameSession {
                id,
                kind: "matched".into(),
                game_name: name.clone(),
                candidates: Vec::new(),
                start_ms,
                end_ms: 0,
                last_seen_ms: start_ms,
                exe_path,
            },
            Detection::Ambiguous(names) => GameSession {
                id,
                kind: "ambiguous".into(),
                game_name: String::new(),
                candidates: names.clone(),
                start_ms,
                end_ms: 0,
                last_seen_ms: start_ms,
                exe_path,
            },
            Detection::None => unreachable!("sessão sem detecção"),
        }
    }
}

/// Evento pendente de sincronização: só início/fim sobem.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingEvent {
    pub session: GameSession,
    /// true = fechamento (end_ms preenchido); false = abertura.
    pub closing: bool,
}

/// Registro ambíguo aguardando a resposta de 1 toque no Android.
/// Só depois da resposta a foto daquele jogo pode ser buscada
/// (antes seria chute); o desktop confere a resposta de tempos em
/// tempos, com teto e validade — ver lib.rs/game_art.rs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AwaitingAnswer {
    pub id: String,
    pub candidates: Vec<String>,
    /// Contexto local p/ capa do Steam (nunca sincronizado).
    #[serde(default)]
    pub exe_path: String,
    pub start_ms: u64,
    #[serde(default)]
    pub last_check_ms: u64,
}

const MAX_AWAITING: usize = 20;
/// Resposta velha demais não busca foto retroativa para sempre.
pub const AWAITING_TTL_MS: u64 = 30 * 24 * 3600 * 1000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Persisted {
    enabled: bool,
    open: Option<GameSession>,
    pending: Vec<PendingEvent>,
    #[serde(default)]
    awaiting: Vec<AwaitingAnswer>,
    #[serde(default)]
    custom_games: Vec<CustomGame>,
}

#[derive(Clone, Debug, Default)]
pub struct Diagnostics {
    pub last_scan_ms: u64,
    pub process_count: usize,
    pub scan_duration_ms: u64,
    pub poll_secs: u64,
    pub snapshot_games: usize,
    pub snapshot_generated: String,
    pub last_error: String,
    /// Última detecção crua da varredura (antes da confirmação).
    pub last_detection: String,
    /// Processo conhecido visto (só basename, só local na tela).
    pub last_known_process: String,
    /// Processo parecido com um jogo da lista mas sem casar
    /// (ex.: splitfiction_repack.exe) — só basename, só local.
    pub near_miss_process: String,
    /// Jogos que esse processo parecido lembra (sugestão 1 toque).
    pub near_miss_candidates: Vec<String>,
    /// Motivo legível de não ter casado (diagnóstico).
    pub no_match_reason: String,
}

struct Inner {
    index: Option<Arc<Index>>,
    open: Option<GameSession>,
    /// Mudança aguardando confirmação: (chave, detecção, 1ª vez, nº).
    pending_change: Option<(String, Detection, u64, u32)>,
    pending: Vec<PendingEvent>,
    awaiting: Vec<AwaitingAnswer>,
    custom_games: Vec<CustomGame>,
    diag: Diagnostics,
    config_path: Option<PathBuf>,
}

pub struct GamesState {
    pub enabled: AtomicBool,
    pub running: AtomicBool,
    inner: Mutex<Inner>,
}

impl Default for GamesState {
    fn default() -> Self {
        GamesState {
            enabled: AtomicBool::new(false),
            running: AtomicBool::new(false),
            inner: Mutex::new(Inner {
                index: None,
                open: None,
                pending_change: None,
                pending: Vec::new(),
                awaiting: Vec::new(),
                custom_games: Vec::new(),
                diag: Diagnostics {
                    poll_secs: POLL_IDLE_SECS,
                    ..Default::default()
                },
                config_path: None,
            }),
        }
    }
}

impl GamesState {
    /// Carrega opt-in/fila/sessão aberta do arquivo local. Chamado
    /// uma vez na subida do app; sem arquivo = desligado (padrão).
    pub fn load_persisted(&self, dir: &Path) {
        let path = dir.join("game-detector.json");
        // Teto de leitura: fila/sessão/aguardando são pequenos;
        // arquivo gigante é corrupção, não estado nosso.
        let small_enough = std::fs::metadata(&path)
            .map(|m| m.is_file() && m.len() <= 4 * 1024 * 1024)
            .unwrap_or(false);
        let persisted: Persisted = if small_enough {
            std::fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or_default()
        } else {
            Persisted::default()
        };
        self.enabled.store(persisted.enabled, Ordering::Relaxed);
        if let Ok(mut inner) = self.inner.lock() {
            inner.config_path = Some(path);
            inner.open = persisted.open;
            inner.pending = persisted.pending;
            inner.awaiting = persisted.awaiting;
            // Regra manual do arquivo passa pela mesma validação
            // do cadastro: arquivo adulterado/velho com executável
            // genérico (game.exe) etiquetaria qualquer programa.
            let mut custom: Vec<CustomGame> = Vec::new();
            for rule in persisted.custom_games {
                if let Ok(valid) = validate_custom_game(&rule.name, &rule.exe) {
                    if !custom.iter().any(|c| c.exe == valid.exe) {
                        custom.push(valid);
                    }
                }
                if custom.len() >= 100 {
                    break;
                }
            }
            inner.custom_games = custom;
            prune_awaiting(&mut inner.awaiting, now_ms());
            // Teto mantendo os mais NOVOS: truncar pelo fim
            // descartaria justamente o fechamento mais recente e
            // a sessão ficaria aberta para sempre no Firestore.
            if inner.pending.len() > MAX_PENDING {
                let excess = inner.pending.len() - MAX_PENDING;
                inner.pending.drain(..excess);
            }
        }
    }

    fn persist(&self, inner: &Inner) {
        let Some(path) = &inner.config_path else {
            return;
        };
        let persisted = Persisted {
            enabled: self.enabled.load(Ordering::Relaxed),
            open: inner.open.clone(),
            pending: inner.pending.clone(),
            awaiting: inner.awaiting.clone(),
            custom_games: inner.custom_games.clone(),
        };
        if let Ok(raw) = serde_json::to_string(&persisted) {
            let tmp = path.with_extension("json.tmp");
            // Só do dono (0600 no Unix): o arquivo guarda caminho
            // de executável (com o usuário do PC) e nomes de jogo.
            if write_private(&tmp, raw.as_bytes()).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Liga/desliga o opt-in. Desligar fecha a sessão aberta (evento
    /// de fim entra na fila), descarta o índice (libera a RAM do
    /// snapshot) e para a thread na próxima checagem.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        if let Ok(mut inner) = self.inner.lock() {
            if !enabled {
                close_open_locked(&mut inner, now_ms());
                inner.pending_change = None;
                inner.index = None;
                inner.diag.snapshot_games = 0;
            }
            self.persist(&inner);
        }
    }

    /// Sair da conta: desliga o detector e apaga fila/sessão
    /// aberta locais. Sem isso, eventos coletados na conta
    /// anterior subiriam para a próxima conta que entrar neste PC
    /// (e o opt-in de um dono não vale para outro).
    pub fn clear_for_logout(&self) {
        self.enabled.store(false, Ordering::Relaxed);
        if let Ok(mut inner) = self.inner.lock() {
            inner.open = None;
            inner.pending.clear();
            inner.awaiting.clear();
            inner.custom_games.clear();
            inner.pending_change = None;
            inner.index = None;
            inner.diag.snapshot_games = 0;
            self.persist(&inner);
        }
    }

    /// Fecha a sessão aberta já (saída pelo menu da bandeja), para
    /// o fechamento entrar na fila e tentar subir antes de sair —
    /// sem isso o registro ficava aberto no Firestore até a
    /// próxima abertura do app.
    pub fn close_open_now(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            close_open_locked(&mut inner, now_ms());
            inner.pending_change = None;
            self.persist(&inner);
        }
    }

    /// Erro de sincronização visível no diagnóstico (antes o
    /// flush falhava em silêncio e só o contador de pendentes
    /// crescia, sem dizer o porquê).
    pub fn set_last_error(&self, error: String) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.diag.last_error = error;
        }
    }

    fn index(&self) -> Result<Arc<Index>, String> {
        let mut inner = self.inner.lock().map_err(|_| "detector travado")?;
        if !self.is_enabled() {
            // Desligado no meio do caminho: não remontar o índice
            // que o opt-out acabou de descartar (RAM + privacidade).
            inner.index = None;
            return Err("detector desligado".into());
        }
        if let Some(index) = &inner.index {
            return Ok(index.clone());
        }
        let index = Arc::new(Index::load()?);
        inner.diag.snapshot_games = index.game_count;
        inner.diag.snapshot_generated = index.generated.clone();
        inner.index = Some(index.clone());
        Ok(index)
    }

    /// Uma varredura + máquina de estados. Devolve o intervalo até
    /// a próxima (adaptativo). `new_id` gera o id da sessão nova.
    pub fn scan_once(&self, new_id: &dyn Fn() -> String) -> u64 {
        if !self.is_enabled() {
            return POLL_IDLE_SECS;
        }
        let started = Instant::now();
        let index = match self.index() {
            Ok(index) => index,
            Err(e) => {
                if let Ok(mut inner) = self.inner.lock() {
                    inner.diag.last_error = e;
                    inner.diag.last_scan_ms = now_ms();
                }
                return POLL_IDLE_SECS;
            }
        };
        let custom = self.custom_games();
        let (procs, total, near_miss) = scan_processes(&index, &custom);
        let detail = match_processes_detailed(&index, &procs, &custom);
        let detection = detail.detection.clone();
        let exe_path = detail.exe_path.clone();
        let now = now_ms();
        let mut poll = if detection == Detection::None {
            POLL_IDLE_SECS
        } else {
            POLL_ACTIVE_SECS
        };
        if let Ok(mut inner) = self.inner.lock() {
            if !self.is_enabled() {
                // Opt-out durante a varredura: o set_enabled já
                // fechou a sessão e descartou o índice sob este
                // mesmo lock; esta varredura velha não pode abrir
                // sessão nova nem remontar estado depois dele.
                inner.pending_change = None;
                inner.index = None;
                inner.diag.snapshot_games = 0;
                self.persist(&inner);
                return POLL_IDLE_SECS;
            }
            inner.diag.last_scan_ms = now;
            inner.diag.process_count = total;
            inner.diag.scan_duration_ms = started.elapsed().as_millis() as u64;
            inner.diag.last_error.clear();
            inner.diag.last_detection = match &detection {
                Detection::None => String::new(),
                Detection::Matched(name) => name.clone(),
                Detection::Ambiguous(names) => format!("ambíguo: {}", names.join(", ")),
            };
            inner.diag.last_known_process = procs
                .first()
                .map(|p| p.basename.clone())
                .unwrap_or_default();
            match near_miss {
                Some((process, candidates)) => {
                    inner.diag.no_match_reason = format!(
                        "{process} parece {}, mas o nome não casa com a lista interna — confirme em 1 toque ou cadastre o jogo manualmente",
                        candidates.join(" / ")
                    );
                    inner.diag.near_miss_process = process;
                    inner.diag.near_miss_candidates = candidates;
                }
                None => {
                    inner.diag.near_miss_process = String::new();
                    inner.diag.near_miss_candidates = Vec::new();
                    inner.diag.no_match_reason = if detection == Detection::None {
                        "nenhum executável conhecido, variante, pasta ou título de jogo visto"
                            .into()
                    } else {
                        String::new()
                    };
                }
            }
            let open_key = inner
                .open
                .as_ref()
                .map(|s| {
                    if s.kind == "matched" {
                        format!("m:{}", s.game_name)
                    } else {
                        format!("a:{}", s.candidates.join("|"))
                    }
                })
                .unwrap_or_default();
            if detection.key() == open_key {
                // Mesmo estado: só atualiza o "visto por último"
                // (local; não sincroniza — só início/fim sobem).
                inner.pending_change = None;
                if let Some(open) = &mut inner.open {
                    open.last_seen_ms = now;
                    // 1ª varredura pode vir sem caminho (processo
                    // protegido) e a seguinte com: sem atualizar,
                    // a capa local do Steam nunca era achada.
                    if open.exe_path.is_empty() {
                        if let Some(path) = &exe_path {
                            open.exe_path = path.clone();
                            let open_id = open.id.clone();
                            if let Some(item) = inner.awaiting.iter_mut().find(|a| a.id == open_id)
                            {
                                if item.exe_path.is_empty() {
                                    item.exe_path = path.clone();
                                }
                            }
                        }
                    }
                }
            } else {
                let confirmed = match &mut inner.pending_change {
                    Some((key, _, _, count)) if *key == detection.key() => {
                        *count += 1;
                        *count >= CONFIRM_SCANS
                    }
                    _ => {
                        inner.pending_change = Some((detection.key(), detection.clone(), now, 1));
                        CONFIRM_SCANS <= 1
                    }
                };
                poll = POLL_CONFIRM_SECS;
                if confirmed {
                    let (_, new_detection, first_ms, _) = inner.pending_change.take().unwrap();
                    if let Some(mut open) = inner.open.take() {
                        // Fim = 1ª varredura sem o jogo (teto do
                        // fim real, resolução do polling). Se o app
                        // ficou fechado, last_seen é o teto honesto.
                        open.end_ms = if first_ms > open.last_seen_ms
                            && first_ms - open.last_seen_ms
                                > (POLL_IDLE_SECS + POLL_ACTIVE_SECS) * 1000
                        {
                            open.last_seen_ms
                        } else {
                            first_ms
                        }
                        .max(open.start_ms);
                        push_pending(&mut inner.pending, open, true);
                    }
                    if new_detection != Detection::None {
                        let session = GameSession::from_detection(
                            new_id(),
                            &new_detection,
                            first_ms,
                            exe_path.as_deref(),
                        );
                        if session.kind == "ambiguous" {
                            // Foto só depois da resposta no Android:
                            // guarda o contexto local p/ conferir.
                            inner.awaiting.retain(|a| a.id != session.id);
                            inner.awaiting.push(AwaitingAnswer {
                                id: session.id.clone(),
                                candidates: session.candidates.clone(),
                                exe_path: session.exe_path.clone(),
                                start_ms: session.start_ms,
                                last_check_ms: 0,
                            });
                            prune_awaiting(&mut inner.awaiting, now);
                        }
                        push_pending(&mut inner.pending, session.clone(), false);
                        inner.open = Some(session);
                    }
                }
            }
            inner.diag.poll_secs = poll;
            self.persist(&inner);
        }
        poll
    }

    pub fn pending_events(&self) -> Vec<PendingEvent> {
        self.inner
            .lock()
            .map(|inner| inner.pending.clone())
            .unwrap_or_default()
    }

    /// O evento ainda está na fila? (logout limpa a fila: flush
    /// que capturou eventos da conta anterior não grava depois,
    /// nem na conta seguinte que entrar neste PC.)
    pub fn contains_pending(&self, session_id: &str, closing: bool) -> bool {
        self.inner
            .lock()
            .map(|inner| {
                inner
                    .pending
                    .iter()
                    .any(|e| e.session.id == session_id && e.closing == closing)
            })
            .unwrap_or(false)
    }

    pub fn mark_synced(&self, session_id: &str, closing: bool) {
        if let Ok(mut inner) = self.inner.lock() {
            inner
                .pending
                .retain(|e| !(e.session.id == session_id && e.closing == closing));
            self.persist(&inner);
        }
    }

    /// Sessão aberta atual (contexto local p/ foto do jogo).
    pub fn open_session(&self) -> Option<GameSession> {
        self.inner.lock().ok().and_then(|inner| inner.open.clone())
    }

    pub fn awaiting_answers(&self) -> Vec<AwaitingAnswer> {
        self.inner
            .lock()
            .map(|inner| inner.awaiting.clone())
            .unwrap_or_default()
    }

    /// Marca a conferência da resposta (cadência limitada no
    /// chamador) e remove o registro quando resolvido/expirado.
    pub fn note_answer_check(&self, id: &str, resolved: bool) {
        if let Ok(mut inner) = self.inner.lock() {
            if resolved {
                inner.awaiting.retain(|a| a.id != id);
            } else if let Some(item) = inner.awaiting.iter_mut().find(|a| a.id == id) {
                item.last_check_ms = now_ms();
            }
            prune_awaiting(&mut inner.awaiting, now_ms());
            self.persist(&inner);
        }
    }

    pub fn custom_games(&self) -> Vec<CustomGame> {
        self.inner
            .lock()
            .map(|i| i.custom_games.clone())
            .unwrap_or_default()
    }

    pub fn add_custom_game(&self, name: &str, exe: &str) -> Result<Vec<CustomGame>, String> {
        let rule = validate_custom_game(name, exe)?;
        let mut inner = self.inner.lock().map_err(|_| "detector travado")?;
        if inner.custom_games.len() >= 100 {
            return Err("limite de 100 jogos personalizados".into());
        }
        inner.custom_games.retain(|c| c.exe != rule.exe);
        inner.custom_games.push(rule);
        inner.custom_games.sort_by(|a, b| a.name.cmp(&b.name));
        let out = inner.custom_games.clone();
        self.persist(&inner);
        Ok(out)
    }

    pub fn remove_custom_game(&self, exe: &str) -> Vec<CustomGame> {
        let exe = basename_of(&normalize_path(exe)).to_string();
        if let Ok(mut inner) = self.inner.lock() {
            inner.custom_games.retain(|c| c.exe != exe);
            let out = inner.custom_games.clone();
            self.persist(&inner);
            return out;
        }
        Vec::new()
    }

    pub fn status_json(&self) -> serde_json::Value {
        let inner = self.inner.lock().ok();
        let (open, diag, pending, custom) = match &inner {
            Some(inner) => (
                inner.open.clone(),
                inner.diag.clone(),
                inner.pending.len(),
                inner.custom_games.clone(),
            ),
            None => (None, Diagnostics::default(), 0, Vec::new()),
        };
        serde_json::json!({
            "enabled": self.is_enabled(),
            "running": self.running.load(Ordering::Relaxed),
            "currentGame": open.as_ref().filter(|s| s.kind == "matched")
                .map(|s| s.game_name.clone()),
            "ambiguousCandidates": open.as_ref()
                .filter(|s| s.kind == "ambiguous")
                .map(|s| s.candidates.clone())
                .unwrap_or_default(),
            "currentSinceMs": open.as_ref().map(|s| s.start_ms),
            "pendingSync": pending,
            "lastScanMs": diag.last_scan_ms,
            "processCount": diag.process_count,
            "scanDurationMs": diag.scan_duration_ms,
            "pollSecs": diag.poll_secs,
            "snapshotGames": diag.snapshot_games,
            "snapshotGenerated": diag.snapshot_generated,
            "lastError": diag.last_error,
            "lastDetection": diag.last_detection,
            "lastKnownProcess": diag.last_known_process,
            "nearMissProcess": diag.near_miss_process,
            "nearMissCandidates": diag.near_miss_candidates,
            "noMatchReason": diag.no_match_reason,
            "customGames": custom.iter().map(|c| serde_json::json!({
                "name": c.name, "exe": c.exe,
            })).collect::<Vec<_>>(),
        })
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // mode(0o600) só vale na criação: tmp que já existia com
        // permissão larga continuava larga depois do rename.
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    file.write_all(bytes)
}

fn prune_awaiting(awaiting: &mut Vec<AwaitingAnswer>, now: u64) {
    awaiting.retain(|a| now.saturating_sub(a.start_ms) <= AWAITING_TTL_MS);
    if awaiting.len() > MAX_AWAITING {
        let excess = awaiting.len() - MAX_AWAITING;
        awaiting.drain(..excess);
    }
}

fn close_open_locked(inner: &mut Inner, end_ms: u64) {
    if let Some(mut open) = inner.open.take() {
        open.end_ms = end_ms.max(open.start_ms);
        push_pending(&mut inner.pending, open, true);
    }
}

fn push_pending(pending: &mut Vec<PendingEvent>, session: GameSession, closing: bool) {
    // Abertura ainda não sincronizada + fechamento: funde num evento
    // só já fechado (uma escrita em vez de duas).
    if closing {
        if let Some(existing) = pending
            .iter_mut()
            .find(|e| e.session.id == session.id && !e.closing)
        {
            existing.session = session;
            existing.closing = true;
            return;
        }
    }
    pending.push(PendingEvent { session, closing });
    if pending.len() > MAX_PENDING {
        // Fila cheia (muito tempo sem login/rede): descarta o mais
        // antigo em vez de crescer sem limite.
        pending.remove(0);
    }
}

// ---------- varredura de processos por plataforma ----------

/// Devolve (processos que podem casar, total de processos vistos).
/// Só nome/caminho de executável; nada disso sai do computador.
#[cfg(target_os = "linux")]
pub fn scan_processes(
    index: &Index,
    custom: &[CustomGame],
) -> (Vec<ProcInfo>, usize, Option<(String, Vec<String>)>) {
    let mut out = Vec::new();
    let mut total = 0usize;
    let own_pid = std::process::id().to_string();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return (out, 0, None);
    };
    let mut near_miss: Option<(String, Vec<String>)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str() else { continue };
        if pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        total += 1;
        if pid == own_pid {
            continue;
        }
        // Caminho real do executável (resolve Wine/Proton .exe pelo
        // caminho quando o binário é o do jogo; quando é o wine,
        // o comm abaixo ainda pode casar pelo nome).
        let exe_path = std::fs::read_link(entry.path().join("exe"))
            .ok()
            .map(|p| normalize_path(&p.to_string_lossy()));
        let mut candidates: Vec<ProcInfo> = Vec::new();
        if let Some(path) = &exe_path {
            candidates.push(ProcInfo {
                basename: basename_of(path).to_string(),
                path: Some(path.clone()),
                title: None,
            });
        }
        if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm")) {
            let comm = normalize_path(comm.trim());
            if !comm.is_empty() && candidates.iter().all(|c| c.basename != comm) {
                // Wine/Proton: o comm é o .exe do jogo, mas o
                // caminho do exe é o do wine — anexar esse caminho
                // ao nome do jogo vetaria o cruzamento. Caminho só
                // quando ele é do próprio basename.
                let path = exe_path.clone().filter(|p| basename_of(p) == comm.as_str());
                candidates.push(ProcInfo {
                    basename: comm,
                    path,
                    title: None,
                });
            }
        }
        for candidate in candidates {
            if index.could_match(&candidate, custom) {
                out.push(candidate);
            } else if near_miss.is_none() {
                let candidates = index.near_miss_candidates(&candidate.basename);
                if !candidates.is_empty() {
                    near_miss = Some((candidate.basename.clone(), candidates));
                }
            }
        }
    }
    (out, total, near_miss)
}

#[cfg(target_os = "windows")]
pub fn scan_processes(
    index: &Index,
    custom: &[CustomGame],
) -> (Vec<ProcInfo>, usize, Option<(String, Vec<String>)>) {
    // Toolhelp32: nome do executável de cada processo. Caminho
    // só dos que podem casar (OpenProcess limitado). Título da
    // janela via EnumWindows, casado por PID, só local.
    use std::collections::HashMap as Map;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible,
    };
    fn exe_path(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let result = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(handle);
            result.ok()?;
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            if path.is_empty() {
                None
            } else {
                Some(normalize_path(&path))
            }
        }
    }
    // PID -> título da janela visível mais longa. Só local.
    fn window_titles() -> Map<u32, String> {
        unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
            unsafe {
                let titles = &mut *(lparam.0 as *mut Map<u32, String>);
                if IsWindowVisible(hwnd).as_bool() {
                    let len = GetWindowTextLengthW(hwnd);
                    if len > 0 && len < 512 {
                        let mut buf = vec![0u16; (len + 1) as usize];
                        let got = GetWindowTextW(hwnd, &mut buf);
                        if got > 0 {
                            let title = String::from_utf16_lossy(&buf[..got as usize]);
                            let mut pid = 0u32;
                            GetWindowThreadProcessId(hwnd, Some(&mut pid));
                            if pid != 0 && !title.trim().is_empty() {
                                let slot = titles.entry(pid).or_default();
                                if title.len() > slot.len() {
                                    *slot = title;
                                }
                            }
                        }
                    }
                }
                windows::core::BOOL(1)
            }
        }
        let mut titles: Map<u32, String> = Map::new();
        unsafe {
            let _ = EnumWindows(Some(collect), LPARAM(&mut titles as *mut _ as isize));
        }
        titles
    }
    let titles = window_titles();
    let mut out = Vec::new();
    let mut total = 0usize;
    let mut near_miss: Option<(String, Vec<String>)> = None;
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return (out, 0, None);
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                total += 1;
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let basename = normalize_path(&String::from_utf16_lossy(&entry.szExeFile[..len]));
                let pid = entry.th32ProcessID;
                if pid != std::process::id() {
                    // Caminho p/ quem pode casar por nome/variante/
                    // regra/título, p/ parecido (sugestão) e p/
                    // processo com janela visível que não é app
                    // conhecido: sem o caminho, a pasta com nome do
                    // jogo nunca era alcançada no Windows justamente
                    // no repack com executável renomeado (o caso que
                    // a pasta existe p/ cobrir). Jogo rodando tem
                    // janela; serviço/helper sem janela não paga o
                    // OpenProcess. Só local, como o resto.
                    let title = titles.get(&pid).cloned();
                    let probe = ProcInfo {
                        basename: basename.clone(),
                        path: None,
                        title: title.clone(),
                    };
                    let titled = title
                        .as_deref()
                        .map(|t| !t.trim().is_empty())
                        .unwrap_or(false);
                    let path = if index.could_match(&probe, custom)
                        || (titled && !TITLE_BLOCKED.contains(&basename.as_str()))
                        || !index.near_miss_candidates(&basename).is_empty()
                    {
                        exe_path(pid)
                    } else {
                        None
                    };
                    let candidate = ProcInfo {
                        basename,
                        path,
                        title,
                    };
                    if index.could_match(&candidate, custom) {
                        out.push(candidate);
                    } else if near_miss.is_none() {
                        let candidates = index.near_miss_candidates(&candidate.basename);
                        if !candidates.is_empty() {
                            near_miss = Some((candidate.basename.clone(), candidates));
                        }
                    }
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    (out, total, near_miss)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn scan_processes(
    _index: &Index,
    _custom: &[CustomGame],
) -> (Vec<ProcInfo>, usize, Option<(String, Vec<String>)>) {
    (Vec::new(), 0, None)
}

/// Dorme em fatias de 1 s para desligar rápido sem thread zumbi.
pub fn sleep_while_enabled(state: &GamesState, secs: u64) {
    for _ in 0..secs {
        if !state.is_enabled() {
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

// ---------- testes puros ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn test_index() -> Index {
        Index::from_snapshot(
            r#"{"generated":"2026-12-29","games":[
              ["Back 4 Blood",["win64/back4blood.exe"]],
              ["Counter-Strike 2",["win64/cs2.exe"]],
              ["Jogo Genérico",["meujogo/game.exe"]],
              ["Half-Life 2",[">hl2.exe","hl2.exe"]],
              ["Team Fortress 2",[">hl2.exe"]],
              ["Minecraft",["minecraft.windows.exe","content/minecraft.exe"]]
            ]}"#,
        )
        .unwrap()
    }

    fn proc(basename: &str, path: Option<&str>) -> ProcInfo {
        ProcInfo {
            basename: basename.into(),
            path: path.map(|p| p.into()),
            title: None,
        }
    }

    #[test]
    fn basename_unico_casa() {
        let index = test_index();
        assert_eq!(
            match_processes(&index, &[proc("back4blood.exe", None)]),
            Detection::Matched("Back 4 Blood".into())
        );
        assert_eq!(
            match_processes(&index, &[proc("cs2.exe", None)]),
            Detection::Matched("Counter-Strike 2".into())
        );
    }

    #[test]
    fn generico_pelado_nao_casa_mas_com_caminho_casa() {
        let index = test_index();
        assert_eq!(
            match_processes(&index, &[proc("game.exe", None)]),
            Detection::None
        );
        assert_eq!(
            match_processes(&index, &[proc("game.exe", Some("c:/outro/game.exe"))]),
            Detection::None
        );
        assert_eq!(
            match_processes(
                &index,
                &[proc("game.exe", Some("d:/steam/meujogo/game.exe"))]
            ),
            Detection::Matched("Jogo Genérico".into())
        );
    }

    #[test]
    fn ambiguo_vira_candidatos_sem_chute() {
        let index = test_index();
        // hl2.exe pelado: Half-Life 2 (nível 2) vence o > do TF2.
        assert_eq!(
            match_processes(&index, &[proc("hl2.exe", None)]),
            Detection::Matched("Half-Life 2".into())
        );
        // Dois jogos fortes ao mesmo tempo: ambíguo, ordenado.
        assert_eq!(
            match_processes(
                &index,
                &[proc("cs2.exe", None), proc("back4blood.exe", None)]
            ),
            Detection::Ambiguous(vec!["Back 4 Blood".into(), "Counter-Strike 2".into()])
        );
    }

    #[test]
    fn caminho_forte_vence_nome_fraco() {
        let index = test_index();
        let procs = vec![
            proc("minecraft.exe", Some("c:/x/content/minecraft.exe")),
            proc("cs2.exe", None),
        ];
        assert_eq!(
            match_processes(&index, &procs),
            Detection::Matched("Minecraft".into())
        );
    }

    #[test]
    fn desconhecido_e_proprio_processo_sem_etiqueta() {
        let index = test_index();
        assert_eq!(
            match_processes(
                &index,
                &[
                    proc("chrome.exe", None),
                    proc("tomadasmart-windows.exe", None)
                ]
            ),
            Detection::None
        );
    }

    #[test]
    fn snapshot_real_carrega_e_tem_back_4_blood() {
        let index = Index::load().unwrap();
        assert!(index.game_count > 5000, "jogos: {}", index.game_count);
        assert_eq!(
            match_processes(&index, &[proc("back4blood.exe", None)]),
            Detection::Matched("Back 4 Blood".into())
        );
        // game.exe genérico pelado nunca etiqueta.
        assert_eq!(
            match_processes(&index, &[proc("game.exe", None)]),
            Detection::None
        );
    }

    #[test]
    fn split_fiction_casa_e_trial_e_quase() {
        let index = Index::load().unwrap();
        assert_eq!(
            match_processes(&index, &[proc("splitfiction.exe", None)]),
            Detection::Matched("Split Fiction".into())
        );
        assert_eq!(
            match_processes(
                &index,
                &[proc(
                    "splitfiction.exe",
                    Some("d:/steam/steamapps/common/split fiction/split/binaries/win64/splitfiction.exe")
                )]
            ),
            Detection::Matched("Split Fiction".into())
        );
        // Trial agora casa tolerante (sufixo curado).
        assert_eq!(
            match_processes(&index, &[proc("splitfiction_trial.exe", None)]),
            Detection::Matched("Split Fiction".into())
        );
        assert!(!index.near_miss("splitfiction.exe"));
    }

    #[test]
    fn fila_funde_abertura_e_fechamento() {
        let mut pending = Vec::new();
        let mut session = GameSession::from_detection(
            "id1".into(),
            &Detection::Matched("Back 4 Blood".into()),
            1000,
            None,
        );
        push_pending(&mut pending, session.clone(), false);
        session.end_ms = 2000;
        push_pending(&mut pending, session, true);
        assert_eq!(pending.len(), 1);
        assert!(pending[0].closing);
        assert_eq!(pending[0].session.end_ms, 2000);
    }

    #[test]
    fn nome_compartilhado_desambigua_pelo_caminho_e_veta_fora_dele() {
        // hl2.exe/fm.exe: dezenas de jogos, só a pasta decide.
        let index = Index::from_snapshot(
            r#"{"generated":"2026-12-29","games":[
              ["Half-Life 2",["half-life 2/hl2.exe"]],
              ["Counter-Strike: Source",["counter-strike source/hl2.exe"]],
              ["Football Manager 2024",["football manager 2024/fm.exe"]],
              ["Football Manager 2023",["football manager 2023/fm.exe"]]
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            match_processes(
                &index,
                &[proc(
                    "hl2.exe",
                    Some("d:/steam/counter-strike source/hl2.exe")
                )]
            ),
            Detection::Matched("Counter-Strike: Source".into())
        );
        // Caminho conhecido fora das pastas conhecidas: sem chute.
        assert_eq!(
            match_processes(&index, &[proc("hl2.exe", Some("c:/outro/hl2.exe"))]),
            Detection::None
        );
        // Sem caminho: ambíguo com os dois candidatos.
        assert_eq!(
            match_processes(&index, &[proc("fm.exe", None)]),
            Detection::Ambiguous(vec![
                "Football Manager 2023".into(),
                "Football Manager 2024".into()
            ])
        );
        // Nome pelado de um jogo não vence o mesmo arquivo com
        // caminho de outro (Garry's Mod × jogos Source).
        let index = Index::from_snapshot(
            r#"{"generated":"2026-12-29","games":[
              ["Garry's Mod",["hl2.exe"]],
              ["Counter-Strike: Source",["counter-strike source/hl2.exe"]]
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            match_processes(&index, &[proc("hl2.exe", None)]),
            Detection::Ambiguous(vec!["Counter-Strike: Source".into(), "Garry's Mod".into()])
        );
        // Com caminho fora da pasta do outro, o pelado sobrevive.
        assert_eq!(
            match_processes(
                &index,
                &[proc("hl2.exe", Some("d:/steam/garrysmod/hl2.exe"))]
            ),
            Detection::Matched("Garry's Mod".into())
        );
    }

    #[test]
    fn generico_com_pasta_generica_nao_casa() {
        let index = Index::from_snapshot(
            r#"{"generated":"2026-12-29","games":[
              ["Age of War",["windows/game.exe"]],
              ["Jogo Genérico",["meujogo/game.exe"]]
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            match_processes(&index, &[proc("game.exe", Some("c:/x/windows/game.exe"))]),
            Detection::None
        );
        assert_eq!(
            match_processes(&index, &[proc("game.exe", Some("c:/x/meujogo/game.exe"))]),
            Detection::Matched("Jogo Genérico".into())
        );
    }

    #[test]
    fn ambiguo_com_candidatos_demais_sem_etiqueta() {
        // Truncar esconderia o jogo certo da pergunta: sem etiqueta.
        let mut games = String::new();
        for i in 0..(MAX_CANDIDATES + 1) {
            if i > 0 {
                games.push(',');
            }
            games.push_str(&format!(r#"["Jogo {i}",["pasta{i}/hl2.exe"]]"#));
        }
        let index = Index::from_snapshot(&format!(
            r#"{{"generated":"2026-12-29","games":[{games}]}}"#
        ))
        .unwrap();
        assert_eq!(
            match_processes(&index, &[proc("hl2.exe", None)]),
            Detection::None
        );
    }

    #[test]
    fn desligado_nao_varre_nem_remonta_indice() {
        let state = GamesState::default();
        assert!(!state.is_enabled());
        state.scan_once(&|| "id".into());
        let status = state.status_json();
        assert_eq!(status["snapshotGames"], 0);
        assert_eq!(status["pendingSync"], 0);
        assert!(status["currentGame"].is_null());
    }

    #[test]
    fn logout_limpa_fila_e_desliga() {
        let state = GamesState::default();
        state.set_enabled(true);
        {
            let mut inner = state.inner.lock().unwrap();
            push_pending(
                &mut inner.pending,
                GameSession::from_detection(
                    "id1".into(),
                    &Detection::Matched("Back 4 Blood".into()),
                    1000,
                    None,
                ),
                false,
            );
        }
        state.clear_for_logout();
        assert!(!state.is_enabled());
        assert!(state.pending_events().is_empty());
    }

    #[test]
    fn snapshot_com_icone_discord_parse_e_lookup() {
        let json = r#"{"generated":"2026-12-30","games":[
          ["Back 4 Blood",["win64/back4blood.exe"],"123456789012345678","0123456789abcdef0123456789abcdef"],
          ["Sem Icone",["sem.exe"]],
          ["Icone Ruim",["ruim.exe"],"abc","xyz"]
        ]}"#;
        let index = Index::from_snapshot(json).unwrap();
        assert_eq!(index.game_count, 3);
        assert_eq!(
            discord_art_for_name(json, "Back 4 Blood"),
            Some((
                "123456789012345678".to_string(),
                "0123456789abcdef0123456789abcdef".to_string()
            ))
        );
        assert_eq!(discord_art_for_name(json, "Sem Icone"), None);
        assert_eq!(discord_art_for_name(json, "Icone Ruim"), None);
        assert_eq!(discord_art_for_name(json, "Outro"), None);
        // Homônimo repetido com ícone diferente: ambíguo, sem foto.
        let dup = r#"{"generated":"x","games":[
          ["Doom",["doom.exe"],"111111111111111111","0123456789abcdef0123456789abcdef"],
          ["Doom",["doom2.exe"],"222222222222222222","fedcba9876543210fedcba9876543210"]
        ]}"#;
        assert_eq!(discord_art_for_name(dup, "Doom"), None);
        // Snapshot real: Back 4 Blood tem par id/hash válido.
        let (id, hash) = discord_art_for_name(SNAPSHOT_JSON, "Back 4 Blood")
            .expect("Back 4 Blood com ícone no snapshot real");
        assert!(id.bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(hash.len(), 32);
    }

    #[test]
    fn detalhe_traz_caminho_do_executavel() {
        let index = test_index();
        let detail = match_processes_detailed(
            &index,
            &[proc(
                "back4blood.exe",
                Some("d:/steam/steamapps/common/back 4 blood/win64/back4blood.exe"),
            )],
            &[],
        );
        assert_eq!(detail.detection, Detection::Matched("Back 4 Blood".into()));
        assert_eq!(
            detail.exe_path.as_deref(),
            Some("d:/steam/steamapps/common/back 4 blood/win64/back4blood.exe")
        );
        let none = match_processes_detailed(&index, &[proc("chrome.exe", None)], &[]);
        assert_eq!(none.detection, Detection::None);
        assert_eq!(none.exe_path, None);
    }

    #[test]
    fn nome_repetido_no_snapshot_mantem_caminho() {
        // Mesmo nome em duas entradas: o dedupe de vencedores
        // não pode descartar justamente a que tem caminho
        // (contexto da capa local do Steam).
        let index = Index::from_snapshot(
            r#"{"generated":"x","games":[
              ["Doom",["doom.exe"]],
              ["Doom",["pasta/doom.exe"]]
            ]}"#,
        )
        .unwrap();
        let detail = match_processes_detailed(
            &index,
            &[
                proc("doom.exe", None),
                proc("doom.exe", Some("c:/jogos/pasta/doom.exe")),
            ],
            &[],
        );
        assert_eq!(detail.detection, Detection::Matched("Doom".into()));
        assert_eq!(detail.exe_path.as_deref(), Some("c:/jogos/pasta/doom.exe"));
    }

    #[test]
    fn fila_contem_evento_ate_sincronizar_ou_logout() {
        let state = GamesState::default();
        {
            let mut inner = state.inner.lock().unwrap();
            push_pending(
                &mut inner.pending,
                GameSession {
                    id: "s1".into(),
                    kind: "matched".into(),
                    game_name: "Doom".into(),
                    candidates: Vec::new(),
                    start_ms: 1,
                    end_ms: 0,
                    last_seen_ms: 1,
                    exe_path: String::new(),
                },
                false,
            );
        }
        assert!(state.contains_pending("s1", false));
        assert!(!state.contains_pending("s1", true));
        state.clear_for_logout();
        assert!(!state.contains_pending("s1", false));
    }

    #[test]
    fn conjunto_de_candidatos_estavel() {
        // BTreeSet só para garantir ordenação determinística no teste.
        let set: std::collections::BTreeSet<String> =
            ["b".to_string(), "a".to_string()].into_iter().collect();
        assert_eq!(set.into_iter().collect::<Vec<_>>(), vec!["a", "b"]);
    }
    #[test]
    fn variantes_repack_trial_launcher_casam() {
        let index = Index::load().unwrap();
        for exe in [
            "splitfiction_trial.exe",
            "splitfiction-win64-shipping.exe",
            "SplitFictionLauncher.exe",
            "play_splitfiction.exe",
            "splitfiction_repack.exe",
            "splitfiction-cracked.exe",
        ] {
            assert_eq!(
                match_processes(&index, &[proc(&exe.to_lowercase(), None)]),
                Detection::Matched("Split Fiction".into()),
                "{exe}"
            );
        }
        assert_eq!(canonical_stem("SplitFiction_Trial.exe"), "splitfiction");
        assert_eq!(canonical_stem("game_trial.exe"), "game");
    }

    #[test]
    fn tolerante_nao_inventa_nem_usa_generico() {
        let index = Index::load().unwrap();
        // Genérico com sufixo continua genérico.
        assert_eq!(
            match_processes(&index, &[proc("game_trial.exe", None)]),
            Detection::None
        );
        assert_eq!(
            match_processes(&index, &[proc("launcher.exe", None)]),
            Detection::None
        );
        // Nome contido sem sufixo curado NÃO etiqueta: vira
        // sugestão de 1 toque com o candidato certo.
        assert_eq!(
            match_processes(&index, &[proc("splitfictionrepackfitgirl.exe", None)]),
            Detection::None
        );
        assert_eq!(
            index.near_miss_candidates("splitfictionrepackfitgirl.exe"),
            vec!["Split Fiction".to_string()]
        );
        // Programa qualquer não sugere nada.
        assert!(index.near_miss_candidates("chrome.exe").is_empty());
        assert!(index.near_miss_candidates("notepad.exe").is_empty());
    }

    #[test]
    fn pasta_com_nome_do_jogo_etiqueta_repack_renomeado() {
        let index = Index::load().unwrap();
        assert_eq!(
            match_processes(
                &index,
                &[proc(
                    "qualquercoisa.exe",
                    Some("d:/jogos/split fiction/binaries/win64/qualquercoisa.exe"),
                )]
            ),
            Detection::Matched("Split Fiction".into())
        );
        // Instalador dentro da pasta não etiqueta.
        assert_eq!(
            match_processes(
                &index,
                &[proc("setup.exe", Some("d:/jogos/split fiction/setup.exe"),)]
            ),
            Detection::None
        );
        // App conhecido (navegador/Discord/OBS) dentro da pasta
        // também não: pasta é evidência do executável do jogo,
        // não de qualquer programa guardado lá.
        assert_eq!(
            match_processes(
                &index,
                &[proc(
                    "chrome.exe",
                    Some("d:/jogos/split fiction/chrome.exe"),
                )]
            ),
            Detection::None
        );
        // Pasta genérica não etiqueta.
        assert_eq!(
            match_processes(
                &index,
                &[proc(
                    "qualquercoisa.exe",
                    Some("d:/jogos/bin/qualquercoisa.exe"),
                )]
            ),
            Detection::None
        );
    }

    #[test]
    fn titulo_da_janela_auxiliar_sem_navegador() {
        let index = Index::load().unwrap();
        let mut p = proc("renomeado.exe", None);
        p.title = Some("Split Fiction".into());
        assert_eq!(
            match_processes(&index, &[p]),
            Detection::Matched("Split Fiction".into())
        );
        // Aba do navegador com o nome do jogo não etiqueta.
        let mut chrome = proc("chrome.exe", None);
        chrome.title = Some("Split Fiction - YouTube".into());
        assert_eq!(match_processes(&index, &[chrome]), Detection::None);
    }

    #[test]
    fn jogo_personalizado_e_validacao() {
        let index = test_index();
        let custom =
            vec![validate_custom_game("Meu Jogo Pirata", "C:\\Jogos\\meujogo_x.exe").unwrap()];
        assert_eq!(custom[0].exe, "meujogo_x.exe");
        assert_eq!(
            match_processes_detailed(&index, &[proc("meujogo_x.exe", None)], &custom).detection,
            Detection::Matched("Meu Jogo Pirata".into())
        );
        assert!(validate_custom_game("X", "game.exe").is_err());
        assert!(validate_custom_game("", "jogo.exe").is_err());
        // Nome longo do snapshot (85 chars) cabe na sugestão 1 toque.
        assert!(validate_custom_game(&"J".repeat(85), "jogo.exe").is_ok());
        // Regra do dono não vence detecção exata forte de outro jogo.
        let custom2 = vec![validate_custom_game("Errado", "cs2.exe").unwrap()];
        assert_eq!(
            match_processes_detailed(&index, &[proc("cs2.exe", None)], &custom2).detection,
            Detection::Matched("Counter-Strike 2".into())
        );
    }
}
