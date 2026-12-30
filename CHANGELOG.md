<div align="center">

# 📜 Histórico de atualizações — TomadaSmart

**Um histórico só, para o Android, o Windows e o Linux — mesma versão, mesmas notas.**

![Versão atual](https://img.shields.io/badge/vers%C3%A3o%20atual-v3.3-2ea44f)
![Plataformas](https://img.shields.io/badge/plataformas-Android%20%7C%20Windows%20%7C%20Linux-1f6feb)

[⬅️ Voltar ao README](README.md) · [📥 Releases](https://github.com/niscofer/tomadasmart-releases/releases)

</div>

---

Todas as versões do app, da mais nova para a mais antiga. As versões
anteriores à v2.4 foram entregues diretamente ao usuário e não têm
release neste repositório; o histórico completo fica registrado aqui.
A partir da v2.4, cada versão nova sai como release aqui no GitHub e
pode ser instalada de dentro do app, em **Ajustes → 🔄 Atualizações**.
A partir da v3.0, **Android e Windows lançam juntos**, na mesma
release e com as mesmas notas; a partir da v3.1, o **Linux** entra junto.

**Ir direto para:** [v3.3](#v33--30122026--android--windows--linux-juntos) · [v3.2](#v32--29122026--android--windows--linux-juntos) · [v3.1](#v31--28122026--android--windows--linux-juntos) · [v3.0](#v30--26122026--android--windows-juntos) · [v2.9](#v29--25122026) · [v2.8](#v28--25122026) · [v2.7](#v27--25122026) · [v2.6](#v26--25122026) · [v2.5](#v25--24122026) · [v2.4](#v24--24122026) · [v2.3](#v23--24122026) · [v2.1 / v2.2](#v21--v22--24122026) · [v2.0](#v20--23122026) · [v1.9.1](#v191--23122026) · [v1.9](#v19--23122026) · [v1.8.1](#v181--23122026) · [v1.8](#v18--23122026) · [v1.7.3](#v173--23122026) · [v1.7.2](#v172--23122026) · [v1.7.1](#v171--23122026) · [v1.7](#v17--23122026) · [v1.6](#v16--20122026) · [v1.5](#v15--20122026) · [v1.4](#v14--20122026) · [v1.3](#v13--20122026) · [v1.2](#v12--20122026) · [v1.1](#v11--20122026) · [v1.0](#v10--20122026)

---

## v3.3 — 30/12/2026 — Android + Windows + Linux juntos

- **Atualizar no Windows sem perder dados:** o instalador interno
  agora abre em modo de atualização (`/UPDATE`), sem pedir para
  desinstalar a versão antiga e sem apagar tema, ajustes, histórico
  nem sessão. Era a causa de tudo voltar ao padrão depois de
  atualizar.
- **Configurações do computador sincronizadas:** tema, fechar para a
  bandeja, bloquear o cofre ao ocultar e o detector/foto de jogo
  ficam salvos em arquivo local e sincronizam com a sua conta (só
  campos não secretos), então voltam sozinhos mesmo se algo local se
  perder.
- **Histórico de hoje não some mais:** o computador guarda o último
  painel bom da conta e mescla as leituras de hoje por união, sem
  apagar dado bom quando uma leitura leve vem vazia ou parcial. Dado
  velho continua rotulado com a idade real, nunca com cara de atual.
- **Detector de jogo mais esperto (opt-in no computador):** reconhece
  variante trial/demo/beta, repack e executável renomeado pela pasta
  do jogo ou pelo título da janela (só local), confirma em 10
  segundos com vigia que religa a varredura se ela morrer, e tem
  **Meus jogos** nos Ajustes para cadastrar nome + executável —
  processo parecido vira sugestão de 1 toque no diagnóstico, que
  também diz o motivo de não casar. Genérico continua nunca
  etiquetando: sem chute, e nada é lido do Discord.
- **Correções de confiabilidade (caça-bugs final):** troca de conta
  não mistura dados da conta anterior, o histórico de hoje completa
  sem buraco, a pasta de repack no Windows é reconhecida, a
  sincronização não atropela uma edição em andamento e o cache só
  guarda o que está na lista permitida.

Bugs conhecidos / limites honestos:

- Validações no PC/celular reais ainda pendentes: atualizar o
  Windows preservando tema/ajustes/histórico, Split Fiction de
  repack etiquetando a sessão, RAM real do desktop na bandeja, foto
  do jogo no Samsung e widgets no launcher. O provado antes do
  lançamento foi em emulador/testes.
- Se a foto do jogo vier errada (homônimo), ainda não há botão de
  buscar de novo: dá para desligar a foto nos Ajustes, mas trocar a
  foto de um jogo específico fica para uma próxima versão.
- O timer na nuvem Tuya segue retornando o erro 28841101 (serviço
  não liberado no projeto), mesmo com as estatísticas da nuvem
  funcionando pelo Beta APIs; ticket aberto com a Tuya.
- Tarifa branca: horários de dias úteis ainda a confirmar em fonte
  oficial (valores já são os da ANEEL); escala da energia acumulada
  da tomada em validação. Coleta em segundo plano pode atrasar com
  restrição de bateria; sessões/regras têm resolução de cerca de
  15 minutos com o app fechado.
- Instaladores do computador sem assinatura (app pessoal): o
  SmartScreen pode avisar no Windows — "Mais informações → Executar
  assim mesmo", só baixando da página oficial. SHA-256 publicado
  junto de cada pacote. Windows Hello lembrando a senha do cofre é
  conveniência, não passkey; a senha digitada é o caminho forte.

---

## v3.2 — 29/12/2026 — Android + Windows + Linux juntos

- **Botões do Acesso Rápido corrigidos (Android):** os botões de duas
  linhas nos Ajustes não ficam mais cortados no aparelho (mais altura
  e respiro), com a mesma classe de corte conferida em abas, chips e
  ícones.
- **Relógio que volta não congela (Android):** se a hora do celular
  andar para trás (mudança manual, fuso ou restauração), alertas,
  cooldowns e a coleta em segundo plano se recuperam e voltam a
  contar, sem inventar duração que não foi observada.
- **Etiqueta de jogo com foto/capa (opt-in, desligado por padrão):**
  ligando no app do computador (Windows/Linux), ele detecta
  localmente o jogo em execução e sincroniza só o nome do jogo +
  início/fim; o celular etiqueta a sessão de energia e compara média
  e custo por hora por jogo. A foto vem em cascata: capa local do
  Steam → SteamGridDB, só com a sua chave pessoal colada nos Ajustes
  do computador → ícone público do Discord → 🎮. Só uma miniatura
  sincroniza, uma vez por jogo. Jogo ambíguo ou não achado fica sem
  etiqueta: nunca chute, e nada é lido do Discord.
- **Bandeja do computador mais leve (Windows/Linux):** fechar para a
  bandeja destrói a janela/WebView em vez de só esconder, e clicar no
  ícone recria a janela. O cofre de chaves bloqueia ao ir para a
  bandeja.
- **Energia da nuvem Tuya destravada:** com o Beta APIs autorizado no
  projeto, o cartão de energia da nuvem voltou a responder (validado
  no aparelho em 29/12/2026). Sem essa liberação no projeto, o app
  mostra o erro real da Tuya e usa a estimativa local, sem inventar
  número.

Bugs conhecidos / limites honestos:

- Se a foto do jogo vier errada (homônimo), ainda não há botão de
  buscar de novo: dá para desligar a foto nos Ajustes, mas trocar a
  foto de um jogo específico fica para uma próxima versão.
- O timer na nuvem Tuya segue retornando o erro 28841101 (serviço não
  liberado no projeto), mesmo com as estatísticas da nuvem
  funcionando pelo Beta APIs; ticket aberto com a Tuya.
- Validações no PC/celular reais ainda pendentes: RAM real do desktop
  na bandeja, jogo real etiquetando a sessão, chave do SteamGridDB
  colada nos Ajustes buscando capa, foto do jogo no Samsung e widgets
  no launcher. O provado antes do lançamento foi em emulador/testes.
- Tarifa branca: horários de dias úteis ainda a confirmar em fonte
  oficial (valores já são os da ANEEL); escala da energia acumulada
  da tomada em validação. Coleta em segundo plano pode atrasar com
  restrição de bateria; sessões/regras têm resolução de cerca de
  15 minutos com o app fechado.
- Instaladores do computador sem assinatura (app pessoal): o
  SmartScreen pode avisar no Windows — "Mais informações → Executar
  assim mesmo", só baixando da página oficial. SHA-256 publicado
  junto de cada pacote. Windows Hello lembrando a senha do cofre é
  conveniência, não passkey; a senha digitada é o caminho forte.

---

## v3.1 — 28/12/2026 — Android + Windows + Linux juntos

- **Timer na nuvem Tuya** no cartão de agendamento: criar, listar, pausar, ativar e excluir timer que fica na nuvem para ligar/desligar todos os dias ou em data única. Celular desligado não impede o disparo se a tomada estiver online na hora; se o serviço não estiver assinado no projeto, o app mostra o erro real. Dias da semana específicos ainda não entram porque a ordem nas docs da Tuya diverge — sem chute.
- **Alertas de falha elétrica**: quando a tomada reporta o DP `fault` (sobrecorrente, sobretensão, sobrepotência e abaixo do esperado), o app registra no centro de mensagens e avisa uma vez por episódio; quando normaliza, avisa também. Sem DP `fault` na leitura, é sem coleta — nunca "sem falha" inventado.
- **Centro de mensagens e não perturbe** em Ajustes › Alertas: caixa de entrada com não lidas, marcar como lidas e limpar. Dentro do não perturbe, mensagem deste centro fica só na caixa (alertas antigos seguem as regras deles); falha crítica só fura se você deixar ligado.
- **Contador de chamadas/cota Tuya** na Saúde do app e em Ajustes › Diagnóstico: chamadas contadas neste celular no mês, limite configurável (padrão 26.000 do trial pesquisado), percentual e projeção rotulada pelo ritmo. Não é fatura oficial e não inclui Smart Life, outro celular ou PC.
- **Webhooks Discord/Telegram opt-in** em Ajustes › Alertas, desligados por padrão: URL/token são credenciais cifradas só neste celular, mascaradas na tela, fora de sincronização e exportação, com mensagem de teste e respeito ao não perturbe.
- **Away/saiu de casa opt-in**: compara o Wi-Fi atual deste celular com o Wi-Fi de casa configurado e só avisa se o consumo continuar acima do limiar pelo tempo escolhido. Sem permissão/localização/Wi-Fi legível, o estado é sem leitura. Nunca desliga por inferência.
- **Sugestão proativa explicável**: com base medida suficiente de standby nos últimos 7 dias, o app pode sugerir revisar standby mostrando horas, kWh e custo estimado da base. Sem base, silêncio. Dá para ignorar sugestões por 30 dias; nada é desligado sem você aprovar.
- **Correções**: emojis das faixas de potência no Samsung, números dos cartões Windows sem sobrepor em janela menor, PC sincronizando junto com o celular (app aberto em segundos; segundo plano na coleta de cerca de 15 min), cor dos widgets ao voltar ao verde clássico e widgets de tomadas diferentes atualizando todos.
- **Windows e Linux na mesma versão e notas**: o painel mostra mensagens recentes, não perturbe, cota contada no celular, Away configurado, webhooks ligados/desligados e timers na nuvem do snapshot seguro — sem SSID, URL, token, chat, Device ID ou chaves. Configurar continua no celular. No Linux, a sessão fica no Secret Service do sistema (GNOME Keyring/KWallet) e o cofre abre só com a senha; sem cofre do sistema, o login não guarda sessão em arquivo.

Bugs conhecidos / limites honestos:

- A energia oficial da nuvem Tuya aguarda a liberação do Statistics Service no projeto (ticket aberto com a Tuya); enquanto isso o cartão mostra o erro da Tuya e o app usa a estimativa local, sem inventar número.
- Os horários da tarifa branca em dias úteis ainda estão a confirmar em fonte oficial (os valores já são os da ANEEL).
- A escala da energia acumulada da tomada ainda está em validação.
- Com restrição de bateria, a coleta em segundo plano pode atrasar (guia em Ajustes).
- Agendamentos locais de horário fixo rodam neste celular e não sincronizam/exportam. Timer na nuvem depende do serviço Tuya assinado, da tomada online na hora e ainda precisa validar no aparelho real se aparece no Smart Life; dias da semana específicos ficaram fora até confirmar a ordem do `loops`.
- Away depende de permissão de localização, localização ligada e Wi-Fi legível; sem leitura, ele não afirma que você saiu.
- Se o Wi-Fi cair, a volta da tomada à rede depende dela e do roteador; passar a senha do Wi-Fi de novo continua sendo pelo Smart Life.
- Timer na nuvem, falha elétrica real, Away, webhooks, widgets no launcher Samsung, Material You dinâmico e duas tomadas reais seguem validação no aparelho/conta real; login/cofre no Linux seguem validação num desktop Linux real.

## v3.0 — 26/12/2026 — Android + Windows juntos

Lote completo de uma vez: sessões, tile e atalhos, regras por condição, calendário e faixas de potência, tarifa pela fatura, visual novo, confiabilidade reforçada, cofre de chaves para comandar pelo app Windows e bloqueio com biometria/PIN aqui e Windows Hello no PC.

- Sessões de uso no Consumo: o app agrupa o histórico medido de cada tomada em sessões com duração, energia e custo estimados, potência média e máxima e cobertura — lacuna de coleta quebra a sessão sem inventar energia. Limiares ajustáveis em Ajustes.
- Tile nas Configurações Rápidas e atalhos no ícone do app: o tile mostra a potência só com leitura fresca e nunca desliga a tomada — desligar continua pedindo confirmação dentro do app. Atalhos por tomada e "desligar em 30 min" com confirmação.
- Caixa-preta de crash: se o app fechar por erro, na próxima abertura ele mostra um relatório sem chaves nem identificadores, com botão para copiar. Dois fechamentos seguidos ao abrir ligam o modo seguro, que mantém leitura e comando funcionando.
- Medidor que respira: o arco pulsa de leve e muda de tom conforme a faixa real de potência, só com leitura fresca — leitura velha continua cinza e parada. Estados vazios ganharam ilustração e botão de ação, e trocar de aba ou de tomada ficou suave.
- Saúde do app agora vigia a coleta: cobertura medida por tomada e aviso acionável se o coletor parar. E se a hora do celular estiver errada, o app avisa — relógio torto quebra a conexão com a Tuya — com atalho para corrigir.
- Botão atualizar consertado: tocar no ↻ agora busca leitura fresca e atualiza a medição na hora, sem precisar sair e reabrir o app. Se a busca falhar, o aviso é honesto em vez de silêncio.
- Regras por condição elétrica em Ajustes: "potência abaixo/acima de X W por Y minutos" (janela de horário opcional) pode só avisar, perguntar se desliga ou desligar automaticamente — este último só com regra explícita sua, confirmada na criação. Lacuna de coleta não dispara, e as regras ficam só neste celular (não sincronizam nem exportam, para não disparar em dois aparelhos).
- Controles nativos da tomada em Ajustes: volta após queda de energia (relay_status), trava do botão físico (child_lock) e LED do botão — só os que a sua tomada realmente expõe nas functions dela; o que ela não expõe fica dito na tela, sem controle inventado. Comando com confirmação relendo o estado.
- Calendário mensal e faixas de potência no Consumo: energia estimada por dia do mês (dia sem coleta aparece como "sem coleta", nunca zero disfarçado) e tempo/energia em desligada, standby, idle, uso e jogo, com limiares ajustáveis — lacuna e transição liga/desliga ficam fora da conta, com a cobertura dita na tela.
- Tarifa pela fatura em Ajustes: total da conta ÷ kWh faturados vira o custo médio efetivo por kWh (com a CIP separável), rotulado como custo médio da fatura — nunca como tarifa da EDP. Você escolhe se usa; a base EDP fica guardada e volta ao desligar o modo, sem somar imposto e bandeira em dobro.
- Visual: boas-vindas em tela cheia na primeira abertura sem configuração (pulável, revisível em Ajustes › Ajuda), ícone do app trocável nas cores dos temas, tema automático por horário (claro de dia, escuro à noite), widget termômetro da meta do ciclo e cartão "seu dia em energia" compartilhável do dia medido — sem coleta hoje, ele avisa em vez de compartilhar zero inventado.
- Confiabilidade: livro de comandos por tomada (intenção → envio → confirmação, sem re-disparar comando interrompido), backup automático semanal criptografado com a sua senha e ensaio de restauração, snapshot antes de atualizar com conferência na primeira abertura da versão nova e arquivos locais com checksum (corrompido vai para quarentena, sem apagar o resto).
- App Windows acompanhando esta atualização, na mesma versão e nas mesmas notas: painel no PC com consumo, custo, gráficos e sessões sincronizados (última leitura sempre com a idade) e ligar/desligar pelo PC com o cofre de chaves novo em Ajustes — as chaves da Tuya sobem só criptografadas com uma senha sua (mínimo de 12 caracteres) para a sua área privada, e no PC só quem entrar na sua conta Google e digitar a senha abre o cofre; desligar pede confirmação e o comando só é dado como feito após a tomada confirmar. Apagar o cofre aqui revoga o acesso futuro do PC (quem já abriu antes continua com as chaves até você trocá-las na Tuya). O app Windows atualiza de dentro dele, conferindo o SHA-256 do instalador antes de abrir. O instalador Windows (`.exe` e `.msi`) saiu na mesma release, compilado pelo GitHub Actions.
- Bloqueio com biometria/PIN opcional em Ajustes: ao abrir o app, confirma com a digital, o rosto ou o PIN deste celular, igual aos apps que usam chave de acesso. No PC, o Windows Hello pode desbloquear o cofre se você marcar para lembrar neste PC. É conveniência local, não é passkey da conta Google: não muda o login, não substitui a senha do cofre (que continua sendo a recuperação) e não trava widgets, tile nem a coleta em segundo plano.
- Casa conectada: guia novo em Ajustes para vincular a conta Smart Life ao Google Home e à Alexa (voz e rotinas) e compartilhar com a família pelo Smart Life, sem entregar senha nem chaves. Medição W/kWh nesses apps não está confirmada para tomada vinculada por conta e segue aqui; papéis só ver/controlar/administrar dentro do app, painel web e Matter ainda não foram lançados — papéis e painel dependem de regras de acesso no Firebase validadas antes de abrir, e Matter depende da tomada suportar; o motivo está dito no guia.

Bugs conhecidos / limites honestos:

- A energia oficial da nuvem Tuya aguarda a liberação do Statistics Service no projeto (ticket aberto com a Tuya); enquanto isso o cartão mostra o erro da Tuya e o app usa a estimativa local, sem inventar número.
- Os horários da tarifa branca em dias úteis ainda estão a confirmar em fonte oficial (os valores já são os da ANEEL).
- A escala da energia acumulada da tomada ainda está em validação.
- Com restrição de bateria, a coleta em segundo plano pode atrasar (guia em Ajustes).
- No tamanho mínimo, o nome da tomada no widget pode encurtar com reticências; aumente um pouco o widget se acontecer.
- O resumo diário pelo canal privado antigo não é lido pelo Muse (o serviço é bloqueado do lado dele); o resumo semanal já usa o Firebase.
- Com várias tomadas, a tarifa e os horários de alerta são da casa toda, e o resumo diário antigo cobre só a tomada selecionada.
- Agendamentos de horário fixo rodam neste celular: ele precisa estar ligado e com internet na hora, e não sincronizam nem exportam para não disparar em dois aparelhos.
- Se o Wi-Fi cair, a volta da tomada à rede depende dela e do roteador; o Bluetooth do app detecta a tomada por perto, mas passar a senha do Wi-Fi de novo continua sendo pelo Smart Life.
- O tile das Configurações Rápidas precisa ser adicionado manualmente no editor do painel do Android.
- As sessões de uso têm a resolução da coleta (cerca de 15 minutos): início e fim são estimativas rotuladas, não o segundo exato.
- As regras por condição avaliam nas leituras da coleta (cerca de 15 minutos com o app fechado): a duração é observada nessa resolução, não no segundo exato.
- Ao trocar a cor do ícone, alguns launchers mudam o ícone de lugar ou tiram da tela inicial; é só arrastar de volta da gaveta de apps. Papéis dentro do app e painel web aguardam as regras de acesso do Firebase validadas — por segurança, não foram abertos nesta versão.
- O instalador Windows não é assinado digitalmente (app pessoal): o SmartScreen pode avisar na primeira instalação — baixe só da release oficial e confira o SHA-256 publicado.
- Windows Hello lembrando a senha é conveniência: a senha do cofre fica no cofre de credenciais do Windows e qualquer programa rodando na mesma conta do PC pode lê-la sem prompt — o Hello só confirma presença na tela. Sem marcar lembrar, vale só a senha digitada, que é o caminho forte.

## v2.9 — 25/12/2026

Um lote inteiro de uma vez: temas, meta de custo, agendamento, comparações, saúde do app e Ajustes reorganizados.

- **Temas para o app inteiro**: seis temas próprios com amostras de cor em Ajustes — Floresta Elétrica, Luz do Dia e Céu da Manhã (claros), Oceano Profundo, Violeta Neon e Terra Quente — além do Material You. A escolha vale para o app inteiro e para os widgets, sincroniza com a conta e vai no exportar/importar.
- **Meta mensal e ciclo de faturamento**: meta de custo em reais com dia de fechamento do ciclo, cartão no Consumo com gasto medido, porcentagem, dias restantes e projeção rotulada com a base — sem base suficiente, diz "coletando" em vez de chutar. Avisos em 80% e 100% da meta, uma vez por ciclo.
- **Agendamento, contagem e auto-off**: contagem regressiva e auto-off com confirmação clara antes de desligar e aviso 5 minutos antes; horário fixo e recorrente rodam neste celular, com os limites ditos na tela. Nada dispara sem você configurar.
- **Comparações de custo**: hoje até agora contra o mesmo dia da semana passada, ciclo atual contra o anterior no mesmo ponto e custo do standby projetado em reais por mês com a base mostrada — só com dados medidos, sem coleta nunca vira zero.
- **Saúde do app num lugar só**: última leitura e falhas por tomada, coleta, bateria, notificações, nuvem Tuya, Firebase e atualizações, cada item com ação de correção. Sem dado, "sem registro".
- **Ajustes com busca e categorias**: categorias por objetivo, busca no topo ("conta de luz" acha a tarifa, "desligar sozinho" acha o auto-off), resumo do estado real em cada linha e pendências só quando há algo acionável.

Limite honesto: agendamentos de horário fixo rodam neste celular (precisa estar ligado e com internet na hora) e não sincronizam nem exportam, para não disparar em dois aparelhos.

## v2.8 — 25/12/2026

- **Várias tomadas, um app só**: seletor de tomadas no topo do Início
  (toque para trocar, segure para renomear ou remover), cada uma com
  estado, leitura, histórico, alertas e coleta próprios, sem misturar
  os dados. A tomada atual migra sem perder nada.
- **Procurar tomadas na sua conta**: tela de procurar em tela cheia,
  no mesmo estilo das Novidades, que encontra as tomadas da conta
  Tuya, mostra se estão online e adiciona com nome e ícone em poucos
  toques; também pelo ID, com detecção por Bluetooth como apoio.
  Limite honesto: passar a senha do Wi-Fi (pareamento) continua pelo
  Smart Life.
- **Ranking do dia e widgets por tomada**: cartão "Suas tomadas hoje"
  com o ranking de consumo do dia, aba Consumo da tomada selecionada
  e widgets configuráveis por tomada.
- **Gráficos que falam**: medidor e gráficos com descrição falada
  (TalkBack) usando os dados reais, dizendo "sem coleta" e "última
  potência medida" quando for o caso.

## v2.7 — 25/12/2026

- **Medidor honesto quando a tomada cai**: offline ou com leitura
  velha, o medidor fica cinza, o número diminui e o rótulo mostra
  "última potência medida" com a idade dela, no app e nos widgets.
  Verde com "potência agora" só com leitura fresca.
- **Potência cinza não entra no histórico**: só leitura fresca e
  confirmada online é registrada — histórico, gráficos, contas de
  consumo, resumos, CSV, sincronização e alertas. Período offline
  vira lacuna de coleta, nunca potência repetida nem zero
  inventado. A linha do gráfico de potência quebra na lacuna.

## v2.6 — 25/12/2026

- **Tela de Novidades em tela cheia**: ao atualizar, o app abre uma tela
  nova com banner, a data da versão e uma seção para cada novidade —
  feche no X ou no botão Entendi no fim.
- **Bugs conhecidos e histórico na mesma tela**: o que ainda está em
  validação aparece sem esconder, e o histórico recolhível mostra as
  versões anteriores. Dá para reler quando quiser em Ajustes.

## v2.5 — 24/12/2026

- **Tomada offline detectada de verdade**: se o Wi-Fi cair, o app
  mostra o selo "Offline na Tuya" com a idade da última leitura, em
  vez de tratar leitura velha como atual — e volta a medir sozinho
  quando ela reaparecer na rede.
- **Cartão de ajuda quando a tomada some**: passos para reconectar
  (conferir no Smart Life, tirar e pôr na parede, roteador 2,4 GHz)
  e botão para procurar sinais Tuya por Bluetooth por perto. Limite
  honesto: passar a senha do Wi-Fi de novo continua sendo pelo
  Smart Life.
- **Ligar/desligar mais confiável**: o app descobre o interruptor
  certo da sua tomada, espera a confirmação com mais paciência e, se
  não confirmar, mostra um diagnóstico claro em vez de só dizer que
  falhou.

## v2.4 — 24/12/2026

- **Atualização de dentro do app**: em Ajustes, o cartão Atualizações
  verifica a versão nova neste repositório, mostra as novidades, baixa
  o APK conferindo tamanho, hash e assinatura, e abre o instalador do
  Android. Sem precisar de link de APK.
- Widgets responsivos de verdade: cada um se adapta ao tamanho
  colocado na tela inicial, gráfico sem esticar, sem espaço morto e
  sem título cortado.
- Widgets redesenhados no padrão do app: caixinhas centralizadas e
  selo de estado com respiro.
- Ao trocar de tomada nas configurações, a leitura e os caches da
  tomada antiga são limpos da tela e dos widgets.
- Barrinha de uso/standby neutra enquanto ainda não há dado medido
  (não finge proporção).
- Bandeira tarifária de janeiro/2027 verde confirmada pela ANEEL:
  sem adicional, igual a dezembro/2026.

## v2.3 — 24/12/2026

- Widgets responsivos: cada um lê o tamanho real colocado e se
  redesenha ao redimensionar (gráfico sem esticar, sem espaço morto,
  sem título cortado; o secundário some no aperto).
- Cartão "🔄 Atualizações" em Ajustes (canal ainda não configurado
  nesta versão).

## v2.1 / v2.2 — 24/12/2026

- Widgets redesenhados no padrão do app: caixinhas de métrica
  centralizadas, selo de estado com respiro e selinhos de tensão,
  corrente e tarifa — sem texto corrido.
- Cache limpo ao trocar de tomada nas configurações.
- Barrinha de uso/standby neutra sem dado medido.
- Bandeira de janeiro/2027 verde (ANEEL).

## v2.0 — 23/12/2026

- **Exportar/importar configurações** para outro celular: arquivo com
  configurações, histórico e, opcionalmente, as chaves da Tuya. Com
  chaves, a criptografia por senha é obrigatória; a importação valida
  tudo antes, mostra um resumo e mescla o histórico sem duplicar.

## v1.9.1 — 23/12/2026

- Correção da assinatura da consulta de estatísticas da nuvem Tuya.
  A consulta passou a responder que o serviço de estatísticas ainda
  não está liberado no projeto (aguardando a Tuya); enquanto isso, o
  app usa a estimativa local, sem inventar número.

## v1.9 — 23/12/2026

- **Visual Material You** opcional: cores dinâmicas do papel de
  parede (Android 12+) no app inteiro e nos 4 widgets. Em aparelhos
  mais antigos, visual verde com aviso honesto.

## v1.8.1 — 23/12/2026

- Respiro do número grande no medidor circular: não encosta mais no
  arco.

## v1.8 — 23/12/2026

- **Login com conta Google (Firebase)** e sincronização de métricas,
  histórico e configurações do app, com restauração em aparelho novo.
  As chaves da Tuya nunca são sincronizadas.

## v1.7.3 — 23/12/2026

- Correção do corte de texto nas caixinhas de métrica ("0,08 kWh"
  virava "0,08 k") e revisão completa de bugs: o toque duplo no
  widget não pula mais a confirmação de desligar e nenhum número é
  mostrado sem dado medido.

## v1.7.2 — 23/12/2026

- Correção do fechamento do app ao abrir e blindagem por cartão.

## v1.7.1 — 23/12/2026

- Cartões de consumo redesenhados: métricas grandes centralizadas nas
  caixinhas, barrinhas de proporção e explicação recolhida em
  "Como é calculado".

## v1.7 — 23/12/2026

- Painel "Dados de hoje" e consumo estimado **até aqui** (hoje e mês,
  até a última leitura real) — saiu a projeção "se ficar assim 24h".
- Tempo de uso e standby, mapa de calor de consumo por hora com
  horário de pico e linha do tempo de eventos detectados.
- Gráficos clicáveis mostrando valor e total; puxar para baixo na
  tela Início atualiza a medição.
- Exportação do histórico em CSV.
- Alertas de standby longo e de consumo acima do padrão observado.
- Curva de preço da tarifa branca da EDP São Paulo.
- Energia oficial da nuvem Tuya com estimativa local de reserva.
- Mini tutorial de primeira conexão e tela de novidades/bugs
  conhecidos ao atualizar.
- Revisão completa do código antes da entrega: o widget nunca faz o
  contrário do botão tocado, leitura incompleta não apaga a última
  boa, dia sem coleta aparece como "sem coleta" (nunca zero
  disfarçado) e toda falha mostra a idade da última leitura.

## v1.6 — 20/12/2026

- Design novo: gradiente verde-profundo, abas em pílula flutuante,
  medidor circular animado, gráficos refinados, Ajustes em seções e
  ícone novo.
- **4 widgets** para a tela inicial (Pequeno, Médio, Custo do dia e
  Grande com gráfico de 7 dias), todos com botão de ligar/desligar e
  confirmação ao desligar.
- 23 correções de bugs.

## v1.5 — 20/12/2026

- Histórico de leituras com cópia de segurança e restauração:
  atualizar o app por cima não perde leituras, configuração nem
  chaves.
- Interface em abas: Início, Consumo e Ajustes.
- Medidor circular de potência na tela inicial.

## v1.4 — 20/12/2026

- Novas tentativas automáticas em falhas de rede ao ler a tomada.
- O widget preserva a última leitura boa e mostra "Sem conexão" com
  o horário, em vez de erro técnico.

## v1.3 — 20/12/2026

- **Tarifa regional EDP São Paulo** (Jacareí/SP): bandeira
  selecionável, ICMS por faixa de consumo e PIS/COFINS configurável,
  com o custo estimado sempre rotulado como estimativa.

## v1.2 — 20/12/2026

- Confirmação ao desligar, no app e no widget.
- Consumo de hoje, 7 dias e 30 dias em kWh e R$, com gráfico de
  barras dos últimos 7 dias.
- Coleta em segundo plano a cada ~15 minutos.
- Alertas de muitas horas de consumo e de consumo alto.
- Widget com custo do dia e cor por estado.

## v1.1 — 20/12/2026

- Correção da criptografia das chaves da Tuya guardadas no aparelho.

## v1.0 — 20/12/2026

- Primeira versão: estado da tomada, potência, tensão, corrente,
  energia acumulada e custo estimado, com botão de ligar/desligar
  remotamente, histórico simples, configuração das chaves da Tuya e
  widget para a tela inicial.

## Bugs e limites conhecidos (atuais)

- A energia oficial da nuvem Tuya aguarda a liberação do serviço de
  estatísticas no projeto (ticket aberto com a Tuya); enquanto isso o
  cartão mostra o erro da Tuya e o app usa a estimativa local, sem
  inventar número.
- Os horários da tarifa branca em dias úteis ainda estão a confirmar
  em fonte oficial (os valores já são os da ANEEL).
- A escala da energia acumulada da tomada ainda está em validação.
- Com restrição de bateria, a coleta em segundo plano pode atrasar
  (há um guia em Ajustes).
- No tamanho mínimo, o nome da tomada no widget pode encurtar com
  reticências; aumente um pouco o widget se acontecer.
- Com várias tomadas, a tarifa e os horários de alerta são da casa
  toda, e o resumo diário pelo canal antigo cobre só a tomada
  selecionada (o resumo semanal já usa o Firebase).
- Se o Wi-Fi cair, a volta da tomada à rede depende dela e do
  roteador; o Bluetooth do app detecta a tomada por perto, mas
  passar a senha do Wi-Fi de novo continua sendo pelo Smart Life.

- Agendamentos de horário fixo rodam neste celular: ele precisa
  estar ligado e com internet na hora, e não sincronizam nem
  exportam para não disparar em dois aparelhos.
