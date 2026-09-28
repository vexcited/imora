import { useLocation, useNavigate } from "@solidjs/router";
import { Show, untrack } from "solid-js";

import ErrorPage from "../components/ErrorPage";
import { legacyRedirect } from "../legacy";

// gallery answers a missing page with its error page, `Not Found (HTTP 404)`. its redirect-only
// urls, `/link` and friends, land here first and move on.
export default function NotFound() {
  const location = useLocation();
  const navigate = useNavigate();
  const target = untrack(() => legacyRedirect(location.pathname, new URLSearchParams(location.search)));
  if (target) navigate(target, { replace: true });

  return (
    <Show when={!target}>
      <ErrorPage error={{ message: "Not Found", code: 404 }} />
    </Show>
  );
}
