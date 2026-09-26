import { Title } from "@solidjs/meta";
import { revalidate, useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, Loading, Show } from "solid-js";
import IconDeviceDesktop from "~icons/tabler/device-desktop";
import IconDeviceMobile from "~icons/tabler/device-mobile";
import IconKey from "~icons/tabler/key";

import { ApiError, auth, sessions, type Session } from "../api";
import Alert from "../components/Alert";
import Avatar from "../components/Avatar";
import Spinner from "../components/Spinner";
import { getFeatures, getMe, getSessions } from "../queries";

const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");

const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
function lastActive(value: string) {
  const minutes = Math.round((new Date(value).getTime() - Date.now()) / 60_000);
  if (minutes > -2) return "Active now";
  if (minutes > -60) return `Active ${relative.format(minutes, "minute")}`;
  if (minutes > -60 * 24) return `Active ${relative.format(Math.round(minutes / 60), "hour")}`;
  return `Active ${relative.format(Math.round(minutes / (60 * 24)), "day")}`;
}

const isMobile = (session: Session) =>
  session.appVersion !== null || /ios|android/i.test(session.deviceOS) || session.deviceType.startsWith("Mobile");

function SessionRow(props: { session: Session; onRemove: (id: string) => void; busy: boolean }) {
  const name = () =>
    [props.session.deviceType || "Unknown device", props.session.deviceOS].filter(Boolean).join(" on ");

  return (
    <li class="list-row">
      <span class="tile bg-well muted dark:bg-panel-raised">
        <Show when={isMobile(props.session)} fallback={<IconDeviceDesktop class="size-5" />}>
          <IconDeviceMobile class="size-5" />
        </Show>
      </span>
      <div class="min-w-0 flex-1">
        <p class="flex flex-wrap items-center gap-2 font-medium">
          {name()}
          <Show when={props.session.current}>
            <span class="chip">This device</span>
          </Show>
        </p>
        <p class="text-[13px] muted">
          {props.session.current ? "Active now" : lastActive(props.session.updatedAt)}
          {props.session.appVersion ? `, app ${props.session.appVersion}` : ""}
        </p>
      </div>
      <Show when={!props.session.current}>
        <button class="btn-danger" onClick={() => props.onRemove(props.session.id)} disabled={props.busy}>
          Sign out
        </button>
      </Show>
    </li>
  );
}

export default function UserSettings() {
  const navigate = useNavigate();
  const user = createMemo(() => getMe());
  const features = createMemo(() => getFeatures());
  const list = createMemo(() => getSessions());
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);

  const run = async (task: () => Promise<unknown>) => {
    setBusy(true);
    setError(undefined);
    try {
      await task();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy(false);
    }
  };

  const linkOAuth = () =>
    run(async () => {
      const { url } = await auth.oauthAuthorize(`${window.location.origin}/user-settings`);
      window.location.href = url;
    });

  const unlinkOAuth = () =>
    run(async () => {
      await auth.oauthUnlink();
      revalidate(getMe.key);
    });

  const removeSession = (id: string) =>
    run(async () => {
      await sessions.remove(id);
      revalidate(getSessions.key);
    });

  const removeOtherSessions = () =>
    run(async () => {
      await sessions.removeOthers();
      revalidate(getSessions.key);
    });

  // the provider sends us back here with a code when linking an account.
  createEffect(
    () => new URLSearchParams(window.location.search).has("code"),
    (hasCode) => {
      if (!hasCode) return;
      void run(async () => {
        try {
          await auth.oauthLink(window.location.href);
          revalidate(getMe.key);
        } finally {
          navigate("/user-settings", { replace: true });
        }
      });
    },
  );

  return (
    <div class="mx-auto flex max-w-2xl flex-col gap-8">
      <Title>Settings · Imora</Title>
      <h1 class="display px-1 text-4xl">Settings</h1>

      <Show when={error()}>{(error) => <Alert message={error()} />}</Show>

      <Loading fallback={<Spinner />}>
        <Show when={user()}>
          {(user) => (
            <section class="surface flex items-center gap-5 p-6">
              <Avatar user={user()} size={72} />
              <div class="min-w-0">
                <p class="display flex items-center gap-2 text-2xl">
                  {user().name}
                  <Show when={user().isAdmin}>
                    <span class="chip font-sans tracking-normal">Admin</span>
                  </Show>
                </p>
                <p class="mt-0.5 truncate muted">{user().email}</p>
              </div>
            </section>
          )}
        </Show>

        <Show when={features().oauth}>
          <section>
            <h2 class="section-label">Sign in</h2>
            <div class="list-card">
              <div class="list-row">
                <span class="tile bg-amethyst/12 text-grape dark:(bg-wisteria/12 text-wisteria)">
                  <IconKey class="size-5" />
                </span>
                <div class="min-w-0 flex-1">
                  <p class="font-medium">Single sign-on</p>
                  <p class="text-[13px] muted">
                    {user()?.oauthId ? "Linked to your identity provider." : "Not linked yet."}
                  </p>
                </div>
                <Show
                  when={user()?.oauthId}
                  fallback={
                    <button class="btn-quiet" onClick={linkOAuth} disabled={busy()}>
                      Link
                    </button>
                  }
                >
                  <button class="btn-danger" onClick={unlinkOAuth} disabled={busy()}>
                    Unlink
                  </button>
                </Show>
              </div>
            </div>
          </section>
        </Show>

        <section>
          <h2 class="section-label">Devices</h2>
          <ul class="list-card">
            <For each={list()}>
              {(session) => <SessionRow session={session} onRemove={removeSession} busy={busy()} />}
            </For>
          </ul>
          <Show when={list().length > 1}>
            <button class="btn-danger mt-3 ml-2" onClick={removeOtherSessions} disabled={busy()}>
              Sign out of all other devices
            </button>
          </Show>
        </section>
      </Loading>
    </div>
  );
}
