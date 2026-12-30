# Etiquetar sessões com o jogo em execução

Recurso aprovado em 29/12/2026 (etiqueta) + foto do jogo junto
da etiqueta, aprovada também em 29/12/2026, incluindo capa via
SteamGridDB. Implementado no lote da semana e lançado na v3.2
(29/12/2026, lançamento combinado Android + Windows + Linux).

## O que é

Com o opt-in ligado no app desktop (Windows/Linux), o app detecta
localmente qual jogo está em execução e sincroniza **só o nome do
jogo + início/fim** para a área privada do dono no Firebase
(`users/{uid}/gameSessions/{id}`). O Android cruza esses registros
com as sessões de energia medidas, etiqueta a sessão
(🎮 nome + cobertura) e mostra a comparação por jogo: média
kWh/h, custo/h estimado, nº de sessões e total — só sessões em que
o jogo cobre ≥ 60% da sessão e há tempo observado medido.

## Privacidade (desenho)

- **Não lê Discord**: nada de status, Rich Presence ou conta.
- A lista de processos **nunca sai do computador**. O cruzamento é
  local, contra um snapshot embarcado no app.
- Opt-in explícito, **desligado por padrão** (Ajustes do desktop).
  Desligar para a detecção na hora, fecha a sessão aberta e
  descarta o índice da memória.
- Ambíguo (mais de um jogo casa) sobe só os candidatos e o Android
  pergunta com 1 toque; não achado = sem etiqueta. Nunca chute.
- Executável genérico (`game.exe`, `client.exe`, runtimes…) pelado
  nunca etiqueta; só casa com contexto de caminho forte.
- Schema novo cabe nas regras atuais do Firestore: subcoleção de
  `users/{uid}` já é só-dono (`match /{document=**}`). **Nenhuma
  regra nova necessária.** Vale p/ `gameSessions` e `gameArt`.

## Snapshot de jogos

- Fonte pública: lista de aplicações detectáveis do Discord
  (`GET https://discord.com/api/v10/applications/detectable`, sem
  login). O endpoint não é documentado oficialmente, então **o app
  nunca o chama em runtime** — o snapshot é gerado em
  desenvolvimento e versionado no repo.
- Geração: `python3 scripts/update-games-snapshot.py` (rodar à mão
  de tempos em tempos e commitar o resultado + esta data).
- Snapshot atual (v2): regenerado em **29/12/2026** (o arquivo
  carimba `generated: 2026-12-30` pelo relógio UTC da VM de
  desenvolvimento), de 25.894 aplicações da fonte → **10.367
  jogos / 11.090 executáveis / 1.180.074 bytes**
  (`src-tauri/data/games-snapshot.json`: nome + executáveis
  Windows/Linux não-launcher, deduplicado; nomes pelados genéricos
  e nomes pelados reivindicados por mais de um jogo removidos — as
  formas com caminho ficam; instalador/desinstalador/configurador
  e genérico só com pasta genérica (`bin/game.exe`) também fora —
  revisão Sherlock 29/12/2026).
- **Custo do ícone no snapshot (medido)**: a entrada v2 guarda
  também `[discordId, iconHash]` quando a fonte tem exatamente um
  par para aquele nome — **9.918 de 10.367 jogos** (55 nomes com
  mais de um par distinto ficaram sem ícone, p/ não mostrar foto
  de homônimo; 394 sem ícone na fonte). Isso levou o arquivo de
  **616.156 → 1.180.074 bytes (+563.918 B, +91,5%)**, com os
  mesmos jogos/executáveis. O índice residente **não retém**
  id/hash (o parse descarta): a foto relê o snapshot embarcado
  sob demanda, uma vez por jogo novo — RAM da bandeja não paga
  pelo ícone; o custo é tamanho do binário.

## Foto do jogo junto da etiqueta

Toggle **"Mostrar foto do jogo"** nos Ajustes do desktop (ligado
por padrão, mas só age com o opt-in do detector ligado; desligar
para as buscas na hora) e mostrar/esconder no Android (Ajustes ›
Sessões de uso). Ao **confirmar** um jogo — evento raro, fora do
polling — o desktop procura a foto **uma vez por jogo**, nesta
cascata (`src-tauri/src/game_art.rs` + worker em `lib.rs`):

1. **Capa local do Steam** (sem rede): executável→appid pelos
   `steamapps/appmanifest_*.acf` + `libraryfolders.vdf` (o
   executável precisa estar sob `steamapps/common/<installdir>/`
   e exatamente um manifest declarar essa pasta; ambíguo = pula).
   Raiz do Steam: registro `HKCU\Software\Valve\Steam\SteamPath`
   no Windows (+ pastas padrão), `~/.steam/steam`,
   `~/.local/share/Steam` e Flatpak no Linux. Capa no
   `appcache/librarycache` nos três layouts históricos
   (`{appid}_nome`, `{appid}/nome`, `{appid}/{hash}/nome`),
   retrato primeiro (`library_600x900`/`library_capsule`), header
   largo por último. O caminho do executável é contexto **só
   local** (arquivo do detector) e nunca sincroniza.
2. **SteamGridDB API v2** — só com a **chave pessoal do dono**
   colada nos Ajustes do desktop (guia na tela: steamgriddb.com →
   perfil → API). A chave fica no cofre do sistema (Credential
   Manager/Secret Service, entrada própria), nunca embutida,
   logada, sincronizada ou devolvida à tela (só "configurada:
   sim/não"); sair da conta apaga. Sem chave, pula. Busca
   `search/autocomplete` exige nome exato normalizado e único
   (fuzzy/homônimo não vira foto errada); grades estáticas,
   não-NSFW, retrato 600x900 preferido. Uso pessoal, 1x por jogo
   novo, com cache — a busca envia o **nome do jogo** ao
   SteamGridDB (dito na tela).
3. **Ícone público do Discord CDN**
   (`cdn.discordapp.com/app-icons/{id}/{hash}.png?size=128`, par
   do snapshot). Baixar mostra ao Discord qual ícone foi pedido
   (dito na tela), uma vez por jogo.
4. **🎮** sem foto. Ícone do executável ficou de fora de
   propósito: extrair ícone de PE (Windows) / tema de ícones
   (Linux) pediria crate nova e frágil p/ um fallback que o 🎮
   já cobre honestamente.

Imagem de qualquer fonte é validada antes de cachear (magic
bytes PNG/JPEG/WebP — GIF/animado fora —, teto de 10 MiB,
dimensões/pixels conferidos no cabeçalho antes do decode,
decode com limites, download só de hosts permitidos com URL
parseada pelo mesmo parser do cliente HTTP — userinfo/porta
fora da 443 recusados — e redirect conferido; a API do
SteamGridDB é chamada sem redirect, p/ a chave não viajar p/
outro host, e com teto de corpo) e vira **miniatura JPEG
≤128 px e ≤48 KiB**. Só ela sincroniza, uma vez por jogo,
deduplicada pela chave do nome (`g_` + base64url do nome exato;
nome gigante usa hash) em `users/{uid}/gameArt/{chave}` —
documento de ~64 KiB em base64 no pior caso, bem abaixo do teto
de 1 MiB do Firestore, separado da sessão. Outro PC com a foto
já sincronizada não busca de novo (GET antes da cascata).
"Sem foto" re-tenta em 30 dias (ou na hora, se uma chave
SteamGridDB for configurada e a tentativa anterior não a tinha
— inclusive se a chave anterior foi recusada, 401/403; a mesma
chave errada não fica batendo na API); erro transitório tem
backoff e erro definitivo (404 etc.) vira "sem foto" sem
re-pedido eterno. Desligar detector/foto ou sair da conta no
meio da cascata aborta as etapas seguintes e o sync. Fila/cache locais em
`game-art.json` (app data); sair da conta apaga marcadores e
miniaturas pendentes.

**Ambíguo não busca foto até a resposta**: o desktop guarda o
contexto local do registro ambíguo e confere a resposta no
Firestore com cadência limitada (10 min por registro, teto de
20, validade de 30 dias, só com detector+foto ligados); respondido
um candidato, a foto daquele jogo entra na fila. "Nenhum" não
busca nada.

**Android**: busca as miniaturas dos jogos etiquetados
(`gameArt/{chave}`), cache em arquivo por jogo e por conta
(`files/game-art/{uid}/`, com teto de arquivos/bytes e apagado
no logout daquela conta), offline usa o cache, deslogado não
mostra nada, sem foto = 🎮 como antes. A miniatura é aceita
só com dimensões do cabeçalho JPEG dentro do teto (decode
bomb recusado antes do BitmapFactory). Foto aparece ao lado da
etiqueta da sessão e no "Por jogo". Negativo em memória (6 h)
evita GET repetido p/ jogo sem foto; responder a pergunta do
ambíguo esquece o negativo daquele jogo.

**RAM**: busca é evento raro fora do polling (jogo novo
confirmado, resposta do ambíguo, toggle/chave novos); nenhum
WebView novo. A crate `image` (features mínimas png/jpeg/webp)
só trabalha nesse evento e a miniatura/cache são descartados
após o sync (fica só o marcador deduplicado).

## Detector e RAM

- Varredura adaptativa: 60 s sem jogo, 30 s com jogo/candidato;
  mudança confirma com 2 varreduras iguais (splash de launcher não
  vira sessão). Início/fim têm a resolução do intervalo.
- Windows: Toolhelp32 pelo **nome** do executável; só para os
  poucos processos cujo nome casa com o snapshot, lê também o
  caminho do executável (handle limitado, só local) — é o que
  desambigua `hl2.exe`/`fm.exe`/`game.exe` pela pasta. Processo
  protegido fica só com o nome: ambíguo vira pergunta no Android,
  e candidato demais (> 6, sem caminho conferido) fica **sem
  etiqueta** em vez de pergunta truncada escondendo o jogo certo.
- Linux: `/proc` (caminho do executável + `comm`), o que também
  pega jogo via Wine/Proton quando o binário é o do jogo. Mesmo
  desenho, sem custo extra — incluído.
- Sync só em início/fim (fila local persistente com retry
  serializado — abertura nunca grava por cima do fechamento; sem
  login/rede nada se perde nem sobe pela metade; erro de sync
  aparece no diagnóstico). Sair da conta desliga o detector e
  apaga a fila local (nada coletado numa conta sobe para outra).
  A resposta da pergunta do ambíguo mora em campos próprios
  (`answeredGameName`/`answeredMs`), que o desktop nunca escreve:
  o fechamento sincronizado depois não apaga a resposta.
- Registro aberto sem fechamento (desktop morreu) é tratado no
  Android como encerrado no teto de 24 h: não etiqueta sessões
  novas para sempre. Comparação por jogo exige, além de cobertura
  ≥ 60%, pelo menos 30 min medidos e tempo medido ≥ metade da
  sessão; a sobreposição soma por jogo (fragmentos do mesmo jogo
  não perdem cobertura).
- **Bandeja sem WebView**: fechar para a bandeja **destrói** a
  janela/WebView (antes era só `window.hide()`) e bloqueia o
  cofre; clicar no ícone recria a janela. Autostart minimizado
  nasce sem janela. Na bandeja fica só o núcleo Rust + detector
  opcional. Sem ícone de bandeja no ambiente (Linux sem
  appindicator), não destrói: só esconde a janela — processo
  invisível e inalcançável é pior; autostart sem bandeja abre a
  janela. Sair pelo menu da bandeja fecha a sessão de jogo aberta
  e tenta subir o fechamento (sem travar a saída em rede lenta).
- Diagnóstico na tela de Ajustes: última varredura, nº de
  processos vistos (só local), duração da varredura, intervalo,
  tamanho/data do snapshot e eventos aguardando sync. RAM não é
  exibida porque o app não a mede de forma confiável — não
  inventamos número.

### Medição neste Linux de desenvolvimento (29/12/2026)

Binário headless só com o detector (sem Tauri/WebView), release:
RSS 2,1 MB antes do índice → **7,4 MB** com o índice do snapshot
montado e varrendo; 1ª varredura 11 ms (inclui montar o índice),
seguintes < 1 ms neste ambiente (poucos processos). Um processo
falso `win64/back4blood.exe` foi detectado como Back 4 Blood após
as 2 varreduras de confirmação. Isto **não** é o número do PC do
dono nem do app completo na bandeja.

### Portão pré-lançamento (RAM real)

Antes de lançar: medir no PC do dono (Gerenciador de Tarefas) o
app na bandeja com o detector ligado e a janela destruída, e com
um jogo aberto. Meta: **dezenas baixas de MB** no total do
processo na bandeja. Se passar disso, investigar antes de lançar
(WebView residual, índice, fila). Também validar: recriar janela
pelo ícone da bandeja, cofre bloqueado ao voltar, autostart
minimizado sem janela, e um jogo real etiquetando a sessão no
Android (ex.: Back 4 Blood). **Foto do jogo**: capa local do
Steam no PC dele (layout atual do librarycache + biblioteca em
outro disco, se houver), chave SteamGridDB real colada nos
Ajustes (busca + grade retrato), ícone Discord de jogo fora do
Steam, foto aparecendo na sessão e no "Por jogo" no Samsung
(offline depois, pelo cache), ambíguo respondido liberando a
foto, e os dois toggles parando busca/exibição.
