// Comandos do backend (src-tauri/src/lib.rs). Tipos do projeto vêm do schema gerado do Rust.
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { Project } from "./schema/mozaik.zod";

export type { Project };
// o gerador transforma o enum `type` (oneOf de constantes) em `any`; aqui ele volta a ser união literal
export type ItemType = "title" | "text" | "word" | "photo" | "collage" | "video";
export const ITEM_TYPES: ItemType[] = ["title", "text", "word", "photo", "collage", "video"];
type RawSection = Project["sections"][number];
export type Item = Omit<RawSection["items"][number], "type"> & { type: ItemType };
export type Section = Omit<RawSection, "items"> & { items: Item[] };

export interface PlanItem {
  index: number;
  sectionIndex: number;
  sectionId: string;
  itemId: string;
  kind: ItemType;
  frames: number;
  duration: number;
  start: number;
  transitionIn: number;
  speed: number;
  sourceDuration?: number;
  words?: number;
}

export interface MusicZone {
  start: number;
  end: number;
  fadeIn: number;
  fadeOut: number;
  track: number;
}

export interface SectionSpan {
  id: string;
  label: string;
  start: number;
  end: number;
  items: number;
}

export interface Plan {
  fps: number;
  items: PlanItem[];
  total: number;
  musicZones: MusicZone[];
  sections: SectionSpan[];
  warnings: string[];
}

export interface Issue {
  level: "error" | "warning";
  itemId?: string;
  message: string;
}

export interface ProjectView {
  path: string;
  root: string;
  project: Project;
  plan: Plan | null;
  planError: string | null;
  issues: Issue[];
}

export interface PreviewOut {
  path: string;
  thumb: string;
  fontSize: number | null;
  sourceSize: [number, number] | null;
}

export type JobStatus = "queued" | "running" | "done" | "failed" | "canceled";

export interface Job {
  id: string;
  project: string;
  preset: string;
  status: JobStatus;
  stage: string;
  progress: number;
  message: string;
  output?: string;
  error?: string;
  pid?: number;
  startedAt: number;
  updatedAt: number;
  finishedAt?: number;
}

export const api = {
  openProject: (path: string) => invoke<ProjectView>("open_project", { path }),
  saveProject: (path: string, project: Project, expectedRevision: number) =>
    invoke<ProjectView>("save_project", { path, project, expectedRevision }),
  estimate: (path: string, project: Project) => invoke<Plan>("estimate", { path, project }),
  itemPreview: (path: string, project: Project, item: Item) => invoke<PreviewOut>("item_preview", { path, project, item }),
  review: (path: string, deep: boolean) => invoke<Issue[]>("review", { path, deep }),
  buildProject: (folder: string, projectPath: string, recipePath: string | null, overwrite: boolean) =>
    invoke<ProjectView>("build_project", { folder, projectPath, recipePath, overwrite }),
  presets: () => invoke<[string, string][]>("presets"),
  startRender: (path: string, preset: string) => invoke<Job>("start_render", { path, preset }),
  listJobs: (path: string) => invoke<Job[]>("list_jobs", { path }),
  cancelJob: (path: string, id: string) => invoke<Job>("cancel_job", { path, id }),
  reveal: (path: string) => invoke<void>("reveal", { path }),
  watchProject: (path: string) => invoke<void>("watch_project", { path }),
  initialProject: () => invoke<string | null>("initial_project"),
};

/** Filtro dos diálogos de abrir: .mzk e o formato antigo *.mozaik.json. */
export const PROJECT_FILTERS = [{ name: "Projeto Mozaik", extensions: ["mzk", "json"] }];

/** URL para exibir um arquivo local (imagem/vídeo) no webview. */
export const fileUrl = (path: string, v?: string | number) => convertFileSrc(path) + (v !== undefined ? `?v=${v}` : "");

const ABS = /^([a-zA-Z]:[\\/]|\\\\|\/)/;

/** Caminho absoluto de um arquivo do projeto (os caminhos no JSON são relativos à pasta do projeto). */
export function absPath(src: string, root: string): string {
  if (ABS.test(src)) return src;
  return `${root.replace(/[\\/]+$/, "")}/${src}`;
}

/** Caminho relativo à pasta do projeto quando o arquivo está dentro dela (separador "/"). */
export function relPath(file: string, root: string): string {
  const f = file.replace(/\\/g, "/");
  const r = root.replace(/\\/g, "/").replace(/\/+$/, "") + "/";
  return f.toLowerCase().startsWith(r.toLowerCase()) ? f.slice(r.length) : f;
}

export const clone = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

export function mmss(t: number): string {
  const s = Math.max(0, t);
  const m = Math.floor(s / 60);
  return `${m}:${(s - m * 60).toFixed(1).padStart(4, "0")}`;
}

export const KIND_LABEL: Record<ItemType, string> = {
  title: "Título",
  text: "Texto",
  word: "Palavra",
  photo: "Foto",
  collage: "Colagem",
  video: "Vídeo",
};

export const KIND_ICON: Record<ItemType, string> = {
  title: "🎬",
  text: "📝",
  word: "🔤",
  photo: "🖼️",
  collage: "🧩",
  video: "🎥",
};
