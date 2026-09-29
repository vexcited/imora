// ties the viewer to a page's url, `<base>/photos/<id>` opens it over the page's timeline.
// the photos page is its own base, its viewer lives at `/photos/<id>`.

import { useNavigate } from "@solidjs/router";

import type { TimelineAsset } from "../timeline/api";
import type { TimelineController } from "../timeline/Timeline";
import type { ViewerProps } from "./Viewer";

export function createViewerRoute(base: () => string) {
  const navigate = useNavigate();
  // the page's own params, gallery's filters say, stay on while the viewer is open.
  const at = (id: string) =>
    (base() === "/photos" ? `/photos/${id}` : `${base()}/photos/${id}`) + window.location.search;
  let controller: TimelineController | undefined;
  // opened from the grid, closing goes back instead of stacking another history entry.
  let opened = false;

  const props: Pick<ViewerProps, "neighbor" | "onNavigate" | "onClose" | "onRemoved" | "onChanged"> = {
    neighbor: (id, step, month) => controller?.neighbor(id, step, month) ?? Promise.resolve(undefined),
    onNavigate: (id) => navigate(at(id), { replace: true }),
    onClose: (id) => {
      if (opened) {
        opened = false;
        history.back();
      } else navigate(base() + window.location.search, { replace: true });
      requestAnimationFrame(() => controller?.reveal(id));
    },
    onRemoved: (ids) => controller?.remove(ids),
    onChanged: () => controller?.refresh(),
  };

  return {
    props,
    bind: (bound: TimelineController) => {
      controller = bound;
      // gallery's `?at=<id>` scrolls the grid to an asset, on every timeline page.
      const at = new URLSearchParams(window.location.search).get("at");
      if (at) void bound.show(at);
    },
    /** fetches the page's loaded months again. */
    refresh: () => controller?.refresh(),
    open: (asset: Pick<TimelineAsset, "id">) => {
      opened = true;
      navigate(at(asset.id));
    },
  };
}
