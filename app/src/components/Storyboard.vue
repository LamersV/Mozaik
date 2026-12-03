<script setup lang="ts">
import { computed, ref } from "vue";
import { VueDraggable } from "vue-draggable-plus";
import { open } from "@tauri-apps/plugin-dialog";
import { useMozaik } from "../store";
import { ITEM_TYPES, KIND_ICON, KIND_LABEL, mmss, relPath, type ItemType } from "../api";
import Thumb from "./Thumb.vue";

const store = useMozaik();
const menu = ref<string | null>(null);

const problemas = computed(() => {
  const m = new Map<string, "error" | "warning">();
  for (const i of store.view?.issues ?? []) {
    if (!i.itemId) continue;
    if (i.level === "error" || !m.has(i.itemId)) m.set(i.itemId, i.level);
  }
  return m;
});

const spans = computed(() => new Map((store.plan?.sections ?? []).map((s) => [s.id, s])));

function transicao(id: string) {
  const p = store.planById.get(id);
  return p && p.transitionIn > 0 ? p.transitionIn.toFixed(1) : null;
}

const rel = (p: string) => (store.view ? relPath(p, store.view.root) : p);

async function adicionar(secId: string, type: ItemType) {
  menu.value = null;
  const after = store.findSection(store.selectedId ?? "")?.id === secId ? store.selectedId! : undefined;
  const fundo = Object.keys(store.project?.backgrounds ?? {})[0];
  if (type === "photo" || type === "title" || type === "video") {
    const filters =
      type === "video"
        ? [{ name: "Vídeos", extensions: ["mp4", "mov", "m4v", "mkv", "avi", "3gp", "webm"] }]
        : [{ name: "Imagens", extensions: ["jpg", "jpeg", "png", "webp"] }];
    const ps = await open({ title: `Adicionar ${KIND_LABEL[type].toLowerCase()}`, filters, multiple: type !== "title", defaultPath: store.view?.root });
    const lista = Array.isArray(ps) ? ps : typeof ps === "string" ? [ps] : [];
    let ultimo = after;
    for (const p of lista) {
      store.addItem(secId, { type, src: rel(p) }, ultimo);
      ultimo = store.selectedId ?? undefined;
    }
  } else if (type === "collage") {
    const ps = await open({ title: "Fotos da colagem", filters: [{ name: "Imagens", extensions: ["jpg", "jpeg", "png", "webp"] }], multiple: true, defaultPath: store.view?.root });
    if (Array.isArray(ps) && ps.length) store.addItem(secId, { type, srcs: ps.map(rel) }, after);
  } else {
    store.addItem(secId, { type, text: type === "word" ? "FIM" : "NOVO TEXTO", background: fundo }, after);
  }
}
</script>

<template>
  <div class="storyboard" @click.self="menu = null">
    <div v-for="sec in store.sections" :key="sec.id" class="sec">
      <div class="sec-head row">
        <b class="ellipsis" :title="sec.label">{{ sec.label }}</b>
        <span v-if="spans.get(sec.id)" class="muted">{{ mmss(spans.get(sec.id)!.start) }}</span>
        <span class="grow" />
        <div class="add">
          <button class="ghost tiny" title="Adicionar cartão" @click.stop="menu = menu === sec.id ? null : sec.id">＋</button>
          <div v-if="menu === sec.id" class="menu">
            <button v-for="t in ITEM_TYPES" :key="t" class="ghost" @click="adicionar(sec.id, t)">
              {{ KIND_ICON[t] }} {{ KIND_LABEL[t] }}
            </button>
          </div>
        </div>
      </div>
      <VueDraggable
        v-model="sec.items"
        class="cards"
        group="cards"
        :animation="150"
        ghost-class="ghost-card"
        @end="store.touch()"
      >
        <div v-for="it in sec.items" :key="it.id" class="slot">
          <span v-if="transicao(it.id)" class="trans" :title="`transição de ${transicao(it.id)} s`">⟷</span>
          <Thumb :item="it" :selected="store.selectedId === it.id" :problem="problemas.get(it.id)" />
        </div>
      </VueDraggable>
    </div>
  </div>
</template>

<style scoped>
.storyboard {
  display: flex;
  gap: 14px;
  overflow-x: auto;
  overflow-y: hidden;
  padding: 8px 12px;
  background: var(--bg);
}
.sec {
  display: flex;
  flex-direction: column;
  flex: none;
  border-left: 3px solid var(--accent2);
  padding-left: 8px;
  max-width: none;
}
.sec-head {
  gap: 6px;
  font-size: 12px;
  margin-bottom: 6px;
  max-width: 100%;
  min-width: 180px;
}
.cards {
  display: flex;
  gap: 4px;
  min-width: 180px;
  min-height: 130px;
  align-items: flex-start;
}
.slot {
  display: flex;
  align-items: center;
}
.trans {
  color: var(--muted);
  font-size: 11px;
  margin-right: 4px;
}
.ghost-card {
  opacity: 0.35;
}
.add {
  position: relative;
}
.menu {
  position: absolute;
  bottom: 100%;
  right: 0;
  z-index: 30;
  background: var(--bg2);
  border: 1px solid var(--line);
  border-radius: var(--radius);
  padding: 4px;
  display: flex;
  flex-direction: column;
  min-width: 140px;
  box-shadow: 0 6px 18px #0009;
}
.menu button {
  text-align: left;
}
button.tiny {
  padding: 0 6px;
}
</style>
