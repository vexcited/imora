// `/`: the welcome page of a server without an admin yet, otherwise on to photos or the sign in.

import { useNavigate } from "@solidjs/router";
import { createEffect, createMemo, Show } from "solid-js";

import AuthPage from "../components/AuthPage";
import { getMe, getServerConfig } from "../queries";

export default function Index() {
  const navigate = useNavigate();
  const config = createMemo(() => getServerConfig());
  const me = createMemo(() => getMe());

  createEffect(
    () => [!!me(), config().isInitialized] as const,
    ([signedIn, initialized]) => {
      if (signedIn) navigate("/photos", { replace: true });
      else if (initialized) navigate("/auth/login", { replace: true });
    },
  );

  return (
    <Show when={!config().isInitialized && !me()}>
      <AuthPage title="Welcome" heading="Welcome to Imora">
        <p class="text-center text-[17px] leading-relaxed muted">
          Create the admin account to start keeping your photos and memories here.
        </p>
        <a class="btn-primary mt-6 w-full" href="/auth/register">
          Getting started
        </a>
      </AuthPage>
    </Show>
  );
}
