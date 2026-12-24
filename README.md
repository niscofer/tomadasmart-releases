# TomadaSmart ⚡

App Android para monitorar e controlar uma **tomada inteligente
Wi-Fi com medição de consumo** do ecossistema **Tuya / Smart Life**
(criado para uma Kateluo 16A ligada ao PC). Este repositório é o
canal oficial de atualização do app: cada versão nova sai aqui como
release, e o próprio app verifica, baixa e instala a atualização.

## O que o app faz

- **Consumo em tempo real**: potência (W), tensão, corrente e energia
  acumulada (kWh), atualizando a cada 15 segundos com o app aberto e
  com gesto de puxar para baixo para atualizar na hora.
- **Ligar e desligar remotamente**, de qualquer lugar, sempre com
  confirmação antes de desligar.
- **Custo estimado** no ritmo atual e consumo **até aqui** (hoje e
  mês, até a última leitura real), com tarifa regional EDP São Paulo,
  bandeira tarifária e impostos — sem projeção disfarçada e com
  "sem coleta" quando não houve medição.
- **Histórico e gráficos**: consumo por período, energia da semana,
  mapa de calor por hora, tempo de uso/standby, linha do tempo de
  eventos e exportação em CSV.
- **4 widgets** para a tela inicial, responsivos ao tamanho colocado,
  com botão de ligar/desligar sem abrir o app.
- **Alertas**: muitas horas de consumo, standby longo e consumo
  acima do padrão observado.
- **Visual Material You** opcional (Android 12+): cores dinâmicas do
  papel de parede no app e nos widgets.
- **Login com conta Google (Firebase)**: sincroniza métricas,
  histórico e configurações, com restauração em aparelho novo.
- **Levar para outro celular**: exportar/importar configurações em
  arquivo criptografado por senha.
- **Atualização de dentro do app** (v2.4+): em Ajustes →
  🔄 Atualizações, o app lê a release mais nova daqui, mostra as
  novidades, baixa conferindo tamanho, hash e assinatura, e abre o
  instalador do Android.

## Instalar

1. Baixe o APK da [release mais nova](https://github.com/niscofer/tomadasmart-releases/releases/latest).
2. Toque no arquivo baixado e permita a instalação (pode ser preciso
   autorizar "instalar apps desconhecidos" para o navegador).
3. Abra o app e siga o mini tutorial de primeira conexão: ele explica
   como criar o projeto gratuito na plataforma Tuya, vincular sua
   conta Smart Life e pegar as chaves (Access ID, Access Secret e
   Device ID) para colar em Ajustes.
4. Para os widgets: segure um espaço vazio da tela inicial →
   **Widgets** → **Tomada Smart**.

## Atualizar

A partir da v2.4, não precisa baixar APK manualmente: abra
**Ajustes → 🔄 Atualizações**, toque em verificar e, se houver versão
nova, baixe e confirme a instalação na tela do Android. Seus dados,
histórico e chaves são preservados.

## Histórico de versões

Veja o [CHANGELOG.md](CHANGELOG.md) com todas as versões, da v1.0 à
atual, e os bugs/limites conhecidos.

## Suas chaves ficam no seu aparelho

As chaves da Tuya (Access ID, Access Secret e Device ID) ficam
**criptografadas somente no seu celular** e só são enviadas para a
API oficial da Tuya. Elas não vão para este repositório, não são
sincronizadas pelo Firebase e não aparecem em nenhum arquivo público.
Na exportação para outro celular, incluí-las exige senha e o arquivo
vai criptografado.
