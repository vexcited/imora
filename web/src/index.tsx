import { render } from "@solidjs/web";
import { Loading } from "solid-js";
import "virtual:uno.css";

import Spinner from "./components/Spinner";
import Toaster from "./components/Toast";
import { Router } from "./router";
import "./styles/app.css";
import "./styles/fonts.css";

render(
  () => (
    <>
      <Router>{(props) => <Loading fallback={<Spinner fullscreen />}>{props.children}</Loading>}</Router>
      <Toaster />
    </>
  ),
  document.getElementById("app")!,
);
