import { Title } from "@solidjs/meta";
import type { JSX } from "@solidjs/web";
import { createEffect, createSignal, For, onSettled, Show } from "solid-js";

import {
  type MigrationDirection,
  type MigrationEstimate,
  type MigrationFileType,
  type MigrationStatus,
  storageMigration,
} from "../admin/api";
import { errorMessage } from "../admin/UserDialogs";
import { toast } from "../components/Toast";

const FILE_TYPES: [MigrationFileType, string][] = [
  ["originals", "Originals"],
  ["thumbnails", "Thumbnails"],
  ["previews", "Previews"],
  ["fullsize", "Full-size"],
  ["encodedVideos", "Encoded videos"],
  ["sidecars", "Sidecars"],
  ["personThumbnails", "Person thumbnails"],
  ["profileImages", "Profile images"],
];

/** the page's own size format, like gallery's. */
function formatBytes(bytes: number) {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(1024));
  return `${(bytes / 1024 ** i).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}

function Section(props: { title: string; children: JSX.Element }) {
  return (
    <section class="surface flex flex-col gap-4 px-6 py-5">
      <h2 class="text-lg font-semibold">{props.title}</h2>
      {props.children}
    </section>
  );
}

function Figure(props: { label: string; value: string | number; strong?: boolean }) {
  return (
    <div class="flex flex-col">
      <span class="text-[13px] muted">{props.label}</span>
      <span class={props.strong ? "font-bold" : "font-medium"}>{props.value}</span>
    </div>
  );
}

export default function AdminStorageMigration() {
  const [direction, setDirection] = createSignal<MigrationDirection>("toS3");
  const [types, setTypes] = createSignal<Record<MigrationFileType, boolean>>(
    Object.fromEntries(FILE_TYPES.map(([key]) => [key, true])) as Record<MigrationFileType, boolean>,
  );
  const [deleteSource, setDeleteSource] = createSignal(false);
  const [concurrency, setConcurrency] = createSignal(5);
  const [estimate, setEstimate] = createSignal<MigrationEstimate>();
  const [status, setStatus] = createSignal<MigrationStatus>();
  const [loadingEstimate, setLoadingEstimate] = createSignal(false);
  const [starting, setStarting] = createSignal(false);
  const [batchId, setBatchId] = createSignal("");
  const [rollingBack, setRollingBack] = createSignal(false);

  const fetchStatus = () =>
    storageMigration.status().then(setStatus, (error) => toast(`Failed to fetch status: ${errorMessage(error)}`));

  onSettled(() => {
    void fetchStatus();
    const timer = setInterval(() => void fetchStatus(), 5000);
    return () => clearInterval(timer);
  });

  // the estimate follows the direction.
  createEffect(direction, (value) => {
    setLoadingEstimate(true);
    storageMigration
      .estimate(value)
      .then(setEstimate, (error) => toast(`Failed to fetch estimate: ${errorMessage(error)}`))
      .finally(() => setLoadingEstimate(false));
  });

  const total = () => estimate()?.fileCounts.total ?? 0;

  const start = async () => {
    setStarting(true);
    try {
      const { batchId } = await storageMigration.start({
        direction: direction(),
        deleteSource: deleteSource(),
        concurrency: concurrency(),
        fileTypes: types(),
      });
      toast(`Migration started, batch ${batchId}`);
      await fetchStatus();
    } catch (error) {
      toast(`Failed to start migration: ${errorMessage(error)}`);
    } finally {
      setStarting(false);
    }
  };

  const rollback = async () => {
    const id = batchId().trim();
    if (!id) return;
    setRollingBack(true);
    try {
      const result = await storageMigration.rollback(id);
      toast(`Rolled back ${result.rolledBack} of ${result.total} files`);
      setBatchId("");
      await fetchStatus();
    } catch (error) {
      toast(`Failed to rollback batch: ${errorMessage(error)}`);
    } finally {
      setRollingBack(false);
    }
  };

  return (
    <>
      <Title>Storage migration · Administration · Imora</Title>
      <div class="flex flex-col gap-6 pb-10">
        <div>
          <h1 class="display text-4xl">Storage migration</h1>
          <p class="mt-2 max-w-2xl text-[15px] muted">
            Move files between the disk and S3 storage. Imora only stores files on disk for now, so a migration cannot
            start, the estimate, status and rollback still work.
          </p>
        </div>

        <Section title="Migration direction">
          <div class="flex flex-wrap gap-6">
            <For
              each={
                [
                  ["toS3", "Disk → S3"],
                  ["toDisk", "S3 → Disk"],
                ] as const
              }
            >
              {([value, label]) => (
                <label class="flex cursor-pointer items-center gap-2">
                  <input
                    type="radio"
                    name="direction"
                    class="accent-grape"
                    checked={direction() === value}
                    onChange={() => setDirection(value)}
                  />
                  {label}
                </label>
              )}
            </For>
          </div>
        </Section>

        <Section title="File types">
          <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <For each={FILE_TYPES}>
              {([key, label]) => (
                <label class="flex cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    class="accent-grape"
                    checked={types()[key]}
                    onChange={(e) => setTypes({ ...types(), [key]: e.currentTarget.checked })}
                  />
                  {label}
                </label>
              )}
            </For>
          </div>
        </Section>

        <Section title="Estimate">
          <Show
            when={!loadingEstimate() && estimate()}
            fallback={
              <p class="text-[14px] muted">{loadingEstimate() ? "Loading estimate..." : "No estimate available"}</p>
            }
          >
            {(data) => (
              <div class="grid grid-cols-2 gap-3 text-[14px] sm:grid-cols-4">
                <For each={FILE_TYPES}>
                  {([key, label]) => <Figure label={label} value={(data().fileCounts[key] ?? 0).toLocaleString()} />}
                </For>
                <Figure label="Total files" value={data().fileCounts.total.toLocaleString()} strong />
                <Figure label="Estimated size" value={formatBytes(data().estimatedSizeBytes)} strong />
              </div>
            )}
          </Show>
        </Section>

        <Section title="Options">
          <label class="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              class="accent-grape"
              checked={deleteSource()}
              onChange={(e) => setDeleteSource(e.currentTarget.checked)}
            />
            Delete source files after migration
          </label>
          <label class="flex flex-col gap-1.5">
            <span class="text-[14px] font-medium">Concurrency: {concurrency()}</span>
            <input
              type="range"
              min="1"
              max="20"
              class="w-full max-w-xs accent-grape"
              value={concurrency()}
              onInput={(e) => setConcurrency(Number(e.currentTarget.value))}
            />
            <span class="text-[12px] muted">1 to 20 parallel workers</span>
          </label>
        </Section>

        <Section title="Start migration">
          <div class="flex flex-wrap items-center gap-4">
            <button
              class="btn-primary py-2.5"
              onClick={start}
              disabled={starting() || !!status()?.isActive || total() === 0}
            >
              {starting() ? "Starting..." : "Start migration"}
            </button>
            <Show when={status()?.isActive}>
              <span class="text-[14px] font-medium text-amber-600 dark:text-amber-400">
                Migration is currently active
              </span>
            </Show>
            <Show when={!status()?.isActive && total() === 0}>
              <span class="text-[14px] muted">No files to migrate</span>
            </Show>
          </div>
        </Section>

        <Section title="Status">
          <Show when={status()} fallback={<p class="text-[14px] muted">Loading status...</p>}>
            {(s) => (
              <div class="grid grid-cols-2 gap-3 text-[14px] sm:grid-cols-3">
                <Figure label="Active" value={s().isActive ? "Yes" : "No"} />
                <Figure label="Active jobs" value={s().active} />
                <Figure label="Waiting" value={s().waiting} />
                <Figure label="Completed" value={s().completed} />
                <Figure label="Failed" value={s().failed} />
                <Figure label="Delayed" value={s().delayed} />
              </div>
            )}
          </Show>
        </Section>

        <Section title="Rollback">
          <p class="text-[14px] muted">
            Enter the batch ID returned when the migration started to roll back all database path changes.
          </p>
          <div class="flex flex-wrap items-end gap-3">
            <label class="flex flex-col gap-1.5">
              <span class="text-[13px] font-medium">Batch ID</span>
              <input
                class="field w-80 max-w-full font-mono text-[14px]"
                placeholder="xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"
                value={batchId()}
                onInput={(e) => setBatchId(e.currentTarget.value)}
              />
            </label>
            <button class="btn-secondary py-2.5" onClick={rollback} disabled={rollingBack() || !batchId().trim()}>
              {rollingBack() ? "Rolling back..." : "Rollback"}
            </button>
          </div>
        </Section>
      </div>
    </>
  );
}
