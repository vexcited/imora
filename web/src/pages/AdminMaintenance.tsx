// gallery's `/admin/maintenance`: switching the server into maintenance mode, and the integrity
// report, whose checks run as jobs polled every two seconds.

import { Title } from "@solidjs/meta";
import { createSignal, For, onSettled, Show } from "solid-js";
import IconFileAlert from "~icons/tabler/file-alert";
import IconFileSearch from "~icons/tabler/file-search";
import IconFileX from "~icons/tabler/file-x";
import IconRefresh from "~icons/tabler/refresh";
import IconTool from "~icons/tabler/tool";

import { api } from "../api";
import { integrity, type IntegrityType, maintenance, queues } from "../admin/api";
import { errorMessage } from "../admin/UserDialogs";
import { toast } from "../components/Toast";

export const REPORTS: {
  type: IntegrityType;
  title: string;
  description: string;
  check: string;
  icon: typeof IconFileX;
}[] = [
  {
    type: "untracked_file",
    title: "Untracked files",
    description: "Files in Imora's folders that Imora does not have any record of.",
    check: "integrity-untracked-files",
    icon: IconFileSearch,
  },
  {
    type: "missing_file",
    title: "Missing files",
    description: "Files that Imora has tracked in its database but do not exist on the file system.",
    check: "integrity-missing-files",
    icon: IconFileX,
  },
  {
    type: "checksum_mismatch",
    title: "Checksum mismatch",
    description: "Files whose checksum on disk no longer matches the one Imora has stored in its database.",
    check: "integrity-checksum-mismatch",
    icon: IconFileAlert,
  },
];

type LegacyQueues = { integrityCheck?: { queueStatus: { isActive: boolean } } };

export default function AdminMaintenance() {
  const [summary, setSummary] = createSignal<Record<IntegrityType, number>>();
  const [active, setActive] = createSignal<Set<string>>(new Set());
  const [starting, setStarting] = createSignal(false);

  const load = () => integrity.summary().then(setSummary, (error) => toast(errorMessage(error)));

  // while a check runs the buttons stay off, the counts reload once the queue is idle again.
  const poll = async () => {
    const jobs = await api<LegacyQueues>("GET", "/jobs").catch(() => undefined);
    if (jobs?.integrityCheck?.queueStatus.isActive) {
      setActive((set) => new Set([...set, "running"]));
    } else if (active().size > 0) {
      setActive(new Set<string>());
      void load();
    }
  };

  onSettled(() => {
    void load();
    const timer = setInterval(() => void poll(), 2000);
    return () => clearInterval(timer);
  });

  const run = async (names: string[]) => {
    for (const name of names) {
      try {
        await queues.create(name);
        setActive((set) => new Set([...set, name]));
      } catch (error) {
        toast(errorMessage(error));
      }
    }
  };

  const start = async () => {
    setStarting(true);
    try {
      await maintenance.set("start");
    } catch (error) {
      toast(`Failed to start maintenance mode. ${errorMessage(error)}`);
      setStarting(false);
    }
  };

  return (
    <>
      <Title>Maintenance · Administration · Imora</Title>
      <div class="flex flex-col gap-8">
        <div class="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 class="display text-4xl">Maintenance</h1>
            <p class="mt-2 text-[15px] muted">Check the files on disk, or take the server offline for maintenance.</p>
          </div>
          <button class="btn-quiet" disabled={starting()} onClick={start}>
            <IconTool class="size-4.5" />
            Switch to maintenance mode
          </button>
        </div>

        <section>
          <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
            <h2 class="section-label mb-0">Integrity report</h2>
            <div class="flex gap-1">
              <button
                class="btn-quiet py-1.5 text-[14px]"
                disabled={active().size > 0}
                onClick={() => run(REPORTS.map((r) => r.check))}
              >
                Check all
              </button>
              <button
                class="btn-quiet py-1.5 text-[14px]"
                disabled={active().size > 0}
                onClick={() => run(REPORTS.map((r) => `${r.check}-refresh`))}
              >
                <IconRefresh class="size-4" />
                Refresh
              </button>
            </div>
          </div>
          <div class="flex flex-col gap-4 lg:flex-row">
            <For each={REPORTS}>
              {(report) => (
                <div class="surface flex flex-1 flex-col gap-3 px-6 pb-4 pt-5" title={report.description}>
                  <div class="flex items-center gap-2.5 text-grape dark:text-wisteria">
                    <report.icon class="size-5" />
                    <span class="text-[15px] font-semibold">{report.title}</span>
                  </div>
                  <p class="display text-4xl tabular-nums">
                    <Show
                      when={summary()}
                      fallback={
                        <span class="inline-block h-9 w-16 animate-pulse rounded-lg bg-black/6 dark:bg-white/8" />
                      }
                    >
                      {(counts) => <>{counts()[report.type].toLocaleString()}</>}
                    </Show>
                  </p>
                  <p class="text-[13px] leading-snug muted">{report.description}</p>
                  <div class="mt-auto flex items-center justify-between gap-2 pt-1">
                    <div class="-ml-3 flex">
                      <button
                        class="btn-quiet px-3 py-1.5 text-[14px]"
                        disabled={active().has(report.check) || active().has("running")}
                        onClick={() => run([report.check])}
                      >
                        Check
                      </button>
                      <button
                        class="btn-quiet px-3 py-1.5 text-[14px]"
                        disabled={active().has(`${report.check}-refresh`) || active().has("running")}
                        onClick={() => run([`${report.check}-refresh`])}
                      >
                        Refresh
                      </button>
                    </div>
                    <a
                      class="btn-secondary px-4 py-1.5 text-[14px]"
                      href={`/admin/maintenance/integrity-report/${report.type}`}
                    >
                      View
                    </a>
                  </div>
                </div>
              )}
            </For>
          </div>
        </section>
      </div>
    </>
  );
}
