#!/usr/bin/env python3
"""Sherlock: varre o projeto Windows atrás de segredo antes de qualquer
push público. Falha (exit 1) se achar padrão de credencial.

Permitido (identificação pública, documentado): a apiKey do Firebase
(projeto tomadasmart-17db0, a mesma do APK) e o project id.
Proibido: chaves Tuya, código de sincronização, tokens, client_secret
embutido, chave privada do updater, token do GitHub.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SKIP_DIRS = {"node_modules", "target", ".git", "gen"}
SKIP_SUFFIXES = {".png", ".ico", ".lock"}
# A apiKey pública do Firebase é a única exceção, e só no lib.rs.
ALLOWED_FIREBASE_KEY_FILE = "src-tauri/src/lib.rs"

PATTERNS = [
    ("token GitHub", re.compile(r"\b(ghp|github_pat)_[A-Za-z0-9_]{20,}\b")),
    ("chave privada", re.compile(r"-----BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY-----")),
    ("chave privada minisign/updater", re.compile(
        r"(?i)(untrusted comment: minisign (encrypted )?secret key|"
        r"TAURI_SIGNING_PRIVATE_KEY(_PASSWORD)?\s*[:=]\s*[\"'][^\"']{8,}[\"'])")),
    ("client_secret embutido", re.compile(r"GOCSPX-[A-Za-z0-9_-]{10,}")),
    ("access secret Tuya (rótulo+valor)", re.compile(
        r"(?i)(access[_ ]?secret|tuya[_ ]?secret)\s*[:=]\s*[\"'][^\"']{8,}[\"']")),
    ("syncCode com valor", re.compile(r"syncCode\s*[:=]\s*[\"'][A-Za-z0-9]{16,}[\"']")),
    ("refresh/access token com valor", re.compile(
        r"(?i)(refresh_token|access_token)\s*[:=]\s*[\"'][A-Za-z0-9._-]{20,}[\"']")),
    ("apiKey fora do lugar permitido", re.compile(r"AIza[0-9A-Za-z_-]{30,}")),
]

failures = []
for path in sorted(ROOT.rglob("*")):
    if any(part in SKIP_DIRS for part in path.parts):
        continue
    if not path.is_file() or path.suffix in SKIP_SUFFIXES:
        continue
    if path.resolve() == pathlib.Path(__file__).resolve():
        continue
    try:
        text = path.read_text(encoding="utf-8", errors="strict")
    except (UnicodeDecodeError, OSError):
        continue
    # as_posix: no Windows str() usa "\" e a exceção do lib.rs nunca casaria.
    rel = path.relative_to(ROOT).as_posix()
    for name, pattern in PATTERNS:
        for match in pattern.finditer(text):
            if name.startswith("apiKey") and rel == ALLOWED_FIREBASE_KEY_FILE:
                continue  # identificação pública documentada
            line = text[: match.start()].count("\n") + 1
            failures.append(f"{rel}:{line} — {name}")

if failures:
    print("VAZAMENTO SUSPEITO (Sherlock barrou):")
    print("\n".join(failures))
    sys.exit(1)
print("leak-scan: nenhum segredo encontrado "
      "(apiKey pública do Firebase só no lib.rs, documentada).")
