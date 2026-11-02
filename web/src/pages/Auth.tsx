// `/auth/:page`: the pages before the app, one route so the router's typed path list stays small
// enough for typescript.

import { useParams } from "@solidjs/router";
import { type Component, lazy, Show } from "solid-js";

import NotFound from "./NotFound";

const PAGES: Record<string, Component> = {
  login: lazy(() => import("./Login")),
  app: lazy(() => import("./AppLogin")),
  logout: lazy(() => import("./Logout")),
  register: lazy(() => import("./Register")),
  "change-password": lazy(() => import("./ChangePassword")),
  onboarding: lazy(() => import("./Onboarding")),
  "pin-prompt": lazy(() => import("./PinPrompt")),
};

export default function Auth() {
  const params = useParams<{ page: string }>();
  return (
    <Show when={PAGES[params.page]} keyed fallback={<NotFound />}>
      {(Page) => <Page />}
    </Show>
  );
}
