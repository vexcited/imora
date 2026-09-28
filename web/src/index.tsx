import { render } from "@solidjs/web";
import { Errored, Loading } from "solid-js";
import "virtual:uno.css";

import ErrorPage, { describeError } from "./components/ErrorPage";
import LoadingBar from "./components/LoadingBar";
import MaintenanceGuard from "./components/MaintenanceGuard";
import Spinner from "./components/Spinner";
import Toaster from "./components/Toast";
import { Router } from "./router";
import "./styles/app.css";
import "./styles/fonts.css";
import { toggleTheme } from "./theme";

render(
  () => (
    <>
      <Router>
        {(props) => (
          <>
            <LoadingBar />
            <Errored fallback={(error, reset) => <ErrorPage error={describeError(error())} onRetry={reset} />}>
              <Loading fallback={<Spinner fullscreen />}>
                <MaintenanceGuard>{props.children}</MaintenanceGuard>
              </Loading>
            </Errored>
          </>
        )}
      </Router>
      <Toaster />
    </>
  ),
  document.getElementById("app")!,
);

// gallery's shift+t toggles the theme anywhere outside a text field.
window.addEventListener("keydown", (event) => {
  const target = event.target as HTMLElement | null;
  if (!event.shiftKey || event.ctrlKey || event.metaKey || event.altKey || event.key.toLowerCase() !== "t") return;
  if (target?.closest("input, textarea, select, [contenteditable]")) return;
  toggleTheme();
});
