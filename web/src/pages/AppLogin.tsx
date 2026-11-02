import { useLocation, useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, Show } from "solid-js";

import { ApiError, auth } from "../api";
import Alert from "../components/Alert";
import AuthPage from "../components/AuthPage";
import { getMe } from "../queries";

type AppRequest = { redirectUri: string; state: string; codeChallenge: string };

const readRequest = (search: string): AppRequest | string => {
  const params = new URLSearchParams(search);
  const redirectUri = params.get("redirect_uri") ?? "";
  // `URL` lowercases the scheme, like the server's check.
  const scheme = URL.canParse(redirectUri) ? new URL(redirectUri).protocol : "";
  if (scheme !== "app.imora:") return "This sign in request did not come from the Imora app.";
  const state = params.get("state") ?? "";
  const codeChallenge = params.get("code_challenge") ?? "";
  if (!state || params.get("code_challenge_method") !== "S256" || !/^[\w-]{43}$/.test(codeChallenge)) {
    return "The Imora app sent an incomplete sign in request. Try again from the app.";
  }
  return { redirectUri, state, codeChallenge };
};

const returnToApp = (request: AppRequest, params: Record<string, string>) => {
  const url = new URL(request.redirectUri);
  for (const [key, value] of Object.entries({ ...params, state: request.state })) url.searchParams.set(key, value);
  window.location.assign(url.href);
};

export default function AppLogin() {
  const navigate = useNavigate();
  const location = useLocation();
  const me = createMemo(() => getMe());
  // the router's location, the address bar can still show the previous page while this one renders.
  const read = createMemo(() => readRequest(location.search));
  const request = () => (typeof read() === "string" ? void 0 : (read() as AppRequest));
  const problem = () => (typeof read() === "string" ? (read() as string) : void 0);
  const here = () => `/auth/app${location.search}`;
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();

  createEffect(
    () => !!me() || !request(),
    (stay) => {
      if (!stay) navigate(`/auth/login?${new URLSearchParams({ continue: here() })}`, { replace: true });
    },
  );

  const allow = async (request: AppRequest) => {
    setBusy(true);
    setError(void 0);
    try {
      const { code } = await auth.appCode(request.codeChallenge, request.redirectUri);
      returnToApp(request, { code });
    } catch (error) {
      setError(error instanceof ApiError ? error.message : "Something went wrong, try again.");
      setBusy(false);
    }
  };

  const deny = (request: AppRequest) => {
    setBusy(true);
    returnToApp(request, { error: "access_denied" });
  };

  return (
    <AuthPage title="Sign in to the app" heading="Sign in to the app">
      <Show when={request()} fallback={<Alert message={problem() ?? ""} />}>
        {(request) => (
          <Show when={me()}>
            {(user) => (
              <div class="flex flex-col gap-5">
                <div class="flex flex-col gap-1 text-center text-[17px] leading-relaxed">
                  <p class="muted">
                    Sign in to the Imora app as <strong class="font-semibold">{user().name}</strong>?
                  </p>
                  <p class="text-[15px] faint">{user().email}</p>
                </div>

                <Show when={error()}>{(error) => <Alert message={error()} />}</Show>

                <div class="flex flex-col gap-3">
                  <button class="btn-primary w-full" onClick={() => allow(request())} disabled={busy()}>
                    Continue
                  </button>
                  <button class="btn-secondary w-full" onClick={() => deny(request())} disabled={busy()}>
                    Cancel
                  </button>
                </div>

                <a
                  class="text-center text-sm faint hover:underline"
                  href={`/auth/logout?${new URLSearchParams({ continue: here() })}`}
                >
                  Use another account
                </a>
              </div>
            )}
          </Show>
        )}
      </Show>
    </AuthPage>
  );
}
