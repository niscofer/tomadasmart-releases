#!/usr/bin/env python3
"""Sherlock: varre o projeto desktop (Windows + Linux) atrás de segredo
antes de qualquer push público. Falha (exit 1) se achar padrão de
credencial.

Permitido (identificação pública, documentado): a apiKey do Firebase
(projeto tomadasmart-17db0, a mesma do APK) e o project id.
Proibido: chaves Tuya, código de sincronização, tokens, client_secret
embutido, chave privada do updater, token do GitHub.

Artefato binário dentro da árvore do fonte também barra: um
AppImage/.deb/.exe commitado pode embutir segredo e a varredura de
texto passaria batido por ele. Binário só como asset da release.

Modo artefato (conferir o binário antes de publicar):
    python3 scripts/leak-scan.py --artifact TomadaSmart-Linux-vX.Y.AppImage
Varre os bytes atrás do que NUNCA pode estar no artefato (token do
GitHub, chave privada, webhook, rótulos de chave Tuya/syncCode com
valor). O client_id/client_secret do OAuth Desktop e a apiKey do
Firebase VÃO embutidos por desenho (cliente desktop não guarda
segredo; ver docs/SEGURANCA.md) e não são falha aqui — mas a
presença deles é avisada para ninguém estranhar no `strings`.
Limite honesto: AppImage/.deb são comprimidos (squashfs/data.tar),
então a varredura de bytes pega vazamento em claro/metadado, não
prova ausência dentro do payload comprimido — a garantia real é a
varredura do fonte + só os secrets OAuth entrarem no build.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SKIP_DIRS = {"node_modules", "target", ".git", "gen", "dist"}
SKIP_SUFFIXES = {".png", ".ico", ".lock"}
BINARY_SUFFIXES = {".appimage", ".deb", ".exe", ".msi", ".apk", ".dll", ".so", ".dylib"}
SECRET_FILENAMES = re.compile(
    r"(?i)^(\.env(\..*)?|oauth-client.*\.json|client_secret.*\.json|.*\.pem|.*\.key)$")
# A apiKey pública do Firebase é a única exceção, e só no lib.rs.
ALLOWED_FIREBASE_KEY_FILE = "src-tauri/src/lib.rs"

PATTERNS = [
    ("token GitHub", re.compile(r"\b(ghp|github_pat)_[A-Za-z0-9_]{20,}\b")),
    ("chave privada", re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
    ("chave privada minisign/updater", re.compile(
        r"(?i)(untrusted comment: minisign (encrypted )?secret key|"
        r"TAURI_SIGNING_PRIVATE_KEY(_PASSWORD)?\s*[:=]\s*[\"'][^\"']{8,}[\"'])")),
    ("client_secret embutido", re.compile(r"GOCSPX-[A-Za-z0-9_-]{10,}")),
    ("client_id OAuth embutido (vai por secret da CI, não no fonte)",
     re.compile(r"\b\d{6,}-[A-Za-z0-9_-]{10,}\.apps\.googleusercontent\.com\b")),
    ("access secret Tuya (rótulo+valor)", re.compile(
        r"(?i)(access[_ ]?secret|tuya[_ ]?secret)\s*[:=]\s*[\"'][^\"']{8,}[\"']")),
    ("syncCode com valor", re.compile(r"syncCode\s*[:=]\s*[\"'][A-Za-z0-9]{16,}[\"']")),
    ("refresh/access token com valor", re.compile(
        r"(?i)(refresh_token|access_token)\s*[:=]\s*[\"'][A-Za-z0-9._-]{20,}[\"']")),
    ("JWT embutido", re.compile(r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b")),
    ("apiKey fora do lugar permitido", re.compile(r"AIza[0-9A-Za-z_-]{30,}")),
    ("webhook Discord com token", re.compile(
        r"https://(?:discord\.com|discordapp\.com)/api/webhooks/\d{10,}/[A-Za-z0-9._-]{20,}")),
    ("token de bot Telegram", re.compile(r"\b\d{8,12}:[A-Za-z0-9_-]{30,}\b")),
]

# No artefato, estes padrões são falha. GOCSPX/apiKey/client_id são
# esperados (desenho do cliente desktop) e só geram aviso.
ARTIFACT_FAIL = [
    ("token GitHub", re.compile(rb"\b(ghp|github_pat)_[A-Za-z0-9_]{20,}\b")),
    ("chave privada", re.compile(rb"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
    ("chave privada minisign/updater",
     re.compile(rb"(?i)untrusted comment: minisign (encrypted )?secret key")),
    ("webhook Discord com token", re.compile(
        rb"https://(?:discord\.com|discordapp\.com)/api/webhooks/\d{10,}/[A-Za-z0-9._-]{20,}")),
    ("token de bot Telegram", re.compile(rb"\b\d{8,12}:[A-Za-z0-9_-]{30,}\b")),
    ("JWT embutido", re.compile(
        rb"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b")),
]
ARTIFACT_NOTE = [
    ("client_secret OAuth Desktop (esperado no binário; não é confidencial)",
     re.compile(rb"GOCSPX-[A-Za-z0-9_-]{10,}")),
    ("apiKey pública do Firebase (esperada)",
     re.compile(rb"AIza[0-9A-Za-z_-]{30,}")),
    ("client_id OAuth Desktop (esperado)",
     re.compile(rb"\b\d{6,}-[A-Za-z0-9_-]{10,}\.apps\.googleusercontent\.com\b")),
]


def scan_artifact(path: pathlib.Path) -> int:
    data = path.read_bytes()
    failures = [name for name, pattern in ARTIFACT_FAIL if pattern.search(data)]
    notes = [name for name, pattern in ARTIFACT_NOTE if pattern.search(data)]
    for note in notes:
        print(f"leak-scan artefato: presente — {note}")
    if failures:
        print(f"VAZAMENTO SUSPEITO no artefato {path.name} (Sherlock barrou):")
        print("\n".join(failures))
        return 1
    print(f"leak-scan artefato: {path.name} sem segredo proibido "
          f"({len(data)} bytes varridos).")
    return 0


def scan_tree() -> int:
    failures = []
    for path in sorted(ROOT.rglob("*")):
        if any(part in SKIP_DIRS for part in path.parts):
            continue
        if not path.is_file():
            continue
        rel = path.relative_to(ROOT).as_posix()
        if path.suffix.lower() in BINARY_SUFFIXES:
            failures.append(
                f"{rel} — artefato binário na árvore do fonte "
                "(pode embutir segredo; publique só como asset da release)")
            continue
        if SECRET_FILENAMES.match(path.name) and path.name != ".env.example":
            failures.append(f"{rel} — arquivo de segredo na árvore do fonte")
            continue
        if path.suffix in SKIP_SUFFIXES:
            continue
        if path.resolve() == pathlib.Path(__file__).resolve():
            continue
        try:
            text = path.read_text(encoding="utf-8", errors="strict")
        except (UnicodeDecodeError, OSError):
            continue
        # as_posix: no Windows str() usa "\" e a exceção do lib.rs nunca casaria.
        for name, pattern in PATTERNS:
            for match in pattern.finditer(text):
                if name.startswith("apiKey") and rel == ALLOWED_FIREBASE_KEY_FILE:
                    continue  # identificação pública documentada
                line = text[: match.start()].count("\n") + 1
                failures.append(f"{rel}:{line} — {name}")
    if failures:
        print("VAZAMENTO SUSPEITO (Sherlock barrou):")
        print("\n".join(failures))
        return 1
    print("leak-scan: nenhum segredo encontrado "
          "(apiKey pública do Firebase só no lib.rs, documentada).")
    return 0


if __name__ == "__main__":
    args = sys.argv[1:]
    if args[:1] == ["--artifact"] and len(args) == 2:
        sys.exit(scan_artifact(pathlib.Path(args[1])))
    if args:
        print("uso: leak-scan.py [--artifact <arquivo>]")
        sys.exit(2)
    sys.exit(scan_tree())
