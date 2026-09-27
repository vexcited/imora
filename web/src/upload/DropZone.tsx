import { Portal } from "@solidjs/web";
import { createSignal, onSettled, Show } from "solid-js";

import Logo from "../components/Logo";
import type { ShareAuth } from "../sharing/api";
import { uploadFiles } from "./uploads";

export type UploadTarget = {
  albumId?: string;
  share?: ShareAuth;
  visibility?: "locked";
  onUploaded?: (ids: string[]) => void;
};

// directories dropped from the file manager are walked for their files.
async function filesOf(transfer: DataTransfer): Promise<File[]> {
  if (typeof DataTransferItem === "undefined" || typeof DataTransferItem.prototype.webkitGetAsEntry !== "function") {
    return Array.from(transfer.files);
  }
  const files: File[] = [];
  let entries: FileSystemEntry[] = [];
  for (const item of Array.from(transfer.items)) {
    const entry = item.webkitGetAsEntry();
    if (entry) entries.push(entry);
    else {
      const file = item.getAsFile();
      if (file) files.push(file);
    }
  }
  while (entries.length) {
    const entry = entries.pop()!;
    if (entry.isDirectory) {
      const reader = (entry as FileSystemDirectoryEntry).createReader();
      let batch: FileSystemEntry[];
      do {
        batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
        entries = entries.concat(batch);
      } while (batch.length);
    } else if (entry.isFile) {
      files.push(await new Promise<File>((resolve, reject) => (entry as FileSystemFileEntry).file(resolve, reject)));
    }
  }
  return files;
}

const editable = (target: EventTarget | null) =>
  target instanceof HTMLElement &&
  (target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName));

/** drops and pastes files anywhere on the page into an upload, `target` returns where they go. */
export default function DropZone(props: { target: () => UploadTarget | undefined }) {
  const [dragging, setDragging] = createSignal(false);
  let start: EventTarget | null = null;
  let internal = false;

  const handle = async (transfer: DataTransfer | null) => {
    const target = props.target();
    if (!transfer || !target) return;
    const files = await filesOf(transfer);
    if (!files.length) return;
    const ids = await uploadFiles(files, target);
    target.onUploaded?.(ids);
  };

  onSettled(() => {
    const hasFiles = (event: DragEvent) => !!event.dataTransfer?.types.includes("Files");
    const listeners: [string, EventListener][] = [
      ["dragstart", () => (internal = true)],
      ["dragend", () => (internal = false)],
      [
        "dragenter",
        ((event: DragEvent) => {
          if (internal || !props.target() || !hasFiles(event)) return;
          event.preventDefault();
          start = event.target;
          setDragging(true);
        }) as EventListener,
      ],
      [
        "dragleave",
        ((event: DragEvent) => {
          if (event.target === start) {
            start = null;
            setDragging(false);
          }
        }) as EventListener,
      ],
      [
        "dragover",
        ((event: DragEvent) => {
          if (dragging()) event.preventDefault();
        }) as EventListener,
      ],
      [
        "drop",
        ((event: DragEvent) => {
          if (internal) {
            internal = false;
            return;
          }
          if (!dragging()) return;
          event.preventDefault();
          start = null;
          setDragging(false);
          void handle(event.dataTransfer);
        }) as EventListener,
      ],
    ];
    const paste = (event: ClipboardEvent) => {
      if (editable(event.target) || !event.clipboardData?.files.length) return;
      void handle(event.clipboardData);
    };
    for (const [name, listener] of listeners) document.body.addEventListener(name, listener);
    window.addEventListener("paste", paste);
    return () => {
      for (const [name, listener] of listeners) document.body.removeEventListener(name, listener);
      window.removeEventListener("paste", paste);
    };
  });

  return (
    <Show when={dragging()}>
      <Portal>
        <div class="pointer-events-none fixed inset-0 z-50 flex flex-col items-center justify-center gap-8 bg-canvas/90 text-ink backdrop-blur-sm dark:(bg-night/90 text-snow)">
          <div class="animate-bounce">
            <Logo size={96} />
          </div>
          <p class="display text-2xl">Drop files to upload</p>
        </div>
      </Portal>
    </Show>
  );
}
