import { Title } from "@solidjs/meta";
import { useNavigate, useParams } from "@solidjs/router";
import type { JSX } from "@solidjs/web";
import { createEffect, createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconArrowLeft from "~icons/tabler/arrow-left";
import IconCamera from "~icons/tabler/camera";
import IconChartPie from "~icons/tabler/chart-pie";
import IconCheck from "~icons/tabler/check";
import IconCloudUpload from "~icons/tabler/cloud-upload";
import IconDeviceDesktop from "~icons/tabler/device-desktop";
import IconDeviceMobile from "~icons/tabler/device-mobile";
import IconDevices from "~icons/tabler/devices";
import IconLockCog from "~icons/tabler/lock-cog";
import IconPasswordUser from "~icons/tabler/password-user";
import IconPencil from "~icons/tabler/pencil";
import IconPlayerPlay from "~icons/tabler/player-play";
import IconRestore from "~icons/tabler/restore";
import IconSparkles from "~icons/tabler/sparkles";
import IconTrash from "~icons/tabler/trash";
import IconUser from "~icons/tabler/user";
import IconX from "~icons/tabler/x";

import type { Session, User } from "../api";
import { adminUsers, type CalendarHeatmap as HeatmapData, heatmapRange, systemConfig } from "../admin/api";
import StatCard, { bytesWithUnit } from "../admin/StatCard";
import { createUserActions, errorMessage } from "../admin/UserDialogs";
import Alert from "../components/Alert";
import Avatar from "../components/Avatar";
import CalendarHeatmap from "../components/CalendarHeatmap";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { on } from "../realtime";
import { type AssetStatistics, formatSize, type Preferences } from "../settings/api";

const TIB = 1024 ** 4;

type Details = { user: User; statistics: AssetStatistics; preferences: Preferences; sessions: Session[] };

function Card(props: { icon: JSX.Element; title: string; class?: string; children: JSX.Element }) {
  return (
    <section class={["surface flex flex-col gap-4 px-6 py-5", props.class]}>
      <h2 class="flex items-center gap-2.5 text-[15px] font-semibold text-grape dark:text-wisteria">
        {props.icon}
        {props.title}
      </h2>
      {props.children}
    </section>
  );
}

function Field(props: { label: string; children: JSX.Element }) {
  return (
    <div>
      <p class="text-[12px] font-medium uppercase tracking-wide muted">{props.label}</p>
      <p class="mt-0.5 text-[15px]">{props.children}</p>
    </div>
  );
}

function Feature(props: { label: string; on: boolean }) {
  return (
    <div class="flex items-center justify-between text-[15px]">
      <span>{props.label}</span>
      <Show when={props.on} fallback={<IconX class="size-5 text-danger dark:text-danger-dark" />}>
        <IconCheck class="size-5 text-grape dark:text-wisteria" />
      </Show>
    </div>
  );
}

const dateTime = (iso: string) => new Date(iso).toLocaleString(undefined, { dateStyle: "long", timeStyle: "short" });
const isMobile = (session: Session) =>
  session.appVersion !== null || /ios|android/i.test(session.deviceOS) || session.deviceType.startsWith("Mobile");

export default function AdminUser() {
  const params = useParams<{ id: string }>();
  const navigate = useNavigate();
  const [details, setDetails] = createSignal<Details>();
  const [heatmap, setHeatmap] = createSignal<HeatmapData | null>();

  const load = async (id: string) => {
    try {
      const user = await adminUsers.get(id);
      const [statistics, preferences, sessions] = await Promise.all([
        adminUsers.statistics(id),
        adminUsers.preferences(id),
        adminUsers.sessions(id),
      ]);
      if (params.id !== id) return;
      setDetails({ user, statistics, preferences, sessions });
      if (editPath()) actions.edit(user);
      // deleted users have no heatmap, gallery refuses it for them.
      adminUsers.heatmap(id, heatmapRange()).then(
        (data) => params.id === id && setHeatmap(data),
        () => params.id === id && setHeatmap(null),
      );
    } catch (error) {
      toast(errorMessage(error));
      navigate("/admin/users", { replace: true });
    }
  };

  // gallery's `/admin/users/<id>/edit` is the edit dialog over the user's page.
  const editPath = () => window.location.pathname.endsWith("/edit");
  const actions = createUserActions(
    () => load(untrack(() => params.id)),
    () => {
      if (editPath()) navigate(`/admin/users/${untrack(() => params.id)}`, { replace: true });
    },
  );

  createEffect(
    () => params.id,
    (id) => {
      setDetails(undefined);
      setHeatmap(undefined);
      void load(id);
    },
  );

  onSettled(() => {
    systemConfig.get().then(
      (config) => actions.setDeleteDelay(config.user.deleteDelay),
      () => {},
    );
    // purged for good, the page has nothing left to show.
    return on("on_user_delete", (id) => {
      if (id === untrack(() => params.id)) navigate("/admin/users", { replace: true });
    });
  });

  const storage = () => {
    const usage = details()?.user.quotaUsageInBytes ?? 0;
    return bytesWithUnit(usage, usage > TIB ? 2 : 0);
  };

  const quotaShare = () => {
    const user = details()?.user;
    if (!user || user.quotaSizeInBytes === null || user.quotaSizeInBytes <= 0) return 0;
    return (user.quotaUsageInBytes ?? 0) / user.quotaSizeInBytes;
  };

  return (
    <>
      <Title>{details()?.user.name ?? "User"} · Administration · Imora</Title>
      <Show
        when={details()}
        fallback={
          <div class="grid h-60 place-items-center">
            <Spinner />
          </div>
        }
      >
        {(d) => (
          <div class="flex flex-col gap-6">
            <a href="/admin/users" class="btn-quiet self-start -ml-3.5">
              <IconArrowLeft class="size-4.5" />
              Users
            </a>

            <div class="flex flex-wrap items-center justify-between gap-4">
              <div class="flex items-center gap-4">
                <Avatar user={d().user} size={64} />
                <div>
                  <h1 class="display text-3xl sm:text-4xl">{d().user.name}</h1>
                  <Show when={d().user.isAdmin}>
                    <span class="chip mt-1.5">Administrator</span>
                  </Show>
                </div>
              </div>
              <div class="flex flex-wrap items-center gap-1">
                <Show
                  when={!d().user.deletedAt}
                  fallback={
                    <button class="btn-primary py-2.5" onClick={() => actions.restore(d().user)}>
                      <IconRestore class="size-5" />
                      Restore
                    </button>
                  }
                >
                  <button class="btn-quiet" onClick={() => actions.edit(d().user)}>
                    <IconPencil class="size-4.5" />
                    Edit
                  </button>
                  <Show when={!actions.isSelf(d().user)}>
                    <button class="btn-quiet" onClick={() => actions.resetPassword(d().user)}>
                      <IconPasswordUser class="size-4.5" />
                      Reset password
                    </button>
                  </Show>
                  <button class="btn-quiet" onClick={() => actions.resetPin(d().user)}>
                    <IconLockCog class="size-4.5" />
                    Reset PIN code
                  </button>
                  <Show when={!actions.isSelf(d().user)}>
                    <button class="btn-danger" onClick={() => actions.remove(d().user)}>
                      <IconTrash class="size-4.5" />
                      Delete
                    </button>
                  </Show>
                </Show>
              </div>
            </div>

            <Show when={d().user.deletedAt}>
              <Alert
                message={`This user has been deleted, they are removed for good on ${actions.removalDate(d().user)}.`}
              />
            </Show>

            <div class="flex flex-col gap-4 lg:flex-row">
              <StatCard
                icon={<IconCamera class="size-5" />}
                title="Photos"
                value={d().statistics.images.toLocaleString()}
              />
              <StatCard
                icon={<IconPlayerPlay class="size-5" />}
                title="Videos"
                value={d().statistics.videos.toLocaleString()}
              />
              <StatCard
                icon={<IconChartPie class="size-5" />}
                title="Storage"
                value={storage()[0]}
                unit={storage()[1]}
              />
            </div>

            <div class="grid gap-4 lg:grid-cols-2">
              <Card icon={<IconUser class="size-5" />} title="Profile">
                <Field label="Name">{d().user.name}</Field>
                <Field label="Email">{d().user.email}</Field>
                <Field label="Created">{dateTime(d().user.createdAt)}</Field>
                <Field label="Updated">{dateTime(d().user.updatedAt)}</Field>
                <Field label="ID">
                  <code class="select-all font-mono text-[13px]">{d().user.id}</code>
                </Field>
              </Card>

              <Card icon={<IconSparkles class="size-5" />} title="Features">
                <Feature label="Memories" on={d().preferences.memories.enabled} />
                <Feature label="People" on={d().preferences.people.enabled} />
                <Feature label="Shared links" on={d().preferences.sharedLinks.enabled} />
              </Card>

              <Card icon={<IconChartPie class="size-5" />} title="Storage quota">
                <Show
                  when={d().user.quotaSizeInBytes !== null && (d().user.quotaSizeInBytes ?? 0) >= 0}
                  fallback={
                    <p class="flex items-center gap-1.5 text-[15px]">
                      <IconCheck class="size-5 text-grape dark:text-wisteria" />
                      Unlimited
                    </p>
                  }
                >
                  <div class="flex flex-col gap-2 rounded-2xl bg-well px-4 py-3.5 dark:bg-panel-raised">
                    <div class="flex justify-between text-[14px]">
                      <span class="font-medium">Storage</span>
                      <span class="muted">
                        {formatSize(d().user.quotaUsageInBytes ?? 0)} of {formatSize(d().user.quotaSizeInBytes ?? 0)}{" "}
                        used
                      </span>
                    </div>
                    <div class="h-2 overflow-hidden rounded-full bg-black/8 dark:bg-white/10">
                      <div
                        class={[
                          "h-full rounded-full",
                          quotaShare() >= 0.95
                            ? "bg-danger dark:bg-danger-dark"
                            : quotaShare() >= 0.8
                              ? "bg-amber-500"
                              : "bg-grape dark:bg-wisteria",
                        ]}
                        style={{ width: `${Math.min(100, quotaShare() * 100)}%` }}
                      />
                    </div>
                  </div>
                </Show>
              </Card>

              <Card icon={<IconDevices class="size-5" />} title="Authorized devices">
                <Show when={d().sessions.length} fallback={<p class="text-[15px] muted">No devices.</p>}>
                  <ul class="flex flex-col gap-3">
                    <For each={d().sessions}>
                      {(session) => (
                        <li class="flex items-center gap-3">
                          <span class="grid size-10 place-items-center rounded-xl bg-well muted dark:bg-panel-raised">
                            <Show when={isMobile(session)} fallback={<IconDeviceDesktop class="size-5" />}>
                              <IconDeviceMobile class="size-5" />
                            </Show>
                          </span>
                          <div class="min-w-0">
                            <p class="truncate font-medium">
                              {[session.deviceType || "Unknown device", session.deviceOS].filter(Boolean).join(" on ")}
                            </p>
                            <p class="text-[13px] muted">
                              Last active {dateTime(session.updatedAt)}
                              {session.appVersion ? `, app ${session.appVersion}` : ""}
                            </p>
                          </div>
                        </li>
                      )}
                    </For>
                  </ul>
                </Show>
              </Card>
            </div>

            <Show when={heatmap() !== null}>
              <Card icon={<IconCloudUpload class="size-5" />} title="Uploads">
                <Show
                  when={heatmap()}
                  fallback={<div class="h-28 animate-pulse rounded-xl bg-black/6 dark:bg-white/8" />}
                >
                  {(data) => (
                    <CalendarHeatmap
                      data={data()}
                      itemLabel={(date, count) => `${date}: ${count} ${count === 1 ? "upload" : "uploads"}`}
                      totalLabel={(count) => `${count.toLocaleString()} ${count === 1 ? "upload" : "uploads"}`}
                    />
                  )}
                </Show>
              </Card>
            </Show>
          </div>
        )}
      </Show>
      <actions.Dialogs />
    </>
  );
}
