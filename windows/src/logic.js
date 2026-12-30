// TomadaSmart Windows — lógica pura (sem DOM, sem rede).
// Carregada no navegador/Tauri e testável com Node (tests/logic.test.js).
// Regra da casa: nunca inventar dado. Sem leitura = null / "sem coleta",
// nunca zero disfarçado de medição.
(function (global) {
  "use strict";

  function fmtNum(v, digits) {
    if (v === null || v === undefined || !isFinite(v)) return "—";
    return Number(v).toLocaleString("pt-BR", {
      minimumFractionDigits: digits, maximumFractionDigits: digits,
    });
  }
  function fmtW(v) {
    if (v === null || v === undefined || !isFinite(v)) return "sem leitura";
    if (Math.abs(v) >= 1000) return fmtNum(v / 1000, 2) + " kW";
    return fmtNum(v, v < 10 ? 1 : 0) + " W";
  }
  function fmtKwh(v) {
    if (v === null || v === undefined || !isFinite(v)) return "sem coleta";
    return fmtNum(v, v < 1 ? 3 : 2) + " kWh";
  }
  function fmtBrl(v) {
    if (v === null || v === undefined || !isFinite(v)) return "—";
    return "R$ " + fmtNum(v, 2);
  }

  // Idade do dado, sempre visível. ts em ms; now injetável p/ teste.
  function ageLabel(ts, now) {
    if (!ts || !isFinite(ts)) return "idade desconhecida";
    var diff = (now || Date.now()) - ts;
    if (diff < 0) return "agora (relógio adiantado?)";
    var min = Math.floor(diff / 60000);
    if (min < 1) return "há menos de 1 min";
    if (min < 60) return "há " + min + " min";
    var h = Math.floor(min / 60);
    if (h < 24) return "há " + h + " h" + (min % 60 ? " " + (min % 60) + " min" : "");
    var d = Math.floor(h / 24);
    return "há " + d + (d === 1 ? " dia" : " dias") + (h % 24 ? " e " + (h % 24) + " h" : "");
  }

  // Leitura "velha": coleta do celular é ~15 min e a sincronização pode
  // demorar mais. Acima de 45 min o painel pinta de cinza e rotula.
  function isStale(ts, now) {
    if (!ts || !isFinite(ts)) return true;
    return (now || Date.now()) - ts > 45 * 60000;
  }

  function dayKey(date) {
    var d = date instanceof Date ? date : new Date(date);
    var m = String(d.getMonth() + 1).padStart(2, "0");
    var day = String(d.getDate()).padStart(2, "0");
    return d.getFullYear() + "-" + m + "-" + day;
  }

  // Ciclo de faturamento: começa no dia `billingDay` (1..28) mais recente.
  function cycleRange(billingDay, now) {
    var day = Math.min(28, Math.max(1, parseInt(billingDay, 10) || 1));
    var d = new Date(now || Date.now());
    var start = new Date(d.getFullYear(), d.getMonth(), day);
    if (d < start) start = new Date(d.getFullYear(), d.getMonth() - 1, day);
    var end = new Date(start.getFullYear(), start.getMonth() + 1, day);
    return { start: start, end: end, startKey: dayKey(start), endKey: dayKey(end) };
  }

  // Soma resumos diários dentro de [startKey, endKey). Dia sem resumo
  // NÃO entra como zero: devolve também quantos dias têm coleta.
  function sumSummaries(summaries, startKey, endKey) {
    var kwh = 0, custo = 0, dias = 0, temCusto = false;
    (summaries || []).forEach(function (s) {
      if (!s || !s.dia || s.dia < startKey || (endKey && s.dia >= endKey)) return;
      if (isFinite(s.kwh_estimado)) { kwh += s.kwh_estimado; dias++; }
      if (isFinite(s.custo_estimado_brl)) { custo += s.custo_estimado_brl; temCusto = true; }
    });
    return { kwh: dias ? kwh : null, custo: temCusto ? custo : null, diasComColeta: dias };
  }

  // Sessões de uso a partir das leituras sincronizadas (estimativa,
  // mesmos limiares do Android: ativo >= sessionActiveW; encerra após
  // sessionIdleEndMin abaixo do limiar; descarta < sessionMinMin).
  // Lacuna > 30 min sem leitura encerra a sessão (sem inventar o meio).
  function detectSessions(samples, cfg) {
    cfg = cfg || {};
    var activeW = isFinite(cfg.activeW) ? cfg.activeW : 15;
    var idleEndMs = (isFinite(cfg.idleEndMin) ? cfg.idleEndMin : 30) * 60000;
    var minMs = (isFinite(cfg.minMin) ? cfg.minMin : 10) * 60000;
    var list = (samples || []).filter(function (s) {
      return s && isFinite(s.t) && isFinite(s.w);
    }).slice().sort(function (a, b) { return a.t - b.t; });
    var sessions = [], cur = null, lastActive = null, prev = null;
    function close(endMs, ongoing) {
      if (!cur) return;
      cur.endMs = endMs; cur.ongoing = !!ongoing;
      if (cur.endMs - cur.startMs >= minMs || ongoing) sessions.push(cur);
      cur = null; lastActive = null;
    }
    list.forEach(function (s) {
      if (cur && prev && s.t - prev.t > 30 * 60000) close(prev.t, false);
      if (s.on && s.w >= activeW) {
        if (!cur) cur = { startMs: s.t, endMs: s.t, kwh: 0, maxW: s.w, samples: 0 };
        lastActive = s.t;
      }
      if (cur) {
        cur.samples++;
        if (s.w > cur.maxW) cur.maxW = s.w;
        if (prev && prev.t >= cur.startMs && s.t - prev.t <= 30 * 60000) {
          cur.kwh += ((prev.w + s.w) / 2) * ((s.t - prev.t) / 3600000) / 1000;
        }
        if (lastActive !== null && s.t - lastActive >= idleEndMs) close(lastActive, false);
      }
      prev = s;
    });
    if (cur) close(prev ? prev.t : cur.startMs, true);
    return sessions.reverse();
  }

  function fmtBytes(v) {
    if (!isFinite(v) || v < 0) return "tamanho desconhecido";
    if (v < 1024) return Math.round(v) + " B";
    if (v < 1024 * 1024) return fmtNum(v / 1024, 1) + " KB";
    return fmtNum(v / (1024 * 1024), 1) + " MB";
  }

  // Comparação de versão para a UI (o Rust continua sendo a autoridade:
  // ele só oferece versão estritamente maior, sem downgrade).
  function parseVersion(v) {
    var m = /^v?(\d+)\.(\d+)(?:\.(\d+))?$/.exec(String(v || "").trim());
    return m ? [Number(m[1]), Number(m[2]), Number(m[3] || 0)] : null;
  }
  function compareVersions(a, b) {
    var pa = parseVersion(a), pb = parseVersion(b);
    if (!pa || !pb) return null;
    for (var i = 0; i < 3; i++) {
      if (pa[i] !== pb[i]) return pa[i] > pb[i] ? 1 : -1;
    }
    return 0;
  }

  function parseBrNumber(v) {
    if (v === null || v === undefined) return null;
    if (typeof v === "number") return isFinite(v) ? v : null;
    var n = parseFloat(String(v).replace(/\./g, "").replace(",", "."));
    return isFinite(n) ? n : null;
  }

  // Resumo seguro do lote sincronizado pelo celular. Só usa campos
  // já filtrados pelo Rust; sem snapshot, diz que não há dado.
  function batchLines(batch, now) {
    if (!batch || typeof batch !== "object") {
      return ["Sem snapshot do lote sincronizado ainda. Abra o app no celular e sincronize."];
    }
    var lines = [];
    var unread = isFinite(batch.unread) ? batch.unread : null;
    lines.push("Mensagens: " + (unread === null ? "sem contagem" : unread + " não lida(s)"));
    if (batch.dnd) {
      lines.push("Não perturbe: " + (batch.dnd.enabled === null || batch.dnd.enabled === undefined
        ? "sem dado no snapshot"
        : batch.dnd.enabled
        ? (batch.dnd.start || "?") + "–" + (batch.dnd.end || "?")
          + (batch.dnd.activeNow ? " · ativo no último snapshot" : "")
        : "desligado"));
    }
    if (batch.quota && isFinite(batch.quota.used)) {
      var q = "Cota Tuya neste celular (" + (batch.quota.month || "mês atual") + "): "
        + batch.quota.used;
      if (isFinite(batch.quota.limit) && batch.quota.limit > 0) {
        q += " de " + batch.quota.limit;
        if (isFinite(batch.quota.percent)) q += " (" + fmtNum(batch.quota.percent, 1) + "%)";
      }
      if (batch.quota.status) q += " · " + batch.quota.status;
      if (isFinite(batch.quota.projected) && batch.quota.projected > 0) {
        q += " · projeção pelo ritmo: cerca de " + batch.quota.projected + " (estimativa)";
      }
      lines.push(q);
    }
    if (batch.away) {
      lines.push("Away: " + (batch.away.enabled === null || batch.away.enabled === undefined
        ? "sem dado no snapshot"
        : batch.away.enabled
        ? "ligado no celular · avisa acima de " + fmtW(batch.away.thresholdW)
          + " por " + (isFinite(batch.away.sustainedMin) ? batch.away.sustainedMin : "?")
          + " min · nunca desliga por inferência"
        : "desligado"));
    }
    if (batch.webhooks) {
      lines.push("Webhooks: Discord " + (batch.webhooks.discordEnabled === true ? "ligado" : batch.webhooks.discordEnabled === false ? "desligado" : "sem dado")
        + " · Telegram " + (batch.webhooks.telegramEnabled === true ? "ligado" : batch.webhooks.telegramEnabled === false ? "desligado" : "sem dado")
        + " (credenciais ficam só no celular)");
    }
    if (Array.isArray(batch.cloudTimers)) {
      if (!batch.cloudTimers.length) {
        lines.push("Timer na nuvem: nenhum listado no último snapshot.");
      } else {
        batch.cloudTimers.slice(0, 8).forEach(function (t) {
          var when = t.date && t.date !== "00000000" ? t.date
            : t.loops === "1111111" ? "todos os dias"
            : t.loops ? "loops=" + t.loops + " (ordem não interpretada)"
            : "repetição não informada";
          lines.push("Timer na nuvem: " + (t.deviceName || "tomada") + " · "
            + (t.action || "ação não informada") + " às " + (t.time || "?")
            + " · " + when
            + " · " + (t.enable === true ? "ativo" : t.enable === false ? "pausado" : "estado não informado"));
        });
      }
    }
    if (isFinite(batch.updatedAtMs)) {
      lines.push("Snapshot do lote: " + ageLabel(batch.updatedAtMs, now) + ".");
    }
    return lines;
  }

  // Dashboard "bom": tomada com resumo ou leitura. Leitura vazia
  // (doc de hoje ausente, sync do celular atrasado) NÃO prova que
  // o histórico acabou — nunca apaga o que já estava na tela/cache.
  function isGoodDashboard(data) {
    if (!data || !Array.isArray(data.devices)) return false;
    return data.devices.some(function (dev) {
      return !!dev && ((Array.isArray(dev.summaries) && dev.summaries.length > 0) ||
        (Array.isArray(dev.samples) && dev.samples.length > 0));
    });
  }
  function summaryHasData(s) {
    return !!s && (isFinite(s.kwh_estimado) || isFinite(s.custo_estimado_brl) ||
      (isFinite(s.leituras) && s.leituras > 0));
  }
  // Mescla uma tomada: amostras são união por timestamp (a nova
  // corrige a do mesmo instante), resumo do dia só substitui se
  // trouxer dado. Devolve também se a leitura nova contribuiu
  // coleta (p/ não rejuvenescer dado velho sem coleta nova).
  function mergeDevice(old, d) {
    var contributed = false;
    var summariesByDay = {};
    (old.summaries || []).forEach(function (s) { if (s && s.dia) summariesByDay[s.dia] = s; });
    (d.summaries || []).forEach(function (s) {
      if (!s || !s.dia) return;
      if (!summariesByDay[s.dia] || summaryHasData(s)) {
        summariesByDay[s.dia] = s;
        if (summaryHasData(s)) contributed = true;
      }
    });
    var samplesByT = {};
    (old.samples || []).forEach(function (x) {
      if (x && isFinite(x.t) && isFinite(x.w)) samplesByT[x.t] = x;
    });
    (d.samples || []).forEach(function (x) {
      if (x && isFinite(x.t) && isFinite(x.w)) {
        samplesByT[x.t] = x;
        contributed = true;
      }
    });
    var samples = Object.keys(samplesByT).map(function (t) { return samplesByT[t]; })
      .sort(function (a, b) { return a.t - b.t; });
    if (samples.length) {
      var floor = samples[samples.length - 1].t - 7 * 86400000;
      samples = samples.filter(function (x) { return x.t >= floor; });
    }
    var merged = {};
    Object.keys(old).forEach(function (k) { merged[k] = old[k]; });
    Object.keys(d).forEach(function (k) { merged[k] = d[k]; });
    merged.summaries = Object.keys(summariesByDay).sort()
      .map(function (dia) { return summariesByDay[dia]; });
    merged.samples = samples;
    return { device: merged, contributed: contributed };
  }
  // Mescla a leitura nova sobre a anterior/cache SEM apagar
  // coleta. Leve (polling, só hoje): tomada ausente continua na
  // tela. Completa boa: união por tomada presente — leitura boa
  // só por resumo, sem as amostras de hoje (doc atrasado), não
  // apaga o histórico que já estava aqui; tomada ausente na
  // completa sai (foi removida, não é falha de leitura).
  // Completa vazia sobre dado bom mantém o anterior rotulado
  // (keptPrevious). Janela de amostras: poda só o que ficou
  // >7 dias atrás da amostra mais nova conhecida.
  function mergeDashboard(oldData, part) {
    if (!part || typeof part !== "object") return oldData || part;
    if (!oldData || !isGoodDashboard(oldData)) return part;
    if (!part.partial && !isGoodDashboard(part)) {
      var kept = {};
      Object.keys(oldData).forEach(function (k) { kept[k] = oldData[k]; });
      kept.keptPrevious = true;
      return kept;
    }
    var contributed = false;
    var oldByHash = {};
    (oldData.devices || []).forEach(function (d) { oldByHash[d.hash || ""] = d; });
    var seenHash = {};
    var devices = (part.devices || []).map(function (d) {
      seenHash[d.hash || ""] = true;
      var old = oldByHash[d.hash || ""];
      if (!old) {
        if ((d.summaries || []).length || (d.samples || []).length) contributed = true;
        return d;
      }
      var result = mergeDevice(old, d);
      if (result.contributed) contributed = true;
      return result.device;
    });
    if (part.partial) {
      (oldData.devices || []).forEach(function (d) {
        if (!seenHash[d.hash || ""]) devices.push(d);
      });
    }
    var out = {};
    Object.keys(oldData).forEach(function (k) { out[k] = oldData[k]; });
    Object.keys(part).forEach(function (k) { out[k] = part[k]; });
    out.devices = devices;
    out.partial = false;
    if (!part.batch && oldData.batch) out.batch = oldData.batch;
    if (!part.settings && oldData.settings) out.settings = oldData.settings;
    // Leitura leve sem nenhuma coleta nova não rejuvenesce o dado:
    // a idade exibida continua a da última coleta real conhecida.
    out.syncedAtMs = contributed
      ? (Math.max(part.syncedAtMs || 0, oldData.syncedAtMs || 0) || null)
      : (oldData.syncedAtMs || null);
    out.fromCache = contributed ? false : !!oldData.fromCache;
    out.keptPrevious = !contributed;
    return out;
  }

  var api = { fmtNum: fmtNum, fmtW: fmtW, fmtKwh: fmtKwh, fmtBrl: fmtBrl,
    ageLabel: ageLabel, isStale: isStale, dayKey: dayKey,
    cycleRange: cycleRange, sumSummaries: sumSummaries,
    detectSessions: detectSessions, parseBrNumber: parseBrNumber,
    isGoodDashboard: isGoodDashboard, mergeDashboard: mergeDashboard,
    fmtBytes: fmtBytes, parseVersion: parseVersion, compareVersions: compareVersions, batchLines: batchLines };
  global.TomadaLogic = api;
  if (typeof module !== "undefined" && module.exports) module.exports = api;
})(typeof window !== "undefined" ? window : globalThis);
