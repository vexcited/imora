// gallery's root layout redirect: in maintenance mode every page goes to `/maintenance`, and out of it
// `/maintenance` sends back to the page it interrupted. pages render only once the two agree.

import type { JSX } from "@solidjs/web";
import { useLocation, useNavigate } from "@solidjs/router";
import { createEffect, createMemo, Show } from "solid-js";

import { getServerConfig } from "../queries";

/** gallery's `Route.continue`: a path on this site, or the fallback. */
const continueTo = (value: string | null) => (value?.startsWith("/") && !value.startsWith("//") ? value : "/");

export default function MaintenanceGuard(props: { children: JSX.Element }) {
  const navigate = useNavigate();
  const location = useLocation();
  const config = createMemo(() => getServerConfig());
  const onPage = () => location.pathname.startsWith("/maintenance");
  const agree = () => !!config().maintenanceMode === onPage();

  createEffect(
    () => [!!config().maintenanceMode, onPage(), location.pathname, location.search] as const,
    ([mode, on, path, search]) => {
      if (mode === on) return;
      if (mode) navigate(`/maintenance?${new URLSearchParams({ continue: path + search })}`, { replace: true });
      else navigate(continueTo(new URLSearchParams(search).get("continue")), { replace: true });
    },
  );

  return <Show when={agree()}>{props.children}</Show>;
}
