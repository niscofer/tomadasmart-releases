# TomadaSmart para Windows — v3.0 (Tauri)

Companheiro de PC do app Android TomadaSmart, lançado **junto** com ele:
mesma versão (v3.0), mesmas notas, mesma release no GitHub
(`niscofer/tomadasmart-releases`), respeitando os parâmetros de cada
plataforma.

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
- **Não é tempo real.** A potência é a da última sincronização do celular
  (cinza e rotulada quando velha). Dia sem coleta aparece como
  "sem coleta", nunca como zero.
- Login Google no **navegador do sistema** (OAuth + PKCE, redirect
  loopback), sessão no **Windows Credential Manager**, tokens nunca no
  frontend. Detalhes em [docs/SEGURANCA.md](docs/SEGURANCA.md).
- Os **mesmos 6 temas do Android** (Floresta Elétrica, Luz do Dia, Céu da
  Manhã, Oceano Profundo, Violeta Neon, Terra Quente) + automático
  claro/escuro do Windows. Frontend HTML/CSS/JS puro, sem framework.
- Bandeja do sistema e iniciar com o Windows **opcionais**. Sem polling
  com a janela oculta/minimizada: atualiza ao voltar o foco e a cada
  5 min com a janela visível.

## Instalar (usuário)

1. Na release da versão, baixe `TomadaSmart-Windows-v3.0-setup.exe`
   (o `.msi` é alternativa; a atualização interna usa o NSIS, então prefira o setup.exe).
2. O instalador **não é assinado** — é um app pessoal, decisão do dono.
   O Windows SmartScreen pode avisar: **Mais informações → Executar
   assim mesmo**, só se você baixou da página oficial do projeto.
3. Abra, entre com a **mesma conta Google** do Android e pronto. Se o
   painel vier vazio, sincronize antes no celular
   (Ajustes → Conta Google).

Atualização **direto neste app**: ao abrir e em Ajustes → Procurar
atualização, ele consulta a mesma release oficial do Android, mostra as
novidades e, com a sua confirmação, baixa o instalador Windows,
confere tamanho e SHA-256 publicados e só então abre o instalador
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

Compilar o instalador de verdade exige **Windows** (MSVC + WebView2 +
NSIS/WiX): neste Linux não há cross-compile suportado do Tauri para
Windows. O caminho oficial é o GitHub Actions (`windows-latest`, grátis
em repo público) — workflow pronto em
`.github/workflows/windows-release.yml`, para a raiz do repo de releases
com o fonte em `windows/`. Processo completo em
[docs/PROCESSO-LANCAMENTO-COMBINADO.md](docs/PROCESSO-LANCAMENTO-COMBINADO.md).

## Estrutura

```
src/            frontend puro (index.html, styles.css, app.js, logic.js)
src-tauri/      núcleo Rust: login PKCE, cofre, Firestore só-leitura, bandeja
tests/          testes da lógica (Node, sem dependência)
scripts/        leak-scan do Sherlock
docs/           segurança, login Google, processo de lançamento combinado
github/         rascunhos do README/CHANGELOG públicos (dois apps)
.github/        workflow do instalador (vai p/ a raiz do repo de releases)
```
