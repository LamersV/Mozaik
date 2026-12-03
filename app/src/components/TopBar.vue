<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { useMozaik } from "../store";
import { PROJECT_FILTERS, api, mmss, type Issue } from "../api";

const emit = defineEmits<{ new: [] }>();
const store = useMozaik();
const presets = ref<[string, string][]>([]);
const review = ref<Issue[] | null>(null);
const reviewing = ref(false);

onMounted(async () => {
  presets.value = await api.presets().catch(() => []);
});

const PRESET_LABEL: Record<string, string> = {
  "projetor-1080p": "🎞️ Apresentação",
  "whatsapp-100mb": "📱 WhatsApp",
  "rascunho-540p": "⚡ Rascunho",
};

const total = computed(() => (store.plan ? mmss(store.plan.total) : "—"));

async function abrir() {
  const p = await open({ title: "Abrir projeto", filters: PROJECT_FILTERS });
  if (typeof p === "string") await store.open(p);
}

async function revisar(deep: boolean) {
  if (!store.path) return;
  if (store.dirty) await store.save();
  reviewing.value = true;
  try {
    review.value = await api.review(store.path, deep);
  } catch (e) {
    store.error = String(e);
  } finally {
    reviewing.value = false;
  }
}

function irPara(i: Issue) {
  if (i.itemId) store.selectedId = i.itemId;
}
</script>

<template>
  <header class="bar">
    <div class="brand">
      <span class="logo">▦</span>
      <b>Mozaik</b>
    </div>
    <button @click="abrir">Abrir…</button>
    <button @click="emit('new')">Novo da pasta…</button>

    <template v-if="store.project">
      <div class="sep" />
      <div class="title grow">
        <span class="name ellipsis">{{ store.project.name }}</span>
        <span class="badge" title="Revisão do arquivo">r{{ store.view?.project.revision }}</span>
        <span v-if="store.dirty" class="badge warn">não salvo</span>
        <span class="muted">⏱ {{ total }}</span>
        <span v-if="store.plan" class="muted">· {{ store.plan.items.length }} cartões</span>
        <span v-if="store.planError" class="err ellipsis" :title="store.planError">⚠ {{ store.planError }}</span>
      </div>
      <button class="ghost" :disabled="!store.canUndo" title="Desfazer (Ctrl+Z)" @click="store.undo()">↶</button>
      <button class="ghost" :disabled="!store.canRedo" title="Refazer (Ctrl+Y)" @click="store.redo()">↷</button>
      <button :disabled="!store.dirty" class="primary" title="Ctrl+S" @click="store.save()">Salvar</button>
      <button :disabled="reviewing" title="Valida e procura problemas (Shift+clique: inclui checagem profunda dos vídeos)" @click="revisar($event.shiftKey)">
        {{ reviewing ? "Revisando…" : "Revisar" }}
      </button>
      <div class="sep" />
      <button
        v-for="[id, desc] in presets"
        :key="id"
        :title="desc"
        :disabled="store.activeJobs.length > 0"
        @click="store.startRender(id)"
      >
        {{ PRESET_LABEL[id] ?? id }}
      </button>
    </template>
    <div v-else class="grow" />

    <div v-if="review" class="review" @click.self="review = null">
      <div class="review-box">
        <div class="row">
          <h3 class="grow">Revisão: {{ review.length ? `${review.length} ponto(s)` : "nenhum problema" }}</h3>
          <button class="ghost" @click="review = null">✕</button>
        </div>
        <ul>
          <li v-for="(i, n) in review" :key="n" :class="i.level === 'error' ? 'err' : 'warn'" @click="irPara(i)">
            <b>{{ i.level === "error" ? "Erro" : "Aviso" }}</b>
            <span v-if="i.itemId" class="mono"> [{{ i.itemId }}]</span>
            {{ i.message }}
          </li>
        </ul>
      </div>
    </div>
  </header>
</template>

<style scoped>
.bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 12px;
  background: var(--bg2);
  border-bottom: 1px solid var(--line);
  flex: none;
}
.brand {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 15px;
  margin-right: 6px;
}
.logo {
  color: var(--accent);
  font-size: 20px;
}
.sep {
  width: 1px;
  height: 22px;
  background: var(--line);
  margin: 0 4px;
}
.title {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.name {
  font-weight: 600;
  font-size: 14px;
}
.review {
  position: fixed;
  inset: 0;
  background: #0008;
  z-index: 60;
  display: grid;
  place-items: center;
}
.review-box {
  background: var(--bg2);
  border: 1px solid var(--line);
  border-radius: 10px;
  padding: 14px 18px;
  width: min(760px, 90vw);
  max-height: 80vh;
  overflow: auto;
}
.review-box h3 {
  margin: 0;
}
.review-box li {
  margin: 6px 0;
  cursor: pointer;
}
</style>
