# TomadaSmart desktop — Windows + Linux v3.3 (30/12/2026, Tauri)

Companheiro de computador do app Android TomadaSmart, lançado **junto**
com ele: mesma versão (v3.3), mesmas notas, mesma release no GitHub
(`niscofer/tomadasmart-releases`), respeitando os parâmetros de cada
plataforma (Windows: NSIS/MSI; Linux: AppImage/.deb — ver
[docs/LINUX.md](docs/LINUX.md)).

## O que ele faz — e o que ele não faz

- **Lê** os dados que o celular já sincronizou para a sua conta Google no
  Firestore (projeto `tomadasmart-17db0`): tomadas, última potência
  sincronizada **com a idade sempre visível**, hoje/ciclo, gráficos de
  potência e de consumo por dia, sessões de uso estimadas.
- **Liga/desliga pelo cofre de chaves** (opcional): no celular,
  Ajustes → Cofre de chaves cria um cofre com as chaves da Tuya
  criptografadas com uma senha sua (PBKDF2 600 mil iterações +
  AES-256-GCM), guardado só na sua área privada do Firestore. Neste
  PC, só quem entrar na sua conta Google baixa o cofre — e só abre
  com a senha digitada aqui. Senha e chaves vivem só na memória do
  app, bloqueiam sozinhas em 30 min e somem ao bloquear/sair/fechar.
  Sem conta e sem senha, ninguém comanda. Desligar pede confirmação
  e o comando só é dado como feito após a tomada confirmar.
- **Novidades v3.3**: atualizar no Windows sem perder dados (instalador interno com `/UPDATE`, sem desinstalar nem apagar tema/ajustes/histórico), configurações do desktop sincronizadas com a conta (só campos não secretos), histórico de hoje com cache/união sem apagar dado bom, detector de jogo tolerante a variante trial/repack/executável renomeado (pasta/título local) com Meus jogos, sugestão de 1 toque, diagnóstico do motivo e confirmação em 10 s com watchdog, e correções do caça-bugs final (troca de conta, histórico de hoje completa, pasta de repack, sync sem atropelar edição, cache com lista permitida). Bugs conhecidos: foto errada sem buscar de novo, timer na nuvem Tuya 28841101, validações no PC/celular reais pendentes (atualização preservando dados, Split Fiction de repack etiquetando, RAM da bandeja, foto no Samsung, widgets no launcher).
- **Mensagens/cota/automações (v3.1)**: mostra snapshot seguro do celular com mensagens recentes, não perturbe, cota Tuya contada no celular, Away configurado, webhooks ligados/desligados e timers na nuvem — sem SSID, URL, token, chat, Device ID ou chaves. Configurar continua no celular.
- **Não é tempo real.** A potência é a da última sincronização do celular
  (cinza e rotulada quando velha). Dia sem coleta aparece como
  "sem coleta", nunca como zero.
- **Atualizar não apaga seus dados.** Tema, tema automático,
  fechar-para-bandeja, bloquear o cofre ao ocultar e os toggles do
  detector/foto de jogo ficam em `desktop-settings.json` na pasta de
  dados do app (não mais só no localStorage do WebView) e sincronizam
  — só essas opções, nenhum segredo — para
  `users/{uid}/desktopSettings/app` na sua conta: ao entrar, vale o
  mais novo. O último dashboard bom (histórico de hoje incluído)
  fica em cache local amarrado à conta, rotulado com a idade
  original: leitura nova vazia ou offline não apaga o que já estava
  na tela, e sair da conta apaga o cache. No Windows, a atualização
  interna abre o instalador NSIS com `/UPDATE` (modo que preserva
  os dados do app e não pede desinstalar; sem `/P`/`/S` para o
  instalador continuar visível). Desinstalar manualmente marcando
  apagar os dados apaga o que está local, mas histórico e
  configurações sincronizadas voltam ao entrar na conta.
- Login Google no **navegador do sistema** (OAuth + PKCE, redirect
  loopback), sessão no cofre do sistema (**Windows Credential
  Manager**; no Linux, **Secret Service** — GNOME Keyring/KWallet),
  tokens nunca no frontend. Windows Hello é só Windows; no Linux o
  cofre abre só com a senha. Detalhes em
  [docs/SEGURANCA.md](docs/SEGURANCA.md) e [docs/LINUX.md](docs/LINUX.md).
- Os **mesmos 6 temas do Android** (Floresta Elétrica, Luz do Dia, Céu da
  Manhã, Oceano Profundo, Violeta Neon, Terra Quente) + automático
  claro/escuro do sistema. Frontend HTML/CSS/JS puro, sem framework.
- Bandeja do sistema e iniciar com o sistema **opcionais** (no Linux a
  bandeja depende de indicador no ambiente; sem ele, abre sem ícone). Fechar
  para a bandeja **destrói a janela/WebView** (não fica escondido consumindo
  RAM) e bloqueia o cofre; clicar no ícone recria a janela. Sem polling
  com a janela minimizada: atualiza ao voltar o foco e a cada
  30 s com a janela visível.
- **Etiquetar sessões com o jogo (opt-in, desligado por padrão)**: detecta
  localmente o jogo em execução cruzando o executável com um snapshot de
  jogos embarcado no app e sincroniza só nome do jogo + início/fim para a
  área privada do dono — a lista de processos nunca sai do PC e nada é
  lido do Discord. O Android etiqueta a sessão e compara média/custo por
  hora por jogo. **Foto do jogo** junto da etiqueta (toggle próprio):
  capa local do Steam → SteamGridDB com a chave pessoal do dono
  (opcional, guardada só no cofre do sistema deste PC) → ícone público
  do Discord → 🎮; só uma miniatura de até 128 px sincroniza, uma vez
  por jogo. Detalhes e portão de RAM em
  [docs/JOGOS-DETECTAVEIS.md](docs/JOGOS-DETECTAVEIS.md).

## Instalar (usuário)

1. Na release da versão, baixe o pacote do seu sistema:
   Windows `TomadaSmart-Windows-v3.3-setup.exe` (o `.msi` é alternativa;
   a atualização interna usa o NSIS, então prefira o setup.exe) ou
   Linux `TomadaSmart-Linux-v3.3.AppImage` (portátil; é o que o update
   interno usa) / `TomadaSmart-Linux-v3.3-amd64.deb`. Linux: ver
   [docs/LINUX.md](docs/LINUX.md).
2. O instalador **não é assinado** — é um app pessoal, decisão do dono.
   O Windows SmartScreen pode avisar: **Mais informações → Executar
   assim mesmo**, só se você baixou da página oficial do projeto.
3. Abra, entre com a **mesma conta Google** do Android e pronto. Se o
   painel vier vazio, sincronize antes no celular
   (Ajustes → Conta Google).

Atualização **direto neste app**: ao abrir e em Ajustes → Procurar
atualização, ele consulta a mesma release oficial do Android, mostra as
novidades e, com a sua confirmação, baixa o pacote **da sua plataforma**
(Windows: setup.exe; Linux: AppImage — nunca o instalador do outro
sistema), confere tamanho e SHA-256 publicados e só então instala
(o app fecha para a instalação continuar). Só versão maior é oferecida.
O SHA-256 prova integridade do arquivo; ele não substitui assinatura
Authenticode nem a assinatura minisign do updater oficial do Tauri —
a confiança de origem é HTTPS + repositório oficial, igual ao download
manual. O updater oficial fica como evolução quando o dono gerar o par
de chaves e guardar a privada só como secret da CI. Processo em
[docs/PROCESSO-LANCAMENTO-COMBINADO.md](docs/PROCESSO-LANCAMENTO-COMBINADO.md).

## Pré-requisito único do dono (login Google)

O login precisa de um cliente OAuth **"Desktop app"** no projeto Google
do Firebase, injetado no build por secret da CI — não fica no código
público. Passo a passo em
[docs/CONFIGURAR-LOGIN-GOOGLE.md](docs/CONFIGURAR-LOGIN-GOOGLE.md).
Sem isso, o app abre e mostra a demonstração rotulada, mas o login fica
desabilitado com o aviso na tela (e a CI se recusa a gerar instalador).

## Desenvolver / compilar

Pré-visualizar o painel (demonstração rotulada, sem login):

```sh
npm run preview   # http://localhost:8765/?demo=1
npm test          # testes da lógica pura
python3 scripts/leak-scan.py   # Sherlock: nenhum segredo no fonte
```

Compilar o instalador Windows exige **Windows** (MSVC + WebView2 +
NSIS/WiX); o Linux compila nativamente (webkit2gtk, ver
[docs/LINUX.md](docs/LINUX.md)). O caminho oficial dos dois é o GitHub
Actions (`windows-latest` + `ubuntu-24.04`, grátis em repo público) —
workflow pronto em `.github/workflows/windows-release.yml`, para a
raiz do repo de releases com o fonte em `windows/`. Processo completo em
[docs/PROCESSO-LANCAMENTO-COMBINADO.md](docs/PROCESSO-LANCAMENTO-COMBINADO.md).

## Estrutura

```
src/            frontend puro (index.html, styles.css, app.js, logic.js)
src-tauri/      núcleo Rust: login PKCE, cofre, Firestore (whitelist), bandeja, configurações/cache locais
tests/          testes da lógica (Node, sem dependência)
scripts/        leak-scan do Sherlock
docs/           segurança, login Google, processo de lançamento combinado
github/         rascunhos do README/CHANGELOG públicos (dois apps)
.github/        workflow do instalador (vai p/ a raiz do repo de releases)
```
