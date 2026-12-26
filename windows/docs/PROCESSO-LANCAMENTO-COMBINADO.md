# Processo de lançamento combinado — Android + Windows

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
2. **Windows**: mesma versão em `package.json`, `src-tauri/Cargo.toml` e
   `src-tauri/tauri.conf.json`; `npm test` + `scripts/leak-scan.py`
   verdes; fonte em `windows/` e workflow em
   `.github/workflows/windows-release.yml` no repo de releases.
3. **Notas únicas**: o mesmo texto de novidades/bugs conhecidos serve
   para a release, o `CHANGELOG.md` público e a tela Novidades do
   Android — com um parágrafo por plataforma quando algo só existe numa
   delas (ex.: "novo: painel para Windows com cofre de chaves").
4. Publicar a release `vX.Y` com APK + `latest.json` (helper
   `github_releases.py`, como hoje).
5. Rodar **Actions → Windows (instalador Tauri)** com a mesma tag e
   "anexar à release" marcado: a CI compila no Windows de verdade,
   gera SHA-256 e anexa `.exe`/`.msi` à **mesma** release.
6. Atualizar `README.md` + `CHANGELOG.md` públicos (dois apps, como
   instalar cada um, aviso SmartScreen) e conferir publicamente sem
   token: assets, tamanhos e SHA-256.
7. Avisar o usuário: **os dois atualizam dentro do app**. No Windows,
   conferir que a release tem o instalador NSIS e o
   `SHA256SUMS-windows.txt` com a linha exata do `.exe`; sem um dos
   dois, o app avisa e não oferece instalação.

## Build: por que Actions, e o limite honesto

Tauri para Windows precisa de MSVC + WebView2 + NSIS/WiX. Cross-compile
deste Linux não é caminho suportado (MSI é Windows-only; NSIS via
cargo-xwin é experimental). Como o repositório é público, o GitHub
Actions `windows-latest` é gratuito e é o caminho oficial — o
instalador final nasce lá (ou numa máquina Windows), não neste Linux.
Ninguém deve fingir instalador pronto sem a CI ter rodado verde e o
smoke test no PC real ter passado (instalar, logar, ver o painel,
bandeja, iniciar com o Windows).

## Atualização dentro do app Windows (v3.0, fluxo assistido)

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
5. Baixa `SHA256SUMS-windows.txt` e o instalador NSIS da mesma
   release, com redirects só para hosts oficiais do GitHub, teto de
   tamanho e progresso na tela. Confere id/digest dos assets na API,
   tamanho exato e SHA-256; reconfere a release depois do download e
   relê/re-hasheia o arquivo do disco antes de abrir. Divergência
   apaga o temporário e não instala.
6. Abre o instalador conferido e fecha o app para o NSIS substituir os
   arquivos. SmartScreen pode avisar por falta de Authenticode.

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
