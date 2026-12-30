// Testes da lógica pura: node tests/logic.test.js
"use strict";
const assert = require("assert");
const L = require("../src/logic.js");

const now = new Date("2026-12-26T12:00:00").getTime();
assert.strictEqual(L.ageLabel(now - 30 * 60000, now), "há 30 min");
assert.strictEqual(L.ageLabel(null, now), "idade desconhecida");
assert.strictEqual(L.isStale(now - 46 * 60000, now), true);
assert.strictEqual(L.isStale(now - 10 * 60000, now), false);
assert.strictEqual(L.fmtKwh(null), "sem coleta"); // ausência nunca vira zero

const cycle = L.cycleRange(10, now);
assert.strictEqual(cycle.startKey, "2026-12-10");
assert.strictEqual(cycle.endKey, "2027-01-10");
const sum = L.sumSummaries([
  { dia: "2026-12-09", kwh_estimado: 9, custo_estimado_brl: 9 },
  { dia: "2026-12-10", kwh_estimado: 1.5, custo_estimado_brl: 1.4 },
  { dia: "2026-12-26", kwh_estimado: 0.5, custo_estimado_brl: 0.46 },
], cycle.startKey, cycle.endKey);
assert.strictEqual(sum.diasComColeta, 2);
assert.ok(Math.abs(sum.kwh - 2.0) < 1e-9);

const samples = [];
for (let i = 0; i <= 8; i++) samples.push({ t: now + i * 15 * 60000, w: 120, on: true });
for (let i = 9; i <= 12; i++) samples.push({ t: now + i * 15 * 60000, w: 5, on: true });
const sessions = L.detectSessions(samples, { activeW: 15, idleEndMin: 30, minMin: 10 });
assert.strictEqual(sessions.length, 1);
assert.ok(sessions[0].kwh > 0.2 && sessions[0].kwh < 0.35, "kwh da sessão: " + sessions[0].kwh);
assert.strictEqual(L.parseBrNumber("1.234,56"), 1234.56);
assert.strictEqual(L.parseBrNumber(""), null);

assert.strictEqual(L.compareVersions("v3.1", "3.0.0"), 1);
assert.strictEqual(L.compareVersions("v3.0", "3.0.0"), 0);
assert.strictEqual(L.compareVersions("v2.9.9", "3.0.0"), -1);
assert.strictEqual(L.compareVersions("v3.1-beta", "3.0.0"), null);
assert.strictEqual(L.fmtBytes(1536), "1,5 KB");


const batch = L.batchLines({
  updatedAtMs: now - 60000, unread: 2,
  dnd: { enabled: true, start: "22:00", end: "07:00", activeNow: false },
  quota: { month: "2026-12", used: 13000, limit: 26000, percent: 50,
    projected: 26000, status: "dentro do limite configurado" },
  away: { enabled: true, thresholdW: 60, sustainedMin: 30 },
  webhooks: { discordEnabled: true, telegramEnabled: false },
  cloudTimers: [{ deviceName: "PC", action: "desligar", time: "22:30", enable: true }],
}, now).join("\n");
assert.ok(batch.includes("2 não lida"));
assert.ok(batch.includes("13000 de 26000"));
assert.ok(batch.includes("nunca desliga por inferência"));
assert.ok(batch.includes("Timer na nuvem: PC"));
assert.ok(L.batchLines(null, now)[0].includes("Sem snapshot"));

// --- mescla leitura leve × histórico de hoje (não pode sumir) ---
const today = "2026-12-26";
const full = {
  partial: false, syncedAtMs: now, fromCache: true,
  settings: { visualTheme: "verde" }, batch: { unread: 1 },
  devices: [{
    hash: "abc", name: "PC",
    summaries: [
      { dia: "2026-12-25", kwh_estimado: 2.0, leituras: 90 },
      { dia: today, kwh_estimado: 1.0, leituras: 40 },
    ],
    samples: [
      { t: now - 3600000, w: 100, on: true },
      { t: now - 1800000, w: 120, on: true },
    ],
  }],
};
// Hoje vazio na leitura leve (doc ausente/sync atrasado): mantém tudo.
let merged = L.mergeDashboard(full, {
  partial: true, syncedAtMs: now + 60000,
  devices: [{ hash: "abc", name: "PC", summaries: [], samples: [] }],
});
assert.strictEqual(merged.devices[0].samples.length, 2, "hoje vazio apagou amostras");
assert.strictEqual(merged.devices[0].summaries.length, 2, "hoje vazio apagou resumos");
assert.strictEqual(merged.syncedAtMs, now, "leitura vazia rejuvenesceu o dado");
assert.strictEqual(merged.fromCache, true);
assert.strictEqual(merged.batch.unread, 1);
// Hoje parcial (só a última leitura + resumo sem dado): união, sem apagar.
merged = L.mergeDashboard(full, {
  partial: true, syncedAtMs: now + 900000,
  devices: [{
    hash: "abc", name: "PC",
    summaries: [{ dia: today }],
    samples: [{ t: now, w: 130, on: true }],
  }],
});
assert.strictEqual(merged.devices[0].samples.length, 3, "hoje parcial não fez união");
assert.strictEqual(
  merged.devices[0].summaries.find((s) => s.dia === today).kwh_estimado, 1.0,
  "resumo vazio substituiu o resumo bom de hoje");
assert.strictEqual(merged.fromCache, false);
// Hoje completo: amostra nova entra, mesmo timestamp corrige, resumo com dado substitui.
merged = L.mergeDashboard(full, {
  partial: true, syncedAtMs: now + 900000,
  devices: [{
    hash: "abc", name: "PC",
    summaries: [{ dia: today, kwh_estimado: 1.4, leituras: 55 }],
    samples: [
      { t: now - 1800000, w: 121, on: true },
      { t: now, w: 130, on: true },
    ],
  }],
});
assert.strictEqual(merged.devices[0].samples.length, 3);
assert.strictEqual(merged.devices[0].samples[1].w, 121);
assert.strictEqual(
  merged.devices[0].summaries.find((s) => s.dia === today).kwh_estimado, 1.4);
// Tomada ausente na leitura leve continua; leitura completa vazia não apaga o bom.
merged = L.mergeDashboard(full, { partial: true, syncedAtMs: now + 1, devices: [] });
assert.strictEqual(merged.devices.length, 1);
merged = L.mergeDashboard(full, { partial: false, syncedAtMs: now + 1, devices: [] });
assert.strictEqual(merged.keptPrevious, true);
assert.strictEqual(merged.devices[0].samples.length, 2);
assert.strictEqual(L.isGoodDashboard({ devices: [] }), false);
assert.strictEqual(L.isGoodDashboard(full), true);
// Completa boa só por resumo, sem amostras de hoje: união mantém
// o histórico do cache (regressão v3.3 — abertura do app apagava).
merged = L.mergeDashboard(full, {
  partial: false, syncedAtMs: now + 120000,
  settings: { visualTheme: "claro" }, batch: { unread: 2 },
  devices: [{
    hash: "abc", name: "PC",
    summaries: [{ dia: today, kwh_estimado: 1.1, leituras: 42 }],
    samples: [],
  }],
});
assert.strictEqual(merged.devices[0].samples.length, 2,
  "completa sem amostras apagou o histórico de hoje");
assert.strictEqual(merged.devices[0].summaries.length, 2);
assert.strictEqual(merged.settings.visualTheme, "claro");
assert.strictEqual(merged.batch.unread, 2);
assert.strictEqual(merged.fromCache, false);
// Tomada ausente na completa sai (removida ≠ falha de leitura).
merged = L.mergeDashboard(full, {
  partial: false, syncedAtMs: now + 120000,
  devices: [{
    hash: "xyz", name: "TV",
    summaries: [{ dia: today, kwh_estimado: 0.5, leituras: 10 }],
    samples: [{ t: now, w: 50, on: true }],
  }],
});
assert.strictEqual(merged.devices.length, 1);
assert.strictEqual(merged.devices[0].hash, "xyz");

console.log("logic.test.js: todos os testes passaram");
