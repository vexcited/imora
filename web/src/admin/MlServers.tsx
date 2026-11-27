import { createSignal, For, onCleanup, Show } from "solid-js";
import IconArrowDown from "~icons/tabler/arrow-down";
import IconArrowUp from "~icons/tabler/arrow-up";

import Toggle from "../components/Toggle";
import { machineLearningServers, type MlServerStatus, type SystemConfig } from "./api";
import { NumberField, Select, Text } from "./fields";
import { mlTaskLabel } from "./queues";

type Server = {
  name: string;
  url: string;
  enabled: boolean;
  fallback: boolean;
  textQueries: boolean;
  concurrency: number;
  spatialScene: { cpu: boolean | null; canvases: "all" | "compact" | null };
};

const CPU: [string, string][] = [
  ["", "Use the Spatial Scene setting"],
  ["on", "On the CPU"],
  ["off", "On the accelerator"],
];

const CANVASES: [string, string][] = [
  ["", "Use the Spatial Scene setting"],
  ["all", "All 7 shapes"],
  ["compact", "3 shapes, less memory"],
];

const blank = (): Server => ({
  name: "",
  url: "",
  enabled: true,
  fallback: false,
  textQueries: true,
  concurrency: 0,
  spatialScene: { cpu: null, canvases: null },
});

export default function MlServers(props: { c: SystemConfig; set: (path: string, value: unknown) => void }) {
  const servers = (): Server[] => props.c.machineLearning.servers ?? [];
  const save = (list: Server[]) => props.set("machineLearning.servers", list);
  const change = (index: number, patch: Partial<Server>) =>
    save(servers().map((server, i) => (i === index ? { ...server, ...patch } : server)));
  const move = (index: number, by: number) => {
    const list = [...servers()];
    const [server] = list.splice(index, 1);
    list.splice(index + by, 0, server);
    save(list);
  };

  const [status, setStatus] = createSignal<MlServerStatus[]>([]);
  const refresh = async () => setStatus(await machineLearningServers().catch(() => []));
  void refresh();
  const timer = setInterval(() => void refresh(), 3000);
  onCleanup(() => clearInterval(timer));
  const live = (url: string) => status().find((s) => s.url === url);

  return (
    <>
      <For
        each={servers()}
        fallback={<p class="py-3 text-[14px] muted">No servers yet, the URLs below are used as they are.</p>}
      >
        {(server, index) => (
          <div class="my-2 rounded-xl border border-hairline p-4 dark:border-hairline-dark">
            <div class="flex items-center justify-between gap-3">
              <div class="flex min-w-0 flex-wrap items-center gap-2">
                <span class="truncate text-[15px] font-medium">{server.name || server.url || "New server"}</span>
                <Show when={live(server.url)}>
                  {(s) => (
                    <>
                      <span
                        class={`chip ${
                          s().healthy && server.enabled
                            ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300"
                            : "bg-danger/12 text-danger dark:(bg-danger-dark/15 text-danger-dark)"
                        }`}
                      >
                        {!server.enabled ? "Disabled" : s().healthy ? "Online" : "Offline"}
                      </span>
                      <span class="text-[12px] tabular-nums muted">
                        {s().inFlight}/{s().limit || "∞"} in flight · {s().averageMs} ms · {s().served} served
                        <Show when={s().failed}> · {s().failed} failed</Show>
                      </span>
                    </>
                  )}
                </Show>
              </div>
              <div class="flex shrink-0 items-center">
                <button
                  class="btn-quiet"
                  aria-label="Move up"
                  disabled={index() === 0}
                  onClick={() => move(index(), -1)}
                >
                  <IconArrowUp class="size-4.5" />
                </button>
                <button
                  class="btn-quiet"
                  aria-label="Move down"
                  disabled={index() === servers().length - 1}
                  onClick={() => move(index(), 1)}
                >
                  <IconArrowDown class="size-4.5" />
                </button>
                <button class="btn-quiet text-danger" onClick={() => save(servers().filter((_, i) => i !== index()))}>
                  Delete
                </button>
              </div>
            </div>
            <Show when={live(server.url)?.jobs.length}>
              <div class="mt-2 flex flex-wrap gap-1.5">
                <For each={live(server.url)?.jobs}>
                  {(job) => (
                    <span
                      class={`chip tabular-nums ${job.inFlight ? "bg-grape/12 text-grape dark:(bg-wisteria/15 text-wisteria)" : ""}`}
                      title={`${job.served} served, ${job.averageMs} ms on average`}
                    >
                      {mlTaskLabel(job.task)}
                      <Show when={job.inFlight}> · {job.inFlight} running</Show> · {job.averageMs} ms
                    </span>
                  )}
                </For>
              </div>
            </Show>
            <Text label="Name" value={server.name} onChange={(v) => change(index(), { name: v })} />
            <Text
              label="URL"
              placeholder="http://127.0.0.1:3003"
              value={server.url}
              onChange={(v) => change(index(), { url: v })}
            />
            <NumberField
              label="Concurrency"
              hint="Requests sent at once. 0 learns it from how fast the server answers, and keeps adapting as its network changes."
              min={0}
              value={server.concurrency}
              onChange={(v) => change(index(), { concurrency: Math.max(0, Math.floor(v ?? 0)) })}
            />
            <Toggle
              label="Fallback only"
              hint="Only used while no other server answers, like the one on this machine."
              checked={server.fallback}
              onChange={(v) => change(index(), { fallback: v })}
            />
            <Toggle
              label="Search queries"
              hint="Encodes the text of a search. Turn it off on a server kept for the heavy jobs, the others then answer every search."
              checked={server.textQueries ?? true}
              onChange={(v) => change(index(), { textQueries: v })}
            />
            <Select
              label="Spatial Scene depth"
              value={server.spatialScene.cpu === null ? "" : server.spatialScene.cpu ? "on" : "off"}
              options={CPU}
              onChange={(v) =>
                change(index(), { spatialScene: { ...server.spatialScene, cpu: v === "" ? null : v === "on" } })
              }
            />
            <Select
              label="Spatial Scene canvas shapes"
              value={server.spatialScene.canvases ?? ""}
              options={CANVASES}
              onChange={(v) =>
                change(index(), {
                  spatialScene: { ...server.spatialScene, canvases: v === "" ? null : (v as "all" | "compact") },
                })
              }
            />
            <Toggle label="Enabled" checked={server.enabled} onChange={(v) => change(index(), { enabled: v })} />
          </div>
        )}
      </For>
      <div class="flex flex-wrap gap-2 py-2">
        <button class="btn-secondary" onClick={() => save([...servers(), blank()])}>
          Add server
        </button>
      </div>
    </>
  );
}
