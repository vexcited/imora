import { revalidate, useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, Loading, Show } from "solid-js";

import { ApiError, auth, sessions, type Session } from "../api";
import Avatar from "../components/Avatar";
import { getFeatures, getMe, getSessions } from "../queries";

const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");
const date = (value: string) => new Date(value).toLocaleString();

function SessionRow(props: { session: Session; onRemove: (id: string) => void }) {
  return (
    <li class="row">
      <div>
        <strong>
          {props.session.deviceType || "Unknown device"}
          {props.session.deviceOS ? ` on ${props.session.deviceOS}` : ""}
        </strong>
        <Show when={props.session.current}>
          <span class="badge">This device</span>
        </Show>
        <p class="muted small">
          Last active {date(props.session.updatedAt)}, signed in {date(props.session.createdAt)}
          {props.session.appVersion ? `, app ${props.session.appVersion}` : ""}
        </p>
      </div>
      <Show when={!props.session.current}>
        <button class="button ghost" onClick={() => props.onRemove(props.session.id)}>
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
    <div class="settings">
      <h1>Settings</h1>

      <Show when={error()}>
        <p class="error" role="alert">
          {error()}
        </p>
      </Show>

      <Loading fallback={<p class="muted">Loading...</p>}>
        <section class="panel">
          <h2>Account</h2>
          <Show when={user()}>
            {(user) => (
              <div class="profile">
                <Avatar user={user()} size={56} />
                <div>
                  <strong>{user().name}</strong>
                  <p class="muted">{user().email}</p>
                  <Show when={user().isAdmin}>
                    <span class="badge">Admin</span>
                  </Show>
                </div>
              </div>
            )}
          </Show>
        </section>

        <Show when={features().oauth}>
          <section class="panel">
            <h2>OAuth</h2>
            <Show
              when={user()?.oauthId}
              fallback={
                <div class="row">
                  <p class="muted">Your account is not linked to the identity provider.</p>
                  <button class="button" onClick={linkOAuth} disabled={busy()}>
                    Link account
                  </button>
                </div>
              }
            >
              <div class="row">
                <p class="muted">Your account is linked to the identity provider.</p>
                <button class="button ghost" onClick={unlinkOAuth} disabled={busy()}>
                  Unlink
                </button>
              </div>
            </Show>
          </section>
        </Show>

        <section class="panel">
          <div class="row">
            <h2>Devices</h2>
            <Show when={list().length > 1}>
              <button class="button ghost" onClick={removeOtherSessions} disabled={busy()}>
                Sign out other devices
              </button>
            </Show>
          </div>
          <ul class="list">
            <For each={list()}>{(session) => <SessionRow session={session} onRemove={removeSession} />}</For>
          </ul>
        </section>
      </Loading>
    </div>
  );
}
