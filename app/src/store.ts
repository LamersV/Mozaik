import { defineStore } from "pinia";
import { computed, reactive, ref } from "vue";
import { listen } from "@tauri-apps/api/event";
import { api, clone, fileUrl, type Item, type Job, type Plan, type PlanItem, type Project, type ProjectView, type Section } from "./api";
import { projectSchema } from "./schema/mozaik.zod";

interface PreviewEntry {
  key: string;
  url: string;
  thumb: string;
  fontSize: number | null;
  sourceSize: [number, number] | null;
  error?: string;
}

const RECENTES = "mozaik.recentes";

export const useMozaik = defineStore("mozaik", () => {
  const path = ref<string | null>(null);
  const view = ref<ProjectView | null>(null);
  const project = ref<Project | null>(null);
  const plan = ref<Plan | null>(null);
  const planError = ref<string | null>(null);
  const dirty = ref(false);
  const selectedId = ref<string | null>(null);
  const previews = reactive(new Map<string, PreviewEntry>());
  const jobs = ref<Job[]>([]);
  const externalRevision = ref<number | null>(null);
  const toast = ref<string | null>(null);
  const error = ref<string | null>(null);
  const busy = ref<string | null>(null);
  const player = ref<string | null>(null);
  const recentes = ref<string[]>(JSON.parse(localStorage.getItem(RECENTES) ?? "[]"));

  const planById = computed(() => {
    const m = new Map<string, PlanItem>();
    for (const p of plan.value?.items ?? []) m.set(p.itemId, p);
    return m;
  });

  const sections = computed<Section[]>(() => (project.value?.sections ?? []) as Section[]);

  const selectedItem = computed<Item | null>(() => {
    if (!selectedId.value) return null;
    for (const s of sections.value) for (const i of s.items) if (i.id === selectedId.value) return i;
    return null;
  });

  const activeJobs = computed(() => jobs.value.filter((j) => j.status === "queued" || j.status === "running"));

  function flash(msg: string) {
    toast.value = msg;
    setTimeout(() => {
      if (toast.value === msg) toast.value = null;
    }, 4000);
  }

  async function guard<T>(label: string, f: () => Promise<T>): Promise<T | undefined> {
    busy.value = label;
    error.value = null;
    try {
      return await f();
    } catch (e) {
      error.value = String(e);
      return undefined;
    } finally {
      busy.value = null;
    }
  }

  function apply(v: ProjectView) {
    view.value = v;
    path.value = v.path;
    project.value = clone(v.project);
    plan.value = v.plan;
    planError.value = v.planError;
    dirty.value = false;
    externalRevision.value = null;
    resetHistory();
  }

  function remember(p: string) {
    recentes.value = [p, ...recentes.value.filter((x) => x !== p)].slice(0, 8);
    localStorage.setItem(RECENTES, JSON.stringify(recentes.value));
  }

  async function open(p: string) {
    const v = await guard("abrindo projeto", () => api.openProject(p));
    if (!v) return;
    apply(v);
    previews.clear();
    selectedId.value = v.project.sections[0]?.items[0]?.id ?? null;
    remember(v.path);
    await api.watchProject(v.path).catch(() => {});
    await refreshJobs();
  }

  function patchProject(next: Project) {
    if (!project.value) return;
    project.value = { ...next, revision: project.value.revision };
    previews.clear();
    touch();
  }

  function uniqueId(base: string) {
    let id = base;
    let n = 2;
    while (findItem(id)) id = `${base}-${n++}`;
    return id;
  }
  function addItem(sectionId: string, item: Omit<Item, "id"> & { id?: string }, after?: string) {
    const sec = sections.value.find((s) => s.id === sectionId);
    if (!sec) return;
    const novo = { ...item, id: uniqueId(item.id ?? `${sectionId}-${item.type}`) } as Item;
    const idx = after ? sec.items.findIndex((i) => i.id === after) : -1;
    if (idx >= 0) sec.items.splice(idx + 1, 0, novo);
    else sec.items.push(novo);
    selectedId.value = novo.id;
    touch();
  }
  function addSection(label: string) {
    if (!project.value) return null;
    const base = label
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "")
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "") || "secao";
    let id = base;
    let n = 2;
    while (project.value.sections.some((s) => s.id === id)) id = `${base}-${n++}`;
    project.value.sections.push({ id, label, items: [] });
    touch();
    return id;
  }
  function selectRelative(delta: number) {
    const ids = sections.value.flatMap((s) => s.items.map((i) => i.id));
    if (!ids.length) return;
    const cur = selectedId.value ? ids.indexOf(selectedId.value) : -1;
    const next = Math.min(ids.length - 1, Math.max(0, cur + delta));
    selectedId.value = ids[next];
  }

  async function reload() {
    if (path.value) {
      const keep = selectedId.value;
      await open(path.value);
      selectedId.value = keep;
    }
  }

  async function build(folder: string, projectPath: string, recipePath: string | null, overwrite: boolean) {
    const v = await guard("montando o projeto a partir da pasta", () => api.buildProject(folder, projectPath, recipePath, overwrite));
    if (!v) return false;
    apply(v);
    previews.clear();
    selectedId.value = v.project.sections[0]?.items[0]?.id ?? null;
    remember(v.path);
    await api.watchProject(v.path).catch(() => {});
    flash("Projeto criado");
    return true;
  }

  async function save() {
    if (!path.value || !project.value || !view.value) return;
    const parsed = projectSchema.safeParse(project.value);
    if (!parsed.success) {
      error.value = "Projeto inválido: " + parsed.error.issues.map((i) => `${i.path.join(".")}: ${i.message}`).join("; ");
      return;
    }
    const v = await guard("salvando", () => api.saveProject(path.value!, project.value!, view.value!.project.revision));
    if (v) {
      const keep = selectedId.value;
      apply(v);
      selectedId.value = keep;
      flash(`Salvo (revisão ${v.project.revision})`);
    }
  }

  // ---- desfazer/refazer (fotografias do projeto inteiro; é pequeno)
  const undoStack: string[] = [];
  const redoStack: string[] = [];
  const canUndo = ref(false);
  const canRedo = ref(false);
  let snapshot = "";
  let snapTimer: number | undefined;
  function resetHistory() {
    undoStack.length = 0;
    redoStack.length = 0;
    snapshot = project.value ? JSON.stringify(project.value) : "";
    canUndo.value = canRedo.value = false;
  }
  function commitSnapshot() {
    clearTimeout(snapTimer);
    if (!project.value) return;
    const now = JSON.stringify(project.value);
    if (now === snapshot) return;
    undoStack.push(snapshot);
    if (undoStack.length > 200) undoStack.shift();
    redoStack.length = 0;
    snapshot = now;
    canUndo.value = true;
    canRedo.value = false;
  }
  function restore(json: string) {
    const rev = project.value!.revision;
    project.value = { ...(JSON.parse(json) as Project), revision: rev };
    snapshot = json;
    canUndo.value = undoStack.length > 0;
    canRedo.value = redoStack.length > 0;
    if (selectedId.value && !findSection(selectedId.value)) selectedId.value = null;
    touch(false);
  }
  function undo() {
    commitSnapshot();
    const prev = undoStack.pop();
    if (prev === undefined || !project.value) return;
    redoStack.push(snapshot);
    restore(prev);
  }
  function redo() {
    const next = redoStack.pop();
    if (next === undefined || !project.value) return;
    undoStack.push(snapshot);
    restore(next);
  }

  let estimateTimer: number | undefined;
  function touch(history = true) {
    dirty.value = true;
    if (history) {
      clearTimeout(snapTimer);
      snapTimer = window.setTimeout(commitSnapshot, 400);
    }
    clearTimeout(estimateTimer);
    estimateTimer = window.setTimeout(async () => {
      if (!path.value || !project.value) return;
      try {
        plan.value = await api.estimate(path.value, project.value);
        planError.value = null;
      } catch (e) {
        planError.value = String(e);
      }
    }, 350);
  }

  // ---- prévias (fila com no máximo 3 em paralelo)
  const fila: Item[] = [];
  let rodando = 0;
  let versao = 0;
  function previewKey(item: Item) {
    const p = project.value;
    const bg = item.background && p ? p.backgrounds[item.background] : null;
    return JSON.stringify([item, bg, item.type === "text" || item.type === "word" ? p?.style : null]);
  }
  function requestPreview(item: Item) {
    const key = previewKey(item);
    const cur = previews.get(item.id);
    if (cur && cur.key === key) return;
    if (!fila.some((i) => i.id === item.id)) fila.push(clone(item));
    pump();
  }
  function pump() {
    while (rodando < 3 && fila.length && path.value && project.value) {
      const item = fila.shift()!;
      const key = previewKey(item);
      rodando++;
      api
        .itemPreview(path.value, project.value, item)
        .then((r) =>
          previews.set(item.id, {
            key,
            url: fileUrl(r.path, ++versao),
            thumb: fileUrl(r.thumb, versao),
            fontSize: r.fontSize,
            sourceSize: r.sourceSize,
          }),
        )
        .catch((e) => previews.set(item.id, { key, url: "", thumb: "", fontSize: null, sourceSize: null, error: String(e) }))
        .finally(() => {
          rodando--;
          const atual = findItem(item.id);
          if (atual && previewKey(atual) !== key) requestPreview(atual);
          pump();
        });
    }
  }

  // ---- edição
  function findItem(id: string): Item | null {
    for (const s of sections.value) for (const i of s.items) if (i.id === id) return i;
    return null;
  }
  function findSection(itemId: string): Section | null {
    return sections.value.find((s) => s.items.some((i) => i.id === itemId)) ?? null;
  }
  function updateItem(id: string, patch: Partial<Item>) {
    const sec = findSection(id);
    if (!sec) return;
    const idx = sec.items.findIndex((i) => i.id === id);
    const next = { ...sec.items[idx], ...patch } as Item;
    for (const [k, v] of Object.entries(next)) if (v === undefined || v === null || v === "") delete (next as Record<string, unknown>)[k];
    sec.items[idx] = next;
    touch();
  }
  function removeItem(id: string) {
    const sec = findSection(id);
    if (!sec || !project.value) return;
    sec.items = sec.items.filter((i) => i.id !== id);
    project.value.sections = project.value.sections.filter((s) => s.items.length > 0);
    selectedId.value = null;
    touch();
  }
  function duplicateItem(id: string) {
    const sec = findSection(id);
    if (!sec) return;
    const idx = sec.items.findIndex((i) => i.id === id);
    const copy = clone(sec.items[idx]);
    let n = 2;
    while (sections.value.some((s) => s.items.some((i) => i.id === `${id}-${n}`))) n++;
    copy.id = `${id}-${n}`;
    sec.items.splice(idx + 1, 0, copy);
    selectedId.value = copy.id;
    touch();
  }

  // ---- render
  let jobTimer: number | undefined;
  async function refreshJobs() {
    if (!path.value) return;
    try {
      const antes = new Map(jobs.value.map((j) => [j.id, j.status]));
      jobs.value = await api.listJobs(path.value);
      for (const j of jobs.value) {
        const a = antes.get(j.id);
        if (a && a !== j.status && j.status === "done") flash(`Vídeo pronto: ${j.output}`);
        if (a && a !== j.status && j.status === "failed") error.value = `Render falhou: ${j.error}`;
      }
    } catch {
      /* projeto pode ter sido movido */
    }
    clearTimeout(jobTimer);
    jobTimer = window.setTimeout(refreshJobs, activeJobs.value.length ? 1000 : 5000);
  }
  async function startRender(preset: string) {
    if (!path.value) return;
    if (dirty.value) await save();
    if (dirty.value) return;
    const j = await guard("iniciando render", () => api.startRender(path.value!, preset));
    if (j) {
      flash(`Render ${preset} iniciado`);
      await refreshJobs();
    }
  }
  async function cancelJob(id: string) {
    if (path.value) await guard("cancelando", () => api.cancelJob(path.value!, id));
    await refreshJobs();
  }

  // ---- alterações externas (MCP/Claude ou outro editor)
  listen<{ path: string; revision: number }>("project-changed", (ev) => {
    if (!view.value || ev.payload.path !== path.value) return;
    if (ev.payload.revision === view.value.project.revision) return;
    if (dirty.value) {
      externalRevision.value = ev.payload.revision;
    } else {
      reload().then(() => flash(`Projeto atualizado de fora (revisão ${ev.payload.revision})`));
    }
  });

  return {
    path, view, project, plan, planError, dirty, selectedId, previews, jobs, externalRevision, toast, error, busy,
    player, recentes, planById, sections, selectedItem, activeJobs,
    canUndo, canRedo, undo, redo, findItem, addItem, addSection, selectRelative, uniqueId,
    open, reload, build, save, patchProject, touch, requestPreview, updateItem, removeItem, duplicateItem,
    refreshJobs, startRender, cancelJob, flash, findSection,
  };
});
