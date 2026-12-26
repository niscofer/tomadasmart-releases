# TomadaSmart — Android + Windows

Dois aplicativos, **a mesma versão e as mesmas notas** a cada lançamento:

- **Android** — o app completo da tomada smart (Tuya/Smart Life): mede,
  liga/desliga, histórico, widgets, tile, atalhos, regras, alertas,
  sincronização com a conta Google e bloqueio opcional com
  biometria/PIN do aparelho.
- **Windows** (novo na v3.0) — painel no PC com as tomadas, a última
  potência sincronizada (sempre com a idade do dado), consumo de
  hoje/ciclo, gráficos e sessões, a partir dos dados que o celular
  sincronizou para a sua conta — **e ligar/desligar pelo PC com o
  cofre de chaves**: no celular (Ajustes → Cofre de chaves) as chaves
  da Tuya sobem só criptografadas com uma senha sua (mínimo de 12
  caracteres) para a sua área privada; no PC, só quem entrar na mesma
  conta Google baixa o cofre e só abre com a senha digitada lá.
  Desligar pede confirmação e o comando só é dado como feito após a
  tomada confirmar. Apagar o cofre no celular revoga o acesso futuro
  do PC (quem já abriu antes continua com as chaves até trocá-las na
  Tuya). Opcional: desbloquear o cofre com Windows Hello marcando
  "lembrar neste PC" — conveniência, não passkey; a senha digitada
  continua sendo o caminho forte e a recuperação.

> **Instalador Windows:** ainda depende da compilação no CI fechar e
> do cliente OAuth Desktop/secrets configurados. Até o instalador
> sair anexado à mesma release, não há instalador pronto para baixar
> — sem promessa de data. O Android segue completo.

## Como instalar

### Android
Baixe o `TomadaSmart-v3.0.apk` da release mais recente e instale.
Depois da primeira instalação, as atualizações chegam **dentro do app**
(Ajustes → Atualizações).

### Windows (quando o instalador estiver na release)
1. Baixe `TomadaSmart-Windows-v3.0-setup.exe` da **mesma release**
   (o `.msi` é alternativa; a atualização interna usa o NSIS, então prefira o setup.exe) e, se quiser, confira o
   SHA-256 em `SHA256SUMS-windows.txt`.
2. **Aviso do SmartScreen:** este é um app pessoal e o instalador não é
   assinado digitalmente, então o Windows pode mostrar "O Windows
   protegeu o seu PC". Se — e somente se — você baixou daqui, clique em
   **Mais informações → Executar assim mesmo**.
3. Abra o app e entre com a **mesma conta Google** do Android. Painel
   vazio? Sincronize antes no celular (Ajustes → Conta Google). Para
   comandar, crie o cofre no celular (Ajustes → Cofre de chaves) e
   digite a senha dele no PC.
4. Depois da primeira instalação, o Windows também atualiza **dentro
   do app**: ele mostra as novidades da mesma release do Android e,
   com a sua confirmação, baixa o instalador conferindo o SHA-256
   antes de abrir. Só versão maior é oferecida (sem downgrade).

## Código-fonte

O app Windows (Tauri, HTML/CSS/JS + Rust) vive na pasta `windows/`
deste repositório e o instalador é compilado pelo GitHub Actions
(`windows-latest`). Nenhum segredo fica no código: login Google no
navegador do sistema, sessão no cofre do Windows, leitura apenas da
área privada do próprio usuário e chaves da Tuya só cifradas no
cofre, abertas em memória com a senha do dono.

## Histórico

Veja o [CHANGELOG.md](CHANGELOG.md) — um histórico só, para os dois apps.
