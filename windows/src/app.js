// TomadaSmart desktop (Windows + Linux) v3.3 — frontend puro.
// Sherlock: nenhum token passa por aqui. Login, cofre do sistema e leitura
// do Firestore vivem no Rust; este arquivo só recebe dados já filtrados
// (sem código de sincronização, sem chaves da Tuya) e desenha o painel.
"use strict";
var L = window.TomadaLogic;
var $ = function (id) { return document.getElementById(id); };

var THEMES = [
  { id: "verde", name: "Floresta Elétrica", sub: "o verde escuro clássico", sw: "linear-gradient(135deg,#0E7A38,#0A120D)" },
  { id: "claro", name: "Luz do Dia", sub: "claro · verde-menta", sw: "linear-gradient(135deg,#FFFFFF,#AFC9B6)" },
  { id: "ceu", name: "Céu da Manhã", sub: "claro · azul sereno", sw: "linear-gradient(135deg,#FFFFFF,#7DD3FC)" },
  { id: "oceano", name: "Oceano Profundo", sub: "azul-noite · ciano", sw: "linear-gradient(135deg,#0369A1,#06121F)" },
  { id: "violeta", name: "Violeta Neon", sub: "roxo escuro · lilás", sw: "linear-gradient(135deg,#7C3AED,#140B24)" },
  { id: "terra", name: "Terra Quente", sub: "âmbar · terroso", sw: "linear-gradient(135deg,#C2410C,#1B1208)" },
];

var state = {
  demo: false, data: null, deviceIndex: 0, timer: null,
  vaultUnlocked: false, vaultDevices: [], plugBusy: false,
  update: null, updateArmed: false, updateBusy: false,
  platform: "", keyringLabel: "",
  theme: localStorage.getItem("ts-theme") || "",
  autoTheme: localStorage.getItem("ts-auto-theme") === "1",
  // Configurações persistentes: o arquivo desktop-settings.json
  // (Rust) manda; o localStorage acima é só espelho de abertura.
  desktopSettings: null, settingsSyncError: "",
  closeToTray: localStorage.getItem("ts-close-to-tray") === "1",
  vaultLockHide: localStorage.getItem("ts-vault-lock-hide") !== "0",
  fromCache: false, lastCachedSignature: "",
};

function invoke(cmd, args) {
  if (window.__TAURI__ && window.__TAURI__.core) {
    return window.__TAURI__.core.invoke(cmd, args || {});
  }
  return Promise.reject(new Error("fora do app desktop (prévia no navegador)"));
}
function inTauri() { return !!(window.__TAURI__ && window.__TAURI__.core); }

/* Plataforma vem do Rust (auth_status/check_update): a UI nunca chuta.
   Sem ela (prévia no navegador), os textos ficam neutros e a opção
   Windows Hello fica escondida — Hello só existe no Windows; no Linux
   a sessão fica no Secret Service e o cofre abre só com a senha. */
function platformLabel() { return state.platform || "Computador"; }
function applyPlatform(platform, keyringLabel) {
  if (platform) state.platform = platform;
  if (keyringLabel) state.keyringLabel = keyringLabel;
  var p = platformLabel(), isWin = p === "Windows", isLinux = p === "Linux";
  document.title = "TomadaSmart para " + p;
  if (platform) {
    var v = $("app-version").textContent;
    if (v.indexOf("·") < 0) $("app-version").textContent = v + " · " + p;
    var f = $("footer-version").textContent;
    if (f.indexOf(" para ") < 0) $("footer-version").textContent = f + " para " + p;
  }
  $("settings-system-title").textContent = p;
  $("autostart-label").textContent =
    "Iniciar com o " + (isWin || isLinux ? p : "sistema") + " (minimizado na bandeja)";
  $("hello-remember-row").hidden = !isWin;
  $("hello-note").hidden = !isWin;
  if (!isWin) $("opt-vault-hello-remember").checked = false;
  $("update-note").textContent =
    "O download vem da mesma release oficial do Android. Antes de " +
    "instalar, o app confere tamanho e SHA-256 do pacote " + p + ". " +
    "Nada é baixado ou instalado sem a sua confirmação. Atualizar " +
    "pelo app mantém seus dados e configurações neste computador; " +
    "desinstalar manualmente marcando apagar os dados apaga o que " +
    "está local, mas o histórico e as configurações sincronizadas " +
    "voltam ao entrar na sua conta. " +
    (isWin
      ? "A atualização interna usa o instalador NSIS do usuário atual; " +
        "se você instalou pelo MSI, prefira o setup.exe nas próximas " +
        "instalações para não duplicar o app."
      : isLinux
        ? "Rodando como AppImage, o app troca o arquivo atual pelo novo " +
          "conferido; instalado via .deb, ele salva o AppImage conferido " +
          "em ~/Downloads e avisa — o .deb novo se instala pela página " +
          "da release. Nunca é oferecido instalador Windows aqui."
        : "");
  $("update-settings-note").textContent =
    "Atualização direto neste app: ele procura na mesma release oficial " +
    "do Android, mostra as novidades e, com a sua confirmação, baixa o " +
    "pacote " + p + " conferindo tamanho e SHA-256 antes de instalar. " +
    (isWin
      ? "O instalador não tem assinatura Authenticode (app pessoal) — o " +
        "SmartScreen pode avisar na primeira vez: “Mais informações” → " +
        "“Executar assim mesmo”, só para o instalador conferido por este " +
        "app ou baixado da página oficial do projeto."
      : isLinux
        ? "A sessão do Google fica no Secret Service do Linux (GNOME " +
          "Keyring/KWallet); sem um deles ativo, o login não guarda a " +
          "sessão e o app diz isso na tela. Windows Hello não existe no " +
          "Linux: o cofre de chaves abre só com a senha."
        : "");
}

/* ---------- temas ---------- */
function applyTheme(id) {
  if (!THEMES.some(function (t) { return t.id === id; })) id = "verde";
  document.documentElement.setAttribute("data-theme", id);
  document.querySelectorAll(".theme-card").forEach(function (el) {
    el.classList.toggle("active", el.getAttribute("data-theme-id") === id);
  });
  if (state.data) drawCharts(currentDevice());
}
function resolveAutoTheme() {
  return window.matchMedia("(prefers-color-scheme: light)").matches ? "claro" : "verde";
}
function currentThemeChoice() {
  return state.autoTheme ? resolveAutoTheme() : (state.theme || "verde");
}
function buildThemeGrid() {
  var grid = $("theme-grid"); grid.innerHTML = "";
  THEMES.forEach(function (t) {
    var b = document.createElement("button");
    b.type = "button"; b.className = "theme-card"; b.setAttribute("data-theme-id", t.id);
    b.innerHTML = '<div class="theme-swatch" style="background:' + t.sw + '"></div>' +
      "<strong></strong><br><span class='muted small'></span>";
    b.querySelector("strong").textContent = t.name;
    b.querySelector("span").textContent = t.sub;
    b.addEventListener("click", function () {
      state.theme = t.id; state.autoTheme = false;
      $("opt-auto-theme").checked = false;
      applyTheme(t.id);
      saveDesktopSettings({ theme: t.id, autoTheme: false });
    });
    grid.appendChild(b);
  });
}

/* ---------- configurações persistentes (arquivo + nuvem) ---------- */
/* O arquivo desktop-settings.json no Rust é a fonte da verdade;
   o localStorage é só espelho para a primeira pintura. Na primeira
   carga sem arquivo, os valores atuais do localStorage migram.
   Ao logar, o Rust baixa users/{uid}/desktopSettings/app e aplica
   o mais novo (last-write-wins); mudar aqui grava no arquivo já e
   sobe com debounce/retry no Rust. Nenhum segredo entra nisso. */
function mirrorSettingsToLocalStorage(settings) {
  try {
    localStorage.setItem("ts-theme", settings.theme || "");
    localStorage.setItem("ts-auto-theme", settings.autoTheme ? "1" : "0");
    localStorage.setItem("ts-close-to-tray", settings.closeToTray ? "1" : "0");
    localStorage.setItem("ts-vault-lock-hide", settings.vaultLockHide ? "1" : "0");
  } catch (e) { /* espelho é conveniência; o arquivo manda */ }
}
function renderDesktopSettingsStatus() {
  var el = $("desktop-settings-status");
  if (!el) return;
  el.textContent = state.settingsSyncError
    ? "Configurações salvas neste computador; " + state.settingsSyncError + "."
    : "Tema e opções deste computador ficam salvos em arquivo local " +
      "e sincronizados na sua conta (só opções, nenhum segredo): " +
      "atualizar ou reinstalar não apaga.";
}
function applyDesktopSettings(status) {
  if (!status || !status.settings) return;
  var settings = status.settings;
  state.desktopSettings = settings;
  state.settingsSyncError = status.syncError || "";
  state.theme = settings.theme || "";
  state.autoTheme = !!settings.autoTheme;
  state.closeToTray = !!settings.closeToTray;
  state.vaultLockHide = settings.vaultLockHide !== false;
  mirrorSettingsToLocalStorage(settings);
  $("opt-auto-theme").checked = state.autoTheme;
  $("opt-tray").checked = state.closeToTray;
  $("opt-vault-lock-hide").checked = state.vaultLockHide;
  $("opt-game-detector").checked = !!settings.gameDetectorEnabled;
  $("opt-game-art").checked = settings.gameArtEnabled !== false;
  applyTheme(currentThemeChoice());
  renderDesktopSettingsStatus();
}
function saveDesktopSettings(patch) {
  // Espelho otimista: a tela já reflete; o arquivo grava no Rust.
  if (state.desktopSettings) {
    Object.keys(patch).forEach(function (k) { state.desktopSettings[k] = patch[k]; });
    mirrorSettingsToLocalStorage(state.desktopSettings);
  }
  if (!inTauri()) return Promise.resolve();
  return invoke("set_desktop_settings", { patch: patch })
    .then(applyDesktopSettings)
    .catch(function (e) {
      state.settingsSyncError = "não consegui salvar neste PC: " + e;
      renderDesktopSettingsStatus();
    });
}
function loadDesktopSettings() {
  if (!inTauri()) return Promise.resolve();
  var keys = ["ts-theme", "ts-auto-theme", "ts-close-to-tray", "ts-vault-lock-hide"];
  var hasExplicit = keys.some(function (k) {
    try { return localStorage.getItem(k) !== null; } catch (e) { return false; }
  });
  return invoke("get_desktop_settings", {
    migration: {
      theme: localStorage.getItem("ts-theme") || "",
      autoTheme: localStorage.getItem("ts-auto-theme") === "1",
      closeToTray: localStorage.getItem("ts-close-to-tray") === "1",
      vaultLockHide: localStorage.getItem("ts-vault-lock-hide") !== "0",
      hasExplicit: hasExplicit,
    },
  }).then(applyDesktopSettings).catch(function () {
    // Sem o arquivo, o espelho localStorage segue valendo na tela.
  });
}
function syncDesktopSettings() {
  if (!inTauri() || state.demo) return Promise.resolve();
  return invoke("sync_desktop_settings")
    .then(applyDesktopSettings)
    .catch(function (e) {
      // Erro visível nos Ajustes/diagnóstico; o arquivo local manda.
      state.settingsSyncError = String(e);
      renderDesktopSettingsStatus();
    });
}

/* ---------- demonstração (dados de exemplo, rotulados) ---------- */
function demoData() {
  var now = Date.now(), samples = [], summaries = [];
  for (var i = 96; i >= 0; i--) {
    var t = now - i * 15 * 60000, h = new Date(t).getHours();
    var base = (h >= 19 && h <= 23) ? 180 : (h >= 9 && h <= 18 ? 95 : 8);
    samples.push({ t: t, w: Math.round(base + 35 * Math.sin(i / 5) + (i % 7)), on: true });
  }
  for (var d = 13; d >= 0; d--) {
    var day = new Date(now - d * 86400000);
    var kwh = 1.1 + 0.35 * Math.sin(d / 2.3) + (d % 3) * 0.12;
    summaries.push({ dia: L.dayKey(day), parcial: d === 0, kwh_estimado: +kwh.toFixed(3),
      custo_estimado_brl: +(kwh * 0.92).toFixed(2), tarifa_brl_kwh: 0.92,
      tempo_observado_min: d === 0 ? 620 : 1400, leituras: d === 0 ? 42 : 94,
      updatedAtMs: now - 12 * 60000 });
  }
  return { demo: true, syncedAtMs: now - 12 * 60000,
    settings: { visualTheme: "verde", billingCycleDay: 10, goalMonthlyCost: "60,00",
      sessionActiveW: 15, sessionIdleEndMin: 30, sessionMinMin: 10 },
    devices: [{ name: "Tomada Smart PC (exemplo)", icon: "🖥️", summaries: summaries, samples: samples },
              { name: "Tomada da TV (exemplo)", icon: "📺", summaries: summaries.slice(4),
                samples: samples.map(function (s) { return { t: s.t, w: Math.round(s.w * 0.4), on: s.on }; }) }],
    batch: { updatedAtMs: now - 12 * 60000, unread: 1,
      dnd: { enabled: true, start: "22:00", end: "07:00", activeNow: false, criticalBypass: true },
      quota: { month: L.dayKey(new Date(now)).slice(0, 7), used: 1234, limit: 26000,
        percent: 4.7, projected: 5200, status: "dentro do limite configurado" },
      away: { enabled: false, thresholdW: 60, sustainedMin: 30 },
      webhooks: { discordEnabled: false, telegramEnabled: false },
      messages: [{ type: "info", title: "Exemplo de mensagem", body: "Demonstração: nenhum dado real.",
        deviceName: "Tomada Smart PC (exemplo)", timeMs: now - 30 * 60000, read: false, critical: false }],
      cloudTimers: [] } };
}

function syncAgeText(data) {
  var synced = data && data.syncedAtMs;
  var prefix = data && data.fromCache
    ? "cache local (último dado bom sincronizado) · " : "";
  return synced
    ? prefix + "última sincronização " + L.ageLabel(synced) + " · " +
      new Date(synced).toLocaleString("pt-BR")
    : prefix + "idade da sincronização desconhecida";
}

/* ---------- painel ---------- */
function currentDevice() {
  if (!state.data || !state.data.devices.length) return null;
  return state.data.devices[Math.min(state.deviceIndex, state.data.devices.length - 1)];
}
function show(view) {
  state.view = view;
  $("view-login").hidden = view !== "login";
  $("view-panel").hidden = view !== "panel";
  $("view-settings").hidden = view !== "settings";
}
function render() {
  var data = state.data;
  $("demo-bar").hidden = !state.demo;
  if (!data) { show("login"); return; }
  // Render de fundo (tick de 15 s, polling) NÃO expulsa quem está
  // nos Ajustes: sem isto, o opt-in/diagnóstico do detector de
  // jogo sumia da tela em até 15 s (Da Vinci, print 29/12/2026).
  // Login/demo nascem em "login"/sem vista e caem no painel.
  show(state.view === "settings" ? "settings" : "panel");
  $("sync-age").textContent = syncAgeText(data);
  // Tema sincronizado do Android só vale se a pessoa não escolheu aqui.
  if (!state.theme && !state.autoTheme && data.settings && data.settings.visualTheme) {
    applyTheme(data.settings.visualTheme === "material_you" ? "verde" : data.settings.visualTheme);
  }
  var pills = $("device-pills"); pills.innerHTML = "";
  data.devices.forEach(function (dev, i) {
    var b = document.createElement("button");
    b.type = "button"; b.className = "pill" + (i === state.deviceIndex ? " active" : "");
    b.textContent = ((dev.icon || "🔌") + " " + (dev.name || "Tomada")).trim();
    b.addEventListener("click", function () { state.deviceIndex = i; render(); });
    pills.appendChild(b);
  });
  var dev = currentDevice();
  if (!dev) {
    $("panel-status").textContent =
      "Conta conectada, mas nenhuma tomada sincronizada ainda. No Android, sincronize em Ajustes → Conta Google.";
    return;
  }
  $("panel-status").textContent = state.demo
    ? "Demonstração com dados de exemplo." : "";
  renderDevice(dev, data.settings || {});
  renderBatch(data.batch || null);
  if (typeof renderVault === "function") renderVault();
}
function renderBatch(batch) {
  var linesEl = $("batch-lines");
  var messagesEl = $("batch-messages");
  if (!linesEl || !messagesEl) return;
  linesEl.innerHTML = "";
  L.batchLines(batch).forEach(function (line) {
    var li = document.createElement("li");
    li.textContent = line;
    linesEl.appendChild(li);
  });
  messagesEl.innerHTML = "";
  var messages = batch && Array.isArray(batch.messages) ? batch.messages : [];
  messages.slice(-8).reverse().forEach(function (m) {
    var li = document.createElement("li");
    var left = document.createElement("span");
    left.textContent = (m.read ? "" : "● ") + (m.title || "Mensagem") +
      (m.body ? " — " + m.body : "") +
      (m.deviceName ? " · " + m.deviceName : "");
    var right = document.createElement("strong");
    right.textContent = isFinite(m.timeMs)
      ? new Date(m.timeMs).toLocaleString("pt-BR") : "sem horário";
    li.appendChild(left); li.appendChild(right); messagesEl.appendChild(li);
  });
}
/* Valor em blocos indivisíveis com unidade menor (Da Vinci):
   "15 h" e "24 min" nunca quebram no meio nem sobrepõem vizinho. */
function setChunks(el, chunks) {
  el.textContent = "";
  chunks.forEach(function (c, i) {
    if (i) el.appendChild(document.createTextNode(" "));
    var span = document.createElement("span"); span.className = "chunk";
    span.appendChild(document.createTextNode(c[0]));
    if (c[1]) { var u = document.createElement("span");
      u.className = "unit"; u.textContent = c[1]; span.appendChild(u); }
    el.appendChild(span);
  });
}
function renderDevice(dev, settings) {
  var now = Date.now();
  var samples = (dev.samples || []).slice().sort(function (a, b) { return a.t - b.t; });
  var last = samples.length ? samples[samples.length - 1] : null;
  var stale = !last || L.isStale(last.t, now);
  $("hero-name").textContent = ((dev.icon || "🔌") + " " + (dev.name || "Tomada")).trim();
  var stateEl = $("hero-state");
  if (!last) { stateEl.textContent = "sem leitura sincronizada"; stateEl.className = "pill-state stale"; }
  else if (stale) { stateEl.textContent = "dado velho — confira a idade"; stateEl.className = "pill-state stale"; }
  else { stateEl.textContent = last.on ? "ligada na última leitura" : "desligada na última leitura";
         stateEl.className = "pill-state " + (last.on ? "on" : "off"); }
  var powerEl = $("hero-power");
  powerEl.textContent = last ? L.fmtW(last.w) : "sem leitura";
  powerEl.className = "hero-power" + (stale ? " stale" : "");
  $("hero-power-label").textContent = stale && last
    ? "última potência medida (cinza = dado velho, não é agora)"
    : "última potência sincronizada";
  var ageEl = $("hero-age");
  ageEl.textContent = last
    ? "medida " + L.ageLabel(last.t, now) + " · " + new Date(last.t).toLocaleString("pt-BR")
    : "idade desconhecida — sem leitura sincronizada";
  ageEl.className = "age" + (stale ? " stale" : "");
  // Arco: escala 0–500 W só visual; acima disso satura (número manda).
  var arc = $("arc"), len = 267;
  var frac = last ? Math.min(1, Math.max(0, last.w / 500)) : 0;
  arc.style.strokeDasharray = len;
  arc.style.strokeDashoffset = String(len * (1 - frac));
  arc.setAttribute("class", "arc" + (stale ? " stale" : ""));

  var todayKey = L.dayKey(new Date(now));
  var today = (dev.summaries || []).find(function (s) { return s.dia === todayKey; });
  $("today-kwh").textContent = today ? L.fmtKwh(today.kwh_estimado) : "sem coleta";
  $("today-cost").textContent = today ? L.fmtBrl(today.custo_estimado_brl) : "—";
  if (today && isFinite(today.tempo_observado_min)) {
    setChunks($("today-observed"), [
      [String(Math.floor(today.tempo_observado_min / 60)), "h"],
      [String(today.tempo_observado_min % 60), "min"]]);
  } else $("today-observed").textContent = "—";
  $("today-samples").textContent = today && isFinite(today.leituras) ? String(today.leituras) : "—";
  $("today-note").textContent = today
    ? "Resumo parcial do celular" + (today.updatedAtMs ? ", atualizado " + L.ageLabel(today.updatedAtMs, now) : "") +
      ". Estimativa pelas leituras locais" + (isFinite(today.tarifa_brl_kwh) ? " · tarifa " + L.fmtBrl(today.tarifa_brl_kwh) + "/kWh" : "") + "."
    : "Ainda sem resumo de hoje sincronizado — não é zero, é ausência de coleta/sincronização.";

  var cycle = L.cycleRange(settings.billingCycleDay, now);
  var sum = L.sumSummaries(dev.summaries, cycle.startKey, cycle.endKey);
  $("cycle-range").textContent = "(" + cycle.start.toLocaleDateString("pt-BR") +
    " a " + new Date(cycle.end - 86400000).toLocaleDateString("pt-BR") + ")";
  $("cycle-kwh").textContent = L.fmtKwh(sum.kwh);
  $("cycle-cost").textContent = L.fmtBrl(sum.custo);
  $("cycle-days").textContent = String(sum.diasComColeta);
  var goal = L.parseBrNumber(settings.goalMonthlyCost);
  $("cycle-goal").textContent = goal ? L.fmtBrl(goal) : "sem meta";
  var showGoal = !!(goal && sum.custo !== null);
  $("goal-bar-wrap").hidden = !showGoal;
  if (showGoal) {
    var pct = Math.min(100, (sum.custo / goal) * 100);
    $("goal-bar-fill").style.width = pct + "%";
    $("goal-note").textContent = L.fmtNum(pct, 0) + "% da meta, somando só dias com coleta sincronizada.";
  }

  var sessions = L.detectSessions(samples, {
    activeW: settings.sessionActiveW, idleEndMin: settings.sessionIdleEndMin,
    minMin: settings.sessionMinMin });
  var ul = $("sessions"); ul.innerHTML = "";
  $("sessions-empty").hidden = sessions.length > 0;
  sessions.slice(0, 8).forEach(function (s) {
    var li = document.createElement("li");
    var mins = Math.round((s.endMs - s.startMs) / 60000);
    var left = document.createElement("span");
    left.textContent = new Date(s.startMs).toLocaleString("pt-BR") + " → " +
      (s.ongoing ? "em andamento na última leitura" : new Date(s.endMs).toLocaleTimeString("pt-BR")) +
      " · " + Math.floor(mins / 60) + "\u00a0h " + (mins % 60) + "\u00a0min";
    var right = document.createElement("strong");
    right.textContent = L.fmtKwh(s.kwh) + " · pico " + L.fmtW(s.maxW);
    li.appendChild(left); li.appendChild(right); ul.appendChild(li);
  });
  drawCharts(dev);
}

/* ---------- gráficos (canvas puro) ---------- */
function cssVar(name) {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}
function setupCanvas(cv) {
  var ratio = window.devicePixelRatio || 1;
  var w = cv.clientWidth || cv.parentElement.clientWidth - 40;
  var h = 180;
  cv.width = w * ratio; cv.height = h * ratio; cv.style.height = h + "px";
  var ctx = cv.getContext("2d"); ctx.scale(ratio, ratio);
  return { ctx: ctx, w: w, h: h };
}
function drawCharts(dev) {
  if (!dev) return;
  drawPower(dev); drawDays(dev);
}
function drawPower(dev) {
  var cv = $("chart-power"), samples = (dev.samples || []).slice().sort(function (a, b) { return a.t - b.t; });
  $("chart-power-empty").hidden = samples.length > 1;
  cv.hidden = samples.length <= 1;
  if (samples.length <= 1) return;
  var s = setupCanvas(cv), ctx = s.ctx, pad = 34;
  var maxW = Math.max.apply(null, samples.map(function (x) { return x.w; }).concat([10]));
  var t0 = samples[0].t, t1 = samples[samples.length - 1].t || t0 + 1;
  ctx.strokeStyle = cssVar("--stroke"); ctx.fillStyle = cssVar("--muted");
  ctx.font = "12px 'Segoe UI', sans-serif";
  [0, 0.5, 1].forEach(function (f) {
    var y = s.h - 24 - f * (s.h - 44);
    ctx.beginPath(); ctx.moveTo(pad, y); ctx.lineTo(s.w - 8, y); ctx.stroke();
    ctx.fillText(L.fmtW(maxW * f), 2, y + 4);
  });
  ctx.strokeStyle = cssVar("--accent-light"); ctx.lineWidth = 2.4; ctx.beginPath();
  var started = false, prev = null;
  samples.forEach(function (x) {
    var px = pad + ((x.t - t0) / Math.max(1, t1 - t0)) * (s.w - pad - 10);
    var py = s.h - 24 - (x.w / maxW) * (s.h - 44);
    if (!started || (prev && x.t - prev.t > 45 * 60000)) ctx.moveTo(px, py);
    else ctx.lineTo(px, py);
    started = true; prev = x;
  });
  ctx.stroke();
  ctx.fillStyle = cssVar("--muted");
  ctx.fillText(new Date(t0).toLocaleString("pt-BR"), pad, s.h - 6);
  var endLabel = new Date(t1).toLocaleString("pt-BR");
  ctx.fillText(endLabel, Math.max(pad, s.w - 8 - ctx.measureText(endLabel).width), s.h - 6);
}
function drawDays(dev) {
  var cv = $("chart-days");
  var days = (dev.summaries || []).slice().sort(function (a, b) { return a.dia < b.dia ? -1 : 1; }).slice(-14);
  $("chart-days-empty").hidden = days.length > 0;
  cv.hidden = days.length === 0;
  if (!days.length) return;
  var s = setupCanvas(cv), ctx = s.ctx, pad = 34;
  var maxK = Math.max.apply(null, days.map(function (d) { return d.kwh_estimado || 0; }).concat([0.1]));
  var bw = (s.w - pad - 10) / days.length;
  ctx.font = "11px 'Segoe UI', sans-serif";
  days.forEach(function (d, i) {
    var bh = ((d.kwh_estimado || 0) / maxK) * (s.h - 52);
    var x = pad + i * bw + 3, y = s.h - 28 - bh;
    ctx.fillStyle = cssVar("--accent");
    ctx.beginPath();
    // roundRect falta em WebView antigo (ex.: WebKitGTK velho):
    // sem fallback, a exceção derrubava o render inteiro.
    if (ctx.roundRect) ctx.roundRect(x, y, Math.max(4, bw - 6), bh, 4);
    else ctx.rect(x, y, Math.max(4, bw - 6), bh);
    ctx.fill();
    ctx.fillStyle = cssVar("--muted");
    ctx.fillText(d.dia.slice(8) + "/" + d.dia.slice(5, 7), x, s.h - 12);
    if (bw > 42) ctx.fillText(L.fmtNum(d.kwh_estimado, 2), x, y - 5);
  });
  ctx.fillStyle = cssVar("--muted");
  ctx.fillText("kWh", 2, 14);
}

/* ---------- dados / login ---------- */
function setBusy(busy) { $("btn-refresh").disabled = busy; $("btn-login").disabled = busy; }
function recentDayKeys() {
  // Só hoje no polling (Sherlock: ontem em todo ciclo estoura a
  // cota com várias tomadas; ontem vem na leitura completa).
  return [L.dayKey(new Date())];
}
/* Leitura leve mescla sobre a completa/cache sem apagar coleta
   (logic.js mergeDashboard, testado): hoje vazio/menor na leitura
   leve não apaga amostras nem resumo que já estavam aqui. */
function cacheSignature(data) {
  var samples = 0, summaries = 0;
  (data.devices || []).forEach(function (d) {
    samples += (d.samples || []).length;
    summaries += (d.summaries || []).length;
  });
  return (data.syncedAtMs || 0) + ":" + samples + ":" + summaries;
}
function cacheDashboardLocally(data) {
  if (!inTauri() || state.demo || !L.isGoodDashboard(data)) return;
  var signature = cacheSignature(data);
  if (signature === state.lastCachedSignature) return;
  state.lastCachedSignature = signature;
  invoke("cache_dashboard", { dashboard: data }).catch(function () {});
}
function loadCachedDashboard() {
  if (!inTauri() || state.demo) return Promise.resolve(false);
  return invoke("get_cached_dashboard").then(function (cached) {
    if (!cached || !L.isGoodDashboard(cached)) return false;
    if (state.data && L.isGoodDashboard(state.data) && !state.data.fromCache) return false;
    state.data = cached;
    state.fromCache = true;
    render();
    $("panel-status").textContent =
      "Mostrando o cache local do último dado bom sincronizado " +
      "(idade acima). Assim que a leitura nova chegar, ele atualiza.";
    return true;
  }).catch(function () { return false; });
}
function refresh(light) {
  if (state.demo) { state.data = demoData(); render(); return Promise.resolve(); }
  if (!inTauri()) return Promise.resolve();
  if (state.refreshing) return Promise.resolve();
  state.refreshing = true;
  setBusy(true);
  return invoke("fetch_dashboard", { recentDays: light ? recentDayKeys() : [] })
    .then(function (data) {
    state.data = L.mergeDashboard(state.data, data);
    state.fromCache = !!state.data.fromCache;
    render(); refreshVaultStatus();
    if (state.data.keptPrevious) {
      $("panel-status").textContent =
        "A leitura nova veio sem coletas; mantive o histórico que " +
        "já estava aqui (idade acima), sem apagar nada.";
    }
    cacheDashboardLocally(state.data);
  }).then(function () { state.pollBackoffMs = 0; state.nextPollMs = 0; })
  .catch(function (e) {
    // Backoff: erro/cota não vira martelada a cada 30 s.
    state.pollBackoffMs = Math.min(15 * 60000,
      state.pollBackoffMs ? state.pollBackoffMs * 2 : 60000);
    state.nextPollMs = Date.now() + state.pollBackoffMs;
    if (state.data && L.isGoodDashboard(state.data)) {
      // Offline/erro com dado bom na tela: ele fica, rotulado.
      $("panel-status").textContent =
        "Não consegui ler dados novos (" + e + "). Mostrando o " +
        (state.data.fromCache ? "cache local" : "último dado bom") +
        " com a idade acima — nada foi apagado.";
      return;
    }
    return loadCachedDashboard().then(function (hadCache) {
      if (!hadCache) {
        $("panel-status").textContent = "Não consegui ler os dados sincronizados: " + e;
        show("login"); $("login-status").textContent = String(e);
      }
    });
  }).finally(function () { state.refreshing = false; setBusy(false); });
}
function checkAuth() {
  if (!inTauri()) {
    $("login-status").textContent =
      "Prévia no navegador: o login de verdade roda no app desktop. Use a demonstração para ver o painel.";
    return;
  }
  invoke("auth_status").then(function (st) {
    applyPlatform(st.platform, st.keyringLabel);
    if (!st.configured) {
      var w = $("login-config-warn");
      w.hidden = false;
      w.textContent = "Este build ainda não tem o cliente OAuth de desktop do Google " +
        "configurado (passo único do dono do projeto — veja docs/CONFIGURAR-LOGIN-GOOGLE.md). " +
        "A demonstração continua disponível e nenhum dado real é lido sem login.";
      $("btn-login").disabled = true;
    }
    $("account-info").textContent = st.signedIn
      ? "Conectado como " + (st.email || st.name || "conta Google") + " (sessão no " + (state.keyringLabel || "cofre do sistema") + ")."
      : "Não conectado.";
    // Cofre do sistema indisponível/bloqueado (ex.: Linux sem Secret
    // Service) não é "não conectado": diz o motivo, sem fallback
    // para arquivo.
    if (st.keyringError) $("login-status").textContent = st.keyringError;
    if (st.signedIn) {
      // Configurações da conta (mais nova vence) + cache local do
      // histórico antes da leitura completa: a tela abre com o
      // último dado bom rotulado e a leitura nova só melhora.
      syncDesktopSettings()
        .then(loadCachedDashboard)
        .then(function () { refresh(); });
    }
  }).catch(function (e) { $("login-status").textContent = String(e); });
}

/* Sincronização com o celular (26/12/2026): a cada 30 s com a janela
   visível — mesmo sem foco, para acompanhar no segundo monitor
   enquanto joga. Minimizada/oculta/bandeja = pausa total (sem
   polling escondido). O celular sobe leitura nova a cada coleta
   (~15 min) e em segundos com o app aberto; a idade do dado segue
   sempre visível, sem fingir tempo real. */
function schedulePolling() {
  if (state.timer) clearInterval(state.timer);
  state.timer = setInterval(function () {
    if (document.hidden) return;
    if (state.data && !state.demo && Date.now() >= (state.nextPollMs || 0)) refresh(true);
  }, 30000);
}
/* Idade do dado andando de segundo em segundo, mesmo entre buscas. */
setInterval(function () {
  if (document.hidden || !state.data) return;
  // Herói reavalia idade/cinza localmente: rede caída não deixa
  // potência velha verde fingindo atual (Sherlock 26/12).
  if (state.tickCount === undefined) state.tickCount = 0;
  if (++state.tickCount % 15 === 0 && !state.refreshing) render();
  if (!state.data.syncedAtMs) return;
  $("sync-age").textContent = syncAgeText(state.data);
}, 1000);
document.addEventListener("visibilitychange", function () {
  if (document.hidden && state.vaultLockHide && state.vaultUnlocked) lockVault();
  if (!document.hidden && state.data && !state.demo) refresh();
});
window.addEventListener("focus", function () {
  if (state.data && !state.demo) refresh();
});
window.addEventListener("resize", function () { if (state.data) drawCharts(currentDevice()); });
window.matchMedia("(prefers-color-scheme: light)").addEventListener("change", function () {
  if (state.autoTheme) applyTheme(resolveAutoTheme());
});

/* ---------- eventos ---------- */
$("btn-demo").addEventListener("click", function () {
  state.demo = true; state.data = demoData(); state.deviceIndex = 0; render();
});
$("btn-exit-demo").addEventListener("click", function () {
  state.demo = false; state.data = null; render(); checkAuth();
});
$("btn-refresh").addEventListener("click", refresh);
$("btn-login").addEventListener("click", function () {
  setBusy(true);
  $("login-status").textContent = "Abrindo o navegador do sistema para entrar com o Google…";
  invoke("login_google").then(function () {
    $("login-status").textContent = "Login concluído. Lendo os dados sincronizados…";
    checkAuth();
  }).catch(function (e) {
    $("login-status").textContent = "Não consegui entrar: " + e;
  }).finally(function () { setBusy(false); });
});
$("btn-logout").addEventListener("click", function () {
  lockVault();
  invoke("logout").then(function () {
    state.data = null; state.demo = false; state.fromCache = false;
    state.lastCachedSignature = "";
    render(); checkAuth(); show("login");
  }).catch(function (e) { $("account-info").textContent = String(e); });
});
$("btn-settings").addEventListener("click", function () { show("settings"); loadSettings(); });
$("btn-close-settings").addEventListener("click", function () {
  show("panel"); render();
});
$("opt-auto-theme").addEventListener("change", function (e) {
  state.autoTheme = e.target.checked;
  applyTheme(currentThemeChoice());
  saveDesktopSettings({ autoTheme: state.autoTheme });
});
$("opt-autostart").addEventListener("change", function (e) {
  invoke("set_autostart", { enabled: e.target.checked }).catch(function (err) {
    e.target.checked = !e.target.checked;
    $("update-status").textContent = "Iniciar com o " + platformLabel() + ": " + err;
  });
});
$("opt-tray").addEventListener("change", function (e) {
  state.closeToTray = e.target.checked;
  saveDesktopSettings({ closeToTray: state.closeToTray });
});

/* ---------- detector local de jogo (opt-in) ---------- */
function renderGameArt(st) {
  $("opt-game-art").checked = st.artEnabled !== false;
  $("btn-sgdb-remove").hidden = !st.sgdbKeyConfigured;
  var parts = [];
  parts.push(st.sgdbKeyConfigured
    ? "Chave do SteamGridDB configurada neste computador."
    : "Sem chave do SteamGridDB: capa do Steam local ou ícone do Discord.");
  if (st.artSynced) parts.push(st.artSynced + " foto(s) de jogo sincronizada(s).");
  if (st.artPending) parts.push(st.artPending + " foto(s) aguardando busca/sync.");
  if (st.artLastError) parts.push(st.artLastError);
  $("game-art-status").textContent = parts.join(" ");
}
function renderGameDetector(st) {
  if (!st) return;
  $("opt-game-detector").checked = !!st.enabled;
  renderGameArt(st);
  var status = $("game-detector-status"), diag = $("game-detector-diag");
  if (!st.enabled) {
    status.textContent = "Detector desligado — nenhum processo é olhado e nada sobe.";
    diag.textContent = (st.pendingSync
      ? st.pendingSync + " evento(s) de jogo aguardando sincronização" +
        (st.lastError ? " (" + st.lastError + ")" : " (entre com o Google neste app para subir)") + ". "
      : "") + (st.desktopSettingsSyncError
        ? "Diagnóstico: " + st.desktopSettingsSyncError + "." : "");
    renderCustomGames(st);
    return;
  }
  if (st.currentGame) {
    status.textContent = "🎮 Jogando agora (detectado localmente): " + st.currentGame +
      (st.currentSinceMs ? " desde " + new Date(st.currentSinceMs).toLocaleTimeString("pt-BR") : "") + ".";
  } else if (st.ambiguousCandidates && st.ambiguousCandidates.length) {
    status.textContent = "⚠ Mais de um jogo casou (" + st.ambiguousCandidates.join(", ") +
      ") — o Android vai perguntar qual era; nada foi chutado.";
  } else {
    status.textContent = "Detector ligado, nenhum jogo detectado agora.";
  }
  var parts = [];
  if (st.lastScanMs) parts.push("última varredura " + new Date(st.lastScanMs).toLocaleTimeString("pt-BR"));
  if (st.processCount) parts.push(st.processCount + " processos vistos (só localmente)");
  if (st.scanDurationMs != null) parts.push("varredura em " + st.scanDurationMs + " ms");
  if (st.pollSecs) parts.push("próxima em até " + st.pollSecs + " s");
  if (st.snapshotGames) parts.push("lista interna com " + st.snapshotGames + " jogos" +
    (st.snapshotGenerated ? " (snapshot de " + st.snapshotGenerated + ")" : ""));
  if (st.lastDetection && !st.currentGame) parts.push("visto na última varredura: " + st.lastDetection + " (confirmando)");
  if (st.lastKnownProcess) parts.push("processo conhecido: " + st.lastKnownProcess);
  if (!st.currentGame && st.noMatchReason) parts.push(st.noMatchReason);
  if (st.enabled && st.running === false) parts.push("thread do detector parada (religando)");
  if (st.pendingSync) parts.push(st.pendingSync + " evento(s) aguardando sincronização");
  if (st.lastError) parts.push("erro: " + st.lastError);
  if (st.desktopSettingsSyncError) parts.push(st.desktopSettingsSyncError);
  diag.textContent = "Diagnóstico: " + parts.join(" · ") + ".";
  renderCustomGames(st);
}
function renderCustomGames(st) {
  var box = $("game-near-miss");
  box.textContent = "";
  if (!st.currentGame && st.nearMissProcess && st.nearMissCandidates && st.nearMissCandidates.length) {
    var p = document.createElement("p");
    p.className = "muted small";
    p.textContent = "Vi " + st.nearMissProcess + " rodando. É um destes jogos?";
    box.appendChild(p);
    st.nearMissCandidates.forEach(function (name) {
      var b = document.createElement("button");
      b.className = "btn"; b.type = "button";
      b.textContent = "É " + name;
      b.addEventListener("click", function () {
        invoke("add_custom_game", { name: name, exe: st.nearMissProcess })
          .then(renderGameDetector)
          .catch(function (err) { $("game-detector-status").textContent = "Não consegui salvar: " + err; });
      });
      box.appendChild(b);
    });
  }
  var list = $("custom-games-list");
  list.textContent = "";
  (st.customGames || []).forEach(function (c) {
    var row = document.createElement("p");
    row.className = "muted small";
    row.textContent = "🎮 " + c.name + " (" + c.exe + ") ";
    var b = document.createElement("button");
    b.className = "btn"; b.type = "button"; b.textContent = "Remover";
    b.addEventListener("click", function () {
      invoke("remove_custom_game", { exe: c.exe }).then(renderGameDetector).catch(function () {});
    });
    row.appendChild(b);
    list.appendChild(row);
  });
}
function refreshGameDetector() {
  if (!inTauri()) {
    $("game-detector-status").textContent = "Disponível no app desktop instalado.";
    return;
  }
  invoke("game_detector_status").then(renderGameDetector).catch(function () {});
}
$("opt-game-detector").addEventListener("change", function (e) {
  if (state.desktopSettings) {
    state.desktopSettings.gameDetectorEnabled = e.target.checked;
  }
  invoke("set_game_detector", { enabled: e.target.checked })
    .then(renderGameDetector)
    .catch(function (err) {
      e.target.checked = !e.target.checked;
      $("game-detector-status").textContent = "Não consegui mudar o detector: " + err;
    });
});
$("opt-game-art").addEventListener("change", function (e) {
  if (state.desktopSettings) {
    state.desktopSettings.gameArtEnabled = e.target.checked;
  }
  invoke("set_game_art", { enabled: e.target.checked })
    .then(renderGameDetector)
    .catch(function (err) {
      e.target.checked = !e.target.checked;
      $("game-art-status").textContent = "Não consegui mudar a foto do jogo: " + err;
    });
});
$("btn-sgdb-save").addEventListener("click", function () {
  var field = $("sgdb-key");
  var key = field.value.trim();
  if (!key) {
    $("game-art-status").textContent = "Cole a chave primeiro (steamgriddb.com → perfil → API).";
    return;
  }
  // A chave só passa ao Rust, que guarda no cofre do sistema;
  // o campo é limpo já e ela nunca volta para esta tela.
  field.value = "";
  invoke("set_steamgriddb_key", { key: key })
    .then(function (st) {
      renderGameDetector(st);
      $("game-art-status").textContent =
        "Chave salva no cofre deste computador. " + $("game-art-status").textContent;
    })
    .catch(function (err) {
      $("game-art-status").textContent = "Não consegui salvar a chave: " + err;
    });
});
$("btn-sgdb-remove").addEventListener("click", function () {
  invoke("set_steamgriddb_key", { key: "" })
    .then(renderGameDetector)
    .catch(function (err) {
      $("game-art-status").textContent = "Não consegui remover a chave: " + err;
    });
});
$("btn-sgdb-open").addEventListener("click", function () {
  invoke("open_external", { url: "https://www.steamgriddb.com/" })
    .catch(function () {});
});
$("btn-custom-game-add").addEventListener("click", function () {
  var name = $("custom-game-name").value.trim();
  var exe = $("custom-game-exe").value.trim();
  if (!name || !exe) {
    $("game-detector-status").textContent = "Preencha nome do jogo e executável (ex.: Split Fiction / splitfiction.exe).";
    return;
  }
  invoke("add_custom_game", { name: name, exe: exe })
    .then(function (st) {
      $("custom-game-name").value = ""; $("custom-game-exe").value = "";
      renderGameDetector(st);
    })
    .catch(function (err) { $("game-detector-status").textContent = "Não consegui salvar: " + err; });
});
// Estado do detector atualizado enquanto os Ajustes estão abertos.
setInterval(function () {
  if (!$("view-settings").hidden && !document.hidden) refreshGameDetector();
}, 5000);

/* ---------- cofre de chaves + comando (senha só passa ao Rust) ---------- */
function currentHash() {
  var dev = currentDevice();
  return dev && dev.hash ? dev.hash : "";
}
function renderVault() {
  var dev = currentDevice();
  var inVault = state.vaultDevices.some(function (d) { return d.hash === currentHash(); });
  var canCommand = state.vaultUnlocked && inVault && !state.demo && !state.plugBusy;
  $("btn-plug-on").disabled = !canCommand;
  $("btn-plug-off").disabled = !canCommand;
  $("btn-vault-lock").hidden = !state.vaultUnlocked;
  $("vault-password").hidden = state.vaultUnlocked;
  $("btn-vault-unlock").hidden = state.vaultUnlocked;
  if (state.demo) {
    $("vault-status").textContent = "Demonstração: comando desativado.";
    $("plug-status").textContent = "Demonstração com dados de exemplo — nada é comandado.";
  } else if (state.vaultUnlocked && dev && !inVault) {
    $("plug-status").textContent =
      "Esta tomada não está no cofre. Atualize o cofre no celular (Ajustes → Cofre de chaves).";
  } else if (state.vaultUnlocked) {
    $("plug-status").textContent = "Cofre desbloqueado. Desligar pede confirmação.";
  }
}
function refreshVaultStatus() {
  if (!inTauri() || state.demo) { renderVault(); return; }
  invoke("vault_status").then(function (st) {
    state.vaultUnlocked = !!st.unlocked;
    state.vaultDevices = st.devices || [];
    $("vault-status").textContent = !st.exists
      ? (st.message || "Nenhum cofre criado ainda.")
      : st.unlocked
        ? "🔓 Cofre desbloqueado (" + state.vaultDevices.length + " tomada(s)). Bloqueia sozinho em 30 min."
        : "🔒 Cofre encontrado (" + (st.deviceCount || 0) + " tomada(s)), criado/atualizado em " +
          new Date(st.updatedAtMs).toLocaleString("pt-BR") + ". Digite a senha para liberar o comando.";
    renderVault(); refreshHelloStatus();
  }).catch(function (e) {
    $("vault-status").textContent = "Não consegui verificar o cofre: " + e;
    renderVault();
  });
}
function lockVault() {
  if (inTauri()) invoke("vault_lock").catch(function () {});
  state.vaultUnlocked = false; state.vaultDevices = [];
  $("vault-password").value = "";
  $("vault-status").textContent = "🔒 Cofre bloqueado. As chaves saíram da memória.";
  $("plug-status").textContent = "Comando bloqueado: desbloqueie o cofre de chaves abaixo.";
  renderVault();
}
$("btn-vault-unlock").addEventListener("click", function () {
  var password = $("vault-password").value;
  if (!password) { $("vault-status").textContent = "Digite a senha do cofre."; return; }
  $("btn-vault-unlock").disabled = true;
  $("vault-status").textContent = "Abrindo o cofre (a senha é conferida com calma, leva um instante)…";
  invoke("vault_unlock", { password: password, rememberHello: $("opt-vault-hello-remember").checked }).then(function (st) {
    $("vault-password").value = "";
    state.vaultUnlocked = true; state.vaultDevices = st.devices || [];
    $("vault-status").textContent = "🔓 Cofre desbloqueado. Bloqueia sozinho em 30 min.";
    renderVault(); refreshPlugState();
  }).catch(function (e) {
    $("vault-password").value = "";
    $("vault-status").textContent = "Não abriu: " + e;
  }).finally(function () { $("btn-vault-unlock").disabled = false; });
});
$("vault-password").addEventListener("keydown", function (e) {
  if (e.key === "Enter") $("btn-vault-unlock").click();
});
$("btn-vault-lock").addEventListener("click", lockVault);
function refreshHelloStatus() {
  if (!inTauri() || state.demo) return;
  invoke("vault_hello_status").then(function (st) {
    var show = !!(st && st.platform && st.saved) && !state.vaultUnlocked;
    $("btn-vault-hello").hidden = !show;
    $("btn-vault-hello-disable").hidden = !(st && st.saved);
  }).catch(function () {});
}
$("btn-vault-hello").addEventListener("click", function () {
  $("btn-vault-hello").disabled = true;
  $("vault-status").textContent = "Confirme no Windows Hello…";
  invoke("vault_unlock_hello").then(function (st) {
    state.vaultUnlocked = true; state.vaultDevices = st.devices || [];
    $("vault-status").textContent = "🔓 Cofre desbloqueado com Windows Hello. Bloqueia sozinho em 30 min.";
    renderVault(); refreshPlugState(); refreshHelloStatus();
  }).catch(function (e) {
    $("vault-status").textContent = "Não abriu: " + e;
  }).finally(function () { $("btn-vault-hello").disabled = false; });
});
$("btn-vault-hello-disable").addEventListener("click", function () {
  invoke("vault_hello_disable").then(function () {
    $("opt-vault-hello-remember").checked = false;
    $("vault-status").textContent = "Senha esquecida neste PC. O Windows Hello não desbloqueia mais o cofre aqui.";
    refreshHelloStatus();
  }).catch(function () {});
});
$("opt-vault-lock-hide").checked = state.vaultLockHide;
$("opt-vault-lock-hide").addEventListener("change", function (e) {
  state.vaultLockHide = e.target.checked;
  saveDesktopSettings({ vaultLockHide: state.vaultLockHide });
});
function refreshPlugState() {
  if (!state.vaultUnlocked || !currentHash()) return;
  invoke("plug_state", { hash: currentHash() }).then(function (s) {
    var age = "leitura de agora";
    $("plug-status").textContent =
      (s.online === false ? "⚠ Tomada offline na Tuya. " : "") +
      (s.on === true ? "Ligada" : s.on === false ? "Desligada" : "Estado desconhecido") +
      (s.powerW != null ? " · " + s.powerW.toFixed(1).replace(".", ",") + " W" : "") +
      " (" + age + ").";
  }).catch(function (e) { $("plug-status").textContent = "Leitura ao vivo falhou: " + e; });
}
function plugCommand(on) {
  var dev = currentDevice();
  if (!dev || state.plugBusy) return;
  // Preso à tomada de origem: hash capturado antes da confirmação.
  var hash = dev.hash || "";
  if (!on && !window.confirm("Desligar " + (dev.name || "a tomada") +
      " agora? Se o PC estiver ligado, ele perde energia na hora.")) return;
  state.plugBusy = true; renderVault();
  $("plug-status").textContent = on ? "Ligando…" : "Desligando…";
  invoke("plug_command", { hash: hash, on: on, confirmed: !on })
    .then(function (r) {
      $("plug-status").textContent = r.message;
      refresh();
    })
    .catch(function (e) { $("plug-status").textContent = String(e); })
    .finally(function () { state.plugBusy = false; renderVault(); });
}
$("btn-plug-on").addEventListener("click", function () { plugCommand(true); });
$("btn-plug-off").addEventListener("click", function () { plugCommand(false); });

/* ---------- atualização dentro do app ---------- */
function demoUpdateResult() {
  return {
    available: true,
    currentVersion: "3.3",
    version: "3.3",
    tag: "v3.3",
    notes: "DEMONSTRAÇÃO — notas de exemplo, não é uma release real.\n\n" +
      "- Android, Windows e Linux na mesma versão, com as mesmas notas.\n" +
      "- No desktop, baixar e instalar direto pelo app, com SHA-256 conferido.",
    publishedAt: "",
    sizeBytes: 12 * 1024 * 1024,
    url: "https://github.com/niscofer/tomadasmart-releases/releases",
    message: "Demonstração da tela de atualização: nenhum download real será feito.",
    demo: true,
  };
}
function setUpdateBusy(busy) {
  state.updateBusy = busy;
  $("btn-check-update").disabled = busy;
  $("btn-install-update").disabled = busy || !state.update;
  $("btn-dismiss-update").disabled = busy;
}
function renderUpdate(result) {
  if (result && result.currentVersion) {
    if (result.platform) applyPlatform(result.platform);
    $("app-version").textContent = "v" + result.currentVersion + " · " + platformLabel();
    $("footer-version").textContent = "TomadaSmart v" + result.currentVersion + " para " + platformLabel();
  }
  state.update = result && result.available ? result : null;
  state.updateArmed = false;
  $("update-card").hidden = !state.update;
  $("btn-install-update").textContent = "Baixar e instalar";
  $("update-progress-wrap").hidden = true;
  $("update-progress").value = 0;
  if (!state.update) {
    if (result && result.message) $("update-status").textContent = result.message;
    return;
  }
  $("update-title").textContent = "Nova versão v" + result.version + " disponível";
  var meta = ["Você está na v" + (result.currentVersion || "3.3"),
    (result.assetName || "pacote " + platformLabel()) + " de " + L.fmtBytes(result.sizeBytes)];
  if (result.publishedAt) {
    var published = new Date(result.publishedAt);
    if (!isNaN(published.getTime())) {
      meta.push("publicada em " + published.toLocaleString("pt-BR"));
    }
  }
  $("update-meta").textContent = meta.join(" · ");
  $("update-message").textContent = result.message || "";
  $("update-notes").textContent = result.notes || "Sem notas publicadas nesta release.";
  $("update-status").textContent = result.message || "";
  setUpdateBusy(false);
}
function checkUpdate(manual) {
  if (state.updateBusy) return Promise.resolve();
  if (state.demo || !inTauri()) {
    if (manual) renderUpdate(demoUpdateResult());
    return Promise.resolve();
  }
  setUpdateBusy(true);
  if (manual) $("update-status").textContent = "Procurando na release oficial…";
  return invoke("check_update").then(function (result) {
    renderUpdate(result);
    if (manual && result && result.available) {
      $("update-card").scrollIntoView({ behavior: "smooth", block: "start" });
    }
  }).catch(function (e) {
    if (manual) $("update-status").textContent = "Não consegui procurar atualização: " + e;
  }).finally(function () { setUpdateBusy(false); });
}
function updatePhaseLabel(progress) {
  var phases = {
    checking: "Conferindo a release e o SHA-256 publicado…",
    downloading: "Baixando o pacote " + platformLabel() + "…",
    verifying: "Conferindo o SHA-256 do pacote…",
    installing: "SHA-256 conferido. Instalando…",
  };
  var label = phases[progress.phase] || "Atualizando…";
  if (progress.totalBytes) {
    label += " " + L.fmtBytes(progress.downloadedBytes) + " de " +
      L.fmtBytes(progress.totalBytes) + " (" + progress.percent + "%)";
  }
  return label;
}
function showUpdateProgress(progress) {
  $("update-progress-wrap").hidden = false;
  $("update-progress").value = progress.percent || 0;
  $("update-progress-label").textContent = updatePhaseLabel(progress);
}
function installUpdate() {
  if (!state.update || state.updateBusy) return;
  if (!state.updateArmed) {
    state.updateArmed = true;
    $("btn-install-update").textContent =
      "Confirmar: baixar, conferir e instalar v" + state.update.version;
    $("update-message").textContent =
      "Ao confirmar, o app baixa o pacote " + platformLabel() + " da " +
      "release oficial, confere tamanho e SHA-256 e só então instala. " +
      "Este app fecha para a instalação continuar.";
    return;
  }
  setUpdateBusy(true);
  showUpdateProgress({ phase: "checking", downloadedBytes: 0,
    totalBytes: state.update.sizeBytes || 0, percent: 0 });

  if (state.update.demo || !inTauri()) {
    var steps = [
      { phase: "downloading", downloadedBytes: 6 * 1024 * 1024, totalBytes: 12 * 1024 * 1024, percent: 50 },
      { phase: "verifying", downloadedBytes: 12 * 1024 * 1024, totalBytes: 12 * 1024 * 1024, percent: 100 },
      { phase: "installing", downloadedBytes: 12 * 1024 * 1024, totalBytes: 12 * 1024 * 1024, percent: 100 },
    ];
    steps.forEach(function (progress, i) {
      setTimeout(function () {
        showUpdateProgress(progress);
        if (i === steps.length - 1) {
          $("update-message").textContent =
            "Demonstração concluída: no app real, o pacote conferido seria instalado agora.";
          setUpdateBusy(false);
          state.updateArmed = false;
          $("btn-install-update").textContent = "Baixar e instalar";
        }
      }, 450 * (i + 1));
    });
    return;
  }

  var channel = new window.__TAURI__.core.Channel();
  channel.onmessage = showUpdateProgress;
  invoke("install_update", { expectedVersion: state.update.version, onProgress: channel }).then(function (result) {
    $("update-message").textContent = result.message;
    $("update-status").textContent = result.message;
  }).catch(function (e) {
    $("update-message").textContent = "Não instalei nada: " + e;
    $("update-status").textContent = "Não instalei nada: " + e;
    state.updateArmed = false;
    $("btn-install-update").textContent = "Baixar e instalar";
  }).finally(function () { setUpdateBusy(false); });
}
$("btn-check-update").addEventListener("click", function () { checkUpdate(true); });
$("btn-install-update").addEventListener("click", installUpdate);
$("btn-dismiss-update").addEventListener("click", function () {
  $("update-card").hidden = true;
  state.updateArmed = false;
  $("btn-install-update").textContent = "Baixar e instalar";
});
$("btn-open-release").addEventListener("click", function () {
  if (!state.update || !state.update.url) return;
  if (inTauri()) invoke("open_external", { url: state.update.url }).catch(function () {});
  else window.open(state.update.url, "_blank", "noopener");
});
function loadSettings() {
  $("opt-auto-theme").checked = state.autoTheme;
  $("opt-tray").checked = state.closeToTray;
  $("opt-vault-lock-hide").checked = state.vaultLockHide;
  renderDesktopSettingsStatus();
  if (inTauri()) {
    invoke("get_autostart").then(function (v) { $("opt-autostart").checked = !!v; })
      .catch(function () {});
    refreshGameDetector();
  }
}

/* ---------- início ---------- */
buildThemeGrid();
applyTheme(currentThemeChoice());
schedulePolling();
// Configurações do arquivo local (migra o localStorage na
// primeira carga). Fechar-para-bandeja já vale no Rust desde a
// subida do app, lido do mesmo arquivo — janela recriada da
// bandeja relê daqui, sem depender do localStorage do WebView.
var desktopSettingsReady = loadDesktopSettings();
// Auto-lock real: confere o cofre a cada minuto mesmo com a janela
// oculta (o Rust bloqueia ao passar de 30 min desbloqueado).
setInterval(function () {
  if (state.vaultUnlocked && !state.demo) refreshVaultStatus();
}, 60000);
var params = new URLSearchParams(location.search);
if (params.get("update") === "1") {
  state.demo = true; state.data = demoData(); render(); renderUpdate(demoUpdateResult());
} else if (params.get("demo") === "1") {
  state.demo = true; state.data = demoData(); render();
} else if (params.get("settings") === "1") {
  state.demo = true; state.data = demoData(); render(); show("settings"); loadSettings();
} else {
  render();
  desktopSettingsReady.then(function () { checkAuth(); checkUpdate(false); });
}
