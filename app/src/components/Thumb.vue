<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useMozaik } from "../store";
import { KIND_ICON, type Item } from "../api";

const props = defineProps<{ item: Item; selected: boolean; problem?: "error" | "warning" }>();
const store = useMozaik();
const el = ref<HTMLElement | null>(null);
const visivel = ref(false);

const prev = computed(() => store.previews.get(props.item.id));
const plano = computed(() => store.planById.get(props.item.id));
const letraPequena = computed(() => {
  const f = prev.value?.fontSize;
  return !!f && f < (store.project?.style.warnFontSize ?? 48);
});

let obs: IntersectionObserver | undefined;
onMounted(() => {
  obs = new IntersectionObserver((es) => (visivel.value = es.some((e) => e.isIntersecting)), { rootMargin: "0px 400px" });
  if (el.value) obs.observe(el.value);
});
onBeforeUnmount(() => obs?.disconnect());

let t: number | undefined;
watch(
  () => [visivel.value, JSON.stringify(props.item)],
  () => {
    if (!visivel.value) return;
    clearTimeout(t);
    t = window.setTimeout(() => store.requestPreview(props.item), prev.value ? 600 : 0);
  },
);

watch(
  () => props.selected,
  (s) => s && el.value?.scrollIntoView({ behavior: "smooth", block: "nearest", inline: "nearest" }),
);

const legenda = computed(() => {
  const i = props.item;
  if (i.type === "text" || i.type === "word") return (i.text ?? "").split("\n")[0];
  if (i.type === "collage") return `${i.srcs?.length ?? 0} fotos`;
  return (i.src ?? "").split("/").pop() ?? "";
});
</script>

<template>
  <div
    ref="el"
    class="thumb"
    :class="{ selected, error: problem === 'error', warning: problem === 'warning' || letraPequena }"
    :title="`${item.id}\n${legenda}${item.note ? '\n' + item.note : ''}`"
    @click="store.selectedId = item.id"
  >
    <div class="img">
      <img v-if="prev?.thumb" :src="prev.thumb" alt="" draggable="false" />
      <span v-else-if="prev?.error" class="err">⚠</span>
      <span v-else class="muted">…</span>
    </div>
    <div class="info row">
      <span>{{ KIND_ICON[item.type] }}</span>
      <span class="ellipsis grow">{{ legenda }}</span>
      <span v-if="plano" class="dur">{{ plano.duration.toFixed(1) }}s</span>
    </div>
  </div>
</template>

<style scoped>
.thumb {
  width: 172px;
  flex: none;
  border: 2px solid transparent;
  border-radius: var(--radius);
  background: var(--bg3);
  cursor: pointer;
  user-select: none;
  overflow: hidden;
}
.thumb:hover {
  border-color: var(--line);
}
.thumb.warning {
  border-color: #e8b44088;
}
.thumb.error {
  border-color: var(--err);
}
.thumb.selected {
  border-color: var(--accent);
  box-shadow: 0 0 0 2px #5fbf4a44;
}
.img {
  aspect-ratio: 16 / 9;
  background: #000;
  display: grid;
  place-items: center;
}
.img img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
.info {
  padding: 3px 6px;
  font-size: 11px;
  gap: 4px;
}
.dur {
  color: var(--muted);
}
</style>
