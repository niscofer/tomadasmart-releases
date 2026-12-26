# Configurar o login Google do Windows (passo único do dono)

Por que: o cliente OAuth que o Android usa (tipo Android, pacote + SHA-1)
não serve para app de PC. O Google pede um cliente **"Desktop app"**
para o fluxo no navegador do sistema com redirect loopback
(`http://127.0.0.1:<porta>/callback`) + PKCE — é o que o app já
implementa. Falta só criar esse cliente no seu projeto e guardar os
dois valores como **secrets** do GitHub Actions (nunca no código, nunca
no chat).

## 1. Criar o cliente no Google Cloud

1. Abra o [Google Cloud Console](https://console.cloud.google.com/) e
   selecione o projeto do Firebase (**tomadasmart-17db0**).
2. **APIs e serviços → Credenciais → Criar credenciais → ID do cliente
   OAuth**.
3. Tipo de aplicativo: **Aplicativo para computador (Desktop app)**.
   Nome: `TomadaSmart Windows`.
4. Criar. O console mostra **ID do cliente** e **Chave secreta do
   cliente**. Não cole esses valores no chat nem em arquivo do projeto.

> Sobre a "chave secreta": em cliente desktop o Google a trata como
> **não confidencial** (app instalado não consegue guardar segredo; quem
> protege a troca do código é o PKCE). Mesmo assim ela fica fora do
> repositório público: entra só como secret da CI e é embutida no
> instalador no build.

Se o console pedir tela de consentimento OAuth: tipo **Externo**, nome
do app `TomadaSmart`, seu e-mail como suporte/desenvolvedor, escopos
apenas `openid`, `email`, `profile` (os que o app pede). Em modo de
teste, adicione seu e-mail (e o da sua namorada, se ela for usar) como
usuários de teste — ou publique a tela de consentimento.

## 2. Guardar como secrets no GitHub

No repositório **niscofer/tomadasmart-releases**:
**Settings → Secrets and variables → Actions → New repository secret**:

| Nome do secret | Valor |
|---|---|
| `TOMADAS_WINDOWS_GOOGLE_CLIENT_ID` | ID do cliente criado acima |
| `TOMADAS_WINDOWS_GOOGLE_CLIENT_SECRET` | Chave secreta do cliente |

## 3. Gerar o instalador

**Actions → Windows (instalador Tauri) → Run workflow**, tag `v3.0`,
marcando "anexar à release" quando a release combinada já existir com o
APK. Sem os secrets, o workflow para com erro claro e **não** gera
instalador sem login.

## Build local (opcional, numa máquina Windows)

```powershell
$env:TOMADAS_WINDOWS_GOOGLE_CLIENT_ID = "..."
$env:TOMADAS_WINDOWS_GOOGLE_CLIENT_SECRET = "..."
npm install
npm run tauri build -- --bundles nsis,msi
```
