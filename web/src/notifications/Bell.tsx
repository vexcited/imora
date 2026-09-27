import { useNavigate } from "@solidjs/router";
import { dynamic } from "@solidjs/web";
import { createSignal, For, onSettled, Show } from "solid-js";
import IconAlert from "~icons/tabler/alert-triangle";
import IconBell from "~icons/tabler/bell";
import IconBellOff from "~icons/tabler/bell-off";
import IconChecks from "~icons/tabler/checks";
import IconBackup from "~icons/tabler/database-exclamation";
import IconInfo from "~icons/tabler/info-circle";
import IconMessage from "~icons/tabler/message";
import IconPhotoPlus from "~icons/tabler/photo-plus";
import IconUserPlus from "~icons/tabler/user-plus";

import { toast } from "../components/Toast";
import { on } from "../realtime";
import { ago } from "../time";
import { dataOf, type Notification, notifications } from "./api";

const ICONS = {
  BackupFailed: IconBackup,
  JobFailed: IconAlert,
  SystemMessage: IconMessage,
  Custom: IconInfo,
  AlbumInvite: IconUserPlus,
  AlbumUpdate: IconPhotoPlus,
  ClusterGroupRequest: IconUserPlus,
};

const LEVELS = {
  error: "text-danger dark:text-danger-dark",
  warning: "text-amber-600 dark:text-amber-400",
  success: "text-emerald-600 dark:text-emerald-400",
  info: "text-grape dark:text-wisteria",
};

function Item(props: { notification: Notification; onOpen: () => void }) {
  const Icon = dynamic(() => ICONS[props.notification.type] ?? IconInfo);
  return (
    <button
      class="flex w-full items-start gap-3 rounded-xl px-3 py-2.5 text-left transition hover:bg-well dark:hover:bg-panel-raised"
      onClick={() => props.onOpen()}
    >
      <Icon class={["mt-0.5 size-5 shrink-0", LEVELS[props.notification.level]]} />
      <span class="min-w-0 flex-1">
        <span class="block text-sm font-semibold">{props.notification.title}</span>
        <Show when={props.notification.description}>
          <span class="mt-0.5 block text-[13px] leading-snug muted">{props.notification.description}</span>
        </Show>
        <span class="mt-1 block text-[12px] muted" title={new Date(props.notification.createdAt).toLocaleString()}>
          {ago(props.notification.createdAt)}
        </span>
      </span>
      <span class="mt-1.5 size-2 shrink-0 rounded-full bg-amethyst dark:bg-wisteria" aria-label="Unread" />
    </button>
  );
}

/** gallery's notification panel: the unread notifications, kept up to date over the socket. */
export default function NotificationBell() {
  const navigate = useNavigate();
  const [list, setList] = createSignal<Notification[]>([]);
  const close = () => document.getElementById("notification-panel")?.hidePopover();

  onSettled(() => {
    notifications.unread().then(setList, () => {});
    return on("on_notification", (notification) =>
      setList((items) => [
        notification as Notification,
        ...items.filter((item) => item.id !== (notification as Notification).id),
      ]),
    );
  });

  const open = async (notification: Notification) => {
    setList((items) => items.filter((item) => item.id !== notification.id));
    const albumId = dataOf(notification).albumId;
    if ((notification.type === "AlbumInvite" || notification.type === "AlbumUpdate") && typeof albumId === "string") {
      close();
      navigate(`/albums/${albumId}`);
    }
    await notifications.markRead(notification.id).catch(() => {});
  };

  const readAll = async () => {
    const ids = list().map((item) => item.id);
    setList([]);
    try {
      await notifications.markAllRead(ids);
      toast("Marked all as read");
    } catch (error) {
      toast((error as Error).message);
    }
  };

  return (
    <>
      <button
        class="notification-trigger btn-quiet relative size-9 shrink-0 px-0 text-ink dark:text-snow"
        popovertarget="notification-panel"
        aria-label={list().length ? `Notifications, ${list().length} unread` : "Notifications"}
      >
        <IconBell class="size-5" />
        <Show when={list().length}>
          <span class="absolute right-0.5 top-0.5 grid h-4 min-w-4 place-items-center rounded-full bg-grape px-1 text-[10px] font-bold text-white dark:(bg-wisteria text-ink)">
            {list().length > 99 ? "99+" : list().length}
          </span>
        </Show>
      </button>
      <div
        id="notification-panel"
        popover="auto"
        class="surface w-[min(24rem,calc(100vw-2rem))] border border-hairline p-2 text-ink shadow-xl shadow-black/10 dark:(border-hairline-dark text-snow shadow-black/60)"
      >
        <div class="flex items-center justify-between gap-3 px-3 py-2">
          <h2 class="text-[15px] font-semibold">Notifications</h2>
          <button class="btn-quiet px-2.5" disabled={!list().length} onClick={readAll}>
            <IconChecks class="size-4.5" />
            Mark all as read
          </button>
        </div>
        <div class="max-h-[60vh] overflow-y-auto">
          <Show
            when={list().length}
            fallback={
              <div class="flex flex-col items-center gap-2 px-3 py-10 text-center text-sm muted">
                <IconBellOff class="size-8" />
                No notifications
              </div>
            }
          >
            <For each={list()} keyed={(item) => item.id}>
              {(item) => <Item notification={item()} onOpen={() => void open(item())} />}
            </For>
          </Show>
        </div>
      </div>
    </>
  );
}
