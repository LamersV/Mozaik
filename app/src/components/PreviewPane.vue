<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useMozaik } from "../store";
import { KIND_ICON, KIND_LABEL, absPath, fileUrl, mmss } from "../api";

const store = useMozaik();
const tocandoOriginal = ref(false);
const videoEl = ref<HTMLVideoElement | null>(null);

const item = computed(() => store.selectedItem);
const prev = computed(() => (item.value ? store.previews.get(item.value.id) : undefined));
const plano = computed(() => (item.value ? store.planById.get(item.value.id) : undefined));
const warnFont = computed(() => store.project?.style.warnFontSize ?? 48);

// a prévia é pedida com atraso curto para não disparar a cada tecla
let t: number | undefined;
watch(
  () => (item.value ? JSON.stringify(item.value) : ""),
  () => {
    tocandoOriginal.value = false;
    clearTimeout(t);
    if (!item.value) return;
    const it = item.value;
    t = window.setTimeout(() => store.requestPreview(it), store.previews.has(it.id) ? 450 : 0);
  },
  { immediate: true },
);

const original = computed(() => {
  if (!item.value?.src || !store.view) return null;
  return fileUrl(absPath(item.value.src, store.view.root));
});

function onLoaded() {
  if (videoEl.value && plano.value) videoEl.value.playbackRate = plano.value.speed || 1;
}
</script>

<template>
  <section class="preview">
    <div v-if="store.player" class="stage">
      <video :src="fileUrl(store.player)" controls autoplay class="media" />
      <div class="overlay row">
        <span class="badge">▶ {{ store.player.split(/[\\/]/).pop() }}</span>
        <button class="ghost" @click="store.player = null">✕ Fechar (Esc)</button>
      </div>
    </div>

    <div v-else-if="item" class="stage">
      <video
        v-if="tocandoOriginal && original"
        ref="videoEl"
        :src="original"
        controls
        autoplay
        class="media"
        @loadedmetadata="onLoaded"
      />
      <img v-else-if="prev?.url" :src="prev.url" class="media" alt="" />
      <div v-else-if="prev?.error" class="placeholder err">{{ prev.error }}</div>
      <div v-else class="placeholder muted">gerando prévia…</div>

      <div class="overlay row">
        <span class="badge">{{ KIND_ICON[item.type] }} {{ KIND_LABEL[item.type] }}</span>
        <span class="badge mono">{{ item.id }}</span>
        <span v-if="plano" class="badge">⏱ {{ plano.duration.toFixed(2) }} s</span>
        <span v-if="plano" class="badge">em {{ mmss(plano.start) }}</span>
        <span v-if="plano?.transitionIn" class="badge">transição {{ plano.transitionIn.toFixed(1) }} s</span>
        <span v-if="plano?.words" class="badge">{{ plano.words }} palavras</span>
        <span v-if="prev?.fontSize" class="badge" :class="{ warn: prev.fontSize < warnFont }">letra {{ prev.fontSize }} px</span>
        <span v-if="prev?.sourceSize" class="badge" :class="{ warn: prev.sourceSize[1] < 720 }">
          original {{ prev.sourceSize[0] }}×{{ prev.sourceSize[1] }}
        </span>
        <span v-if="plano?.sourceDuration" class="badge">
          vídeo {{ plano.sourceDuration.toFixed(1) }} s × {{ plano.speed }}
        </span>
        <span class="grow" />
        <button v-if="item.type === 'video' && original" @click="tocandoOriginal = !tocandoOriginal">
          {{ tocandoOriginal ? "■ Prévia" : "▶ Tocar vídeo" }}
        </button>
      </div>
      <div class="nav">
        <button class="ghost" title="Anterior (←)" @click="store.selectRelative(-1)">‹</button>
        <button class="ghost" title="Próximo (→)" @click="store.selectRelative(1)">›</button>
      </div>
    </div>

    <div v-else class="stage placeholder muted">Selecione um cartão no storyboard.</div>
  </section>
</template>

<style scoped>
.preview {
  min-width: 0;
  min-height: 0;
  display: flex;
  background: #0b0d10;
}
.stage {
  position: relative;
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px 16px 52px;
  min-height: 0;
}
.media {
  max-width: 100%;
  max-height: 100%;
  aspect-ratio: 16 / 9;
  object-fit: contain;
  background: #000;
  box-shadow: 0 8px 30px #000a;
}
.placeholder {
  display: grid;
  place-items: center;
  white-space: pre-wrap;
  padding: 20px;
}
.overlay {
  position: absolute;
  left: 12px;
  right: 12px;
  bottom: 10px;
  flex-wrap: wrap;
}
.nav {
  position: absolute;
  top: 50%;
  left: 0;
  right: 0;
  display: flex;
  justify-content: space-between;
  pointer-events: none;
  transform: translateY(-50%);
}
.nav button {
  pointer-events: auto;
  font-size: 28px;
  padding: 4px 10px;
  opacity: 0.5;
}
.nav button:hover {
  opacity: 1;
}
</style>
