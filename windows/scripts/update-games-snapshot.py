#!/usr/bin/env python3
"""Gera o snapshot enxuto de jogos detectáveis (SÓ em desenvolvimento).

Fonte pública: lista de aplicações detectáveis do Discord
(GET https://discord.com/api/v10/applications/detectable, sem login).
O endpoint não é documentado oficialmente, então o app NUNCA o chama
em runtime: ele embarca este snapshot versionado no repositório e a
detecção é 100% local. Rodar à mão de tempos em tempos e commitar o
resultado junto com a data em docs/JOGOS-DETECTAVEIS.md.

O que fica por jogo: nome + executáveis Windows/Linux que não são
launcher, como o Discord os escreve (nome de arquivo, fim de caminho
`pasta/jogo.exe` ou `>nome`) e, quando a fonte traz exatamente um par
(id, icon_hash) para aquele nome, também `discordId` + `iconHash`
(3º/4º item da entrada) — é o ícone público do jogo no CDN do
Discord, usado só como foto de reserva da etiqueta (ver
docs/JOGOS-DETECTAVEIS.md). Nome com mais de um par distinto (dois
jogos homônimos mesclados) fica SEM ícone: foto errada é pior que
nenhuma. O que sai:
- macOS, launchers (`is_launcher`) e entradas sem executável útil;
- nomes pelados genéricos (game.exe, client.exe, runtimes...): eles
  não dizem qual é o jogo — as formas com caminho deles ficam;
- nome pelado reivindicado por mais de um jogo (ambíguo por si só):
  as formas com caminho ficam e o matcher decide pelo caminho;
- duplicatas (mesmo nome de jogo mesclado, executável repetido).

Uso: python3 scripts/update-games-snapshot.py [detectable.json]
Sem argumento baixa da fonte; com argumento lê um arquivo já baixado.
"""
import json
import re
import subprocess
import sys
from collections import Counter, defaultdict
from datetime import date
from pathlib import Path

URL = "https://discord.com/api/v10/applications/detectable"
OUT = Path(__file__).resolve().parent.parent / "src-tauri" / "data" / "games-snapshot.json"

GENERIC = {
    "game.exe", "client.exe", "launcher.exe", "start.exe", "play.exe",
    "run.exe", "main.exe", "app.exe", "engine.exe", "autorun.exe",
    "setup.exe", "install.exe", "update.exe", "updater.exe",
    "javaw.exe", "java.exe", "java", "python.exe", "pythonw.exe",
    "python", "node.exe", "node", "electron.exe", "electron",
    "nw.exe", "nw", "love.exe", "love", "dosbox.exe", "dosbox",
    "scummvm.exe", "scummvm", "mono", "wine", "explorer.exe",
    "cmd.exe", "conhost.exe", "steam.exe", "unitycrashhandler64.exe",
    "unitycrashhandler32.exe", "crashreportclient.exe",
    "crashpad_handler.exe", "supporttool.exe", "configurator.exe",
    "unins000.exe", "dxsetup.exe", "vcredist_x64.exe",
    "vcredist_x86.exe", "easyanticheat.exe", "easyanticheat_eos.exe",
    "beservice.exe", "battleye.exe", "start_protected_game.exe",
    "shipping.exe", "win64-shipping.exe", "win32-shipping.exe",
    "ue4game.exe", "ue5game.exe", "unrealgame.exe", "cefsubprocess.exe",
    "renderdoc.exe", "x64dbg.exe",
}
# Não são jogos ou rodam ao lado de um e esconderiam o jogo de verdade.
NOT_GAMES = {"Lossless Scaling", "Driver Booster 5 for Steam",
             "Discord Bot Maker"}
# Instalador/desinstalador/configurador/ajudante não é o jogo rodando:
# etiquetar "DayZ" porque o desinstalador abriu é falso positivo.
# Espelha a defesa do matcher (games.rs) para snapshot antigo.
HELPER_BASENAME = re.compile(
    r"(setup|installer|uninstaller|uninstall|redist|vcredist|dxsetup"
    r"|configurator|supporttool|crashreport|crashpad|installermessage"
    r"|easyanticheat.*setup|epiconlineservicesinstaller)")
# Pasta que não identifica jogo: genérico só com pasta assim
# (windows/game.exe, bin/nw.exe) casa qualquer instalação.
GENERIC_FOLDERS = {
    "bin", "bin32", "bin64", "win32", "win64", "windows", "x64",
    "x86", "game", "games", "data", "content", "release", "debug",
    "build", "dist", "app", "client", "launcher", "engine",
    "system", "system32", "program files", "steamapps", "common",
    "binaries", "shipping", "pc", "desktop", "linux", "macos",
    "www", "html5", "nwjs", "electron", "resources", "dosbox",
}


def useful_entry(entry: str) -> bool:
    bare = entry.lstrip(">")
    basename = bare.rsplit("/", 1)[-1]
    if HELPER_BASENAME.search(basename):
        return False
    if "/" in bare and basename in GENERIC:
        folders = bare.split("/")[:-1]
        if not any(f and f not in GENERIC_FOLDERS for f in folders):
            return False
    return True


def normalize(raw: str) -> str:
    return raw.strip().replace("\\", "/").lower()


def main() -> int:
    if len(sys.argv) > 1:
        apps = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    else:
        # curl em vez de urllib: respeita proxy do ambiente de dev.
        raw = subprocess.run(
            ["curl", "--fail", "--silent", "--show-error", "--compressed",
             "--max-time", "120", "-A", "tomadasmart-games-snapshot-dev",
             URL],
            check=True, capture_output=True).stdout
        apps = json.loads(raw.decode("utf-8"))
    if not isinstance(apps, list) or len(apps) < 1000:
        raise SystemExit(f"resposta inesperada da fonte: {str(apps)[:200]}")

    # nome do jogo -> conjunto de executáveis normalizados
    games: dict[str, set[str]] = defaultdict(set)
    # nome -> pares (id, icon_hash) distintos na fonte
    art: dict[str, set[tuple[str, str]]] = defaultdict(set)
    for app in apps:
        name = (app.get("name") or "").strip()
        if not name or name in NOT_GAMES:
            continue
        discord_id = str(app.get("id") or "")
        icon_hash = str(app.get("icon_hash") or "")
        if discord_id.isdigit() and re.fullmatch(r"[0-9a-f]{32}", icon_hash):
            art[name].add((discord_id, icon_hash))
        for exe in app.get("executables") or []:
            if exe.get("is_launcher"):
                continue
            if exe.get("os") not in ("win32", "linux"):
                continue
            entry = normalize(exe.get("name") or "")
            if not entry:
                continue
            games[name].add(entry)

    # Nome pelado (sem pasta, sem ">") reivindicado por >1 jogo é
    # ambíguo sozinho: sai; a forma com caminho do mesmo jogo fica.
    bare_owners: Counter[str] = Counter()
    for exes in games.values():
        for entry in exes:
            if "/" not in entry and not entry.startswith(">"):
                bare_owners[entry] += 1

    kept = []
    for name in sorted(games, key=str.lower):
        exes = []
        for entry in sorted(games[name]):
            bare = entry.lstrip(">")
            if not useful_entry(entry):
                continue
            if "/" not in entry:
                if bare in GENERIC:
                    continue
                if not entry.startswith(">") and bare_owners[entry] > 1:
                    continue
            exes.append(entry)
        if exes:
            entry = [name, exes]
            pairs = art.get(name) or set()
            if len(pairs) == 1:
                (discord_id, icon_hash), = pairs
                entry.extend([discord_id, icon_hash])
            kept.append(entry)

    snapshot = {
        "version": 2,
        "generated": date.today().isoformat(),
        "source": "Discord detectable applications (public list), "
                  "snapshot gerado em desenvolvimento; o app não "
                  "chama a fonte em runtime",
        "games": kept,
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(snapshot, ensure_ascii=False,
                              separators=(",", ":")) + "\n",
                   encoding="utf-8")
    total_exes = sum(len(g[1]) for g in kept)
    with_icon = sum(1 for g in kept if len(g) > 2)
    print(f"{OUT}: {len(kept)} jogos, {total_exes} executáveis, "
          f"{with_icon} com ícone Discord, "
          f"{OUT.stat().st_size} bytes (fonte: {len(apps)} aplicações)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
