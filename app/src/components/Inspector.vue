<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { useMozaik } from "../store";
import { ITEM_TYPES, KIND_LABEL, clone, relPath, type Item, type ItemType, type Project } from "../api";
import { projectSchema } from "../schema/mozaik.zod";

const store = useMozaik();
const aba = ref<"item" | "json" | "projeto">("item");

const item = computed(() => store.selectedItem);
const plano = computed(() => (item.value ? store.planById.get(item.value.id) : undefined));
const fundos = computed(() => Object.keys(store.project?.backgrounds ?? {}));
const regras = computed(() => store.project?.rules);

const IMAGENS = [{ name: "Imagens", extensions: ["jpg", "jpeg", "png", "webp"] }];
const VIDEOS = [{ name: "Vídeos", extensions: ["mp4", "mov", "m4v", "mkv", "avi", "3gp", "webm"] }];

function set(patch: Partial<Item>) {
  if (item.value) store.updateItem(item.value.id, patch);
}

function num(v: string): number | undefined {
  if (v.trim() === "") return undefined;
  const n = Number(v.replace(",", "."));
  return Number.isFinite(n) ? n : undefined;
}

function rel(p: string) {
  return store.view ? relPath(p, store.view.root) : p;
}

async function escolherSrc() {
  if (!item.value) return;
  const filters = item.value.type === "video" ? VIDEOS : IMAGENS;
  const p = await open({ title: "Escolher arquivo", filters, defaultPath: store.view?.root });
  if (typeof p === "string") set({ src: rel(p) });
}

async function adicionarFotos() {
  if (!item.value) return;
  const ps = await open({ title: "Adicionar fotos", filters: IMAGENS, multiple: true, defaultPath: store.view?.root });
  if (Array.isArray(ps) && ps.length) set({ srcs: [...(item.value.srcs ?? []), ...ps.map(rel)] });
}

function moverFoto(i: number, d: number) {
  const srcs = [...(item.value?.srcs ?? [])];
  const j = i + d;
  if (j < 0 || j >= srcs.length) return;
  [srcs[i], srcs[j]] = [srcs[j], srcs[i]];
  set({ srcs });
}

function removerFoto(i: number) {
  const srcs = [...(item.value?.srcs ?? [])];
  srcs.splice(i, 1);
  set({ srcs });
}

function trocarTipo(t: ItemType) {
  const patch: Partial<Item> = { type: t };
  if ((t === "text" || t === "word") && !item.value?.background && fundos.value[0]) patch.background = fundos.value[0];
  set(patch);
}

// ---- JSON do cartão
const jsonItem = ref("");
const jsonErro = ref<string | null>(null);
watch(
  () => [aba.value, item.value ? JSON.stringify(item.value) : ""],
  () => {
    if (aba.value === "json" && item.value) {
      jsonItem.value = JSON.stringify(item.value, null, 2);
      jsonErro.value = null;
    }
  },
  { immediate: true },
);

function validar(candidato: Project): string | null {
  const r = projectSchema.safeParse(candidato);
  return r.success ? null : r.error.issues.map((i) => `${i.path.join(".")}: ${i.message}`).join("\n");
}

function aplicarJsonItem() {
  if (!item.value || !store.project) return;
  let novo: Item;
  try {
    novo = JSON.parse(jsonItem.value);
  } catch (e) {
    jsonErro.value = String(e);
    return;
  }
  const sec = store.findSection(item.value.id)!;
  const idx = sec.items.findIndex((i) => i.id === item.value!.id);
  if (novo.id !== item.value.id && store.findItem(novo.id)) {
    jsonErro.value = `já existe um cartão com id "${novo.id}"`;
    return;
  }
  const candidato = clone(store.project);
  const csec = candidato.sections.find((s) => s.id === sec.id)!;
  csec.items[idx] = novo;
  const err = validar(candidato);
  if (err) {
    jsonErro.value = err;
    return;
  }
  sec.items[idx] = novo;
  store.selectedId = novo.id;
  store.touch();
  jsonErro.value = null;
}

// ---- configurações do projeto (tudo menos as seções)
const jsonProjeto = ref("");
const projetoErro = ref<string | null>(null);
function carregarProjeto() {
  if (!store.project) return;
  const { sections: _s, revision: _r, schema: _v, ...resto } = store.project;
  jsonProjeto.value = JSON.stringify(resto, null, 2);
  projetoErro.value = null;
}
watch(aba, (a) => a === "projeto" && carregarProjeto());
watch(
  () => store.view?.project.revision,
  () => aba.value === "projeto" && carregarProjeto(),
);

function aplicarProjeto() {
  if (!store.project) return;
  let cfg: Partial<Project>;
  try {
    cfg = JSON.parse(jsonProjeto.value);
  } catch (e) {
    projetoErro.value = String(e);
    return;
  }
  const candidato = {
    ...cfg,
    schema: store.project.schema,
    revision: store.project.revision,
    sections: store.project.sections,
  } as Project;
  const err = validar(candidato);
  if (err) {
    projetoErro.value = err;
    return;
  }
  store.patchProject(projectSchema.parse(candidato));
  projetoErro.value = null;
  store.flash("Configurações aplicadas (falta salvar)");
}
</script>

<template>
  <aside class="inspector">
    <nav class="tabs">
      <button :class="{ on: aba === 'item' }" @click="aba = 'item'">Cartão</button>
      <button :class="{ on: aba === 'json' }" @click="aba = 'json'">JSON</button>
      <button :class="{ on: aba === 'projeto' }" @click="aba = 'projeto'">Projeto</button>
    </nav>

    <div class="body">
      <!-- formulário do cartão -->
      <template v-if="aba === 'item'">
        <div v-if="!item" class="muted">Nenhum cartão selecionado.</div>
        <template v-else>
          <div class="row" style="margin-bottom: 10px">
            <span class="mono grow ellipsis" :title="item.id">{{ item.id }}</span>
            <button title="Duplicar (Ctrl+D)" @click="store.duplicateItem(item.id)">Duplicar</button>
            <button class="danger" title="Remover (Delete)" @click="store.removeItem(item.id)">Remover</button>
          </div>

          <label class="field">
            <span>Tipo</span>
            <select :value="item.type" @change="trocarTipo(($event.target as HTMLSelectElement).value as ItemType)">
              <option v-for="t in ITEM_TYPES" :key="t" :value="t">{{ KIND_LABEL[t] }}</option>
            </select>
          </label>

          <!-- arquivo único -->
          <label v-if="item.type === 'title' || item.type === 'photo' || item.type === 'video'" class="field">
            <span>Arquivo</span>
            <div class="row">
              <input :value="item.src ?? ''" class="mono" @change="set({ src: ($event.target as HTMLInputElement).value })" />
              <button @click="escolherSrc">…</button>
            </div>
          </label>

          <!-- colagem -->
          <template v-if="item.type === 'collage'">
            <div class="field">
              <span class="muted small">Fotos ({{ item.srcs?.length ?? 0 }})</span>
              <div class="fotos">
                <div v-for="(f, i) in item.srcs ?? []" :key="i + f" class="foto row">
                  <span class="mono ellipsis grow" :title="f">{{ f.split("/").pop() }}</span>
                  <button class="ghost tiny" @click="moverFoto(i, -1)">▲</button>
                  <button class="ghost tiny" @click="moverFoto(i, 1)">▼</button>
                  <button class="ghost tiny danger" @click="removerFoto(i)">✕</button>
                </div>
              </div>
              <button style="margin-top: 6px" @click="adicionarFotos">Adicionar fotos…</button>
            </div>
            <label class="field">
              <span>Colunas (vazio = automático: 3 em pé, 2 deitadas)</span>
              <input
                type="number"
                min="1"
                max="6"
                :value="item.columns ?? ''"
                @change="set({ columns: num(($event.target as HTMLInputElement).value) })"
              />
            </label>
          </template>

          <!-- texto / palavra -->
          <template v-if="item.type === 'text' || item.type === 'word'">
            <label class="field">
              <span>Fundo</span>
              <select :value="item.background ?? ''" @change="set({ background: ($event.target as HTMLSelectElement).value })">
                <option value="">—</option>
                <option v-for="f in fundos" :key="f" :value="f">{{ f }}</option>
              </select>
            </label>
            <label class="field">
              <span>
                {{ item.type === "word" ? "Palavra" : "Texto (um parágrafo por linha)" }}
                <template v-if="store.project?.style.uppercase"> · vira MAIÚSCULAS no vídeo</template>
              </span>
              <textarea
                :value="item.text ?? ''"
                :rows="item.type === 'word' ? 2 : 12"
                @input="set({ text: ($event.target as HTMLTextAreaElement).value })"
              />
            </label>
            <label v-if="item.type === 'word'" class="field">
              <span>Ocupação da área (0–1, padrão 0,62)</span>
              <input
                type="number"
                step="0.02"
                min="0.1"
                max="1"
                :value="item.fill ?? ''"
                @change="set({ fill: num(($event.target as HTMLInputElement).value) })"
              />
            </label>
          </template>

          <!-- tempos -->
          <div class="grid2">
            <label class="field">
              <span>Duração (s)</span>
              <input
                type="number"
                step="0.1"
                min="0.2"
                :value="item.duration ?? ''"
                :placeholder="plano ? `auto: ${plano.duration.toFixed(2)}` : 'auto'"
                @change="set({ duration: num(($event.target as HTMLInputElement).value) })"
              />
            </label>
            <label class="field">
              <span>Transição de entrada (s)</span>
              <input
                type="number"
                step="0.1"
                min="0"
                :value="item.transitionIn ?? ''"
                :placeholder="plano ? `auto: ${plano.transitionIn.toFixed(1)}` : 'auto'"
                @change="set({ transitionIn: num(($event.target as HTMLInputElement).value) })"
              />
            </label>
            <label v-if="item.type === 'video'" class="field">
              <span>Velocidade</span>
              <input
                type="number"
                step="0.05"
                min="0.5"
                max="2"
                :value="item.speed ?? ''"
                :placeholder="`padrão: ${regras?.videoSpeed ?? 1}`"
                @change="set({ speed: num(($event.target as HTMLInputElement).value) })"
              />
            </label>
          </div>

          <label class="field">
            <span>Nota (não aparece no vídeo)</span>
            <input :value="item.note ?? ''" @change="set({ note: ($event.target as HTMLInputElement).value })" />
          </label>
        </template>
      </template>

      <!-- JSON do cartão -->
      <template v-else-if="aba === 'json'">
        <div v-if="!item" class="muted">Nenhum cartão selecionado.</div>
        <template v-else>
          <textarea v-model="jsonItem" class="mono code" spellcheck="false" />
          <pre v-if="jsonErro" class="err msg">{{ jsonErro }}</pre>
          <div class="row" style="margin-top: 8px">
            <span class="muted grow">Validado pelo schema (Zod) antes de aplicar.</span>
            <button class="primary" @click="aplicarJsonItem">Aplicar</button>
          </div>
        </template>
      </template>

      <!-- configurações do projeto -->
      <template v-else>
        <p class="muted small">Saída, estilo do texto, regras de tempo e transição, música, fundos e exportação.</p>
        <textarea v-model="jsonProjeto" class="mono code tall" spellcheck="false" />
        <pre v-if="projetoErro" class="err msg">{{ projetoErro }}</pre>
        <div class="row" style="margin-top: 8px">
          <button class="ghost" @click="carregarProjeto">Descartar</button>
          <span class="grow" />
          <button class="primary" @click="aplicarProjeto">Aplicar</button>
        </div>
      </template>
    </div>
  </aside>
</template>

<style scoped>
.inspector {
  display: flex;
  flex-direction: column;
  min-height: 0;
  background: var(--bg2);
}
.tabs {
  display: flex;
  border-bottom: 1px solid var(--line);
  flex: none;
}
.tabs button {
  flex: 1;
  border: none;
  border-radius: 0;
  background: transparent;
  padding: 9px;
  color: var(--muted);
  border-bottom: 2px solid transparent;
}
.tabs button.on {
  color: var(--fg);
  border-bottom-color: var(--accent);
}
.body {
  flex: 1;
  overflow: auto;
  padding: 12px;
}
.grid2 {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 0 10px;
}
.fotos {
  max-height: 220px;
  overflow: auto;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  padding: 4px;
}
.foto {
  gap: 2px;
}
button.tiny {
  padding: 0 5px;
  font-size: 10px;
}
.small {
  font-size: 12px;
}
.code {
  min-height: 340px;
  white-space: pre;
}
.code.tall {
  min-height: 60vh;
}
.msg {
  white-space: pre-wrap;
  font-size: 12px;
  margin: 6px 0 0;
}
</style>
