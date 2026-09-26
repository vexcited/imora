import { createMemo } from "solid-js";

import { getMe } from "../queries";

export default function Photos() {
  const user = createMemo(() => getMe());

  return (
    <section class="empty">
      <h1>Welcome back, {user()?.name}</h1>
      <p class="muted">Your library will show up here once browsing assets lands in Imora.</p>
    </section>
  );
}
