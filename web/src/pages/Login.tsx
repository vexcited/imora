import { revalidate, useNavigate, useSearchParams } from "@solidjs/router";
import { createMemo, createSignal, Loading, onSettled, Show } from "solid-js";

import { ApiError, auth } from "../api";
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

  return (
    <>
      <Show when={config().loginPageMessage}>
        <p class="muted">{config().loginPageMessage}</p>
      </Show>

      <Show when={error()}>
        <p class="error" role="alert">
          {error()}
        </p>
      </Show>

      <Show when={features().passwordLogin}>
        <form class="stack" onSubmit={submit}>
          <label>
            Email
            <input
              type="email"
              autocomplete="email"
              required
              value={email()}
              onInput={(e) => setEmail(e.currentTarget.value)}
            />
          </label>
          <label>
            Password
            <input
              type="password"
              autocomplete="current-password"
              required
              value={password()}
              onInput={(e) => setPassword(e.currentTarget.value)}
            />
          </label>
          <button class="button" type="submit" disabled={busy()}>
            Sign in
          </button>
        </form>
      </Show>

      <Show when={features().oauth}>
        <Show when={features().passwordLogin}>
          <div class="divider">or</div>
        </Show>
        <button class="button secondary" onClick={startOAuth} disabled={busy()}>
          {config().oauthButtonText || "Login with OAuth"}
        </button>
      </Show>

      <Show when={!features().oauth && !features().passwordLogin}>
        <p class="muted">Login has been disabled on this server.</p>
      </Show>
    </>
  );
}

export default function Login() {
  return (
    <main class="centered">
      <div class="card login">
        <img class="logo" src="/favicon.svg" alt="" />
        <h1>Sign in to Imora</h1>
        <Loading fallback={<p class="muted">Loading...</p>}>
          <LoginOptions />
        </Loading>
      </div>
    </main>
  );
}
