import { Portal } from "@solidjs/web";
import { createMemo, createSignal, Show } from "solid-js";
import IconAlert from "~icons/tabler/alert-triangle";
import IconSparkles from "~icons/tabler/sparkles";

import type { User } from "../api";
import { connected, release, restarting, serverVersion, versionName, type ReleaseEvent } from "../realtime";
import Dialog from "./Dialog";
import Spinner from "./Spinner";

const releaseUrl = (version: string) => `https://github.com/open-noodle/gallery/releases/tag/${version}`;

/** gallery's `ServerStatus`: whether the socket is up, the server version, and a newer release for admins. */
export function ServerStatus(props: { user: User }) {
  const available = createMemo(() => {
    const event = release();
    if (!event?.isAvailable || !props.user.isAdmin) return;
    const version = versionName(event.releaseVersion);
    return version === versionName(event.serverVersion) ? undefined : version;
  });

  return (
    <div class="flex items-center justify-between gap-2 px-3 text-[12px]">
      <Show
        when={connected()}
        fallback={
          <span class="flex items-center gap-1.5 text-danger dark:text-danger-dark">
            <span class="size-1.75 rounded-full bg-danger dark:bg-danger-dark" />
            Server offline
          </span>
        }
      >
        <span class="flex items-center gap-1.5 muted">
          <span class="size-1.75 rounded-full bg-green-500" />
          Server online
        </span>
      </Show>
      <Show when={connected() && serverVersion()}>
        {(version) => (
          <Show when={available()} fallback={<span class="faint">{versionName(version())}</span>}>
            {(next) => (
              <a
                class="flex items-center gap-1 font-medium text-grape hover:underline dark:text-wisteria"
                href={releaseUrl(next())}
                target="_blank"
                rel="noreferrer"
              >
                <IconAlert class="size-3.5" />
                {next()} available
              </a>
            )}
          </Show>
        )}
      </Show>
    </div>
  );
}

const SEEN_KEY = "appVersion";

/** gallery's `VersionAnnouncement`: admins hear about new major and minor releases once. */
export function VersionAnnouncement(props: { user: User }) {
  const [dismissed, setDismissed] = createSignal<string>();
  const seen = () => {
    try {
      return localStorage.getItem(SEEN_KEY);
    } catch {
      return null;
    }
  };
  const announcement = createMemo(() => {
    const event: ReleaseEvent | undefined = release();
    if (!event?.isAvailable || !props.user.isAdmin) return;
    if (!event.type || event.type === "patch" || event.type === "prepatch") return;
    const next = versionName(event.releaseVersion);
    if (next === dismissed() || next === seen()) return;
    return { next, current: versionName(event.serverVersion) };
  });
  const close = () => {
    const next = announcement()?.next;
    if (!next) return;
    try {
      localStorage.setItem(SEEN_KEY, next);
    } catch {}
    setDismissed(next);
  };

  return (
    <Dialog
      open={!!announcement()}
      title="New version available"
      onClose={close}
      footer={
        <button class="btn-primary" onClick={close}>
          Got it
        </button>
      }
    >
      <Show when={announcement()}>
        {(value) => (
          <div class="flex gap-4">
            <IconSparkles class="mt-0.5 size-6 shrink-0 text-grape dark:text-wisteria" />
            <p class="text-[15px] leading-relaxed">
              Gallery {value().next} is out, this server runs {value().current}. Read the{" "}
              <a
                class="font-medium text-grape underline dark:text-wisteria"
                href={releaseUrl(value().next)}
                target="_blank"
                rel="noreferrer"
              >
                release notes
              </a>{" "}
              before upgrading.
            </p>
          </div>
        )}
      </Show>
    </Dialog>
  );
}

/** gallery's `ServerRestartingModal`, shown until the server comes back. */
export function RestartOverlay() {
  return (
    <Show when={restarting()}>
      {(state) => (
        <Portal>
          <div
            class="fixed inset-0 z-[60] grid place-items-center bg-black/50 p-4 backdrop-blur-sm"
            role="alertdialog"
            aria-live="assertive"
          >
            <div class="surface flex max-w-sm flex-col items-center gap-4 p-8 text-center shadow-2xl">
              <Spinner />
              <div>
                <p class="display text-xl">
                  {state().isMaintenanceMode ? "Entering maintenance" : "Server restarting"}
                </p>
                <p class="mt-1.5 text-sm muted">This page reloads once the server is back.</p>
              </div>
            </div>
          </div>
        </Portal>
      )}
    </Show>
  );
}
