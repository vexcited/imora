// gallery's `/maintenance`: what everyone sees while the server is in maintenance mode, and for the
// admin holding the maintenance token, who they are and the button that ends it.

import { createMemo, createSignal, onSettled, Show } from "solid-js";

import { ApiError } from "../api";
import { maintenance, type MaintenanceStatus } from "../admin/api";
import AuthPage from "../components/AuthPage";
import { RestartOverlay } from "../components/Realtime";
import { toast } from "../components/Toast";
import { closeRealtime, on, openRealtime, setRestarting } from "../realtime";

const TASKS: Record<string, string> = {
  backup: "Creating a backup of the existing database...",
  restore: "Restoring the chosen backup...",
  migrations: "Running database migrations...",
  rollback: "Restore failed, rolling back to restore point...",
};

export default function Maintenance() {
  const [auth, setAuth] = createSignal<{ username: string }>();
  const [status, setStatus] = createSignal<MaintenanceStatus>();
  const [ending, setEnding] = createSignal(false);

  // `loadMaintenanceStatus`: a restarting server answers 5xx for a moment, so it is asked again.
  const loadStatus = async () => {
    while (true) {
      try {
        const current = await maintenance.status();
        setStatus(current);
        if (current.action === "end") setRestarting({ isMaintenanceMode: false });
        return;
      } catch (error) {
        if (error instanceof ApiError && error.status >= 500) {
          await new Promise((resolve) => setTimeout(resolve, 1000));
          continue;
        }
        return;
      }
    }
  };

  onSettled(() => {
    const token = new URLSearchParams(location.search).get("token") ?? undefined;
    maintenance.login(token).then(setAuth, () => {});
    // the token stays out of the address bar and the history once used.
    if (token) {
      const url = new URL(location.href);
      url.searchParams.delete("token");
      history.replaceState({}, document.title, url);
    }
    void loadStatus();
    openRealtime();
    const off = on("MaintenanceStatusV1", setStatus);
    return () => {
      off();
      closeRealtime();
    };
  });

  const end = async () => {
    setEnding(true);
    try {
      await maintenance.set("end");
    } catch (error) {
      toast(`Failed to end maintenance mode. ${error instanceof Error ? error.message : ""}`);
      setEnding(false);
    }
  };

  const error = createMemo(() =>
    status()
      ?.error?.split("\n")
      .filter((line) => !line.includes("drop cascades"))
      .join("\n"),
  );

  const EndButton = () => (
    <button class="btn-primary mt-6 w-full" disabled={ending()} onClick={end}>
      End maintenance mode
    </button>
  );

  return (
    <>
      <Show
        when={status()?.action === "restore_database"}
        fallback={
          <AuthPage title="Maintenance" heading="Temporarily unavailable">
            <p class="text-center text-[17px] leading-relaxed muted">Imora has been put into maintenance mode.</p>
            <Show when={auth()}>
              {(user) => (
                <>
                  <p class="mt-4 text-center text-[15px]">Currently logged in as {user().username}</p>
                  <EndButton />
                </>
              )}
            </Show>
          </AuthPage>
        }
      >
        <AuthPage title="Maintenance" heading="Restoring database">
          <Show
            when={status()?.error}
            fallback={
              <>
                <div class="h-2 w-full overflow-hidden rounded-full bg-black/8 dark:bg-white/10">
                  <div class="h-full bg-grape dark:bg-wisteria" style={{ width: `${status()?.progress ?? 0}%` }} />
                </div>
                <Show when={TASKS[status()?.task ?? ""]}>
                  {(task) => <p class="mt-4 text-center text-[15px] muted">{task()}</p>}
                </Show>
              </>
            }
          >
            <pre class="surface max-h-80 overflow-auto p-4 text-left text-[13px]">
              <code>{error()}</code>
            </pre>
            <EndButton />
          </Show>
        </AuthPage>
      </Show>
      <RestartOverlay />
    </>
  );
}
