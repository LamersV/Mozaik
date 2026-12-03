<script setup lang="ts">
import { computed, nextTick, ref } from "vue";
import { useMozaik } from "../store";
import { mmss } from "../api";

const store = useMozaik();
const editando = ref<string | null>(null);
const rotulo = ref("");
const input = ref<HTMLInputElement[]>([]);

const spans = computed(() => new Map((store.plan?.sections ?? []).map((s) => [s.id, s])));

const atual = computed(() => (store.selectedId ? store.findSection(store.selectedId)?.id : null));

const avisos = computed(() => {
  const out: { level: string; itemId?: string; message: string }[] = [];
  for (const i of store.view?.issues ?? []) out.push(i);
  for (const w of store.plan?.warnings ?? []) out.push({ level: "warning", message: w });
  return out;
});

function ir(secId: string) {
  const s = store.sections.find((x) => x.id === secId);
  if (s?.items[0]) store.selectedId = s.items[0].id;
}

async function renomear(secId: string, label: string) {
  editando.value = secId;
  rotulo.value = label;
  await nextTick();
  input.value[0]?.select();
}

function confirmar() {
  const s = store.sections.find((x) => x.id === editando.value);
  if (s && rotulo.value.trim() && rotulo.value !== s.label) {
    s.label = rotulo.value.trim();
    store.touch();
  }
  editando.value = null;
}

function novaSecao() {
  const id = store.addSection("Nova seção");
  if (id) renomear(id, "Nova seção");
}

function moverSecao(idx: number, delta: number) {
  const secs = store.project!.sections;
  const j = idx + delta;
  if (j < 0 || j >= secs.length) return;
  const [s] = secs.splice(idx, 1);
  secs.splice(j, 0, s);
  store.touch();
}
</script>

<template>
  <aside class="sections">
    <div class="block grow-block">
      <div class="row">
        <h4 class="panel-title grow">Seções</h4>
        <button class="ghost small" title="Nova seção" @click="novaSecao">＋</button>
      </div>
      <div
        v-for="(s, idx) in store.sections"
        :key="s.id"
        class="sec"
        :class="{ active: atual === s.id }"
        @click="ir(s.id)"
        @dblclick="renomear(s.id, s.label)"
      >
        <template v-if="editando === s.id">
          <input
            ref="input"
            v-model="rotulo"
            @keydown.enter="confirmar"
            @keydown.esc="editando = null"
            @blur="confirmar"
            @click.stop
          />
        </template>
        <template v-else>
          <div class="ellipsis label" :title="`${s.label} (duplo clique para renomear)`">{{ s.label }}</div>
          <div class="meta muted">
            <span>{{ s.items.length }} cartões</span>
            <span v-if="spans.get(s.id)">{{ mmss(spans.get(s.id)!.start) }}–{{ mmss(spans.get(s.id)!.end) }}</span>
            <span class="moves">
              <button class="ghost tiny" title="Subir" @click.stop="moverSecao(idx, -1)">▲</button>
              <button class="ghost tiny" title="Descer" @click.stop="moverSecao(idx, 1)">▼</button>
            </span>
          </div>
        </template>
      </div>
    </div>

    <div v-if="store.plan?.musicZones.length" class="block">
      <h4 class="panel-title">Música</h4>
      <div v-for="(z, n) in store.plan.musicZones" :key="n" class="zone">
        🎵 {{ mmss(z.start) }} – {{ mmss(z.end) }}
        <span class="muted">({{ Math.round(z.end - z.start) }} s, faixa {{ z.track + 1 }})</span>
      </div>
      <div v-if="!store.project?.music.tracks.length" class="muted">sem faixa definida</div>
    </div>

    <div v-if="avisos.length" class="block warns">
      <h4 class="panel-title">Avisos ({{ avisos.length }})</h4>
      <div
        v-for="(a, n) in avisos"
        :key="n"
        class="aviso"
        :class="a.level === 'error' ? 'err' : 'warn'"
        @click="a.itemId && (store.selectedId = a.itemId)"
      >
        {{ a.level === "error" ? "⛔" : "⚠" }} <span v-if="a.itemId" class="mono">{{ a.itemId }}:</span> {{ a.message }}
      </div>
    </div>
  </aside>
</template>

<style scoped>
.sections {
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: var(--bg2);
}
.block {
  padding: 10px 10px 6px;
  border-bottom: 1px solid var(--line);
}
.grow-block {
  flex: 1;
  overflow: auto;
}
.sec {
  padding: 6px 8px;
  border-radius: var(--radius);
  cursor: pointer;
  border: 1px solid transparent;
}
.sec:hover {
  background: var(--bg3);
}
.sec.active {
  border-color: var(--accent);
  background: var(--bg3);
}
.label {
  font-weight: 500;
}
.meta {
  display: flex;
  gap: 8px;
  font-size: 11px;
  align-items: center;
}
.moves {
  margin-left: auto;
  visibility: hidden;
}
.sec:hover .moves {
  visibility: visible;
}
button.tiny {
  padding: 0 4px;
  font-size: 9px;
}
button.small {
  padding: 0 6px;
}
.zone {
  padding: 2px 0;
}
.warns {
  max-height: 32%;
  overflow: auto;
}
.aviso {
  font-size: 12px;
  padding: 3px 0;
  cursor: pointer;
}
</style>
