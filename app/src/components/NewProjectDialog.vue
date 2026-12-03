<script setup lang="ts">
import { computed, ref } from "vue";
import { open, save } from "@tauri-apps/plugin-dialog";
import { useMozaik } from "../store";

const emit = defineEmits<{ close: [] }>();
const store = useMozaik();

const pasta = ref("");
const arquivo = ref("");
const receita = ref("");
const sobrescrever = ref(false);

const nomeBase = computed(() => {
  const n = pasta.value.split(/[\\/]/).filter(Boolean).pop() ?? "projeto";
  return (
    n
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "")
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "") || "projeto"
  );
});

async function escolherPasta() {
  const p = await open({ title: "Pasta com o material (seções numeradas: ETAPA 1, ETAPA 2…)", directory: true });
  if (typeof p === "string") {
    pasta.value = p;
    arquivo.value = `${p.replace(/[\\/]+$/, "")}\\${nomeBase.value}.mzk`;
  }
}

async function escolherArquivo() {
  const p = await save({
    title: "Salvar projeto como",
    defaultPath: arquivo.value || undefined,
    filters: [{ name: "Projeto Mozaik", extensions: ["mzk"] }],
  });
  if (p) arquivo.value = /\.mzk$/i.test(p) ? p : `${p}.mzk`;
}

async function escolherReceita() {
  const p = await open({ title: "Receita (opcional)", filters: [{ name: "Receita", extensions: ["json"] }] });
  if (typeof p === "string") receita.value = p;
}

async function criar() {
  if (await store.build(pasta.value, arquivo.value, receita.value || null, sobrescrever.value)) emit("close");
}
</script>

<template>
  <div class="modal" @click.self="emit('close')">
    <div class="box">
      <div class="row">
        <h3 class="grow">Novo projeto a partir de uma pasta</h3>
        <button class="ghost" @click="emit('close')">✕</button>
      </div>
      <p class="muted">
        Cada subpasta (ou arquivo) numerada vira uma seção, em ordem. Imagens viram fotos (ou colagens, se forem muitas), vídeos
        entram inteiros, .docx vira tela de texto. Depois é só ajustar no storyboard, ou pedir ao Claude pelo MCP.
      </p>

      <label class="field">
        <span>Pasta do material</span>
        <div class="row">
          <input v-model="pasta" class="mono" placeholder="D:\Fotos\Festa" />
          <button @click="escolherPasta">…</button>
        </div>
      </label>
      <label class="field">
        <span>Arquivo do projeto</span>
        <div class="row">
          <input v-model="arquivo" class="mono" placeholder="…\festa.mzk" />
          <button @click="escolherArquivo">…</button>
        </div>
      </label>
      <label class="field">
        <span>Receita (opcional: fundos, divisão de textos, trilha, final…)</span>
        <div class="row">
          <input v-model="receita" class="mono" placeholder="—" />
          <button @click="escolherReceita">…</button>
        </div>
      </label>
      <label class="row check">
        <input v-model="sobrescrever" type="checkbox" />
        <span>Sobrescrever se o arquivo já existir</span>
      </label>

      <div class="row actions">
        <span class="grow" />
        <button @click="emit('close')">Cancelar</button>
        <button class="primary" :disabled="!pasta || !arquivo || !!store.busy" @click="criar">
          {{ store.busy ? "Montando…" : "Criar projeto" }}
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.modal {
  position: fixed;
  inset: 0;
  background: #000a;
  display: grid;
  place-items: center;
  z-index: 70;
}
.box {
  width: min(640px, 92vw);
  background: var(--bg2);
  border: 1px solid var(--line);
  border-radius: 10px;
  padding: 16px 20px;
}
h3 {
  margin: 0;
}
.check {
  margin: 4px 0 14px;
}
.actions {
  margin-top: 6px;
}
</style>
