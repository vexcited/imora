import { Title } from "@solidjs/meta";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconAlertCircle from "~icons/tabler/alert-circle";
import IconChartLine from "~icons/tabler/chart-line";
import IconInfinity from "~icons/tabler/infinity";
import IconPlayerPause from "~icons/tabler/player-pause";
import IconPlayerPlay from "~icons/tabler/player-play";
import IconPlayerSkipForward from "~icons/tabler/player-skip-forward";
import IconPlus from "~icons/tabler/plus";
import IconRefresh from "~icons/tabler/refresh";
import IconScan from "~icons/tabler/scan";
import IconSettings from "~icons/tabler/settings";
import IconX from "~icons/tabler/x";

import {
  machineLearningServers,
  type MlServerStatus,
  type Queue,
  type QueueCommand,
  type QueueName,
  queues as api,
} from "../admin/api";
import {
  jobTypeLabel,
  latestQueues,
  listenQueues,
  MANUAL_JOBS,
  ML_TASKS,
  QUEUE_INFO,
  type QueueButtons,
  queueTitle,
  refreshQueues,
  VISIBLE_QUEUES,
  queueHref,
} from "../admin/queues";
import { errorMessage } from "../admin/UserDialogs";
import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { getFeatures } from "../queries";

const count = (n: number) => n.toLocaleString();
const sampled = (n: number) => (n > 1000 ? `${count(1000)}+` : count(n));

/** a machine working on a queue right now, and how many of its jobs it holds. */
type Machine = { name: string; inFlight: number; averageMs: number };

function QueueCard(props: {
  queue: Queue;
  buttons: QueueButtons;
  machines: Machine[];
  disabled: boolean;
  onCommand: (command: QueueCommand, force?: boolean) => void;
}) {
  const stats = () => props.queue.statistics;
  const waiting = () => stats().waiting + stats().paused + stats().delayed;
  const idle = () => stats().active + stats().waiting === 0 && !props.queue.isPaused;
  const info = () => QUEUE_INFO[props.queue.name];

  const jobTypes = createMemo(() => {
    const rows = new Map<string, { active: number; pending: number }>();
    for (const type of props.queue.jobTypes ?? []) {
      const label = jobTypeLabel(type.name);
      const row = rows.get(label) ?? { active: 0, pending: 0 };
      row.active += type.active;
      row.pending += type.waiting + type.delayed + type.paused;
      rows.set(label, row);
    }
    return [...rows.entries()]
      .map(([label, row]) => ({ label, ...row }))
      .filter((row) => row.active + row.pending > 0)
      .sort((a, b) => b.active - a.active || b.pending - a.pending || a.label.localeCompare(b.label));
  });
  const jobTypesSampled = () => jobTypes().reduce((sum, row) => sum + row.active + row.pending, 0);

  const Button = (p: { label: string; onClick: () => void; icon: unknown; big?: boolean }) => (
    <button
      class="flex flex-1 flex-col items-center justify-center gap-1.5 px-6 py-3 text-[12px] font-medium text-steel transition hover:(bg-grape text-white) dark:(text-silver hover:(bg-wisteria text-ink)) disabled:(cursor-not-allowed hover:bg-transparent)"
      disabled={props.disabled}
      onClick={p.onClick}
    >
      {p.icon as never}
      {p.label}
    </button>
  );

  return (
    <article class="surface flex flex-col overflow-hidden sm:flex-row">
      <div class="flex min-w-0 flex-1 flex-col gap-3 px-6 py-5 sm:px-8 sm:py-7">
        <div class="flex flex-wrap items-center gap-2">
          <a
            href={queueHref(props.queue.name)}
            class="flex items-center gap-2 text-lg font-semibold text-grape hover:underline dark:text-wisteria"
          >
            {queueTitle(props.queue.name)}
            <IconChartLine class="size-4.5" />
          </a>
          <Show when={props.queue.isPaused}>
            <span class="chip bg-amber-500/15 text-amber-700 dark:text-amber-300">Paused</span>
          </Show>
          <Show when={!props.queue.isPaused && stats().active > 0}>
            <span class="chip bg-emerald-500/15 text-emerald-700 dark:text-emerald-300">Active</span>
          </Show>
          <Show when={stats().failed > 0}>
            <span class="chip gap-1 bg-danger/12 text-danger dark:(bg-danger-dark/15 text-danger-dark)">
              {count(stats().failed)} failed
              <button
                aria-label="Clear failed jobs"
                title="Clear failed jobs"
                onClick={() => props.onCommand("clear-failed", false)}
              >
                <IconX class="size-3.5" />
              </button>
            </span>
          </Show>
          <Show when={stats().delayed > 0}>
            <span class="chip">{count(stats().delayed)} delayed</span>
          </Show>
        </div>
        <Show when={info()?.description}>
          <p class="text-[14px] muted">{info()?.description}</p>
        </Show>

        <Show when={props.machines.length}>
          <div class="flex flex-wrap items-center gap-1.5 text-[13px]">
            <span class="muted">Working on it:</span>
            <For each={props.machines}>
              {(machine) => (
                <span class="chip tabular-nums bg-grape/12 text-grape dark:(bg-wisteria/15 text-wisteria)">
                  {machine.name} · {machine.inFlight} · {machine.averageMs} ms
                </span>
              )}
            </For>
          </div>
        </Show>

        <div class="mt-1 flex max-w-md overflow-hidden rounded-xl text-[14px]">
          <div class="flex flex-1 items-center justify-between bg-grape px-4 py-2.5 text-white dark:(bg-wisteria text-ink)">
            <span>Active</span>
            <span class="text-2xl tabular-nums">{count(stats().active)}</span>
          </div>
          <div class="flex flex-1 items-center justify-between bg-well px-4 py-2.5 dark:bg-panel-raised">
            <span class="text-2xl tabular-nums">{count(waiting())}</span>
            <span>Waiting</span>
          </div>
        </div>

        <Show when={jobTypes().length}>
          <div class="max-w-xl overflow-hidden rounded-xl bg-well text-[13px] dark:bg-panel-raised">
            <div class="grid grid-cols-[minmax(0,1fr)_7rem_5rem] gap-3 px-4 py-2 text-[11px] font-semibold uppercase tracking-wide muted">
              <span>Job type</span>
              <span class="text-end">In progress</span>
              <span class="text-end">Queued</span>
            </div>
            <For each={jobTypes()}>
              {(row) => (
                <div class="grid grid-cols-[minmax(0,1fr)_7rem_5rem] gap-3 border-t border-hairline px-4 py-2 dark:border-hairline-dark">
                  <span class="truncate">{row.label}</span>
                  <span class="text-end tabular-nums">{sampled(row.active)}</span>
                  <span class="text-end tabular-nums muted">{sampled(row.pending)}</span>
                </div>
              )}
            </For>
            <Show when={jobTypesSampled() < stats().active + waiting()}>
              <p class="border-t border-hairline px-4 py-2 text-[12px] muted dark:border-hairline-dark">
                Sampled from the first {count(jobTypesSampled())} jobs
              </p>
            </Show>
          </div>
        </Show>
      </div>

      <div class="flex divide-hairline border-hairline bg-black/3 sm:w-32 sm:flex-col sm:border-l dark:(divide-hairline-dark border-hairline-dark bg-white/3)">
        <Show when={props.disabled}>
          <Button label="Disabled" icon={<IconAlertCircle class="size-7" />} onClick={() => {}} />
        </Show>
        <Show when={!props.disabled && !idle()}>
          <Show when={waiting() > 0}>
            <Button label="Clear" icon={<IconX class="size-6" />} onClick={() => props.onCommand("empty", false)} />
          </Show>
          <Show
            when={props.queue.isPaused}
            fallback={
              <Button
                label="Pause"
                icon={<IconPlayerPause class="size-6" />}
                onClick={() => props.onCommand("pause", false)}
              />
            }
          >
            <Button
              label="Resume"
              icon={<IconPlayerSkipForward class="size-6" />}
              onClick={() => props.onCommand("resume", false)}
            />
          </Show>
        </Show>
        <Show when={!props.disabled && idle()}>
          <Show when={props.buttons.all}>
            <Button
              label={props.buttons.all!}
              icon={<IconInfinity class="size-6" />}
              onClick={() => props.onCommand("start", true)}
            />
          </Show>
          <Show when={props.buttons.refresh}>
            <Button
              label={props.buttons.refresh!}
              icon={<IconRefresh class="size-6" />}
              onClick={() => props.onCommand("start")}
            />
          </Show>
          <Button
            label={props.buttons.missing}
            icon={props.buttons.all ? <IconScan class="size-6" /> : <IconPlayerPlay class="size-8" />}
            onClick={() => props.onCommand("start", false)}
          />
        </Show>
      </div>
    </article>
  );
}

export default function AdminQueues() {
  const features = createMemo(() => getFeatures());
  const [creating, setCreating] = createSignal(false);
  const [job, setJob] = createSignal(MANUAL_JOBS[0][0]);
  const [confirm, setConfirm] = createSignal<{ prompt: string; run: () => void }>();

  onSettled(() => listenQueues());

  const [servers, setServers] = createSignal<MlServerStatus[]>([]);
  const refreshServers = async () => setServers(await machineLearningServers().catch(() => []));
  onSettled(() => {
    void refreshServers();
    const timer = setInterval(() => void refreshServers(), 3000);
    return () => clearInterval(timer);
  });

  /** the machines holding a queue's machine learning jobs, busiest first. */
  const machines = (name: QueueName): Machine[] =>
    servers()
      .flatMap((server) =>
        server.jobs
          .filter((job) => job.inFlight > 0 && ML_TASKS[job.task]?.queue === name)
          .map((job) => ({
            name: server.name || server.url.replace(/^https?:\/\//, ""),
            inFlight: job.inFlight,
            averageMs: job.averageMs,
          })),
      )
      .sort((a, b) => b.inFlight - a.inFlight);

  const disabled = (name: QueueName) => {
    const f = features();
    if (!f) return false;
    switch (name) {
      case "sidecar":
        return !f.sidecar;
      case "smartSearch":
        return !f.smartSearch;
      case "duplicateDetection":
        return !f.duplicateDetection;
      case "faceDetection":
      case "facialRecognition":
        return !f.facialRecognition;
      case "ocr":
        return !f.ocr;
      case "spatialScene":
        return !f.spatialScene;
      default:
        return false;
    }
  };

  const paused = createMemo(() => (latestQueues() ?? []).filter((q) => q.isPaused));

  const command = async (name: QueueName, cmd: QueueCommand, force?: boolean) => {
    try {
      await api.command(name, cmd, force);
      await refreshQueues();
      if (cmd === "empty") toast(`Cleared jobs for: ${queueTitle(name)}`);
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  const onCommand = (name: QueueName, buttons: QueueButtons) => (cmd: QueueCommand, force?: boolean) => {
    if (cmd === "start" && force && buttons.confirmAll) {
      setConfirm({ prompt: buttons.confirmAll, run: () => void command(name, cmd, force) });
      return;
    }
    void command(name, cmd, force);
  };

  const resumePaused = async () => {
    try {
      for (const queue of paused()) await api.command(queue.name, "resume", false);
      await refreshQueues();
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  const createJob = async () => {
    try {
      await api.create(job());
      toast("Job created");
      setCreating(false);
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  return (
    <>
      <Title>Job queues · Administration · Imora</Title>
      <div class="flex flex-col gap-8">
        <div class="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 class="display text-4xl">Job queues</h1>
            <p class="mt-2 text-[15px] muted">The background work behind thumbnails, metadata, search and people.</p>
          </div>
          <div class="flex flex-wrap gap-1">
            <Show when={paused().length}>
              <button
                class="btn-quiet"
                title={paused()
                  .map((q) => q.name)
                  .join(", ")}
                onClick={resumePaused}
              >
                <IconPlayerPlay class="size-4.5" />
                Resume {paused().length} paused {paused().length === 1 ? "job" : "jobs"}
              </button>
            </Show>
            <button class="btn-quiet" onClick={() => setCreating(true)}>
              <IconPlus class="size-4.5" />
              Create job
            </button>
            <a class="btn-quiet" href="/admin/settings/jobs">
              <IconSettings class="size-4.5" />
              Manage concurrency
            </a>
          </div>
        </div>

        <Show
          when={latestQueues()}
          fallback={
            <div class="grid h-40 place-items-center">
              <Spinner />
            </div>
          }
        >
          {(list) => (
            <div class="flex flex-col gap-5">
              <For each={VISIBLE_QUEUES}>
                {([name, buttons]) => (
                  <Show when={list().find((q) => q.name === name)}>
                    {(queue) => (
                      <QueueCard
                        queue={queue()}
                        buttons={buttons}
                        machines={machines(name)}
                        disabled={disabled(name)}
                        onCommand={onCommand(name, buttons)}
                      />
                    )}
                  </Show>
                )}
              </For>
            </div>
          )}
        </Show>
      </div>

      <Dialog
        open={creating()}
        title="Create job"
        onClose={() => setCreating(false)}
        footer={
          <button class="btn-primary py-2.5" onClick={createJob}>
            Create
          </button>
        }
      >
        <label class="flex flex-col gap-1.5">
          <span class="text-[13px] font-medium">Job</span>
          <select class="field" value={job()} onChange={(e) => setJob(e.currentTarget.value)}>
            <For each={MANUAL_JOBS}>{([value, label]) => <option value={value}>{label}</option>}</For>
          </select>
        </label>
      </Dialog>

      <Dialog
        open={!!confirm()}
        title="Are you sure?"
        onClose={() => setConfirm(undefined)}
        footer={
          <>
            <button class="btn-quiet" onClick={() => setConfirm(undefined)}>
              Cancel
            </button>
            <button
              class="btn-primary py-2.5"
              onClick={() => {
                confirm()?.run();
                setConfirm(undefined);
              }}
            >
              Confirm
            </button>
          </>
        }
      >
        <p class="text-[15px]">{confirm()?.prompt}</p>
      </Dialog>
    </>
  );
}
