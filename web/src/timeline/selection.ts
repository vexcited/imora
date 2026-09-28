import { createMemo, createSignal } from "solid-js";

import type { TimelineAsset } from "./api";
import type { Selection } from "./Timeline";

/** a selection of timeline assets, kept by id. */
export function createSelection() {
  const [picked, setPicked] = createSignal(new Map<string, TimelineAsset>());
  const count = createMemo(() => picked().size);

  const selection: Selection = {
    isSelected: (id) => picked().has(id),
    toggle: (asset) =>
      setPicked((current) => {
        const next = new Map(current);
        if (next.has(asset.id)) next.delete(asset.id);
        else next.set(asset.id, asset);
        return next;
      }),
    active: () => count() > 0,
  };

  return {
    selection,
    count,
    ids: () => [...picked().keys()],
    assets: () => [...picked().values()],
    clear: () => setPicked(new Map()),
  };
}
