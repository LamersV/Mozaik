<script setup lang="ts">
import { computed, ref } from "vue";
import { useMozaik } from "../store";
import { api, type Job } from "../api";

const store = useMozaik();
const aberto = ref(true);

const recentes = computed(() => [...store.jobs].sort((a, b) => b.startedAt - a.startedAt).slice(0, 4));

const STATUS: Record<Job["status"], string> = {
  queued: "na fila",
  running: "gerando",
  done: "pronto",
  failed: "falhou",
  canceled: "cancelado",
};

function tempo(j: Job) {
  const fim = j.finishedAt ?? Math.floor(Date.now() / 1000);
  const s = Math.max(0, fim - j.startedAt);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

function nome(p?: string) {
  return p ? p.split(/[\\/]/).pop() : "";
}
</script>

<template>
  <div v-if="recentes.length" class="jobs" :class="{ fechado: !aberto }">
    <div class="head row" @click="aberto = !aberto">
      <b class="grow">Renders</b>
      <span v-if="store.activeJobs.length" class="badge">{{ store.activeJobs.length }} ativo(s)</span>
      <span class="muted">{{ aberto ? "▾" : "▸" }}</span>
    </div>
    <template v-if="aberto">
      <div v-for="j in recentes" :key="j.id" class="job" :class="j.status">
        <div class="row">
          <b class="grow ellipsis">{{ j.preset }}</b>
          <span class="muted">{{ tempo(j) }}</span>
          <span class="badge" :class="{ err: j.status === 'failed', warn: j.status === 'canceled' }">{{ STATUS[j.status] }}</span>
        </div>
        <div v-if="j.status === 'running' || j.status === 'queued'" class="bar">
          <div class="fill" :style="{ width: `${Math.round(j.progress * 100)}%` }" />
        </div>
        <div class="row small">
          <span class="ellipsis grow muted" :title="j.error ?? j.message">
            <template v-if="j.status === 'running'">{{ Math.round(j.progress * 100) }}% · {{ j.stage }} · {{ j.message }}</template>
            <template v-else-if="j.status === 'done'">{{ nome(j.output) }}</template>
            <template v-else-if="j.status === 'failed'">{{ j.error }}</template>
            <template v-else>{{ j.message }}</template>
          </span>
          <button v-if="j.status === 'running' || j.status === 'queued'" class="tiny danger" @click="store.cancelJob(j.id)">Cancelar</button>
          <template v-if="j.status === 'done' && j.output">
            <button class="tiny" @click="store.player = j.output!">▶</button>
            <button class="tiny" title="Mostrar na pasta" @click="api.reveal(j.output!)">📂</button>
          </template>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.jobs {
  position: fixed;
  right: 14px;
  bottom: 210px;
  width: 340px;
  background: var(--bg2);
  border: 1px solid var(--line);
  border-radius: 8px;
  box-shadow: 0 8px 24px #000a;
  z-index: 40;
  padding: 8px 10px;
}
.head {
  cursor: pointer;
}
.job {
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px solid var(--line);
}
.bar {
  height: 6px;
  background: var(--bg);
  border-radius: 3px;
  margin: 6px 0 4px;
  overflow: hidden;
}
.fill {
  height: 100%;
  background: var(--accent);
  transition: width 0.4s;
}
.small {
  font-size: 11px;
  margin-top: 3px;
}
button.tiny {
  padding: 1px 7px;
  font-size: 11px;
}
</style>
