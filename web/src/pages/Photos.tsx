import { Title } from "@solidjs/meta";
import { createMemo, Show } from "solid-js";

import { getMe } from "../queries";
import Timeline from "../timeline/Timeline";

export default function Photos() {
  const user = createMemo(() => getMe());

  // the same options gallery's photos page sends.
  return (
    <>
      <Title>Photos · Imora</Title>
      <Show when={user()}>
        {(user) => (
          <Timeline
            options={{
              userId: user().id,
              visibility: "timeline",
              withStacked: true,
              withPartners: true,
              withSharedSpaces: true,
            }}
          />
        )}
      </Show>
    </>
  );
}
