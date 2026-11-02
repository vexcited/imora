// one photo on the stage: progressive loading, zoom, pan, pinch, swipes, the ocr overlay and the face editor.

import { createMemo, createSignal, For, onSettled, Show } from "solid-js";

import type { ShareAuth } from "../sharing/api";
import { placeholder } from "../timeline/Timeline";
import { type Asset, mediaUrl, type OcrBox } from "./api";

const MAX_SCALE = 8;
// past this zoom the preview gets blurry, so the full size replaces it.
const FULLSIZE_AT = 1.4;
const SWIPE = 60;

type Point = { x: number; y: number };

/** a face drawn over the photo, its box in fractions of the photo. */
export type FaceOverlay = { id: string; label: string; x: number; y: number; width: number; height: number };
/** a box drawn by hand, in fractions of the photo. */
export type DrawnBox = { x: number; y: number; width: number; height: number };

const LABEL_GAP = 4;

/** a face's name under its box, above it when it would leave the photo, slid sideways to stay inside. */
function FaceLabel(props: { face: FaceOverlay; photo: { width: number; height: number } }) {
  let label!: HTMLSpanElement;
  const [size, setSize] = createSignal({ width: 0, height: 0 });
  onSettled(() => {
    const observer = new ResizeObserver(() => setSize({ width: label.offsetWidth, height: label.offsetHeight }));
    observer.observe(label);
    return () => observer.disconnect();
  });
  const above = () => {
    const { y, height } = props.face;
    const room = size().height + LABEL_GAP;
    return (y + height) * props.photo.height + room > props.photo.height && y * props.photo.height >= room;
  };
  const left = () => {
    const boxLeft = props.face.x * props.photo.width;
    const centered = boxLeft + (props.face.width * props.photo.width - size().width) / 2;
    const inside = Math.max(0, Math.min(centered, props.photo.width - size().width));
    // offsets start inside the box's 2px border.
    return inside - boxLeft - 2;
  };
  return (
    <span
      ref={label}
      class="absolute whitespace-nowrap rounded-full bg-black/70 px-2 py-0.5 text-xs font-medium text-white backdrop-blur"
      style={{
        left: `${left()}px`,
        top: above() ? "auto" : `calc(100% + ${LABEL_GAP}px)`,
        bottom: above() ? `calc(100% + ${LABEL_GAP}px)` : "auto",
      }}
    >
      {props.face.label}
    </span>
  );
}

export default function PhotoView(props: {
  asset: Asset;
  share?: ShareAuth;
  ocr?: OcrBox[];
  /** the motion part of a live photo, played over the still while set. */
  motion?: string;
  onMotionEnd?: () => void;
  onSwipe: (step: 1 | -1) => void;
  onDismiss: () => void;
  /** a single tap on touch screens, the viewer shows or hides its bars. */
  onTap?: () => void;
  /** tells the viewer when the photo is zoomed, arrow keys then pan instead of navigating. */
  onZoom?: (zoomed: boolean) => void;
  /** the face editor: boxes to pick, and dragging draws a new one instead of panning. */
  faces?: FaceOverlay[];
  onFace?: (id: string) => void;
  onDraw?: (box: DrawnBox, natural: { width: number; height: number }) => void;
}) {
  let stage!: HTMLDivElement;
  const [box, setBox] = createSignal({ width: 0, height: 0 });
  const [natural, setNatural] = createSignal<{ width: number; height: number }>();
  const [previewReady, setPreviewReady] = createSignal(false);
  const [fullReady, setFullReady] = createSignal(false);
  const [wantFull, setWantFull] = createSignal(false);
  const [scale, setScale] = createSignal(1);
  const [offset, setOffset] = createSignal<Point>({ x: 0, y: 0 });
  const [drag, setDrag] = createSignal<Point>({ x: 0, y: 0 });
  const [animate, setAnimate] = createSignal(true);
  const [ocrHover, setOcrHover] = createSignal<string>();
  const [drawing, setDrawing] = createSignal<{ from: Point; to: Point }>();

  const cache = () => props.asset.thumbhash;
  const exif = () => props.asset.exifInfo;

  // the shape before the preview loads, taken from the recorded size, swapped for rotated photos.
  const shape = createMemo(() => {
    const loaded = natural();
    if (loaded) return loaded;
    const width = props.asset.width ?? exif()?.exifImageWidth ?? 0;
    const height = props.asset.height ?? exif()?.exifImageHeight ?? 0;
    return width && height ? { width, height } : { width: 4, height: 3 };
  });

  // the photo fitted into the stage, before any zoom.
  const fitted = createMemo(() => {
    const { width, height } = box();
    const ratio = Math.min(width / shape().width, height / shape().height);
    const w = shape().width * ratio;
    const h = shape().height * ratio;
    return { left: (width - w) / 2, top: (height - h) / 2, width: w, height: h };
  });

  const clamp = (point: Point, zoom: number): Point => {
    const maxX = Math.max(0, (fitted().width * zoom - box().width) / 2);
    const maxY = Math.max(0, (fitted().height * zoom - box().height) / 2);
    return { x: Math.min(maxX, Math.max(-maxX, point.x)), y: Math.min(maxY, Math.max(-maxY, point.y)) };
  };

  /** zooms to `next`, keeping `at` (stage coordinates) under the same pixel of the photo. */
  const zoomTo = (next: number, at?: Point) => {
    const target = Math.min(MAX_SCALE, Math.max(1, next));
    const anchor = at ?? { x: box().width / 2, y: box().height / 2 };
    const fromCenter = { x: anchor.x - box().width / 2, y: anchor.y - box().height / 2 };
    const ratio = target / scale();
    const moved = {
      x: fromCenter.x - (fromCenter.x - offset().x) * ratio,
      y: fromCenter.y - (fromCenter.y - offset().y) * ratio,
    };
    setScale(target);
    setOffset(target === 1 ? { x: 0, y: 0 } : clamp(moved, target));
    if (target >= FULLSIZE_AT) setWantFull(true);
    props.onZoom?.(target > 1);
  };

  const local = (event: { clientX: number; clientY: number }): Point => {
    const rect = stage.getBoundingClientRect();
    return { x: event.clientX - rect.left, y: event.clientY - rect.top };
  };

  onSettled(() => {
    const observer = new ResizeObserver(([entry]) => {
      setBox({ width: entry.contentRect.width, height: entry.contentRect.height });
      setOffset((point) => clamp(point, scale()));
    });
    observer.observe(stage);
    return () => {
      observer.disconnect();
      clearTimeout(tapTimer);
    };
  });

  // gestures, tracked by pointer id so two fingers pinch and one pans or swipes.
  const pointers = new Map<number, Point>();
  let start: { points: Point[]; scale: number; offset: Point; distance: number; time: number } | undefined;
  let lastTap = 0;
  let tapTimer: ReturnType<typeof setTimeout> | undefined;

  const distance = (a: Point, b: Point) => Math.hypot(a.x - b.x, a.y - b.y);
  const middle = (a: Point, b: Point) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });

  const begin = () => {
    const points = [...pointers.values()];
    start = {
      points,
      scale: scale(),
      offset: offset(),
      distance: points.length > 1 ? distance(points[0], points[1]) : 0,
      time: performance.now(),
    };
  };

  /** a stage point as fractions of the photo, through the current zoom. */
  const onPhoto = (point: Point): Point => {
    const f = fitted();
    const centre = { x: box().width / 2 + offset().x, y: box().height / 2 + offset().y };
    const clampUnit = (n: number) => Math.min(1, Math.max(0, n));
    return {
      x: clampUnit((point.x - centre.x) / (f.width * scale()) + 0.5),
      y: clampUnit((point.y - centre.y) / (f.height * scale()) + 0.5),
    };
  };

  const onPointerDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    // a mouse press would otherwise start the browser's own image drag or a text selection.
    if (event.pointerType === "mouse") event.preventDefault();
    if (props.onDraw) {
      stage.setPointerCapture(event.pointerId);
      const at = onPhoto(local(event));
      setDrawing({ from: at, to: at });
      return;
    }
    stage.setPointerCapture(event.pointerId);
    pointers.set(event.pointerId, local(event));
    setAnimate(false);
    begin();
  };

  const onPointerMove = (event: PointerEvent) => {
    const drawn = drawing();
    if (drawn) return void setDrawing({ from: drawn.from, to: onPhoto(local(event)) });
    if (!pointers.has(event.pointerId) || !start) return;
    pointers.set(event.pointerId, local(event));
    const points = [...pointers.values()];
    if (points.length > 1 && start.points.length > 1) {
      const center = middle(points[0], points[1]);
      const next = Math.min(MAX_SCALE, Math.max(1, (start.scale * distance(points[0], points[1])) / start.distance));
      // keeps the photo under the fingers while they spread and move together.
      const was = middle(start.points[0], start.points[1]);
      const origin = { x: was.x - box().width / 2, y: was.y - box().height / 2 };
      const ratio = next / start.scale;
      const moved = {
        x: center.x - box().width / 2 - (origin.x - start.offset.x) * ratio,
        y: center.y - box().height / 2 - (origin.y - start.offset.y) * ratio,
      };
      setScale(next);
      setOffset(clamp(moved, next));
      if (next >= FULLSIZE_AT) setWantFull(true);
      return;
    }
    const delta = { x: points[0].x - start.points[0].x, y: points[0].y - start.points[0].y };
    if (scale() > 1) setOffset(clamp({ x: start.offset.x + delta.x, y: start.offset.y + delta.y }, scale()));
    else setDrag(delta);
  };

  const drawnBox = (): DrawnBox | undefined => {
    const drawn = drawing();
    if (!drawn) return undefined;
    const x = Math.min(drawn.from.x, drawn.to.x);
    const y = Math.min(drawn.from.y, drawn.to.y);
    return { x, y, width: Math.abs(drawn.to.x - drawn.from.x), height: Math.abs(drawn.to.y - drawn.from.y) };
  };

  const onPointerUp = (event: PointerEvent) => {
    const drawn = drawnBox();
    if (drawn) {
      setDrawing(undefined);
      // a tap is not a face.
      if (drawn.width > 0.02 && drawn.height > 0.02) props.onDraw?.(drawn, shape());
      return;
    }
    if (!pointers.has(event.pointerId)) return;
    const moved = drag();
    const wasPinch = (start?.points.length ?? 0) > 1;
    const quick = start ? performance.now() - start.time < 250 : false;
    pointers.delete(event.pointerId);
    setAnimate(true);
    setDrag({ x: 0, y: 0 });
    if (pointers.size) return begin();
    start = undefined;
    props.onZoom?.(scale() > 1);
    if (wasPinch) return;

    if (scale() === 1 && Math.abs(moved.x) > SWIPE && Math.abs(moved.x) > Math.abs(moved.y)) {
      return props.onSwipe(moved.x < 0 ? 1 : -1);
    }
    if (scale() === 1 && moved.y > SWIPE * 1.5 && moved.y > Math.abs(moved.x)) return props.onDismiss();

    // a double tap or double click toggles between fitted and zoomed in on the spot.
    if (quick && Math.hypot(moved.x, moved.y) < 10) {
      const now = performance.now();
      clearTimeout(tapTimer);
      if (now - lastTap < 300) {
        zoomTo(scale() > 1 ? 1 : 2.5, local(event));
        lastTap = 0;
      } else {
        lastTap = now;
        if (event.pointerType === "touch") tapTimer = setTimeout(() => props.onTap?.(), 300);
      }
    }
  };

  const onWheel = (event: WheelEvent) => {
    event.preventDefault();
    setAnimate(false);
    // trackpad pinches arrive as wheel events with `ctrlKey`, their deltas are smaller.
    const speed = event.ctrlKey ? 0.01 : 0.002;
    zoomTo(scale() * Math.exp(-event.deltaY * speed), local(event));
  };

  const transform = () => {
    const dragged = drag();
    const lift = scale() === 1 ? Math.max(0, dragged.y) : 0;
    const shrink = 1 - Math.min(0.25, lift / 1200);
    return `translate(${offset().x + dragged.x}px, ${offset().y + lift}px) scale(${scale() * shrink})`;
  };

  const polygon = (box: OcrBox) =>
    [
      [box.x1, box.y1],
      [box.x2, box.y2],
      [box.x3, box.y3],
      [box.x4, box.y4],
    ]
      .map(([x, y]) => `${x * 100},${y * 100}`)
      .join(" ");

  return (
    <div
      ref={stage}
      class="relative size-full touch-none select-none overflow-hidden"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onWheel={onWheel}
      onDragStart={(event) => event.preventDefault()}
      style={{ cursor: props.onDraw ? "crosshair" : scale() > 1 ? "grab" : "default" }}
    >
      <div
        data-viewer-photo
        class={["absolute will-change-transform", { "transition-transform duration-200 ease-out": animate() }]}
        style={{
          left: `${fitted().left}px`,
          top: `${fitted().top}px`,
          width: `${fitted().width}px`,
          height: `${fitted().height}px`,
          transform: transform(),
          opacity: scale() === 1 ? 1 - Math.min(0.6, Math.max(0, drag().y) / 400) : 1,
          "background-image": cache() ? `url(${placeholder(cache()!)})` : undefined,
          "background-size": "100% 100%",
        }}
      >
        <img
          class="absolute inset-0 size-full"
          src={mediaUrl(props.asset.id, "thumbnail", props.share, cache())}
          alt=""
          draggable="false"
        />
        <img
          class={[
            "absolute inset-0 size-full transition-opacity duration-200",
            previewReady() ? "opacity-100" : "opacity-0",
          ]}
          src={mediaUrl(props.asset.id, "preview", props.share, cache())}
          alt={props.asset.exifInfo?.description || props.asset.originalFileName || ""}
          draggable="false"
          onLoad={(event) => {
            const image = event.currentTarget;
            setNatural({ width: image.naturalWidth, height: image.naturalHeight });
            setPreviewReady(true);
          }}
        />
        <Show when={wantFull()}>
          <img
            class={["absolute inset-0 size-full", fullReady() ? "opacity-100" : "opacity-0"]}
            src={mediaUrl(props.asset.id, "fullsize", props.share, cache())}
            alt=""
            draggable="false"
            onLoad={() => setFullReady(true)}
          />
        </Show>

        <Show when={props.motion}>
          {(src) => (
            <video
              class="absolute inset-0 size-full object-cover"
              src={src()}
              autoplay
              muted
              playsinline
              onEnded={() => props.onMotionEnd?.()}
            />
          )}
        </Show>

        <For each={props.faces ?? []} keyed={(face) => face.id}>
          {(face) => (
            <button
              class="group/face absolute cursor-pointer rounded-lg border-2 border-white/90 shadow-[0_0_0_1px_rgba(0,0,0,0.35)] transition hover:(border-lavender bg-lavender/15)"
              style={{
                left: `${face().x * 100}%`,
                top: `${face().y * 100}%`,
                width: `${face().width * 100}%`,
                height: `${face().height * 100}%`,
              }}
              aria-label={`Change ${face().label}`}
              onPointerDown={(event) => event.stopPropagation()}
              onClick={() => props.onFace?.(face().id)}
            >
              <FaceLabel face={face()} photo={fitted()} />
            </button>
          )}
        </For>
        <Show when={drawnBox()}>
          {(drawn) => (
            <span
              class="pointer-events-none absolute rounded-lg border-2 border-dashed border-lavender bg-lavender/15"
              style={{
                left: `${drawn().x * 100}%`,
                top: `${drawn().y * 100}%`,
                width: `${drawn().width * 100}%`,
                height: `${drawn().height * 100}%`,
              }}
            />
          )}
        </Show>

        <Show when={props.ocr?.length}>
          <svg class="absolute inset-0 size-full" viewBox="0 0 100 100" preserveAspectRatio="none">
            <For each={props.ocr!} keyed={(box) => box.id}>
              {(box) => (
                <polygon
                  points={polygon(box())}
                  class="cursor-copy fill-amethyst/15 stroke-lavender transition hover:fill-amethyst/35"
                  stroke-width="0.3"
                  vector-effect="non-scaling-stroke"
                  onPointerEnter={() => setOcrHover(box().text)}
                  onPointerLeave={() => setOcrHover(undefined)}
                  onPointerDown={(event) => event.stopPropagation()}
                  onClick={() => navigator.clipboard?.writeText(box().text)}
                >
                  <title>{box().text}</title>
                </polygon>
              )}
            </For>
          </svg>
        </Show>
      </div>

      <Show when={ocrHover()}>
        {(text) => (
          <div class="pointer-events-none absolute bottom-6 left-1/2 max-w-[80%] -translate-x-1/2 rounded-xl bg-black/75 px-3 py-1.5 text-center text-sm text-white backdrop-blur">
            {text()} <span class="text-white/60">· click to copy</span>
          </div>
        )}
      </Show>
    </div>
  );
}
