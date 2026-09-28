// gallery's `/admin/maintenance/integrity-report/[type]`: the reported paths, 500 at a time, reloaded
// when a check finishes, with the csv export, deleting one report or all of them.

import { Title } from "@solidjs/meta";
import { useParams } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconDownload from "~icons/tabler/download";
import IconTrash from "~icons/tabler/trash";

import { api } from "../api";
import { integrity, type IntegrityItem, type IntegrityType, queues } from "../admin/api";
import { errorMessage } from "../admin/UserDialogs";
import ConfirmDialog from "../components/ConfirmDialog";
import { toast } from "../components/Toast";
import { REPORTS } from "./AdminMaintenance";

type LegacyQueues = { integrityCheck?: { queueStatus: { isActive: boolean } } };

const DELETE_ALL: Record<IntegrityType, string> = {
  untracked_file: "integrity-untracked-files-delete-all",
  missing_file: "integrity-missing-files-delete-all",
  checksum_mismatch: "integrity-checksum-mismatch-delete-all",
};

export default function AdminIntegrityReport() {
  const params = useParams<{ type: IntegrityType }>();
  const report = createMemo(() => REPORTS.find((r) => r.type === params.type));
  const [items, setItems] = createSignal<IntegrityItem[]>([]);
  const [cursor, setCursor] = createSignal<string>();
  const [deleting, setDeleting] = createSignal<Set<string>>(new Set());
  const [confirm, setConfirm] = createSignal<IntegrityItem | "all">();

  const load = async () => {
    try {
      const page = await integrity.report(params.type);
      setItems(page.items);
      setCursor(page.nextCursor);
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  const loadMore = async () => {
    try {
      const page = await integrity.report(params.type, cursor());
      setItems((list) => [...list, ...page.items]);
      setCursor(page.nextCursor);
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  // gallery reloads the page once a running integrity job is over.
  onSettled(() => {
    void load();
    let expecting = false;
    const timer = setInterval(async () => {
      const jobs = await api<LegacyQueues>("GET", "/jobs").catch(() => undefined);
      if (jobs?.integrityCheck?.queueStatus.isActive) expecting = true;
      else if (expecting) {
        expecting = false;
        void load();
      }
    }, 2000);
    return () => clearInterval(timer);
  });

  const remove = async (target: IntegrityItem | "all") => {
    if (target === "all") {
      try {
        await queues.create(DELETE_ALL[params.type]);
        toast("Job created");
        setItems([]);
        setCursor(undefined);
      } catch (error) {
        toast(`Failed to delete file. ${errorMessage(error)}`);
      }
      return;
    }
    setDeleting((set) => new Set([...set, target.id]));
    try {
      await integrity.remove(target.id);
      setItems((list) => list.filter((item) => item.id !== target.id));
    } catch (error) {
      toast(`Failed to delete file. ${errorMessage(error)}`);
    } finally {
      setDeleting((set) => new Set([...set].filter((id) => id !== target.id)));
    }
  };

  const downloadable = () => params.type === "untracked_file" || params.type === "checksum_mismatch";

  return (
    <>
      <Title>{report()?.title ?? "Integrity report"} · Maintenance · Imora</Title>
      <div class="flex flex-col gap-8">
        <div class="flex flex-wrap items-end justify-between gap-4">
          <div>
            <nav class="mb-2 flex gap-1.5 text-[14px] muted" aria-label="Breadcrumb">
              <a class="hover:underline" href="/admin/maintenance">
                Maintenance
              </a>
              <span>/</span>
              <span>Integrity report</span>
            </nav>
            <h1 class="display text-4xl">{report()?.title ?? "Integrity report"}</h1>
            <p class="mt-2 text-[15px] muted">{report()?.description}</p>
          </div>
          <div class="flex flex-wrap gap-1">
            <a class="btn-quiet" href={integrity.csvUrl(params.type)} download>
              <IconDownload class="size-4.5" />
              Download CSV
            </a>
            <button class="btn-quiet text-danger dark:text-danger-dark" onClick={() => setConfirm("all")}>
              <IconTrash class="size-4.5" />
              Delete all
            </button>
          </div>
        </div>

        <div class="surface overflow-hidden">
          <Show
            when={items().length}
            fallback={<p class="px-5 py-8 text-center text-[15px] muted">Nothing reported.</p>}
          >
            <ul class="divide-y divide-hairline dark:divide-hairline-dark">
              <For each={items()}>
                {(item) => (
                  <li class={["flex items-center gap-3 px-5 py-2.5", { "opacity-50": deleting().has(item.id) }]}>
                    <span class="min-w-0 flex-1 break-all font-mono text-[13px]">{item.path}</span>
                    <Show when={downloadable()}>
                      <a
                        class="btn-quiet p-2"
                        href={integrity.fileUrl(item.id)}
                        download
                        aria-label="Download"
                        title="Download"
                      >
                        <IconDownload class="size-4.5" />
                      </a>
                    </Show>
                    <button
                      class="btn-quiet p-2 text-danger dark:text-danger-dark"
                      disabled={deleting().has(item.id)}
                      aria-label="Delete"
                      title="Delete"
                      onClick={() => setConfirm(item)}
                    >
                      <IconTrash class="size-4.5" />
                    </button>
                  </li>
                )}
              </For>
            </ul>
          </Show>
        </div>
        <Show when={cursor()}>
          <button class="btn-secondary self-center" onClick={loadMore}>
            Load more
          </button>
        </Show>
      </div>

      <ConfirmDialog
        open={!!confirm()}
        title={confirm() === "all" ? "Delete all reports?" : "Delete this report?"}
        confirm="Delete"
        danger
        onConfirm={async () => {
          const target = confirm();
          setConfirm(undefined);
          if (target) await remove(target);
        }}
        onClose={() => setConfirm(undefined)}
      >
        <p class="text-[15px] leading-relaxed">
          {params.type === "untracked_file"
            ? "Untracked files are removed from disk."
            : params.type === "missing_file"
              ? "Photos whose original is missing go to the trash, missing thumbnails are forgotten."
              : "Photos whose original no longer matches go to the trash."}
        </p>
      </ConfirmDialog>
    </>
  );
}
