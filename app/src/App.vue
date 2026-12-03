<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { ask } from "@tauri-apps/plugin-dialog";
import { useMozaik } from "./store";
import { api } from "./api";
import TopBar from "./components/TopBar.vue";
import Welcome from "./components/Welcome.vue";
import SectionList from "./components/SectionList.vue";
import PreviewPane from "./components/PreviewPane.vue";
import Inspector from "./components/Inspector.vue";
import Storyboard from "./components/Storyboard.vue";
import JobsBar from "./components/JobsBar.vue";
import NewProjectDialog from "./components/NewProjectDialog.vue";

const store = useMozaik();
const showNew = ref(false);

function editing(ev: KeyboardEvent) {
  const t = ev.target as HTMLElement | null;
  return !!t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable);
}

function onKey(ev: KeyboardEvent) {
  const mod = ev.ctrlKey || ev.metaKey;
  if (mod && ev.key.toLowerCase() === "s") {
    ev.preventDefault();
    store.save();
    return;
  }
  if (editing(ev)) return;
  if (mod && ev.key.toLowerCase() === "z") {
    ev.preventDefault();
    if (ev.shiftKey) store.redo();
    else store.undo();
  } else if (mod && ev.key.toLowerCase() === "y") {
    ev.preventDefault();
    store.redo();
  } else if (mod && ev.key.toLowerCase() === "d" && store.selectedId) {
    ev.preventDefault();
    store.duplicateItem(store.selectedId);
  } else if (ev.key === "ArrowRight") {
    store.selectRelative(1);
  } else if (ev.key === "ArrowLeft") {
    store.selectRelative(-1);
  } else if (ev.key === "Delete" && store.selectedId) {
    store.removeItem(store.selectedId);
  } else if (ev.key === "Escape") {
    store.player = null;
  }
}

let unlisten: (() => void) | undefined;
let unlistenOpen: (() => void) | undefined;
onMounted(async () => {
  window.addEventListener("keydown", onKey);
  const inicial = await api.initialProject().catch(() => null);
  if (inicial) store.open(inicial);
  // .mzk aberto (duplo clique) com o app já aberto
  unlistenOpen = await listen<string>("open-project", async (ev) => {
    if (ev.payload === store.path) return;
    if (store.dirty && !(await ask("Há alterações não salvas. Abrir o outro projeto mesmo assim?", { title: "Mozaik", kind: "warning" }))) return;
    await store.open(ev.payload);
  });
  unlisten = await getCurrentWindow().onCloseRequested(async (ev) => {
    if (store.dirty && !(await ask("Há alterações não salvas. Sair mesmo assim?", { title: "Mozaik", kind: "warning" }))) {
      ev.preventDefault();
    }
  });
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKey);
  unlisten?.();
  unlistenOpen?.();
});
</script>

<template>
  <div class="shell">
    <TopBar @new="showNew = true" />

    <div v-if="store.externalRevision !== null" class="banner">
      O arquivo do projeto foi alterado fora do app (revisão {{ store.externalRevision }}), provavelmente pelo Claude via MCP.
      <button @click="store.reload()">Recarregar (descarta minhas alterações)</button>
      <button class="ghost" @click="store.externalRevision = null">Ignorar</button>
    </div>

    <Welcome v-if="!store.project" @new="showNew = true" />

    <template v-else>
      <div class="main">
        <SectionList class="left" />
        <PreviewPane class="center" />
        <Inspector class="right" />
      </div>
      <Storyboard class="bottom" />
    </template>

    <JobsBar />

    <div class="toasts">
      <div v-if="store.busy" class="toast busy">⏳ {{ store.busy }}…</div>
      <div v-if="store.toast" class="toast">{{ store.toast }}</div>
      <div v-if="store.error" class="toast error" @click="store.error = null" title="Clique para fechar">
        {{ store.error }}
      </div>
    </div>

    <NewProjectDialog v-if="showNew" @close="showNew = false" />
  </div>
</template>

<style scoped>
.shell {
  height: 100%;
  display: flex;
  flex-direction: column;
}
.banner {
  display: flex;
  gap: 10px;
  align-items: center;
  padding: 8px 14px;
  background: #4a3b12;
  border-bottom: 1px solid var(--warn);
}
.main {
  flex: 1;
  min-height: 0;
  display: grid;
  grid-template-columns: 250px 1fr 390px;
}
.left {
  border-right: 1px solid var(--line);
}
.right {
  border-left: 1px solid var(--line);
}
.bottom {
  border-top: 1px solid var(--line);
  height: 196px;
  flex: none;
}
.toasts {
  position: fixed;
  top: 56px;
  left: 50%;
  transform: translateX(-50%);
  display: flex;
  flex-direction: column;
  gap: 6px;
  z-index: 50;
  max-width: 70vw;
}
.toast {
  background: var(--bg3);
  border: 1px solid var(--accent);
  border-radius: var(--radius);
  padding: 8px 14px;
  box-shadow: 0 6px 20px #0008;
  white-space: pre-wrap;
}
.toast.busy {
  border-color: var(--line);
}
.toast.error {
  border-color: var(--err);
  cursor: pointer;
  max-height: 40vh;
  overflow: auto;
}
</style>
