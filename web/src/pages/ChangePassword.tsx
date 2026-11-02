// `/auth/change-password`: a first sign in, or an admin reset, asks for a new password.

import { useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, Show } from "solid-js";

import { ApiError, auth } from "../api";
import Alert from "../components/Alert";
import AuthPage from "../components/AuthPage";
import { getMe } from "../queries";
import { account } from "../settings/api";

export default function ChangePassword() {
  const navigate = useNavigate();
  const me = createMemo(() => getMe());
  const [current, setCurrent] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [confirm, setConfirm] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [failed, setFailed] = createSignal<string>();

  createEffect(
    () => me(),
    (user) => {
      if (!user) navigate("/auth/login?continue=%2Fauth%2Fchange-password", { replace: true });
      else if (!user.shouldChangePassword) navigate("/photos", { replace: true });
    },
  );

  const valid = () => current().length > 0 && confirm().length > 0 && password() === confirm();
  const error = () => failed() ?? (confirm().length === 0 || valid() ? undefined : "Password does not match");

  // like gallery, the new password takes effect by signing in again.
  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    if (!valid() || busy()) return;
    setBusy(true);
    setFailed(undefined);
    try {
      await account.changePassword(current(), password(), false);
      const { redirectUri } = await auth.logout();
      window.location.href = redirectUri;
    } catch (error) {
      setFailed(error instanceof ApiError ? error.message : "Something went wrong, try again.");
      setBusy(false);
    }
  };

  return (
    <AuthPage title="Change password" heading="Change password">
      <Show when={me()}>
        {(user) => (
          <form class="flex flex-col gap-3" onSubmit={submit}>
            <div class="mb-2 flex flex-col gap-2 text-center text-[15px] leading-relaxed muted">
              <p>
                Hi {user().name} ({user().email})
              </p>
              <p>
                This is either the first time you are signing into the system or a request has been made to change your
                password. Please enter the new password below.
              </p>
            </div>
            <label class="flex flex-col gap-1.5">
              <span class="text-[13px] font-medium muted">Password</span>
              <input
                class="field"
                type="password"
                required
                autocomplete="current-password"
                value={current()}
                onInput={(e) => setCurrent(e.currentTarget.value)}
              />
            </label>
            <label class="flex flex-col gap-1.5">
              <span class="text-[13px] font-medium muted">New password</span>
              <input
                class="field"
                type="password"
                required
                autocomplete="new-password"
                value={password()}
                onInput={(e) => setPassword(e.currentTarget.value)}
              />
            </label>
            <label class="flex flex-col gap-1.5">
              <span class="text-[13px] font-medium muted">Confirm password</span>
              <input
                class="field"
                type="password"
                required
                autocomplete="new-password"
                value={confirm()}
                onInput={(e) => setConfirm(e.currentTarget.value)}
              />
            </label>
            <Show when={error()}>{(message) => <Alert message={message()} />}</Show>
            <button class="btn-primary mt-3 w-full" type="submit" disabled={!valid() || busy()}>
              Change password
            </button>
          </form>
        )}
      </Show>
    </AuthPage>
  );
}
