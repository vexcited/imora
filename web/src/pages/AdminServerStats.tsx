import { Title } from "@solidjs/meta";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconCamera from "~icons/tabler/camera";
import IconChartPie from "~icons/tabler/chart-pie";
import IconPlayerPlay from "~icons/tabler/player-play";

import type { User } from "../api";
import { adminUsers, type ServerStatistics, serverStatistics } from "../admin/api";
import StatCard, { bytesWithUnit } from "../admin/StatCard";
import { errorMessage } from "../admin/UserDialogs";
import { toast } from "../components/Toast";

const TIB = 1024 ** 4;

/** `FormatBytes`: binary units with `precision` decimals at most. */
const bytes = (value: number, precision = 1) => bytesWithUnit(value, precision).join(" ");

export default function AdminServerStats() {
  const [stats, setStats] = createSignal<ServerStatistics>();
  const [users, setUsers] = createSignal<User[]>([]);

  const update = () => serverStatistics().then(setStats, (error) => toast(errorMessage(error)));

  // gallery refreshes the numbers every five seconds.
  onSettled(() => {
    void update();
    adminUsers.list(false).then(setUsers, () => {});
    const timer = setInterval(() => void update(), 5000);
    return () => clearInterval(timer);
  });

  const storage = createMemo(() => {
    const usage = stats()?.usage;
    return usage === undefined ? undefined : bytesWithUnit(usage, usage > TIB ? 2 : 0);
  });

  const byUser = (id: string) => stats()?.usageByUser.find((row) => row.userId === id);

  return (
    <>
      <Title>Server stats · Administration · Imora</Title>
      <div class="flex flex-col gap-8">
        <div>
          <h1 class="display text-4xl">Server stats</h1>
          <p class="mt-2 text-[15px] muted">How much everyone keeps on this server.</p>
        </div>

        <section>
          <h2 class="section-label">Total usage</h2>
          <div class="flex flex-col gap-4 lg:flex-row">
            <StatCard icon={<IconCamera class="size-5" />} title="Photos" value={stats()?.photos.toLocaleString()} />
            <StatCard
              icon={<IconPlayerPlay class="size-5" />}
              title="Videos"
              value={stats()?.videos.toLocaleString()}
            />
            <StatCard
              icon={<IconChartPie class="size-5" />}
              title="Storage"
              value={storage()?.[0]}
              unit={storage()?.[1]}
            />
          </div>
        </section>

        <section>
          <h2 class="section-label">User usage detail</h2>
          <div class="surface overflow-x-auto">
            <table class="w-full min-w-[560px] text-left text-[14px]">
              <thead class="text-[12px] uppercase tracking-wide muted">
                <tr>
                  <th class="px-5 py-3 font-semibold">User</th>
                  <th class="px-5 py-3 font-semibold">Photos</th>
                  <th class="px-5 py-3 font-semibold">Videos</th>
                  <th class="px-5 py-3 font-semibold">Usage</th>
                </tr>
              </thead>
              <tbody class="divide-y divide-hairline dark:divide-hairline-dark">
                <For each={users()}>
                  {(user) => (
                    <tr class="border-t border-hairline dark:border-hairline-dark">
                      <td class="px-5 py-3 font-medium">{user.name}</td>
                      <Show
                        when={byUser(user.id)}
                        fallback={
                          <For each={[0, 1, 2]}>
                            {() => (
                              <td class="px-5 py-3">
                                <span class="inline-block h-4 w-16 animate-pulse rounded bg-black/6 dark:bg-white/8" />
                              </td>
                            )}
                          </For>
                        }
                      >
                        {(row) => (
                          <>
                            <td class="px-5 py-3 tabular-nums">
                              {row().photos.toLocaleString()} <span class="muted">({bytes(row().usagePhotos)})</span>
                            </td>
                            <td class="px-5 py-3 tabular-nums">
                              {row().videos.toLocaleString()} <span class="muted">({bytes(row().usageVideos, 0)})</span>
                            </td>
                            <td class="px-5 py-3 tabular-nums">
                              {bytes(row().usage, 0)}
                              <Show when={row().quotaSizeInBytes !== null}>
                                {" / "}
                                {bytes(row().quotaSizeInBytes ?? 0, 0)}
                                <span class="ml-1 text-grape dark:text-wisteria">
                                  (
                                  {row().quotaSizeInBytes === 0
                                    ? 100
                                    : Math.round((row().usage / (row().quotaSizeInBytes ?? 1)) * 100)}
                                  %)
                                </span>
                              </Show>
                              <Show when={row().quotaSizeInBytes === null}>
                                <span class="ml-1 muted">(unlimited)</span>
                              </Show>
                            </td>
                          </>
                        )}
                      </Show>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
        </section>
      </div>
    </>
  );
}
