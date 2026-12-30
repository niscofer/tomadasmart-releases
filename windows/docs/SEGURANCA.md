# Segurança — TomadaSmart Windows (revisão do Sherlock 🔍)

## Modelo

App pessoal para o dono (e no máximo uma terceira pessoa de
confiança, cada um na **própria** conta Google). A fonte de verdade
continua sendo o celular: é ele quem mede e sincroniza. O PC lê o que
já subiu para a área privada do dono e, com o cofre de chaves
desbloqueado, também comanda a tomada.

## Cofre de chaves e comando (26/12/2026)

- O Android guarda em `users/{uid}/vault/keys` **só o texto cifrado**
  das chaves (PBKDF2-HMAC-SHA256, 600 mil iterações, AES-256-GCM,
  senha do usuário com mínimo de 12 caracteres). As regras só-dono já
  publicadas cobrem a subcoleção — nenhuma regra nova.
- Duas barreiras independentes: sem login na conta Google do dono,
  ninguém baixa o cofre; com o cofre em mãos mas sem a senha, o
  conteúdo é ilegível e cada tentativa de força bruta offline custa
  600 mil iterações. Rate limit local no desbloqueio (5 erros = 30 s,
  10 = 5 min) é só freio de interface — a proteção real é a senha.
- Senha e chaves descriptografadas vivem **só em memória do Rust**,
  nunca em disco/log/frontend; bloqueio manual, automático em 30 min,
  opcional ao ocultar a janela, e sempre ao sair da conta/fechar.
  Apagar o cofre no celular revoga o acesso futuro; quem já abriu o
  cofre antes continua com as chaves até trocá-las na Tuya.
- Comando com as travas do Android: confirmação para desligar,
  leitura fresca antes, offline não finge sucesso, descoberta do DP
  nas functions, trava única anti-comando-duplo, confirmação relendo
  o estado (1,5/2,5/4/6 s) e livro de comandos local sem id/chave.
- **Limites honestos:** malware com o app desbloqueado, ou sessão
  Google + senha roubadas juntas, vencem este desenho. Senha fraca
  continua fraca mesmo com 600 mil iterações.

## O que NÃO existe neste app

- Nenhuma chave da Tuya em claro em disco, log ou frontend.
- Escritas no Firestore a partir do PC só na área privada do dono
  e com whitelist: sessões/foto de jogo (opt-in) e configurações
  não-secretas do desktop (`users/{uid}/desktopSettings/app` —
  tema e toggles; sessão, chave SteamGridDB, senha do cofre e
  chaves da Tuya nunca entram, teste no Rust). O cofre de chaves
  continua criado/apagado só pelo celular.
- Configurações do desktop e o cache do último dashboard bom
  ficam em arquivos só do dono (0600 no Unix) na pasta de dados
  do app, fora do localStorage do WebView. O cache é amarrado à
  conta por hash do uid e apagado no logout; a configuração local
  guarda o hash da conta dona para uma conta não subir a
  configuração da anterior neste PC.
- O código de sincronização de 32 caracteres (`syncCode` /
  `publicSummaries`) **nunca é lido para a UI**: o parser de
  `settings/app` usa whitelist de campos no Rust e descarta o resto.
  O `legacyHash` é usado só dentro do Rust para localizar a coleção
  legada e também não vai para o frontend. Hash de dispositivo idem.

## Login e sessão

- OAuth 2.0 authorization code + **PKCE S256** + `state`, no
  **navegador do sistema** (Google recusa WebView embutida), redirect
  loopback `http://127.0.0.1:<porta aleatória>/callback`, escuta de uso
  único com prazo de 5 min e conferência de `state`.
- Cliente OAuth tipo **Desktop app**, injetado no build por secret da CI
  (`TOMADAS_WINDOWS_GOOGLE_CLIENT_ID/SECRET`), fora do fonte público.
  O `client_secret` de cliente desktop não é confidencial por desenho
  do Google; o PKCE é quem protege a troca do código.
- Troca pela sessão Firebase via `accounts:signInWithIdp` (mesmo caminho
  do Android); renovação via `securetoken` com rotação do refresh token.
- **Refresh token só no Windows Credential Manager** (crate `keyring`,
  feature `windows-native`); ID token só em memória do Rust. Nenhum
  token atravessa para o JavaScript — o frontend recebe apenas dados
  filtrados. Sair da conta apaga a entrada do cofre.
- A `apiKey` do Firebase embutida é **identificação pública** do projeto
  (a mesma do APK Android). Quem protege os dados são as regras do
  Firestore + o login do dono — não essa chave.

## Regras do Firestore: bastam, sem mudança

As regras atuais já cobrem o Windows: `users/{uid}/**` só é legível/
gravável pelo dono autenticado (`request.auth.uid == uid`), e todo o
resto é fechado (exceto o `get` do resumo público por código, que este
app nem usa). Leitura do dono logado no PC é exatamente o caso
permitido — **nenhuma regra nova, nenhuma abertura extra**.

## Superfície do app

- CSP restritiva, frontend local sem rede (toda rede é do Rust, para
  `accounts.google.com`, `oauth2.googleapis.com`,
  `identitytoolkit/securetoken/firestore.googleapis.com`,
  `api.github.com`, `github.com` e
  `objects/release-assets.githubusercontent.com` na atualização e o host regional
  `openapi*.tuya*.com` só com o cofre desbloqueado).
- "Abrir página da release" só aceita a página oficial de releases ou
  a tag exata `vX.Y/vX.Y.Z` dela.
- Atualização dentro do app: fonte fixa no Rust (última release do
  repo oficial), UI sem fornecer URL, só versão maior, assets com
  nome/URL/tamanho exatos, redirects só para hosts oficiais do GitHub,
  teto de tamanho, id/digest dos assets, reconferência da release no
  clique e depois do download, e SHA-256 relido do disco antes de
  abrir o instalador. Sem confirmação, nada baixa. Instância única
  evita duas atualizações ao mesmo tempo.
- Capabilities Tauri mínimas (`core:default`); plugins de arquivo/rede
  não são expostos à UI.
- Sem polling com janela oculta/minimizada.
- `scripts/leak-scan.py` roda antes de push público e na CI: barra token
  do GitHub, chave privada, `client_secret` embutido, rótulos de chave
  Tuya com valor, `syncCode` com valor e apiKey fora do lugar permitido.

## Instalador sem assinatura (decisão do dono)

App pessoal: sem certificado Authenticode, o SmartScreen pode avisar na
primeira execução. Mitigação honesta: atualizar pelo próprio app (que baixa da release
oficial e confere o SHA-256 antes de abrir) ou baixar só da página
oficial conferindo o SHA-256 publicado, e "Mais informações →
Executar assim mesmo" apenas nesse caso. O SHA-256 da mesma release
não autentica o publicador se a conta do GitHub for comprometida.
Assinatura do **updater** do Tauri é outra coisa (minisign, gratuita)
e é a evolução desenhada quando o dono aprovar a custódia da chave
privada como secret da CI — ver processo de lançamento.

## Desbloqueio com Windows Hello (conveniência opt-in, 26/12/2026)

Não é passkey/WebAuthn e não substitui o login Google nem a senha
do cofre. Se o dono marcar "Lembrar neste PC", a senha do cofre
fica no Credential Manager do Windows e o prompt do Windows Hello
(`UserConsentVerifier`, digital/rosto/PIN) só confirma presença na
tela antes de o app usá-la. O Hello não cifra nada: qualquer
processo rodando na mesma conta do Windows pode ler a credencial
guardada sem prompt — a fronteira cai para a conta/sessão do
Windows. A senha digitada continua sendo o caminho forte e a
recuperação; "Esquecer neste PC" apaga a credencial guardada.

## Linux (v3.1, revisão do Sherlock 🔍)

Mesmo desenho do Windows, com as fronteiras do sistema trocadas:

- **Sessão só no Secret Service** (crate `keyring`, feature
  `sync-secret-service`): GNOME Keyring ou KWallet via D-Bus.
  **Sem fallback para arquivo**: sem um provedor Secret Service ativo
  (ou com a coleção bloqueada), o login nem abre o navegador e a tela
  diz o motivo — refresh token nunca vai para disco em claro.
  Qualquer processo na mesma sessão D-Bus do usuário pode pedir o
  item ao Secret Service (a coleção desbloqueada é a fronteira,
  igual ao Credential Manager no Windows).
- **Windows Hello não existe no Linux**: a opção some da tela, o
  Rust recusa guardar/ler senha do cofre fora do Windows e apaga
  qualquer resíduo. No Linux o cofre abre só com a senha digitada.
- **Login Google igual**: navegador do sistema (xdg-open), PKCE S256
  + `state`, redirect loopback 127.0.0.1 em porta aleatória; só a
  requisição em `/callback` com o `state` exato decide o login.
- **Updater só oferece o pacote da própria plataforma**: no Linux,
  `TomadaSmart-Linux-vX.Y.AppImage` + `SHA256SUMS-linux.txt` da mesma
  release oficial, com nome/URL/tamanho/digest conferidos e SHA-256
  relido do disco — instalador Windows nunca é baixado nem aberto
  aqui. Rodando como AppImage, a cópia final é escrita sem seguir
  symlink, sincronizada e re-conferida por SHA-256 no destino antes
  do rename sobre o arquivo atual. Instalado via `.deb`, o app salva
  o AppImage conferido em `~/Downloads` e avisa; atualizar o `.deb`
  é pela página da release (o app não roda `sudo`/dpkg).
- **Memória do cofre**: senha e chaves só em memória, auto-lock de
  30 min garantido por thread no Rust (não depende do timer da UI),
  e **core dump desligado** (`RLIMIT_CORE=0` + `PR_SET_DUMPABLE=0`)
  para um crash não gravar a memória desbloqueada em disco. Swap sem
  criptografia e malware na mesma conta continuam fora do desenho.
- Pasta de dados e livro de comandos com permissão só do dono
  (0700/0600); pasta temporária do update idem.
- Antes de publicar o AppImage/.deb, rodar
  `python3 scripts/leak-scan.py --artifact <arquivo>`: o
  client_id/secret do OAuth Desktop e a apiKey pública vão embutidos
  por desenho (avisados, não é falha); token do GitHub, chave
  privada ou webhook em claro no artefato barram a publicação
  (AppImage/.deb são comprimidos: é rede de segurança, não prova —
  a garantia é a varredura do fonte + secrets só do OAuth na CI).
