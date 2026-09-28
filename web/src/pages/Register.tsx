// `/auth/register`: the first account of a new server, which becomes its admin.

import { revalidate, useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, Show } from "solid-js";

import { ApiError, auth } from "../api";
import Alert from "../components/Alert";
import AuthPage from "../components/AuthPage";
import { getServerConfig } from "../queries";

export default function Register() {
  const navigate = useNavigate();
  const config = createMemo(() => getServerConfig());
  const [email, setEmail] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [confirm, setConfirm] = createSignal("");
  const [name, setName] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [failed, setFailed] = createSignal<string>();

  // registration closes once an admin exists.
  createEffect(
    () => config().isInitialized,
    (initialized) => {
      if (initialized) navigate("/auth/login", { replace: true });
    },
  );

  const valid = () => confirm().length > 0 && password() === confirm();
  const error = () => failed() ?? (confirm().length === 0 || valid() ? undefined : "Password does not match");

  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    if (!valid() || busy()) return;
    setBusy(true);
    setFailed(undefined);
    try {
      await auth.adminSignUp(email(), password(), name());
      revalidate(getServerConfig.key);
      navigate("/auth/login", { replace: true });
    } catch (error) {
      setFailed(error instanceof ApiError ? error.message : "Unable to create admin account");
      setBusy(false);
    }
  };

  const field = (label: string, type: string, value: () => string, set: (v: string) => void, autocomplete: string) => (
    <label class="flex flex-col gap-1.5">
      <span class="text-[13px] font-medium muted">{label}</span>
      <input
        class="field"
        type={type}
        required
        autocomplete={autocomplete}
        value={value()}
        onInput={(e) => set(e.currentTarget.value)}
      />
    </label>
  );

  return (
    <AuthPage title="Admin registration" heading="Create the admin">
      <form class="flex flex-col gap-3" onSubmit={submit}>
        <p class="mb-2 text-center text-[15px] leading-relaxed muted">
          Since you are the first user on the system, you will be assigned as the Admin and are responsible for
          administrative tasks, and additional users will be created by you.
        </p>
        {field("Admin email", "email", email, setEmail, "email")}
        {field("Admin password", "password", password, setPassword, "new-password")}
        {field("Confirm admin password", "password", confirm, setConfirm, "new-password")}
        {field("Name", "text", name, setName, "name")}
        <Show when={error()}>{(message) => <Alert message={message()} />}</Show>
        <button class="btn-primary mt-3 w-full" type="submit" disabled={!valid() || busy()}>
          Sign up
        </button>
      </form>
    </AuthPage>
  );
}
