import { render } from "@solidjs/web";
import { Loading } from "solid-js";

import { Router } from "./router";
import "./styles.css";

render(
  () => (
    <Router>
      {(props) => <Loading fallback={<div class="centered muted">Loading...</div>}>{props.children}</Loading>}
    </Router>
  ),
  document.getElementById("app")!,
);
