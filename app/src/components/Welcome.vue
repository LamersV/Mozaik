<script setup lang="ts">
import { open } from "@tauri-apps/plugin-dialog";
import { useMozaik } from "../store";
import { PROJECT_FILTERS } from "../api";

const emit = defineEmits<{ new: [] }>();
const store = useMozaik();

async function abrir() {
  const p = await open({ title: "Abrir projeto", filters: PROJECT_FILTERS });
  if (typeof p === "string") await store.open(p);
}

function esquecer(p: string) {
  store.recentes = store.recentes.filter((x) => x !== p);
  localStorage.setItem("mozaik.recentes", JSON.stringify(store.recentes));
}
</script>

<template>
  <div class="welcome">
    <div class="card">
      <div class="logo">▦</div>
      <h1>Mozaik</h1>
      <p class="muted">Monte vídeos de storyboard a partir de pastas de fotos, textos e vídeos, à mão ou pelo Claude (MCP).</p>
      <div class="row center">
        <button class="primary" @click="abrir">Abrir projeto…</button>
        <button @click="emit('new')">Novo a partir de uma pasta…</button>
      </div>
      <div v-if="store.recentes.length" class="recentes">
        <h4 class="panel-title">Recentes</h4>
        <div v-for="r in store.recentes" :key="r" class="recente">
          <a class="ellipsis grow" :title="r" @click="store.open(r)">{{ r.split(/[\\/]/).pop() }}</a>
          <span class="muted ellipsis path">{{ r }}</span>
          <button class="ghost" title="Remover da lista" @click="esquecer(r)">✕</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.welcome {
  flex: 1;
  display: grid;
  place-items: center;
}
.card {
  width: min(680px, 90vw);
  text-align: center;
}
.logo {
  font-size: 64px;
  color: var(--accent);
  line-height: 1;
}
h1 {
  margin: 8px 0 4px;
  font-size: 32px;
}
.center {
  justify-content: center;
  margin: 18px 0 28px;
}
.recentes {
  text-align: left;
}
.recente {
  display: flex;
  gap: 10px;
  align-items: center;
  padding: 4px 0;
  border-bottom: 1px solid var(--line);
}
.recente a {
  cursor: pointer;
  color: var(--accent);
  flex: none;
  max-width: 40%;
}
.recente .path {
  flex: 1;
  font-size: 11px;
}
</style>
