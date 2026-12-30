//! Foto do jogo junto da etiqueta de sessão (aprovado 29/12/2026).
//!
//! Cascata ao confirmar um jogo (evento raro, fora do polling do
//! detector; nada aqui roda na varredura):
//!   1. capa local do Steam (`appcache/librarycache`, layouts
//!      históricos `{appid}_nome`, `{appid}/nome` e
//!      `{appid}/{hash}/nome`; executável→appid pelos
//!      `steamapps/appmanifest_*.acf` + `libraryfolders.vdf`);
//!   2. SteamGridDB (só com a chave PESSOAL do dono configurada
//!      nos Ajustes — guardada no cofre do sistema, nunca embutida,
//!      logada ou sincronizada; sem chave, pula);
//!   3. ícone público do Discord CDN (`app-icons/{id}/{hash}.png`,
//!      id/hash do snapshot embarcado);
//!   4. 🎮 (sem foto). Ícone do executável ficou de fora: extrair
//!      ícone de PE no Windows / tema de ícones no Linux pediria
//!      crate nova e frágil para um fallback que o 🎮 já cobre com
//!      honestidade — documentado em docs/JOGOS-DETECTAVEIS.md.
//!
//! O que sincroniza é só uma miniatura JPEG de até 128 px (teto de
//! 48 KiB; o documento do Firestore aguenta 1 MiB, ficamos bem
//! abaixo), uma vez por jogo, em `users/{uid}/gameArt/{chave}` —
//! separado da sessão e deduplicado pela chave do nome. Nome
//! ambíguo não busca foto até a resposta no Android (lib.rs
//! confere a resposta com cadência limitada). Desligar o toggle
//! "mostrar foto do jogo" para as buscas na hora; o opt-in do
//! detector continua mandando em tudo.
//!
//! Este módulo é o miolo testável (Steam local, parsers, escolha
//! de arte, validação/miniatura, fila/cache). Rede e Firestore
//! ficam em lib.rs.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::games::now_ms;

pub const THUMB_MAX_DIM: u32 = 128;
/// Teto da miniatura sincronizada: documento Firestore ≤ 1 MiB;
/// 48 KiB de JPEG (≈64 KiB em base64) fica bem abaixo.
pub const THUMB_MAX_BYTES: usize = 48 * 1024;
/// Teto da imagem de origem (capa local ou download).
pub const SOURCE_MAX_BYTES: usize = 10 * 1024 * 1024;
const SOURCE_MAX_DIM: u32 = 4096;
const SOURCE_MAX_PIXELS: u64 = 16_777_216;
const MAX_ENTRIES: usize = 500;
/// "Sem foto" não é para sempre: capa pode aparecer depois
/// (jogo instalado no Steam, arte nova). Re-tenta em 30 dias —
/// ou na hora, se uma chave SteamGridDB for configurada e a
/// tentativa anterior não a tinha.
const NONE_RETRY_MS: u64 = 30 * 24 * 3600 * 1000;

// ---------- chave do documento/cache por jogo ----------

/// Chave estável do jogo p/ `gameArt/{chave}` e cache do Android:
/// `g_` + base64url (sem padding) do nome exato (trim). Nome
/// gigante vira `h_` + sha256 truncado. O Android calcula a mesma
/// chave (GameSessions.artKey) — os dois lados têm teste do mesmo
/// vetor. Nome exato (sem normalizar caixa): a etiqueta e a
/// resposta do ambíguo carregam a mesma string do snapshot.
pub fn art_key(game_name: &str) -> String {
    use base64::Engine;
    let name = game_name.trim();
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(name.as_bytes());
    if encoded.len() <= 180 {
        format!("g_{encoded}")
    } else {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(name.as_bytes());
        let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
        format!("h_{hex}")
    }
}

/// Normalização só para COMPARAR nomes (busca SteamGridDB):
/// minúsculas, sem ™®©, pontuação vira espaço. Nunca renomeia o
/// jogo exibido/sincronizado.
pub fn normalize_name(name: &str) -> String {
    let mut out = String::new();
    let mut last_space = true;
    for ch in name.chars() {
        if matches!(ch, '™' | '®' | '©') {
            continue;
        }
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

// ---------- Discord CDN ----------

pub fn valid_discord_art(id: &str, hash: &str) -> bool {
    !id.is_empty()
        && id.len() <= 20
        && id.bytes().all(|b| b.is_ascii_digit())
        && hash.len() == 32
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn discord_icon_url(id: &str, hash: &str) -> Option<String> {
    if valid_discord_art(id, hash) {
        Some(format!(
            "https://cdn.discordapp.com/app-icons/{id}/{hash}.png?size=128"
        ))
    } else {
        None
    }
}

// ---------- Steam local ----------

/// Raízes do Steam neste computador (só leitura local).
pub fn steam_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Some(path) = steam_path_from_registry() {
            roots.push(PathBuf::from(path));
        }
        for var in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Ok(base) = std::env::var(var) {
                roots.push(PathBuf::from(base).join("Steam"));
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let home = PathBuf::from(home);
            roots.push(home.join(".steam/steam"));
            roots.push(home.join(".local/share/Steam"));
            roots.push(home.join(".steam/root"));
            roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
            roots.push(home.join("Library/Application Support/Steam"));
        }
    }
    roots.retain(|root| root.join("steamapps").is_dir());
    roots.sort();
    roots.dedup();
    roots
}

/// HKCU\Software\Valve\Steam\SteamPath (onde o cliente grava a
/// instalação; bibliotecas em outros discos vêm do
/// libraryfolders.vdf dessa raiz).
#[cfg(target_os = "windows")]
fn steam_path_from_registry() -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_VALUE_TYPE,
    };
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    unsafe {
        let subkey = wide(r"Software\Valve\Steam");
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        let value_name = wide("SteamPath");
        let mut kind = REG_VALUE_TYPE::default();
        let mut buf = [0u16; 1024];
        let mut bytes = (buf.len() * 2) as u32;
        let result = RegQueryValueExW(
            key,
            PCWSTR(value_name.as_ptr()),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut bytes),
        );
        let _ = RegCloseKey(key);
        if result != ERROR_SUCCESS {
            return None;
        }
        let len = (bytes as usize / 2).min(buf.len());
        let text = String::from_utf16_lossy(&buf[..len]);
        let text = text.trim_end_matches('\0').trim().to_string();
        if text.is_empty() {
            None
        } else {
            Some(text.replace('/', "\\"))
        }
    }
}

/// Tokens entre aspas de um arquivo KeyValues (VDF/ACF) do Steam,
/// na ordem: chaves e valores alternam na prática que nos importa
/// (`"path" "D:\\SteamLibrary"`, `"appid" "123"`). Escape `\"` e
/// `\\` dentro das aspas é desfeito.
pub fn vdf_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '"' {
            continue;
        }
        let mut token = String::new();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some(next) => token.push(next),
                    None => break,
                },
                '"' => break,
                other => token.push(other),
            }
        }
        tokens.push(token);
    }
    tokens
}

fn vdf_value(tokens: &[String], key: &str) -> Option<String> {
    tokens
        .windows(2)
        .find(|pair| pair[0].eq_ignore_ascii_case(key))
        .map(|pair| pair[1].clone())
}

/// Pastas de biblioteca do `libraryfolders.vdf` (formato novo:
/// `"path"` por biblioteca; o antigo numérico também cai aqui
/// porque só os valores de `path` interessam).
pub fn parse_library_folders(raw: &str) -> Vec<PathBuf> {
    let tokens = vdf_tokens(raw);
    let mut out: Vec<PathBuf> = Vec::new();
    for pair in tokens.windows(2) {
        if pair[0].eq_ignore_ascii_case("path") && !pair[1].trim().is_empty() {
            out.push(PathBuf::from(pair[1].trim()));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// `(appid, installdir)` de um `appmanifest_*.acf`.
pub fn parse_appmanifest(raw: &str) -> Option<(String, String)> {
    let tokens = vdf_tokens(raw);
    let appid = vdf_value(&tokens, "appid")?;
    let installdir = vdf_value(&tokens, "installdir")?;
    if appid.is_empty()
        || !appid.bytes().all(|b| b.is_ascii_digit())
        || installdir.trim().is_empty()
    {
        return None;
    }
    Some((appid, installdir.trim().to_string()))
}

fn norm_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

/// Nomes de capa em ordem de preferência (retrato primeiro, que é
/// o formato da foto junto da etiqueta; header largo por último).
const COVER_NAMES: &[&str] = &[
    "library_600x900.jpg",
    "library_600x900.png",
    "library_capsule.jpg",
    "library_capsule.png",
    "capsule_600x900.jpg",
    "header.jpg",
    "header.png",
    "library_header.jpg",
    "library_header.png",
];

/// Capa local do Steam para o executável confirmado, ou None.
/// Mapeamento executável→appid: o executável precisa estar sob
/// `<biblioteca>/steamapps/common/<installdir>/` e exatamente um
/// `appmanifest_*.acf` daquela biblioteca declara esse installdir
/// (dois appids p/ a mesma pasta = ambíguo, sem chute). A capa é
/// procurada no `appcache/librarycache` de todas as raízes, nos
/// três layouts históricos. Só leitura; nada sai do PC.
pub fn steam_cover_for_exe(exe_path: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    let exe = exe_path.replace('\\', "/").to_lowercase();
    let marker = "/steamapps/common/";
    let pos = exe.find(marker)?;
    let library_prefix = &exe[..pos];
    let rest = &exe[pos + marker.len()..];
    let installdir = rest.split('/').next()?;
    if installdir.is_empty() {
        return None;
    }

    // Bibliotecas candidatas: raízes + libraryfolders de cada uma,
    // filtradas pela que contém o executável (prefixo igual).
    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in roots {
        libraries.push(root.clone());
        let vdf = root.join("steamapps/libraryfolders.vdf");
        // Arquivo gigante não é libraryfolders: teto antes de ler.
        let vdf_small = std::fs::metadata(&vdf)
            .map(|m| m.is_file() && m.len() <= 1024 * 1024)
            .unwrap_or(false);
        if vdf_small {
            if let Ok(raw) = std::fs::read_to_string(&vdf) {
                libraries.extend(parse_library_folders(&raw));
            }
        }
    }
    libraries.sort();
    libraries.dedup();
    let library = libraries
        .iter()
        .find(|lib| norm_path(lib).trim_end_matches('/') == library_prefix)?;

    let steamapps = library.join("steamapps");
    let mut appids: Vec<String> = Vec::new();
    let entries = std::fs::read_dir(&steamapps).ok()?;
    for entry in entries.flatten().take(4096) {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
            continue;
        }
        // O appid também está no nome do arquivo; ler o conteúdo
        // só confirma o installdir. Arquivo gigante não é acf.
        if entry.metadata().map(|m| m.len()).unwrap_or(u64::MAX) > 1024 * 1024 {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        if let Some((appid, dir)) = parse_appmanifest(&raw) {
            if dir.to_lowercase() == installdir && !appids.contains(&appid) {
                appids.push(appid);
            }
        }
    }
    if appids.len() != 1 {
        return None;
    }
    let appid = &appids[0];

    for root in roots {
        let cache = root.join("appcache/librarycache");
        for name in COVER_NAMES {
            // Layout antigo plano: {appid}_library_600x900.jpg
            let flat = cache.join(format!("{appid}_{name}"));
            if flat.is_file() {
                return Some(flat);
            }
            // Layout {appid}/nome
            let nested = cache.join(appid).join(name);
            if nested.is_file() {
                return Some(nested);
            }
        }
        // Layout atual {appid}/{hash}/nome: enumera as subpastas
        // (teto p/ cache estranho não virar varredura infinita).
        let appid_dir = cache.join(appid);
        if let Ok(subdirs) = std::fs::read_dir(&appid_dir) {
            let mut subdirs: Vec<PathBuf> = subdirs
                .flatten()
                .take(1024)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            subdirs.sort();
            for name in COVER_NAMES {
                for subdir in subdirs.iter().take(64) {
                    let candidate = subdir.join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

// ---------- SteamGridDB (parsers/escolha; rede em lib.rs) ----------

/// Hosts de onde aceitamos baixar arte (resposta da API não vira
/// URL arbitrária) + o CDN do Discord. Parse com o MESMO parser
/// do cliente HTTP (reqwest::Url): conferir a string na mão
/// deixava passar userinfo (`https://cdn.steamgriddb.com:443@
/// 127.0.0.1/` tem host 127.0.0.1 p/ o reqwest, mas "parecia"
/// steamgriddb p/ split(':')) — SSRF via URL da API/redirect.
/// Porta fora da 443 e credencial embutida também não entram.
pub fn allowed_art_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().map(|port| port != 443).unwrap_or(false)
    {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host.to_lowercase();
    host == "cdn.discordapp.com"
        || host == "steamgriddb.com"
        || host == "www.steamgriddb.com"
        || host.ends_with(".steamgriddb.com")
}

/// Jogo do autocomplete: só match EXATO do nome normalizado, e
/// único. Busca fuzzy que devolve outro jogo não vira foto errada.
pub fn choose_sgdb_game(search_json: &serde_json::Value, game_name: &str) -> Option<u64> {
    let data = search_json.get("data")?.as_array()?;
    let wanted = normalize_name(game_name);
    let mut found: Option<u64> = None;
    for item in data {
        let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        if normalize_name(name) != wanted {
            continue;
        }
        let id = item.get("id").and_then(|v| v.as_u64())?;
        if let Some(previous) = found {
            if previous != id {
                return None; // homônimos exatos: ambíguo
            }
        }
        found = Some(id);
    }
    found
}

#[derive(Clone, Debug, PartialEq)]
pub struct GridChoice {
    pub url: String,
    pub width: u64,
    pub height: u64,
}

/// Grade adequada: estática, não-NSFW, PNG/JPEG/WebP, host
/// permitido; retrato (600x900 e afins) antes de paisagem, maior
/// resolução útil antes, score da comunidade como desempate.
/// Prefere a `thumb` da API quando a original é grande (a
/// miniatura final é 128 px; baixar 600x900 inteiro é desperdício
/// de banda do dono) — a validação de imagem acontece depois.
pub fn choose_sgdb_grid(grids_json: &serde_json::Value) -> Option<GridChoice> {
    let data = grids_json.get("data")?.as_array()?;
    let mut best: Option<(i64, GridChoice)> = None;
    for item in data {
        // NSFW/humor fora; campo ausente = desconhecido, não
        // "seguro" (a API devolve os dois booleanos; sem eles,
        // sem foto dessa fonte — nunca chute).
        if item.get("nsfw").and_then(|v| v.as_bool()) != Some(false)
            || item.get("humor").and_then(|v| v.as_bool()) == Some(true)
        {
            continue;
        }
        let mime = item.get("mime").and_then(|v| v.as_str()).unwrap_or("");
        if !matches!(mime, "image/png" | "image/jpeg" | "image/webp") {
            continue;
        }
        let width = item.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
        let height = item.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
        if width < 64
            || height < 64
            || width > SOURCE_MAX_DIM as u64
            || height > SOURCE_MAX_DIM as u64
        {
            continue;
        }
        let url = item.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let thumb = item.get("thumb").and_then(|v| v.as_str()).unwrap_or("");
        let download = if width > 320 && allowed_art_url(thumb) {
            thumb
        } else if allowed_art_url(url) {
            url
        } else {
            continue;
        };
        let portrait = height > width;
        let score = item.get("score").and_then(|v| v.as_i64()).unwrap_or(0);
        // Retrato vale muito; resolução até ~900 de altura ajuda;
        // score desempata sem dominar o formato.
        let rank = (if portrait { 1_000_000 } else { 0 })
            + (height.min(900) as i64) * 10
            + score.clamp(-100, 100);
        let choice = GridChoice {
            url: download.to_string(),
            width,
            height,
        };
        if best.as_ref().map(|(r, _)| rank > *r).unwrap_or(true) {
            best = Some((rank, choice));
        }
    }
    best.map(|(_, choice)| choice)
}

/// Chave pessoal do SteamGridDB colada nos Ajustes: só formato
/// (a validade quem diz é a API no primeiro uso). Nunca logar.
pub fn validate_sgdb_key(raw: &str) -> Result<String, String> {
    let key = raw.trim();
    if key.len() < 16 || key.len() > 128 {
        return Err("a chave do SteamGridDB parece incompleta (confira a cópia)".into());
    }
    // Charset de token Bearer (RFC 6750 b64token): qualquer outra
    // coisa (aspas, unicode, quebra) só falharia depois, no
    // header, com erro confuso — recusa já na colagem.
    if !key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~' | '+' | '/' | '='))
    {
        return Err(
            "a chave do SteamGridDB tem caracteres estranhos — cole só a chave".into(),
        );
    }
    Ok(key.to_string())
}

// ---------- validação + miniatura ----------

pub fn sniff_image_format(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpeg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct Thumbnail {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Valida a imagem de origem (tipo por magic bytes, teto de
/// bytes/dimensões/pixels, decode com limites) e gera a
/// miniatura JPEG ≤128 px e ≤48 KiB que sincroniza. GIF/animado
/// e formato desconhecido não entram (foto é estática).
pub fn make_thumbnail(source: &[u8]) -> Result<Thumbnail, String> {
    if source.is_empty() || source.len() > SOURCE_MAX_BYTES {
        return Err("imagem de origem fora do tamanho aceito".into());
    }
    match sniff_image_format(source) {
        Some("png") | Some("jpeg") | Some("webp") => {}
        _ => return Err("formato de imagem não aceito para a foto".into()),
    }
    // Dimensões do CABEÇALHO antes de decodificar: imagem que
    // declara 60000x60000 num arquivo pequeno (decode bomb) é
    // recusada sem o decoder tentar alocar o bitmap gigante —
    // os limites do decoder são a segunda linha, não a única.
    let header = image::ImageReader::new(std::io::Cursor::new(source))
        .with_guessed_format()
        .map_err(|_| "não consegui identificar a imagem".to_string())?;
    let (declared_w, declared_h) = header
        .into_dimensions()
        .map_err(|_| "não consegui ler as dimensões da imagem".to_string())?;
    if declared_w == 0
        || declared_h == 0
        || declared_w > SOURCE_MAX_DIM
        || declared_h > SOURCE_MAX_DIM
        || (declared_w as u64) * (declared_h as u64) > SOURCE_MAX_PIXELS
    {
        return Err("dimensões da imagem fora do aceito".into());
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(source));
    reader = reader
        .with_guessed_format()
        .map_err(|_| "não consegui identificar a imagem".to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(SOURCE_MAX_DIM);
    limits.max_image_height = Some(SOURCE_MAX_DIM);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|_| "a imagem não decodificou".to_string())?;
    let (width, height) = (decoded.width(), decoded.height());
    if width == 0
        || height == 0
        || width > SOURCE_MAX_DIM
        || height > SOURCE_MAX_DIM
        || (width as u64) * (height as u64) > SOURCE_MAX_PIXELS
    {
        return Err("dimensões da imagem fora do aceito".into());
    }
    // Reduz em degraus de qualidade/tamanho até caber no teto.
    for (dim, quality) in [(THUMB_MAX_DIM, 82u8), (128, 65), (96, 65), (80, 55)] {
        let small = decoded.thumbnail(dim, dim);
        let rgb = flatten_to_rgb(&small);
        let mut out: Vec<u8> = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
        rgb.write_with_encoder(encoder)
            .map_err(|_| "não consegui gerar a miniatura".to_string())?;
        if out.len() <= THUMB_MAX_BYTES {
            return Ok(Thumbnail {
                width: rgb.width(),
                height: rgb.height(),
                jpeg: out,
            });
        }
    }
    Err("miniatura não coube no teto de tamanho".into())
}

/// JPEG não tem alfa: compõe sobre fundo escuro neutro (ícone
/// transparente do Discord não vira quadrado branco estourado).
fn flatten_to_rgb(img: &image::DynamicImage) -> image::RgbImage {
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    let mut rgb = image::RgbImage::new(width, height);
    for (x, y, pixel) in rgba.enumerate_pixels() {
        let alpha = pixel[3] as u32;
        let blend =
            |channel: u8| -> u8 { ((channel as u32 * alpha + 24 * (255 - alpha)) / 255) as u8 };
        rgb.put_pixel(
            x,
            y,
            image::Rgb([blend(pixel[0]), blend(pixel[1]), blend(pixel[2])]),
        );
    }
    rgb
}

// ---------- fila/cache local da foto ----------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ArtEntry {
    game_name: String,
    /// "pending" (buscar/sincronizar) | "synced" | "none" | "failed"
    status: String,
    #[serde(default)]
    source: String,
    /// Miniatura aguardando sync (base64); some após sincronizar.
    #[serde(default)]
    thumb_b64: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
    /// A tentativa já incluiu SteamGridDB? (chave nova re-tenta)
    #[serde(default)]
    tried_sgdb: bool,
    /// SteamGridDB recusou a chave (401/403): "sem foto" não é
    /// conclusão sobre o jogo — salvar chave nova re-tenta, mas
    /// a mesma chave errada não fica batendo na API a cada scan.
    #[serde(default)]
    sgdb_rejected: bool,
    #[serde(default)]
    exe_path: String,
    #[serde(default)]
    discord_id: String,
    #[serde(default)]
    discord_hash: String,
    #[serde(default)]
    updated_ms: u64,
    #[serde(default)]
    retry_after_ms: u64,
}

/// Trabalho pendente para o worker em lib.rs.
#[derive(Clone, Debug)]
pub struct ArtWork {
    pub key: String,
    pub game_name: String,
    pub exe_path: String,
    pub discord: Option<(String, String)>,
    /// Miniatura já gerada aguardando só o sync (sem nova busca).
    pub thumb_b64: String,
    pub width: u32,
    pub height: u32,
    pub source: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedArt {
    /// Toggle "mostrar foto do jogo" (ligado por padrão; só age
    /// com o opt-in do detector ligado).
    enabled: Option<bool>,
    entries: BTreeMap<String, ArtEntry>,
}

struct ArtInner {
    entries: BTreeMap<String, ArtEntry>,
    config_path: Option<PathBuf>,
    last_error: String,
    last_source: String,
}

pub struct GameArtState {
    pub enabled: AtomicBool,
    inner: Mutex<ArtInner>,
}

impl Default for GameArtState {
    fn default() -> Self {
        GameArtState {
            enabled: AtomicBool::new(true),
            inner: Mutex::new(ArtInner {
                entries: BTreeMap::new(),
                config_path: None,
                last_error: String::new(),
                last_source: String::new(),
            }),
        }
    }
}

/// Entrada pronta p/ o worker? Relógio do PC voltando não pode
/// congelar a fila: `retry_after` além do maior backoff (6 h) ou
/// `updated_ms` no futuro além da tolerância é carimbo de antes
/// da volta do relógio — vence já (uma re-tentativa a mais é
/// barata; 30 dias sem foto, não). Caça-bugs final v3.2.
fn entry_due(entry: &ArtEntry, now: u64, sgdb_available: bool) -> bool {
    match entry.status.as_str() {
        "pending" => true,
        "failed" => {
            now >= entry.retry_after_ms
                || entry.retry_after_ms.saturating_sub(now) > 6 * 3600 * 1000 + 60_000
        }
        "none" => {
            entry.updated_ms > now + 3600 * 1000
                || now.saturating_sub(entry.updated_ms) >= NONE_RETRY_MS
                || (sgdb_available && !entry.tried_sgdb && !entry.sgdb_rejected)
        }
        _ => false,
    }
}

impl GameArtState {
    pub fn load_persisted(&self, dir: &Path) {
        let path = dir.join("game-art.json");
        // Teto de leitura: 500 marcadores com miniatura pendente
        // (≤48 KiB → ~64 KiB em base64) cabem em ~35 MiB; arquivo
        // maior que isso é corrupção/adulteração, não fila nossa.
        let small_enough = std::fs::metadata(&path)
            .map(|m| m.is_file() && m.len() <= 48 * 1024 * 1024)
            .unwrap_or(false);
        let mut persisted: PersistedArt = if small_enough {
            std::fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or_default()
        } else {
            PersistedArt::default()
        };
        sanitize_entries(&mut persisted.entries);
        self.enabled
            .store(persisted.enabled.unwrap_or(true), Ordering::Relaxed);
        if let Ok(mut inner) = self.inner.lock() {
            inner.config_path = Some(path);
            inner.entries = persisted.entries;
        }
    }

    fn persist(&self, inner: &ArtInner) {
        let Some(path) = &inner.config_path else {
            return;
        };
        let persisted = PersistedArt {
            enabled: Some(self.enabled.load(Ordering::Relaxed)),
            entries: inner.entries.clone(),
        };
        if let Ok(raw) = serde_json::to_string(&persisted) {
            let tmp = path.with_extension("json.tmp");
            if write_private(&tmp, raw.as_bytes()).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        if let Ok(inner) = self.inner.lock() {
            self.persist(&inner);
        }
    }

    /// Sair da conta: marcadores/miniaturas pendentes são da conta
    /// anterior — apaga. (A chave SteamGridDB também é esquecida
    /// no logout, em lib.rs.)
    pub fn clear_for_logout(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.entries.clear();
            inner.last_error.clear();
            inner.last_source.clear();
            self.persist(&inner);
        }
    }

    /// Registra um jogo confirmado p/ foto. Devolve true se há
    /// trabalho (buscar ou sincronizar). Dedupe: já sincronizado,
    /// "sem foto" recente (com SteamGridDB tentado, se há chave)
    /// ou falha em backoff não re-buscam. Desligado = nada.
    pub fn enqueue(
        &self,
        game_name: &str,
        exe_path: &str,
        discord: Option<(String, String)>,
        sgdb_available: bool,
    ) -> bool {
        if !self.is_enabled() || game_name.trim().is_empty() {
            return false;
        }
        let key = art_key(game_name);
        let now = now_ms();
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        if let Some(entry) = inner.entries.get(&key) {
            let work = match entry.status.as_str() {
                "synced" => false,
                "pending" | "failed" | "none" => entry_due(entry, now, sgdb_available),
                _ => true,
            };
            if !work {
                return false;
            }
            // Contexto mais novo (caminho/discord) vale p/ retry.
            let entry = inner.entries.get_mut(&key).unwrap();
            if !exe_path.is_empty() {
                entry.exe_path = exe_path.to_string();
            }
            if let Some((id, hash)) = discord {
                entry.discord_id = id;
                entry.discord_hash = hash;
            }
            // Miniatura já gerada NUNCA é descartada aqui: falha
            // de sync re-tenta só o sync. Descartar re-busca a
            // cascata inteira (re-envia o nome ao SteamGridDB/
            // Discord à toa) a cada nova sessão do mesmo jogo.
            entry.status = "pending".into();
            self.persist(&inner);
            return true;
        }
        let (discord_id, discord_hash) = discord.unwrap_or_default();
        inner.entries.insert(
            key,
            ArtEntry {
                game_name: game_name.trim().to_string(),
                status: "pending".into(),
                exe_path: exe_path.to_string(),
                discord_id,
                discord_hash,
                updated_ms: now,
                ..Default::default()
            },
        );
        prune_entries(&mut inner.entries);
        self.persist(&inner);
        true
    }

    /// Há pendência pronta? (checagem leve da varredura: NÃO
    /// clona as miniaturas pendentes só p/ saber se existe uma —
    /// a bandeja não paga esse clone a cada poll).
    pub fn has_pending_work(&self, sgdb_available: bool) -> bool {
        if !self.is_enabled() {
            return false;
        }
        let now = now_ms();
        let Ok(inner) = self.inner.lock() else {
            return false;
        };
        inner
            .entries
            .values()
            .any(|entry| entry_due(entry, now, sgdb_available))
    }

    /// Pendências prontas p/ o worker (respeita backoff e o
    /// "sem foto" ainda válido), no máximo `limit` — clonar a
    /// fila inteira (miniatura e tudo) p/ processar 3 é desperdício.
    pub fn pending_work(&self, sgdb_available: bool) -> Vec<ArtWork> {
        self.pending_work_limited(sgdb_available, usize::MAX)
    }

    pub fn pending_work_limited(
        &self,
        sgdb_available: bool,
        limit: usize,
    ) -> Vec<ArtWork> {
        if !self.is_enabled() {
            return Vec::new();
        }
        let now = now_ms();
        let Ok(inner) = self.inner.lock() else {
            return Vec::new();
        };
        inner
            .entries
            .iter()
            .filter(|(_, entry)| entry_due(entry, now, sgdb_available))
            .map(|(key, entry)| ArtWork {
                key: key.clone(),
                game_name: entry.game_name.clone(),
                exe_path: entry.exe_path.clone(),
                discord: if valid_discord_art(&entry.discord_id, &entry.discord_hash) {
                    Some((entry.discord_id.clone(), entry.discord_hash.clone()))
                } else {
                    None
                },
                thumb_b64: entry.thumb_b64.clone(),
                width: entry.width,
                height: entry.height,
                source: entry.source.clone(),
            })
            .take(limit)
            .collect()
    }

    /// O marcador ainda existe? (logout no meio do worker apaga
    /// a fila: foto da conta anterior não sincroniza na próxima).
    pub fn contains(&self, key: &str) -> bool {
        self.inner
            .lock()
            .map(|inner| inner.entries.contains_key(key))
            .unwrap_or(false)
    }

    /// Descarta miniatura pendente inválida (arquivo adulterado/
    /// corrompido): volta a ser busca, nunca sync do lixo.
    pub fn clear_thumb(&self, key: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(entry) = inner.entries.get_mut(key) {
                entry.thumb_b64.clear();
                entry.width = 0;
                entry.height = 0;
                entry.source.clear();
            }
            self.persist(&inner);
        }
    }

    pub fn set_thumb(&self, key: &str, thumb: &Thumbnail, source: &str) {
        use base64::Engine;
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(entry) = inner.entries.get_mut(key) {
                entry.status = "pending".into();
                entry.source = source.to_string();
                entry.thumb_b64 = base64::engine::general_purpose::STANDARD.encode(&thumb.jpeg);
                entry.width = thumb.width;
                entry.height = thumb.height;
                entry.updated_ms = now_ms();
            }
            inner.last_source = source.to_string();
            self.persist(&inner);
        }
    }

    pub fn mark_synced(&self, key: &str, source: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(entry) = inner.entries.get_mut(key) {
                entry.status = "synced".into();
                entry.source = source.to_string();
                entry.thumb_b64.clear();
                // Foto resolvida: o caminho do executável (que
                // carrega o nome do usuário do PC) não precisa
                // ficar guardado no marcador para sempre.
                entry.exe_path.clear();
                entry.updated_ms = now_ms();
                entry.retry_after_ms = 0;
            }
            inner.last_error.clear();
            if !source.is_empty() {
                inner.last_source = source.to_string();
            }
            self.persist(&inner);
        }
    }

    pub fn mark_none(&self, key: &str, tried_sgdb: bool, sgdb_rejected: bool) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(entry) = inner.entries.get_mut(key) {
                entry.status = "none".into();
                entry.thumb_b64.clear();
                entry.tried_sgdb = tried_sgdb;
                entry.sgdb_rejected = sgdb_rejected;
                entry.updated_ms = now_ms();
            }
            self.persist(&inner);
        }
    }

    pub fn mark_failed(&self, key: &str, error: &str, retry_secs: u64) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(entry) = inner.entries.get_mut(key) {
                entry.status = "failed".into();
                entry.retry_after_ms = now_ms() + retry_secs * 1000;
                entry.updated_ms = now_ms();
            }
            inner.last_error = error.to_string();
            self.persist(&inner);
        }
    }

    pub fn set_last_error(&self, error: String) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.last_error = error;
        }
    }

    /// Chave SteamGridDB nova: "sem foto" de quem nunca tentou a
    /// fonte — ou tentou com chave recusada — volta a ser
    /// buscável. (Antes, chave errada marcava tried_sgdb e a
    /// correção da chave nunca re-tentava: 30 dias sem foto.)
    pub fn invalidate_none_without_sgdb(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.entries.retain(|_, e| {
                !(e.status == "none" && (!e.tried_sgdb || e.sgdb_rejected))
            });
            self.persist(&inner);
        }
    }

    pub fn status_json(&self) -> serde_json::Value {
        let (pending, synced, last_error, last_source) = match self.inner.lock() {
            Ok(inner) => (
                inner
                    .entries
                    .values()
                    .filter(|e| e.status == "pending" || e.status == "failed")
                    .count(),
                inner
                    .entries
                    .values()
                    .filter(|e| e.status == "synced")
                    .count(),
                inner.last_error.clone(),
                inner.last_source.clone(),
            ),
            Err(_) => (0, 0, String::new(), String::new()),
        };
        serde_json::json!({
            "artEnabled": self.is_enabled(),
            "artPending": pending,
            "artSynced": synced,
            "artLastSource": last_source,
            "artLastError": last_error,
        })
    }
}

fn prune_entries(entries: &mut BTreeMap<String, ArtEntry>) {
    // Teto de verdade: antes, fila só de pendentes (sync fora do
    // ar por muito tempo, muitos jogos) crescia sem limite —
    // cada um com miniatura de até 64 KiB em base64 regravada a
    // cada persist. Sai o mais velho, resolvido primeiro.
    while entries.len() > MAX_ENTRIES {
        let rank = |status: &str| match status {
            "synced" | "none" => 0,
            "failed" => 1,
            _ => 2,
        };
        let oldest = entries
            .iter()
            .min_by_key(|(_, e)| (rank(&e.status), e.updated_ms))
            .map(|(key, _)| key.clone());
        match oldest {
            Some(key) => {
                entries.remove(&key);
            }
            None => break,
        }
    }
}

/// Arquivo local da fila só do dono (0600 no Unix): guarda nome
/// de jogo + caminho do executável (com o usuário do PC) +
/// miniaturas pendentes. No Windows, a ACL do app data já é do
/// usuário.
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
        // mode(0o600) só vale na criação (ver games.rs).
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    file.write_all(bytes)
}

/// Saneamento da fila lida do disco: arquivo corrompido/
/// adulterado não vira sync de lixo nem foto no jogo errado
/// (chave do mapa precisa ser a chave do nome guardado).
fn sanitize_entries(entries: &mut BTreeMap<String, ArtEntry>) {
    entries.retain(|key, entry| {
        !entry.game_name.trim().is_empty()
            && entry.game_name.len() <= 512
            && key == &art_key(&entry.game_name)
            && matches!(
                entry.status.as_str(),
                "pending" | "synced" | "none" | "failed"
            )
    });
    for entry in entries.values_mut() {
        if entry.exe_path.len() > 4096 {
            entry.exe_path.clear();
        }
        if !valid_discord_art(&entry.discord_id, &entry.discord_hash) {
            entry.discord_id.clear();
            entry.discord_hash.clear();
        }
        if entry.width > THUMB_MAX_DIM || entry.height > THUMB_MAX_DIM {
            entry.width = 0;
            entry.height = 0;
        }
        if !entry.thumb_b64.is_empty() && !valid_thumb_b64(&entry.thumb_b64) {
            entry.thumb_b64.clear();
            entry.width = 0;
            entry.height = 0;
            entry.source.clear();
            if entry.status == "synced" {
                entry.status = "pending".into();
            }
        }
    }
    prune_entries(entries);
}

/// Miniatura pendente aceita p/ sincronizar: base64 de JPEG
/// ≤48 KiB e ≤128 px (dimensões do cabeçalho, sem decodificar).
/// O que veio do disco não é confiável só porque fomos nós que
/// gravamos um dia.
pub fn valid_thumb_b64(b64: &str) -> bool {
    use base64::Engine;
    // 48 KiB em base64 = 65536 chars; acima disso nem decodifica.
    if b64.is_empty() || b64.len() > 70_000 {
        return false;
    }
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
        return false;
    };
    if bytes.len() < 100 || bytes.len() > THUMB_MAX_BYTES {
        return false;
    }
    if sniff_image_format(&bytes) != Some("jpeg")
        || bytes[bytes.len() - 2] != 0xFF
        || bytes[bytes.len() - 1] != 0xD9
    {
        return false;
    }
    let Ok(reader) =
        image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()
    else {
        return false;
    };
    match reader.into_dimensions() {
        Ok((width, height)) => {
            width > 0 && height > 0 && width <= THUMB_MAX_DIM && height <= THUMB_MAX_DIM
        }
        Err(_) => false,
    }
}

// ---------- testes puros ----------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chave_da_arte_estavel_e_igual_ao_android() {
        // Vetor compartilhado com GameSessions.artKey (Android).
        assert_eq!(art_key("Back 4 Blood"), "g_QmFjayA0IEJsb29k");
        assert_eq!(art_key("  Back 4 Blood  "), "g_QmFjayA0IEJsb29k");
        assert!(art_key(&"x".repeat(300)).starts_with("h_"));
        assert_ne!(art_key("Jogo A"), art_key("Jogo B"));
    }

    #[test]
    fn normalizacao_so_para_comparar() {
        assert_eq!(normalize_name("Back 4 Blood™"), "back 4 blood");
        assert_eq!(normalize_name("Counter-Strike 2"), "counter strike 2");
        assert_eq!(normalize_name("  ELDEN   RING "), "elden ring");
    }

    #[test]
    fn discord_url_validada() {
        let hash = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            discord_icon_url("123456789012345678", hash).as_deref(),
            Some(
                "https://cdn.discordapp.com/app-icons/123456789012345678/0123456789abcdef0123456789abcdef.png?size=128"
            )
        );
        assert_eq!(discord_icon_url("../x", hash), None);
        assert_eq!(discord_icon_url("123", "curto"), None);
    }

    #[test]
    fn vdf_e_acf_parse() {
        let vdf = r#""libraryfolders" { "0" { "path" "C:\\Program Files (x86)\\Steam" }
            "1" { "path" "D:\\SteamLibrary" "apps" { "123" "456" } } }"#;
        let libs = parse_library_folders(vdf);
        assert_eq!(libs.len(), 2);
        assert!(libs
            .iter()
            .any(|p| p.to_string_lossy().contains("SteamLibrary")));
        let acf = r#""AppState" { "appid" "924970" "name" "Back 4 Blood"
            "installdir" "Back 4 Blood" }"#;
        assert_eq!(
            parse_appmanifest(acf),
            Some(("924970".to_string(), "Back 4 Blood".to_string()))
        );
        assert_eq!(parse_appmanifest("\"AppState\" {}"), None);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tomadasmart-art-test-{}-{}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn capa_steam_nos_tres_layouts_e_biblioteca_extra() {
        // Raiz principal + biblioteca em outro "disco" (vdf).
        let root = temp_dir("root");
        let library = temp_dir("library");
        std::fs::create_dir_all(root.join("steamapps")).unwrap();
        std::fs::create_dir_all(library.join("steamapps/common/Meu Jogo")).unwrap();
        std::fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            format!(
                "\"libraryfolders\" {{ \"1\" {{ \"path\" \"{}\" }} }}",
                library.to_string_lossy().replace('\\', "\\\\")
            ),
        )
        .unwrap();
        std::fs::write(
            library.join("steamapps/appmanifest_4242.acf"),
            "\"AppState\" { \"appid\" \"4242\" \"installdir\" \"Meu Jogo\" }",
        )
        .unwrap();
        let exe = format!(
            "{}/steamapps/common/Meu Jogo/game.exe",
            library.to_string_lossy().replace('\\', "/")
        );
        let cache = root.join("appcache/librarycache");
        std::fs::create_dir_all(cache.join("4242/abc123hash")).unwrap();

        // Sem capa ainda: None honesto.
        assert_eq!(steam_cover_for_exe(&exe, &[root.clone()]), None);
        // Layout atual {appid}/{hash}/nome.
        let hashed = cache.join("4242/abc123hash/library_capsule.jpg");
        std::fs::write(&hashed, b"x").unwrap();
        assert_eq!(steam_cover_for_exe(&exe, &[root.clone()]), Some(hashed));
        // Layout {appid}/nome retrato vence o hash.
        let nested = cache.join("4242/library_600x900.jpg");
        std::fs::write(&nested, b"x").unwrap();
        assert_eq!(steam_cover_for_exe(&exe, &[root.clone()]), Some(nested));
        // Fora de steamapps/common: sem mapeamento, sem chute.
        assert_eq!(
            steam_cover_for_exe("c:/outro/game.exe", &[root.clone()]),
            None
        );
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&library);
    }

    #[test]
    fn sgdb_exige_nome_exato_unico() {
        let search = serde_json::json!({"data":[
            {"id": 1, "name": "Back 4 Blood"},
            {"id": 2, "name": "Back 4 Blood: Expansion"}
        ]});
        assert_eq!(choose_sgdb_game(&search, "Back 4 Blood"), Some(1));
        assert_eq!(choose_sgdb_game(&search, "Outro Jogo"), None);
        let dup = serde_json::json!({"data":[
            {"id": 1, "name": "Doom"}, {"id": 2, "name": "DOOM"}
        ]});
        assert_eq!(choose_sgdb_game(&dup, "Doom"), None);
    }

    #[test]
    fn sgdb_grade_retrato_estatica_segura() {
        let grids = serde_json::json!({"data":[
            {"url":"https://cdn.steamgriddb.com/grid/wide.jpg","thumb":"https://cdn.steamgriddb.com/thumb/wide.jpg","width":920,"height":430,"mime":"image/jpeg","nsfw":false,"score":99},
            {"url":"https://cdn.steamgriddb.com/grid/portrait.png","thumb":"https://cdn.steamgriddb.com/thumb/portrait.png","width":600,"height":900,"mime":"image/png","nsfw":false,"score":1},
            {"url":"https://evil.example/x.png","width":600,"height":900,"mime":"image/png","nsfw":false,"score":100},
            {"url":"https://cdn.steamgriddb.com/grid/nsfw.png","width":600,"height":900,"mime":"image/png","nsfw":true,"score":100},
            {"url":"https://cdn.steamgriddb.com/grid/anim.gif","width":600,"height":900,"mime":"image/gif","nsfw":false,"score":100},
            {"url":"https://cdn.steamgriddb.com/grid/humor.png","width":600,"height":900,"mime":"image/png","nsfw":false,"humor":true,"score":100},
            {"url":"https://cdn.steamgriddb.com/grid/sem-flag.png","width":600,"height":900,"mime":"image/png","score":100}
        ]});
        let choice = choose_sgdb_grid(&grids).unwrap();
        assert!(choice.url.contains("portrait"), "{}", choice.url);
        assert_eq!(choose_sgdb_grid(&serde_json::json!({"data":[]})), None);
    }

    #[test]
    fn hosts_de_arte_allowlist() {
        assert!(allowed_art_url(
            "https://cdn.discordapp.com/app-icons/1/a.png"
        ));
        assert!(allowed_art_url("https://cdn.steamgriddb.com/grid/x.jpg"));
        assert!(!allowed_art_url("http://cdn.steamgriddb.com/grid/x.jpg"));
        assert!(!allowed_art_url(
            "https://steamgriddb.com.evil.example/x.jpg"
        ));
        assert!(!allowed_art_url("https://127.0.0.1/x.jpg"));
        // Userinfo: o host de verdade é o que vem depois do @ —
        // conferir a string na mão deixava isto passar (SSRF).
        assert!(!allowed_art_url(
            "https://cdn.steamgriddb.com:443@127.0.0.1/x.jpg"
        ));
        assert!(!allowed_art_url(
            "https://cdn.discordapp.com@evil.example/x.png"
        ));
        assert!(!allowed_art_url(
            "https://cdn.steamgriddb.com:8443/grid/x.jpg"
        ));
        assert!(!allowed_art_url(
            "https://user:pass@cdn.steamgriddb.com/grid/x.jpg"
        ));
        assert!(allowed_art_url(
            "https://cdn.steamgriddb.com:443/grid/x.jpg"
        ));
    }

    #[test]
    fn miniatura_valida_e_reduz() {
        // PNG 600x900 gerado em memória (capa sintética).
        let mut img = image::RgbaImage::new(600, 900);
        for pixel in img.pixels_mut() {
            *pixel = image::Rgba([40, 120, 200, 255]);
        }
        let mut png: Vec<u8> = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let thumb = make_thumbnail(&png).unwrap();
        assert!(thumb.width <= 128 && thumb.height <= 128);
        assert_eq!(thumb.height, 128);
        assert!(thumb.jpeg.len() <= THUMB_MAX_BYTES);
        assert_eq!(sniff_image_format(&thumb.jpeg), Some("jpeg"));
        // Lixo e GIF não viram foto.
        assert!(make_thumbnail(b"nao e imagem").is_err());
        assert!(make_thumbnail(b"GIF89a....").is_err());
        assert!(make_thumbnail(&[]).is_err());
    }

    #[test]
    fn fila_dedupe_toggle_e_chave_nova() {
        let state = GameArtState::default();
        assert!(state.is_enabled());
        assert!(state.enqueue("Back 4 Blood", "d:/x/back4blood.exe", None, false));
        assert_eq!(state.pending_work(false).len(), 1);
        let key = art_key("Back 4 Blood");
        state.mark_none(&key, false, false);
        // Sem chave SGDB: não re-busca; com chave: re-busca.
        assert!(!state.enqueue("Back 4 Blood", "", None, false));
        assert!(state.enqueue("Back 4 Blood", "", None, true));
        state.mark_synced(&key, "steam");
        assert!(!state.enqueue("Back 4 Blood", "", None, true));
        assert!(state.pending_work(true).is_empty());
        // Desligado para buscas novas.
        state.set_enabled(false);
        assert!(!state.enqueue("Outro Jogo", "", None, true));
        assert!(state.pending_work(true).is_empty());
    }

    #[test]
    fn chave_sgdb_formato() {
        assert!(validate_sgdb_key("  abcdefghijklmnop  ").is_ok());
        assert!(validate_sgdb_key("curta").is_err());
        assert!(validate_sgdb_key("abcd efgh ijkl mnop").is_err());
        // Fora do charset de token Bearer: falharia no header.
        assert!(validate_sgdb_key("abcd\"efghijklmnop").is_err());
        assert!(validate_sgdb_key("abcdefghijklmnoç").is_err());
    }

    #[test]
    fn fila_chave_recusada_e_thumb_preservada() {
        let state = GameArtState::default();
        assert!(state.enqueue("Jogo X", "", None, true));
        let key = art_key("Jogo X");
        // Chave recusada: não re-busca sozinho (não martela a
        // API), mas salvar chave nova invalida e re-busca.
        state.mark_none(&key, true, true);
        assert!(!state.enqueue("Jogo X", "", None, true));
        assert!(state.pending_work(true).is_empty());
        state.invalidate_none_without_sgdb();
        assert!(state.enqueue("Jogo X", "", None, true));
        // Miniatura gerada + falha de sync: re-enqueue preserva
        // a miniatura (retry é só do sync, sem re-buscar).
        let thumb = Thumbnail {
            jpeg: vec![0xFF, 0xD8, 0xFF, 1, 2, 3],
            width: 10,
            height: 10,
        };
        state.set_thumb(&key, &thumb, "steam-local");
        state.mark_failed(&key, "sync: HTTP 500", 0);
        assert!(state.enqueue("Jogo X", "", None, true));
        let work = state.pending_work(true);
        assert_eq!(work.len(), 1);
        assert!(!work[0].thumb_b64.is_empty());
        assert!(state.has_pending_work(true));
        assert!(state.contains(&key));
        state.clear_for_logout();
        assert!(!state.contains(&key));
    }

    #[test]
    fn fila_teto_mesmo_so_pendente() {
        let mut entries: BTreeMap<String, ArtEntry> = BTreeMap::new();
        for i in 0..(MAX_ENTRIES + 50) {
            entries.insert(
                format!("g_{i}"),
                ArtEntry {
                    game_name: format!("Jogo {i}"),
                    status: "pending".into(),
                    updated_ms: i as u64,
                    ..Default::default()
                },
            );
        }
        prune_entries(&mut entries);
        assert_eq!(entries.len(), MAX_ENTRIES);
        // Saíram os pendentes mais velhos.
        assert!(!entries.contains_key("g_0"));
        assert!(entries.contains_key(&format!("g_{}", MAX_ENTRIES + 49)));
    }

    #[test]
    fn fila_nao_congela_com_relogio_do_pc_voltando() {
        let now = 1_800_000_000_000u64;
        let failed = ArtEntry {
            status: "failed".into(),
            // Backoff gravado antes de o relógio voltar 1 dia.
            retry_after_ms: now + 24 * 3600 * 1000,
            ..Default::default()
        };
        assert!(entry_due(&failed, now, false));
        let failed_normal = ArtEntry {
            status: "failed".into(),
            retry_after_ms: now + 3600 * 1000,
            ..Default::default()
        };
        assert!(!entry_due(&failed_normal, now, false));
        let none_future = ArtEntry {
            status: "none".into(),
            updated_ms: now + 24 * 3600 * 1000,
            tried_sgdb: true,
            ..Default::default()
        };
        assert!(entry_due(&none_future, now, true));
        let none_recent = ArtEntry {
            status: "none".into(),
            updated_ms: now - 3600 * 1000,
            tried_sgdb: true,
            ..Default::default()
        };
        assert!(!entry_due(&none_recent, now, true));
    }

    #[test]
    fn thumb_pendente_validada() {
        use base64::Engine;
        // JPEG de verdade (gerado pela miniatura) passa; lixo,
        // gigante e dimensões declaradas enormes, não.
        let mut img = image::RgbaImage::new(90, 128);
        for pixel in img.pixels_mut() {
            *pixel = image::Rgba([10, 20, 30, 255]);
        }
        let mut jpeg: Vec<u8> = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&jpeg);
        assert!(valid_thumb_b64(&b64));
        assert!(!valid_thumb_b64("bmFvIGUganBlZw=="));
        assert!(!valid_thumb_b64(&"A".repeat(80_000)));
        assert!(!valid_thumb_b64(""));
    }
}
