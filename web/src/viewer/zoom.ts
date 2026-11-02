// gallery's viewer zoom: a photo flies out of its thumbnail into the viewer and back into it on close.
// the page stays mounted under the viewer, so the thumbnail is found again on both ends.

type Box = { left: number; top: number; width: number; height: number };

const SETTLE = "cubic-bezier(0.22, 1, 0.36, 1)";
const FLIGHT = 380;
// a click older than this did not open the viewer mounting now.
const CLICK_AGE = 3000;

const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
const frame = () => new Promise<void>((done) => requestAnimationFrame(() => done()));

const onScreen = (element: Element | null | undefined) => {
  const rect = element?.getBoundingClientRect();
  if (!rect || !rect.width || rect.bottom < 0 || rect.top > innerHeight || rect.right < 0 || rect.left > innerWidth)
    return void 0;
  return rect;
};

/** a transform drawing an element at `to` over `from`, around its center. */
const between = (from: Box, to: Box) =>
  `translate(${from.left + from.width / 2 - to.left - to.width / 2}px, ${from.top + from.height / 2 - to.top - to.height / 2}px) scale(${from.width / to.width}, ${from.height / to.height})`;

const thumbnail = (id: string) =>
  document.querySelector<HTMLElement>(`#app [data-asset="${CSS.escape(id)}"]`) ?? void 0;

let opening: { id: string; from: Box; at: number } | undefined;

/** a thumbnail is opening the viewer, its spot is read before the viewer covers it. */
export const zoomFrom = (id: string) => {
  const rect = reduced() ? void 0 : onScreen(thumbnail(id));
  opening = rect && { id, from: rect, at: performance.now() };
};

/** whether the viewer opening for `id` flies in, it then starts see-through with its photo hidden. */
export const flyingIn = (id: string) =>
  !!opening && opening.id === id && performance.now() - opening.at < CLICK_AGE && !reduced();

/** opening: the photo grows out of its thumbnail while the black fades in behind it. */
export const zoomIn = async (viewer: HTMLElement, id: string) => {
  const from = flyingIn(id) ? opening!.from : void 0;
  opening = void 0;
  if (!from) {
    if (!reduced()) viewer.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180, easing: "ease-out" });
    return;
  }
  let photo: HTMLElement | undefined;
  // the photo is laid out once its asset loaded and the stage was measured.
  for (let tries = 0; tries < 60 && !photo; tries++) {
    await frame();
    const found = viewer.querySelector<HTMLElement>("[data-viewer-photo]");
    if (onScreen(found)) photo = found ?? void 0;
    if (!viewer.isConnected) return;
  }
  delete viewer.dataset.zooming;
  if (!photo) {
    viewer.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180, easing: "ease-out" });
    return;
  }
  const tile = thumbnail(id);
  if (tile) tile.style.visibility = "hidden";
  viewer.animate([{ backgroundColor: "rgb(0 0 0 / 0)" }, { backgroundColor: "rgb(0 0 0)" }], {
    duration: FLIGHT,
    easing: "ease-out",
  });
  await photo
    .animate([{ transform: between(from, photo.getBoundingClientRect()) }, {}], {
      duration: FLIGHT,
      easing: SETTLE,
    })
    .finished.catch(() => {});
  if (tile) tile.style.visibility = "";
};

const fixed = (box: Box, z: number) =>
  `position:fixed;left:${box.left}px;top:${box.top}px;width:${box.width}px;height:${box.height}px;z-index:${z};pointer-events:none`;

/** closing: a copy of the shown photo shrinks back into its thumbnail as the page comes back. */
export const zoomOut = (viewer: HTMLElement, id: string) => {
  if (reduced()) return;
  const photo = viewer.querySelector<HTMLElement>("[data-viewer-photo]");
  const rect = onScreen(photo);
  const image = [...(photo?.querySelectorAll("img") ?? [])]
    .filter((img) => img.complete && img.naturalWidth > 0 && getComputedStyle(img).opacity !== "0")
    .at(-1);
  if (!rect || !image) return;

  // the black stays up while the copy decodes, the viewer is gone by then.
  const backdrop = document.createElement("div");
  backdrop.style.cssText = `${fixed({ left: 0, top: 0, width: innerWidth, height: innerHeight }, 45)};background:#000`;
  const flyer = new Image();
  flyer.src = image.currentSrc;
  flyer.alt = "";
  flyer.style.cssText = `${fixed(rect, 46)};object-fit:cover;visibility:hidden`;
  document.body.append(backdrop, flyer);

  void (async () => {
    await flyer.decode().catch(() => {});
    flyer.style.visibility = "";
    let to: DOMRect | undefined;
    // the route closes the viewer and scrolls the thumbnail into view first.
    for (let tries = 0; tries < 30 && !to; tries++) {
      await frame();
      if (!document.querySelector("[data-viewer]")) to = onScreen(thumbnail(id));
    }
    backdrop.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 280, easing: "ease-out", fill: "forwards" });
    const tile = to && thumbnail(id);
    if (tile) tile.style.visibility = "hidden";
    await flyer
      .animate(
        to
          ? [{}, { left: `${to.left}px`, top: `${to.top}px`, width: `${to.width}px`, height: `${to.height}px` }]
          : [{}, { opacity: 0, scale: "0.92" }],
        { duration: to ? FLIGHT : 200, easing: to ? SETTLE : "ease-in", fill: "forwards" },
      )
      .finished.catch(() => {});
    if (tile) tile.style.visibility = "";
    flyer.remove();
    backdrop.remove();
  })();
};
