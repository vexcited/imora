import { Title } from "@solidjs/meta";
import { revalidate, useNavigate, useSearchParams } from "@solidjs/router";
import { createMemo, createSignal, Loading, onSettled, Show } from "solid-js";
import IconKey from "~icons/tabler/key";

import { ApiError, auth } from "../api";
import Alert from "../components/Alert";
import Logo from "../components/Logo";
import Spinner from "../components/Spinner";
import { getFeatures, getMe, getServerConfig } from "../queries";

const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");

function LoginOptions() {
  const navigate = useNavigate();
  const [search] = useSearchParams();
  const config = createMemo(() => getServerConfig());
  const features = createMemo(() => getFeatures());

  const [email, setEmail] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);

  const enterApp = () => {
    revalidate(getMe.key);
    navigate("/photos", { replace: true });
  };

  const startOAuth = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const { url } = await auth.oauthAuthorize(`${window.location.origin}/auth/login`);
      window.location.href = url;
    } catch (error) {
      setError(message(error));
      setBusy(false);
    }
  };

  const finishOAuth = async () => {
    setBusy(true);
    try {
      await auth.oauthCallback(window.location.href);
      enterApp();
    } catch (error) {
      setError(message(error));
      setBusy(false);
      // drop the used code from the address bar and stop auto launching.
      navigate("/auth/login?autoLaunch=0", { replace: true });
    }
  };

  // decides how to log in once the server features are known.
  onSettled(() => {
    const params = new URLSearchParams(window.location.search);
    if (params.has("code") || params.has("error")) {
      void finishOAuth();
    } else if (features().oauth && features().oauthAutoLaunch && search.autoLaunch !== "0") {
      void startOAuth();
    }
  });

  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await auth.login(email(), password());
      enterApp();
    } catch (error) {
      setError(message(error));
      setBusy(false);
    }
  };

  const oauthButton = () => (
    <button
      class={features().passwordLogin ? "btn-secondary w-full" : "btn-primary w-full"}
      onClick={startOAuth}
      disabled={busy()}
    >
      <IconKey class="size-4.5" />
      {config().oauthButtonText || "Login with OAuth"}
    </button>
  );

  return (
    <div class="flex flex-col gap-5">
      <p class="text-center text-[17px] leading-relaxed muted">
        {config().loginPageMessage || "Sign in to see the photos and memories you share with your family."}
      </p>

      <Show when={error()}>{(error) => <Alert message={error()} />}</Show>

      <Show when={features().passwordLogin}>
        <form class="flex flex-col gap-3" onSubmit={submit}>
          <label class="sr-only" for="email">
            Email
          </label>
          <input
            id="email"
            class="field"
            type="email"
            placeholder="Email"
            autocomplete="email"
            required
            value={email()}
            onInput={(e) => setEmail(e.currentTarget.value)}
          />
          <label class="sr-only" for="password">
            Password
          </label>
          <input
            id="password"
            class="field"
            type="password"
            placeholder="Password"
            autocomplete="current-password"
            required
            value={password()}
            onInput={(e) => setPassword(e.currentTarget.value)}
          />
          <button class="btn-primary mt-2 w-full" type="submit" disabled={busy()}>
            Sign in
          </button>
        </form>
      </Show>

      <Show when={features().oauth}>
        <Show when={features().passwordLogin}>
          <div class="flex items-center gap-4 text-[13px] faint before:(h-px flex-1 bg-hairline content-[''] dark:bg-hairline-dark) after:(h-px flex-1 bg-hairline content-[''] dark:bg-hairline-dark)">
            or
          </div>
        </Show>
        {oauthButton()}
      </Show>

      <Show when={!features().oauth && !features().passwordLogin}>
        <p class="text-center muted">Signing in has been turned off on this server.</p>
      </Show>
    </div>
  );
}

export default function Login() {
  return (
    <main class="relative grid min-h-screen place-items-center overflow-hidden px-4 py-12">
      <Title>Sign in · Imora</Title>
      <div
        class="pointer-events-none absolute inset-x-0 top-0 h-[36rem] bg-[radial-gradient(ellipse_at_top,rgba(171,115,242,0.22),transparent_65%)]"
        aria-hidden="true"
      />
      <div class="relative flex w-full max-w-[380px] flex-col items-center">
        <Logo size={64} />
        <h1 class="display mt-7 text-center text-[40px] leading-tight">Welcome home</h1>
        <div class="mt-4 w-full">
          <Loading fallback={<Spinner />}>
            <LoginOptions />
          </Loading>
        </div>
      </div>
    </main>
  );
}
