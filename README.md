<div align="center">

# ⚡ TomadaSmart

### Sua tomada smart, seu consumo e seu custo — no celular e no PC

**Android + Windows, sempre na mesma versão e com as mesmas notas.**

![Versão](https://img.shields.io/badge/vers%C3%A3o-v3.0-2ea44f)
![Plataformas](https://img.shields.io/badge/plataformas-Android%20%7C%20Windows-1f6feb)
![Última release](https://img.shields.io/github/v/release/niscofer/tomadasmart-releases?label=%C3%BAltima%20release)
![Atualização](https://img.shields.io/badge/atualiza%C3%A7%C3%A3o-dentro%20do%20app-8957e5)

[📥 Baixar a versão mais recente](https://github.com/niscofer/tomadasmart-releases/releases/latest) ·
[📜 Histórico de atualizações](CHANGELOG.md) ·
[🪟 Código do app Windows](windows/)

</div>

---

O **TomadaSmart** acompanha tomadas inteligentes Wi-Fi do ecossistema
**Tuya / Smart Life** com medição de consumo: potência agora, energia,
custo estimado em reais, histórico, sessões de uso e alertas — sem
inventar número. Leitura velha aparece cinza e rotulada como
**"última potência medida"**, período sem coleta aparece como
**"sem coleta"** (nunca zero disfarçado) e todo custo é rotulado como
**estimativa**, com a base da conta visível.

São dois aplicativos que nascem juntos a cada lançamento:

| | 📱 Android | 🪟 Windows |
|---|---|---|
| **Papel** | App completo: mede, comanda e coleta | Painel no PC + comando com cofre de chaves |
| **Dados** | Leitura direta da tomada via nuvem Tuya | Dados sincronizados pelo celular na sua conta Google, sempre com a idade do dado |
| **Ligar/desligar** | Sim, com confirmação ao desligar | Sim, pelo cofre de chaves (veja Segurança) |
| **Atualização** | Dentro do app (Ajustes → 🔄 Atualizações) | Dentro do app, conferindo o SHA-256 do instalador |
| **Extras** | Widgets, tile, atalhos, regras, agendamento, temas | Bandeja do sistema, iniciar com o Windows, mesmos temas |

## ✨ Recursos

### 📱 Android — o app completo

- **Medição honesta**: potência, tensão, corrente e energia, com
  medidor que só mostra "potência agora" em verde com leitura fresca;
  offline ou velha, fica cinza com a idade — e **não entra no
  histórico, nos gráficos nem nas contas**.
- **Consumo e custo**: hoje, 7 dias, 30 dias, ciclo de faturamento,
  meta mensal com avisos, calendário mensal, faixas de potência
  (standby/idle/uso/jogo), sessões de uso e comparações com a semana
  e o ciclo anteriores — sempre só com dado medido.
- **Várias tomadas**: descoberta automática na sua conta Tuya, cada
  uma com estado, histórico, alertas e widgets próprios.
- **Automação com trava**: agendamento, contagem regressiva,
  auto-off, regras por condição elétrica ("abaixo de X W por Y
  minutos") e alertas de consumo/standby. Desligar sozinho só com
  regra explícita sua, confirmada na criação.
- **Widgets e atalhos**: 4 widgets responsivos por tomada, tile nas
  Configurações Rápidas (nunca desliga sem confirmação) e atalhos no
  ícone do app.
- **Visual do seu jeito**: 6 temas próprios + Material You, ícone
  trocável nas cores dos temas e tema automático por horário.
- **Conta Google (Firebase)**: sincroniza métricas, histórico e
  configurações para restaurar em outro aparelho. As chaves da Tuya
  **nunca** sincronizam em texto puro.
- **Levar para outro celular**: exportar/importar configurações e
  histórico; com chaves, a criptografia por senha é obrigatória.
- **Bloqueio com biometria/PIN** opcional ao abrir o app.
- **Confiabilidade**: caixa-preta de crash sem segredos, modo seguro,
  livro de comandos, backup automático criptografado, snapshot
  pré-atualização e saúde do app num cartão só.

### 🪟 Windows — o companheiro de PC

- Painel leve (Tauri, sem framework pesado) com tomadas, última
  potência sincronizada **com a idade sempre visível**, consumo de
  hoje/ciclo, gráficos e sessões — sem polling com a janela oculta.
- **Ligar/desligar pelo PC** com o cofre de chaves (abaixo), com as
  mesmas travas do Android: confirmação ao desligar e comando só
  dado como feito após a tomada confirmar.
- Login Google no navegador do sistema, sessão no cofre de
  credenciais do Windows, mesmos 6 temas do Android, bandeja do
  sistema e iniciar com o Windows opcionais.
- Desbloqueio do cofre com **Windows Hello** como conveniência
  opt-in — a senha digitada continua sendo o caminho forte.

## 📥 Como instalar

### 📱 Android

1. Baixe o **`TomadaSmart-v3.0.apk`** da
   [release mais recente](https://github.com/niscofer/tomadasmart-releases/releases/latest)
   e instale (o Android pode pedir permissão para instalar apps
   desconhecidos — é normal fora da Play Store).
2. Configure suas chaves da Tuya no app e pareie a tomada antes pelo
   Smart Life, na mesma conta vinculada ao seu projeto Tuya.
3. Depois da primeira instalação, as atualizações chegam **dentro do
   app**, em **Ajustes → 🔄 Atualizações**, com tamanho, hash e
   assinatura conferidos antes de abrir o instalador.

### 🪟 Windows

> ⚠️ **Instalador em compilação:** o instalador Windows da v3.0 é
> gerado pelo GitHub Actions e anexado a esta mesma release. Se ele
> ainda não estiver nos assets da release, aguarde a compilação
> fechar — sem promessa de data. O Android já está completo.

1. Baixe **`TomadaSmart-Windows-v3.0-setup.exe`** da **mesma
   release** (o `.msi` é alternativa; a atualização interna usa o
   NSIS, então prefira o `setup.exe`). Se quiser, confira o SHA-256
   em `SHA256SUMS-windows.txt`.
2. **Aviso do SmartScreen:** é um app pessoal e o instalador não é
   assinado digitalmente, então o Windows pode mostrar *"O Windows
   protegeu o seu PC"*. Se — e somente se — você baixou daqui, clique
   em **Mais informações → Executar assim mesmo**.
3. Abra o app e entre com a **mesma conta Google** do Android.
   Painel vazio? Sincronize antes no celular (Ajustes → Conta
   Google).
4. Para comandar pelo PC, crie o cofre no celular
   (**Ajustes → 🔐 Cofre de chaves**) e digite a senha dele no
   Windows.
5. Depois da primeira instalação, o Windows também atualiza
   **dentro do app**: mostra as novidades da mesma release do
   Android e, com a sua confirmação, baixa o instalador conferindo o
   SHA-256 antes de abrir. Só versão maior é oferecida.

## 🔐 Segurança e privacidade

- **As chaves da Tuya moram no seu celular**, criptografadas no
  cofre do Android (Keystore). Nunca vão para este repositório, para
  o chat de ninguém nem para a sincronização em texto puro.
- **Cofre de chaves (comando pelo PC):** no celular, as chaves sobem
  só criptografadas com uma senha sua (mínimo de 12 caracteres;
  **PBKDF2 com 600 mil iterações + AES-256-GCM**) para a sua área
  privada no Firebase. No PC, só quem entrar na **mesma conta
  Google** baixa o cofre — e só abre com a **senha digitada lá**.
  Senha e chaves vivem só na memória do app Windows, com bloqueio
  automático. Apagar o cofre no celular revoga o acesso futuro do
  PC (quem já abriu antes continua com as chaves até trocá-las na
  Tuya).
- **Sincronização:** métricas, histórico e configurações ficam na
  área privada da sua conta no Firestore, acessível só pelo dono
  logado. O painel Windows lê apenas a sua área.
- **Nenhum segredo neste repositório:** o código do Windows passa
  por varredura anti-vazamento antes de cada publicação; login
  Google usa OAuth no navegador do sistema e os segredos de build
  ficam só nos Secrets do GitHub Actions.
- **Honestidade de dado:** sem leitura, o app diz "sem coleta";
  estimativa vem rotulada com a base; nada de zero ou chute
  disfarçado de medição.

## 💡 Tarifa de energia

O custo é estimado com a tarifa residencial da **EDP São Paulo**
(Jacareí/SP): base de **R$ 0,80168/kWh** sem impostos (vigência
23/10/2026–22/10/2027), bandeira tarifária selecionável (dezembro/2026
e janeiro/2027: **verde**, sem adicional), ICMS por faixa e
PIS/COFINS configuráveis — tarifa efetiva estimada em torno de
**R$ 1,0390/kWh** com ICMS de 18% e bandeira verde. Não inclui
iluminação pública. Também dá para usar o **custo médio da sua
fatura** (total ÷ kWh faturados), rotulado como custo médio — nunca
como tarifa oficial. Ajuste tudo em **Ajustes → Tarifa**.

## ❓ Perguntas frequentes

**Preciso do Smart Life?**
Para parear a tomada no Wi-Fi e passar a senha da rede de novo, sim —
o protocolo de pareamento da Tuya é proprietário. No dia a dia, o
TomadaSmart mede e comanda sozinho pela nuvem Tuya.

**O app Windows mostra a potência em tempo real?**
Não — ele mostra a última leitura que o celular sincronizou, sempre
com a idade visível. Tempo real é no Android, direto da tomada.

**Por que o Windows pede o cofre para ligar/desligar?**
Comandar exige assinar o pedido com suas chaves da Tuya. O cofre
garante que elas só abrem com a sua conta Google **e** a sua senha,
sem copiar chave em texto puro para o PC.

**O instalador Windows é seguro se o SmartScreen avisa?**
O aviso é porque o instalador não tem assinatura digital paga — é um
app pessoal. Baixe só daqui, confira o SHA-256 publicado na release
e use **Mais informações → Executar assim mesmo** apenas se a origem
for esta página.

**Atualizar apaga meu histórico ou minhas chaves?**
Não. Atualização por cima mantém histórico, configurações e chaves,
com snapshot de segurança antes de atualizar.

**Funciona com mais de uma tomada?**
Sim — descoberta automática na conta, histórico e widgets por
tomada, no Android e no painel Windows.

**E a energia oficial da nuvem Tuya?**
Aguarda a liberação do serviço de estatísticas no projeto (ticket
aberto com a Tuya). Enquanto isso, o app usa a estimativa local,
rotulada — sem inventar número.

## 🗂️ Estrutura deste repositório

```
README.md            esta página
CHANGELOG.md         histórico completo, um só para os dois apps
windows/             código-fonte do app Windows (Tauri: HTML/CSS/JS + Rust)
  src/               interface do painel
  src-tauri/         núcleo: login, cofre, leitura do Firestore, bandeja
  docs/              segurança, login Google e processo de lançamento
.github/workflows/   compilação do instalador Windows (GitHub Actions)
```

Cada [release](https://github.com/niscofer/tomadasmart-releases/releases)
traz, na mesma versão: `TomadaSmart-vX.Y.apk` + `latest.json`
(Android) e `TomadaSmart-Windows-vX.Y-setup.exe` +
`TomadaSmart-Windows-vX.Y.msi` + `SHA256SUMS-windows.txt` (Windows).

## 📜 Histórico

Veja o **[CHANGELOG.md](CHANGELOG.md)** — todas as versões, da v1.0 à
atual, com novidades e limites honestos de cada uma.

---

<div align="center">

Feito como projeto pessoal, com calma e sem inventar dado. ⚡

</div>
