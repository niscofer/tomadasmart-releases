# TomadaSmart no Linux (v3.1, mesmo código Tauri do Windows)

Mesmo app, mesma versão e notas do Android/Windows, entrando na mesma
release. Pacotes da release:

- `TomadaSmart-Linux-v3.1.AppImage` — portátil, é o pacote que o
  **update dentro do app** usa no Linux.
- `TomadaSmart-Linux-v3.1-amd64.deb` — para Ubuntu/Debian (amd64).
- `SHA256SUMS-linux.txt` — SHA-256 dos dois; o app confere o AppImage
  contra ele (e contra o digest da API do GitHub) antes de instalar.

## Rodar

AppImage:

```sh
chmod +x TomadaSmart-Linux-v3.1.AppImage
./TomadaSmart-Linux-v3.1.AppImage
```

AppImage precisa de FUSE 2 para montar (no Ubuntu 24.04:
`sudo apt install libfuse2t64`). Sem FUSE, dá para extrair e rodar:
`./TomadaSmart-Linux-v3.1.AppImage --appimage-extract-and-run`.

.deb:

```sh
sudo apt install ./TomadaSmart-Linux-v3.1-amd64.deb
```

As dependências (webkit2gtk 4.1, GTK 3, ayatana-appindicator, rsvg)
vão declaradas no pacote; o apt resolve.

## O que muda em relação ao Windows (honesto)

- **Sessão do Google**: fica no **Secret Service** do Linux (GNOME
  Keyring ou KWallet), via crate `keyring` — equivalente ao Windows
  Credential Manager. Sem um provedor de Secret Service ativo, o
  login não consegue guardar a sessão e o app mostra o erro na tela
  (não guarda token em arquivo). Instale/ative `gnome-keyring` (GNOME)
  ou o KWallet (KDE).
- **Windows Hello não existe no Linux**: a opção de lembrar a senha do
  cofre fica escondida e nada é guardado por ela; o cofre de chaves
  abre **só com a senha** digitada (o caminho forte nos dois sistemas).
- **Update dentro do app**: procura na mesma release, mas só o asset
  Linux (`TomadaSmart-Linux-vX.Y.AppImage` + `SHA256SUMS-linux.txt`) —
  **nunca** o instalador Windows. Rodando como AppImage, troca o
  arquivo atual pelo novo conferido e fecha (abra de novo). Instalado
  via .deb, salva o AppImage conferido em `~/Downloads` e avisa; o
  .deb novo se instala manualmente pela página da release.
- **Bandeja**: depende de indicador no ambiente (libayatana-
  appindicator); sem isso o app abre normal, só sem ícone na bandeja.
  Iniciar com o sistema cria o `.desktop` de autostart do usuário.
- **Login Google**: mesmo cliente OAuth "Desktop app" do Windows,
  injetado no build da CI pelos secrets. Build local sem os secrets
  abre com a demonstração e o login desabilitado com aviso na tela —
  não é o artefato de release.

## Compilar localmente (Ubuntu 24.04)

```sh
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf \
  libdbus-1-dev
# Rust stable (rustup) + Node 22+
npm install
npm test
cargo test --manifest-path src-tauri/Cargo.toml
APPIMAGE_EXTRACT_AND_RUN=1 npm run tauri build -- --bundles appimage,deb
```

Saída em `src-tauri/target/release/bundle/{appimage,deb}/`. A config
Linux vive em `src-tauri/tauri.linux.conf.json` (targets, dependências
do .deb, textos); a do Windows continua em `tauri.conf.json`.
O caminho oficial de release é o job `build-linux` (ubuntu-24.04) do
workflow `.github/workflows/windows-release.yml`, que compila da tag
com os secrets OAuth e anexa os assets Linux à mesma release.
