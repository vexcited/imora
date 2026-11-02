import { revalidate, useNavigate, useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, Loading, Show } from "solid-js";
import IconFingerprint from "~icons/tabler/fingerprint";
import IconKey from "~icons/tabler/key";

import { ApiError, auth, continueUrl, type LoginResponse } from "../api";
import Alert from "../components/Alert";
import AuthPage from "../components/AuthPage";
import Spinner from "../components/Spinner";
import { getPublicConfig, isCancelled, passkeys, supportsPasskeys } from "../passkeys";
import { getFeatures, getMe, getServerConfig } from "../queries";

// the oauth round trip drops the query, so `continue` waits in the tab's storage meanwhile.
const OAUTH_CONTINUE = "imora.oauthContinue";

const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");

function LoginOptions() {
  const navigate = useNavigate();
  const [search] = useSearchParams();
  const config = createMemo(() => getServerConfig());
  const features = createMemo(() => getFeatures());
  const me = createMemo(() => getMe());
  const publicConfig = createMemo(() => getPublicConfig());
  const passkeyEnabled = () => !!publicConfig().passkey?.enabled && supportsPasskeys();

  const [email, setEmail] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);

  let oauthContinue: string | undefined;
  const next = () => continueUrl((search.continue as string | undefined) ?? oauthContinue);

  // an uninitialized server registers its admin first, a signed in visitor goes on.
  createEffect(
    () => [config().isInitialized, !!me()] as const,
    ([initialized, signedIn]) => {
      if (!initialized) navigate("/auth/register", { replace: true });
      else if (signedIn) navigate(next(), { replace: true });
    },
  );

  // gallery's order: an admin sets up the server, a first login changes its password, then
  // anyone not onboarded yet goes through onboarding.
  const enterApp = (user: LoginResponse, viaOAuth = false) => {
    revalidate([getMe.key, getServerConfig.key]);
    let target = next();
    // the app flow hands the session to the app, which onboards on its own.
    if (target.startsWith("/auth/app?")) return navigate(target, { replace: true });
    if (!viaOAuth && user.isAdmin && !config().isOnboarded) target = "/auth/onboarding";
    else if (!viaOAuth && !user.isAdmin && user.shouldChangePassword) target = "/auth/change-password";
    else if (!user.isOnboarded) target = "/auth/onboarding";
    navigate(target, { replace: true });
  };

  const startOAuth = async () => {
    setBusy(true);
    setError(undefined);
    try {
      if (search.continue) sessionStorage.setItem(OAUTH_CONTINUE, next());
      else sessionStorage.removeItem(OAUTH_CONTINUE);
      const { url } = await auth.oauthAuthorize(`${window.location.origin}/auth/login`);
      window.location.href = url;
    } catch (error) {
      setError(message(error));
      setBusy(false);
    }
  };

  const finishOAuth = async () => {
    oauthContinue = sessionStorage.getItem(OAUTH_CONTINUE) ?? void 0;
    sessionStorage.removeItem(OAUTH_CONTINUE);
    setBusy(true);
    try {
      enterApp(await auth.oauthCallback(window.location.href), true);
    } catch (error) {
      setError(message(error));
      setBusy(false);
      // drop the used code from the address bar and stop auto launching.
      const retry = new URLSearchParams({ autoLaunch: "0" });
      if (oauthContinue) retry.set("continue", oauthContinue);
      navigate(`/auth/login?${retry}`, { replace: true });
    }
  };

  // decides how to log in once the server features are known: the compute waits for them, the
  // effect acts on the first decision only.
  let decided = false;
  createEffect(
    () => {
      const params = new URLSearchParams(window.location.search);
      if (params.has("code") || params.has("error")) return "callback";
      const launch =
        config().isInitialized &&
        !me() &&
        features().oauth &&
        (search.autoLaunch === "1" || (features().oauthAutoLaunch && search.autoLaunch !== "0"));
      return launch ? "launch" : "none";
    },
    (decision) => {
      if (decided) return;
      decided = true;
      if (decision === "callback") void finishOAuth();
      else if (decision === "launch") void startOAuth();
    },
  );

  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      enterApp(await auth.login(email(), password()));
    } catch (error) {
      setError(message(error));
      setBusy(false);
    }
  };

  const passkeyLogin = async () => {
    setBusy(true);
    setError(void 0);
    try {
      enterApp(await passkeys.login());
    } catch (error) {
      if (!isCancelled(error)) setError(message(error));
      setBusy(false);
    }
  };

  const divider = () => (
    <div class="flex items-center gap-4 text-[13px] faint before:(h-px flex-1 bg-hairline content-[''] dark:bg-hairline-dark) after:(h-px flex-1 bg-hairline content-[''] dark:bg-hairline-dark)">
      or
    </div>
  );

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

      <Show when={passkeyEnabled()}>
        <Show when={features().passwordLogin}>{divider()}</Show>
        <button
          class={features().passwordLogin ? "btn-secondary w-full" : "btn-primary w-full"}
          onClick={passkeyLogin}
          disabled={busy()}
        >
          <IconFingerprint class="size-4.5" />
          Sign in with a passkey
        </button>
      </Show>

      <Show when={features().oauth}>
        <Show when={features().passwordLogin || passkeyEnabled()}>{divider()}</Show>
        {oauthButton()}
      </Show>

      <Show when={!features().oauth && !features().passwordLogin && !passkeyEnabled()}>
        <p class="text-center muted">Signing in has been turned off on this server.</p>
      </Show>
    </div>
  );
}

export default function Login() {
  return (
    <AuthPage title="Sign in" heading="Welcome home">
      <Loading fallback={<Spinner />}>
        <LoginOptions />
      </Loading>
    </AuthPage>
  );
}
