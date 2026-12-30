# Processo de lançamento combinado — Android + Windows + Linux

Decisão do Nycollas (25/12/2026): os dois aplicativos saem **juntos, na
mesma versão e com as mesmas notas**, sempre respeitando os parâmetros
de cada plataforma. O Windows entra no mesmo GitHub
(`niscofer/tomadasmart-releases`): instalador como asset da mesma
release, README/CHANGELOG públicos apresentando os dois apps e
código-fonte do Tauri no repositório (sem segredo — Sherlock confere).

## Assets de cada release vX.Y

| Asset | Plataforma | Como nasce |
|---|---|---|
| `TomadaSmart-vX.Y.apk` | Android | build manual + caça-bugs + emulador (regra da casa) |
| `latest.json` | Android | manifesto do atualizador interno do Android (formato atual, não muda) |
| `TomadaSmart-Windows-vX.Y-setup.exe` | Windows | GitHub Actions `windows-latest` (NSIS, sem assinatura) |
| `TomadaSmart-Windows-vX.Y.msi` | Windows | idem (alternativa; update interno é NSIS) |
| `SHA256SUMS-windows.txt` | Windows | gerado na CI junto dos instaladores |
| `TomadaSmart-Linux-vX.Y.AppImage` | Linux | GitHub Actions `ubuntu-24.04` (update interno do Linux) |
| `TomadaSmart-Linux-vX.Y-amd64.deb` | Linux | idem (alternativa Ubuntu/Debian) |
| `SHA256SUMS-linux.txt` | Linux | gerado na CI junto dos pacotes |

> Por que não um `latest.json` único: o nome já é do manifesto do
> Android e o formato é diferente do updater do Tauri. Misturar os dois
> arriscaria quebrar a atualização do Android já instalada. O fluxo
> assistido da v3.0 não usa manifesto novo: ele lê a release oficial,
> o instalador NSIS e o `SHA256SUMS-windows.txt` da mesma release. Se
> um dia o updater oficial do Tauri for ligado, o manifesto dele será
> `windows-latest.json` na mesma release.

## Passo a passo (Hermes 📦, após aprovação do usuário)

1. **Android**: bump de versão, caça-bugs, emulador com prints, APK +
   `latest.json` prontos (processo atual, sem mudança).
2. **Desktop (Windows + Linux)**: mesma versão em `package.json`, `src-tauri/Cargo.toml` e
   `src-tauri/tauri.conf.json`; `npm test` + `scripts/leak-scan.py`
   verdes; fonte em `windows/` e workflow em
   `.github/workflows/windows-release.yml` no repo de releases.
3. **Notas únicas**: o mesmo texto de novidades/bugs conhecidos serve
   para a release, o `CHANGELOG.md` público e a tela Novidades do
   Android — com um parágrafo por plataforma quando algo só existe numa
   delas (ex.: "novo: painel para Windows com cofre de chaves").
4. Publicar a release `vX.Y` com APK + `latest.json` (helper
   `github_releases.py`, como hoje).
5. Rodar **Actions → Desktop (Windows + Linux, Tauri)** com a mesma tag e
   "anexar à release" marcado: a CI compila no Windows e no Ubuntu de
   verdade, gera os SHA-256 e anexa `.exe`/`.msi` + AppImage/`.deb` à
   **mesma** release (job `publish-desktop` só roda se os dois builds
   passarem).
6. Atualizar `README.md` + `CHANGELOG.md` públicos (dois apps, como
   instalar cada um, aviso SmartScreen) e conferir publicamente sem
   token: assets, tamanhos e SHA-256.
7. Avisar o usuário: **todos atualizam dentro do app**. Conferir que a
   release tem o NSIS + `SHA256SUMS-windows.txt` (linha exata do `.exe`)
   e o AppImage + `SHA256SUMS-linux.txt` (linha exata do `.AppImage`);
   sem o par da plataforma, o app daquela plataforma avisa e não
   oferece instalação — e nunca oferece o pacote do outro sistema.

## Build: por que Actions, e o limite honesto

Tauri para Windows precisa de MSVC + WebView2 + NSIS/WiX. Cross-compile
deste Linux não é caminho suportado (MSI é Windows-only; NSIS via
cargo-xwin é experimental). Como o repositório é público, o GitHub
Actions `windows-latest` + `ubuntu-24.04` é gratuito e é o caminho
oficial dos dois — com os secrets OAuth, que um build local sem eles
não tem (login desabilitado com aviso). Ninguém deve fingir pacote
pronto sem a CI ter rodado verde e o smoke test real ter passado
(instalar, logar, ver o painel, bandeja, iniciar com o sistema).

## Atualização dentro do app desktop (v3.0 Windows, v3.1 Linux; fluxo assistido)

Decisão Volt + Sherlock (26/12/2026), a pedido do dono: atualizar
direto pelo app Windows, sem prender a v3.0 a um segredo novo.

Como funciona:

1. Ao abrir e em Ajustes → Procurar atualização, o Rust consulta a
   última release pública de `niscofer/tomadasmart-releases`.
2. Só versão estritamente maior que a instalada é oferecida (sem
   downgrade). A tela mostra versão, tamanho, data e as mesmas notas
   da release combinada.
3. Nada baixa sem confirmação explícita (dois toques: baixar/instalar
   e confirmar). A UI nunca fornece URL: fonte, nomes de asset e
   endereços esperados são fixos e conferidos no Rust.
4. No clique de instalar, a release é reconferida. Se mudou desde a
   tela de novidades, para e pede nova confirmação.
5. Baixa o `SHA256SUMS` e o pacote **da própria plataforma** da mesma
   release (Windows: NSIS; Linux: AppImage), com redirects só para
   hosts oficiais do GitHub, teto de tamanho e progresso na tela.
   Confere id/digest dos assets na API, tamanho exato e SHA-256;
   reconfere a release depois do download e relê/re-hasheia o arquivo
   do disco antes de instalar. Divergência apaga o temporário e não
   instala. Asset da outra plataforma não é oferecido (teste no Rust).
6. Windows: abre o instalador conferido **com `/UPDATE`** e fecha o
   app para o NSIS substituir os arquivos (SmartScreen pode avisar).
   Sem `/UPDATE`, o template NSIS do Tauri pede desinstalar a versão
   antiga e o desinstalador apaga os dados do app — foi a causa de
   tema/toggles/histórico sumirem ao atualizar. `/P`/`/S` não são
   usados (instalador visível, com tela final) e `/DELETEAPPDATA`
   nunca. Não existe `deleteAppDataOnUninstall` no Tauri (é campo
   do electron-builder; `NsisConfig` tem `deny_unknown_fields` e o
   build quebraria) — a garantia equivalente é `/UPDATE` +
   configurações/cache em arquivo local + restauração pela conta. Linux: rodando
   como AppImage, troca o arquivo atual pelo conferido e fecha
   (reabrir pega a versão nova); instalado via .deb, salva o AppImage
   conferido em `~/Downloads` e avisa na tela.

Limite honesto: SHA-256 publicado na mesma release prova integridade
contra corrupção/troca isolada do asset, mas não autentica o publicador
se a conta do GitHub for comprometida (instalador e hash poderiam ser
trocados juntos). É o mesmo modelo de confiança do download manual
oficial, sem piorá-lo.

### Evolução: updater oficial do Tauri

O updater oficial verifica assinatura minisign com chave pública
embutida e é o desenho mais forte. Ele exige gerar um par de chaves
uma única vez, embutir a pública no `tauri.conf.json`, guardar a
privada **só** como secret da CI (`TAURI_SIGNING_PRIVATE_KEY` +
senha, se houver), gerar artefatos `.sig` e publicar
`windows-latest.json` na mesma release. Perder a chave privada =
instalações existentes nunca mais auto-atualizam pelo canal oficial;
vazá-la = terceiros podem assinar update malicioso. Por isso a chave
não é gerada de passagem nem guardada no repositório/chat: entra
quando o dono aprovar a custódia e cadastrar o secret. A migração
exige uma instalação manual/assistida da primeira versão com a chave
pública; daí em diante o canal oficial assume. A assinatura do
updater **não** remove o aviso do SmartScreen (isso seria certificado
Authenticode pago, fora do escopo de app pessoal).
