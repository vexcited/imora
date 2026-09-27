// uploads like gallery's web client: each file is hashed, checked against the library, then posted
// with its dates, two at a time, and listed in the upload panel meanwhile.

import { revalidate } from "@solidjs/router";
import { createSignal } from "solid-js";

import { api, ApiError } from "../api";
import { albums } from "../albums/api";
import { toast } from "../components/Toast";
import { getMe } from "../queries";
import type { ShareAuth } from "../sharing/api";

export type UploadState = "pending" | "started" | "done" | "duplicated" | "error";

export type UploadItem = {
  id: string;
  file: File;
  albumId?: string;
  share?: ShareAuth;
  /** files dropped on the locked folder go straight into it. */
  visibility?: "locked";
  state: UploadState;
  progress: number;
  speed: number;
  eta: number;
  message?: string;
  error?: string;
  assetId?: string;
  isTrashed?: boolean;
  startDate?: number;
};

type Stats = { errors: number; duplicates: number; success: number; total: number };
const emptyStats = (): Stats => ({ errors: 0, duplicates: 0, success: 0, total: 0 });

const [items, setItems] = createSignal<UploadItem[]>([]);
// the last batch that went into an album, so its page can reload.
const [albumUploaded, setAlbumUploaded] = createSignal<{ albumId: string; ids: string[] }>();
export { albumUploaded };
const [stats, setStats] = createSignal<Stats>(emptyStats());
export { items as uploads, stats as uploadStats };

export const remaining = () => items().filter((item) => item.state === "pending" || item.state === "started").length;

type MediaTypes = { image: string[]; video: string[]; sidecar: string[] };
let mediaTypes: Promise<MediaTypes> | undefined;

/** the extensions the server accepts, from `/server/media-types`. */
export function extensions(): Promise<string[]> {
  mediaTypes ??= api<MediaTypes>("GET", "/server/media-types").catch(() => {
    mediaTypes = undefined;
    return { image: [], video: [], sidecar: [] };
  });
  return mediaTypes.then((types) => [...types.image, ...types.video]);
}

function update(id: string, patch: Partial<UploadItem>) {
  setItems((list) => list.map((item) => (item.id === id ? { ...item, ...patch } : item)));
}

function track(kind: "success" | "duplicate" | "error") {
  setStats((current) => ({
    ...current,
    success: current.success + (kind === "success" ? 1 : 0),
    duplicates: current.duplicates + (kind === "duplicate" ? 1 : 0),
    errors: current.errors + (kind === "error" ? 1 : 0),
  }));
}

export function dismiss(id: string) {
  const item = items().find((entry) => entry.id === id);
  if (!item || item.state === "pending" || item.state === "started") return;
  setStats((current) => ({
    ...current,
    duplicates: current.duplicates - (item.state === "duplicated" ? 1 : 0),
    errors: current.errors - (item.state === "error" ? 1 : 0),
  }));
  setItems((list) => list.filter((entry) => entry.id !== id));
}

export function dismissFinished() {
  setItems((list) => list.filter((item) => item.state !== "error" && item.state !== "duplicated"));
}

/** closes the panel once everything is settled, with a summary like gallery's. */
export function reset() {
  const { errors, success, duplicates } = stats();
  if (errors > 0) toast(`${errors} ${errors === 1 ? "upload" : "uploads"} failed`);
  else if (success > 0) toast("Upload finished");
  if (duplicates > 0)
    setTimeout(() => toast(`Skipped ${duplicates} ${duplicates === 1 ? "duplicate" : "duplicates"}`), 3600);
  setItems([]);
  setStats(emptyStats());
}

function hash(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL("./hash.worker.ts", import.meta.url), { type: "module" });
    worker.addEventListener("message", ({ data }: MessageEvent<{ result?: string; error?: string }>) => {
      worker.terminate();
      if (data.error) reject(new Error(data.error));
      else resolve(data.result!);
    });
    worker.addEventListener("error", (event) => {
      worker.terminate();
      reject(new Error(event.message));
    });
    worker.postMessage(file);
  });
}

type UploadResponse = { id: string; status: "created" | "duplicate" };

const requests = new Set<XMLHttpRequest>();

/** posts the form with progress, which fetch cannot report for uploads. */
function post(item: UploadItem, form: FormData): Promise<UploadResponse> {
  return new Promise((resolve, reject) => {
    const request = new XMLHttpRequest();
    requests.add(request);
    const query = item.share ? `?${new URLSearchParams(item.share)}` : "";
    request.open("POST", `/api/assets${query}`);
    request.upload.addEventListener("progress", (event) => {
      if (!event.lengthComputable) return;
      const elapsed = (Date.now() - (item.startDate ?? Date.now())) / 1000;
      const speed = elapsed > 0 ? event.loaded / elapsed : 0;
      update(item.id, {
        progress: Math.floor((event.loaded / event.total) * 100),
        speed,
        eta: speed > 0 ? Math.ceil((event.total - event.loaded) / speed) : 0,
      });
    });
    request.addEventListener("load", () => {
      requests.delete(request);
      const data = request.responseText ? JSON.parse(request.responseText) : undefined;
      if (request.status === 200 || request.status === 201) resolve(data);
      else reject(new ApiError(request.status, data?.message ?? "Unable to upload the file"));
    });
    request.addEventListener("error", () => {
      requests.delete(request);
      reject(new Error("The upload was interrupted"));
    });
    request.addEventListener("abort", () => {
      requests.delete(request);
      reject(new Error("The upload was cancelled"));
    });
    request.send(form);
  });
}

async function upload(item: UploadItem): Promise<string | undefined> {
  const { file } = item;
  const started = Date.now();
  item.startDate = started;
  update(item.id, { state: "started", startDate: started });

  try {
    const form = new FormData();
    form.append("fileCreatedAt", new Date(file.lastModified).toISOString());
    form.append("fileModifiedAt", new Date(file.lastModified).toISOString());
    form.append("isFavorite", "false");
    if (item.visibility) form.append("visibility", item.visibility);
    form.append("assetData", new File([file], file.name));

    let response: (UploadResponse & { isTrashed?: boolean }) | undefined;
    // visitors of a shared link cannot ask what is already in the library.
    if (!item.share) {
      update(item.id, { message: "Hashing" });
      try {
        const checksum = await hash(file);
        const { results } = await api<{ results: { action: string; assetId?: string; isTrashed?: boolean }[] }>(
          "POST",
          "/assets/bulk-upload-check",
          { assets: [{ id: file.name, checksum }] },
        );
        const [result] = results;
        if (result?.action === "reject" && result.assetId) {
          response = { status: "duplicate", id: result.assetId, isTrashed: result.isTrashed };
        }
      } catch (error) {
        console.error(`unable to hash ${file.name}`, error);
      }
    }

    if (!response) {
      update(item.id, { message: "Uploading" });
      response = await post(item, form);
    }
    track(response.status === "duplicate" ? "duplicate" : "success");

    if (item.albumId && !item.share) {
      update(item.id, { message: "Adding to album" });
      await albums.addAssets(item.albumId, [response.id]);
    }

    update(item.id, {
      state: response.status === "duplicate" ? "duplicated" : "done",
      assetId: response.id,
      isTrashed: response.isTrashed,
      progress: 100,
    });
    if (response.status !== "duplicate") {
      setTimeout(() => setItems((list) => list.filter((entry) => entry.id !== item.id)), 1000);
    }
    return response.id;
  } catch (error) {
    track("error");
    update(item.id, { state: "error", error: (error as Error).message || "Unable to upload the file" });
  }
}

// gallery uploads two files at a time.
const CONCURRENCY = 2;
const queue: (() => Promise<void>)[] = [];
let running = 0;

function pump() {
  while (running < CONCURRENCY && queue.length) {
    const task = queue.shift()!;
    running++;
    void task().finally(() => {
      running--;
      pump();
    });
  }
}

/** queues `files`, skipping the ones the server would refuse. resolves with the new asset ids. */
export async function uploadFiles(
  files: File[],
  options: { albumId?: string; share?: ShareAuth; visibility?: "locked" } = {},
): Promise<string[]> {
  const accepted = await extensions();
  const tasks: Promise<string | undefined>[] = [];
  for (const file of files) {
    const name = file.name.toLowerCase();
    if (!accepted.some((extension) => name.endsWith(extension))) {
      toast(`${file.name} is not a supported file type`);
      continue;
    }
    const id = `web-${file.name}-${file.lastModified}`;
    const item: UploadItem = { id, file, ...options, state: "pending", progress: 0, speed: 0, eta: 0 };
    const known = items().some((entry) => entry.id === id);
    setItems((list) => (known ? list.map((entry) => (entry.id === id ? item : entry)) : [...list, item]));
    if (!known) setStats((current) => ({ ...current, total: current.total + 1 }));
    tasks.push(new Promise((resolve) => queue.push(() => upload(item).then(resolve))));
  }
  pump();
  const ids = (await Promise.all(tasks)).filter((id): id is string => !!id);
  // the storage meter reads the account's usage.
  if (!options.share) revalidate(getMe.key);
  if (options.albumId && ids.length) setAlbumUploaded({ albumId: options.albumId, ids });
  return ids;
}

export function retry(item: UploadItem) {
  dismiss(item.id);
  void uploadFiles([item.file], { albumId: item.albumId, share: item.share, visibility: item.visibility });
}

/** gallery's file picker: a hidden input limited to the supported extensions. */
export async function pickFiles(options: { multiple?: boolean; accept?: string[] } = {}): Promise<File[]> {
  const accept = options.accept ?? (await extensions());
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = options.multiple ?? true;
    if (accept.length) input.accept = accept.join(",");
    input.hidden = true;
    input.addEventListener("change", () => {
      input.remove();
      resolve(Array.from(input.files ?? []));
    });
    input.addEventListener("cancel", () => {
      input.remove();
      resolve([]);
    });
    // safari only opens inputs that are in the document.
    document.body.append(input);
    input.click();
  });
}

/** stops every upload in flight, when signing out. */
export function cancelUploads() {
  queue.length = 0;
  for (const request of requests) request.abort();
  setItems([]);
  setStats(emptyStats());
}
