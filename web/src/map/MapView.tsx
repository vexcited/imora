// gallery's map component: markers cluster within 35 pixels, clusters show their count and single
// photos a round thumbnail, both drawn as dom markers for what is on screen only.

import "maplibre-gl/dist/maplibre-gl.css";

import {
  AttributionControl,
  GeoJSONSource,
  GeolocateControl,
  GlobeControl,
  type IControl,
  LngLatBounds,
  Map as MapLibre,
  Marker,
  NavigationControl,
  ScaleControl,
  setWorkerUrl,
} from "maplibre-gl";
import workerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import type { Feature, FeatureCollection, Point } from "geojson";
import { createEffect, createMemo, onSettled, untrack } from "solid-js";

import { getServerConfig } from "../queries";
import { mediaUrl } from "../viewer/api";
import type { Bounds, MapMarker } from "./api";

setWorkerUrl(workerUrl);

type Props = {
  markers: MapMarker[];
  /** keeps the position in the url hash, `#zoom/lat/lng` like gallery. */
  hash?: boolean;
  /** the small map of the details panel, without the extra controls. */
  simplified?: boolean;
  center?: { lat: number; lon: number };
  zoom?: number;
  /** a location pin instead of photos. */
  pin?: boolean;
  dark: boolean;
  onPick?: (id: string) => void;
  /** a cluster or the visible area, the photo ids and their bounds. */
  onArea?: (ids: string[], bounds: Bounds) => void;
  onToggleTheme?: () => void;
  onOpenInMap?: () => void;
  /** a click picks a point, shown with a pin, like gallery's location picker. */
  onClickPoint?: (point: { lat: number; lon: number }) => void;
  point?: { lat: number; lon: number };
  class?: string;
};

const SOURCE = "geojson";

/** a map control made of buttons, like svelte-maplibre's `ControlButton`. */
function buttons(items: { title: string; svg: string; run: () => void }[]): IControl {
  const group = document.createElement("div");
  group.className = "maplibregl-ctrl maplibregl-ctrl-group";
  for (const item of items) {
    const button = document.createElement("button");
    button.type = "button";
    button.title = item.title;
    button.setAttribute("aria-label", item.title);
    button.innerHTML = item.svg;
    button.style.display = "grid";
    button.style.placeItems = "center";
    button.addEventListener("click", item.run);
    group.append(button);
  }
  return { onAdd: () => group, onRemove: () => group.remove() };
}

const ICON = (path: string) =>
  `<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="#1d1d1f" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${path}</svg>`;
const PHOTOS_ICON = ICON('<rect x="3" y="5" width="14" height="14" rx="2"/><path d="M7 3h12a2 2 0 0 1 2 2v12"/>');
const THEME_ICON = ICON('<path d="M12 3a9 9 0 1 0 9 9 7 7 0 0 1-9-9z"/>');
const MAP_ICON = ICON('<path d="M3 7l6-3 6 3 6-3v13l-6 3-6-3-6 3z"/><path d="M9 4v13M15 7v13"/>');
const PIN =
  '<svg viewBox="0 0 24 24" width="50" height="50"><path fill="currentColor" d="M12 2a7 7 0 0 0-7 7c0 5.25 7 13 7 13s7-7.75 7-13a7 7 0 0 0-7-7m0 9.5A2.5 2.5 0 1 1 12 6.5a2.5 2.5 0 0 1 0 5"/></svg>';

const features = (markers: MapMarker[]): FeatureCollection => ({
  type: "FeatureCollection",
  features: markers.map((marker) => ({
    type: "Feature",
    geometry: { type: "Point", coordinates: [marker.lon, marker.lat] },
    properties: { id: marker.id, city: marker.city, country: marker.country },
  })),
});

export default function MapView(props: Props) {
  let container!: HTMLDivElement;
  let map: MapLibre | undefined;
  const config = createMemo(() => getServerConfig());
  const styleUrl = () => (props.dark ? config()?.mapDarkStyleUrl : config()?.mapLightStyleUrl);

  // the style the theme asks for, known before or after the map exists.
  let wanted: string | undefined;

  let picked: Marker | undefined;

  // markers for what is on screen, reused by cluster id or asset id while they stay visible.
  const shown = new globalThis.Map<string, Marker>();

  const leaves = async (clusterId: number) => {
    const source = map?.getSource(SOURCE) as GeoJSONSource | undefined;
    const found = (await source?.getClusterLeaves(clusterId, 10_000, 0)) ?? [];
    const ids = found.map((leaf) => leaf.properties?.id as string);
    const points = found.map((leaf) => (leaf.geometry as Point).coordinates as [number, number]);
    const bounds: Bounds = {
      west: Math.min(...points.map((p) => p[0])),
      south: Math.min(...points.map((p) => p[1])),
      east: Math.max(...points.map((p) => p[0])),
      north: Math.max(...points.map((p) => p[1])),
    };
    return { ids, bounds };
  };

  const element = (feature: Feature) => {
    const properties = feature.properties ?? {};
    const button = document.createElement("button");
    button.type = "button";
    if (properties.cluster) {
      button.className =
        "grid size-10 place-items-center rounded-full bg-grape font-mono text-[13px] font-bold text-white opacity-90 shadow-lg transition hover:bg-amethyst cursor-pointer";
      button.textContent = Number(properties.point_count).toLocaleString();
      button.setAttribute("aria-label", `${properties.point_count} photos`);
      button.addEventListener("click", async (event) => {
        event.stopPropagation();
        const { ids, bounds } = await leaves(properties.cluster_id);
        if (props.onArea && ids.length > 1) props.onArea(ids, bounds);
        else if (ids[0]) props.onPick?.(ids[0]);
      });
    } else if (props.pin) {
      button.className = "text-grape -translate-y-[20px] dark:text-wisteria";
      button.innerHTML = PIN;
      button.setAttribute("aria-label", "Location");
    } else {
      const image = document.createElement("img");
      image.src = mediaUrl(properties.id, "thumbnail");
      image.alt =
        properties.city && properties.country
          ? `Map marker for photo taken in ${properties.city}, ${properties.country}`
          : "Map marker with image";
      image.className =
        "size-15 rounded-full border-2 border-grape bg-grape object-cover shadow-lg transition duration-200 hover:scale-150";
      image.draggable = false;
      button.append(image);
      button.className = "cursor-pointer";
      button.setAttribute("aria-label", image.alt);
      button.addEventListener("click", (event) => {
        event.stopPropagation();
        props.onPick?.(properties.id);
      });
    }
    return button;
  };

  const refresh = () => {
    if (!map?.getSource(SOURCE) || !map.isSourceLoaded(SOURCE)) return;
    const seen = new Set<string>();
    for (const feature of map.querySourceFeatures(SOURCE)) {
      const properties = feature.properties ?? {};
      const key = properties.cluster ? `c${properties.cluster_id}` : `p${properties.id}`;
      if (seen.has(key)) continue;
      seen.add(key);
      if (!shown.has(key)) {
        const coordinates = (feature.geometry as Point).coordinates as [number, number];
        shown.set(key, new Marker({ element: element(feature) }).setLngLat(coordinates).addTo(map));
      }
    }
    for (const [key, marker] of shown) {
      if (!seen.has(key)) {
        marker.remove();
        shown.delete(key);
      }
    }
  };

  const addSource = () => {
    if (!map || map.getSource(SOURCE)) return;
    map.addSource(SOURCE, {
      type: "geojson",
      data: features(untrack(() => props.markers)),
      cluster: true,
      clusterRadius: 35,
      clusterMaxZoom: 18,
      // above the cluster zoom, the map itself stops at 18.
      maxzoom: 19,
    });
    // an invisible layer keeps the source's tiles loaded, the markers are drawn as dom elements.
    map.addLayer({
      id: `${SOURCE}-points`,
      type: "circle",
      source: SOURCE,
      paint: { "circle-opacity": 0, "circle-radius": 1 },
    });
  };

  /** `handleViewportSelect`: every marker in view, all of them once the whole world shows. */
  const area = () => {
    if (!map || !props.onArea) return;
    const bounds = map.getBounds();
    const all = bounds.getEast() - bounds.getWest() >= 360;
    const ids = all
      ? props.markers.map((marker) => marker.id)
      : props.markers.filter((m) => bounds.contains([m.lon, m.lat])).map((m) => m.id);
    props.onArea(
      ids,
      all
        ? { west: -180, south: -90, east: 180, north: 90 }
        : { west: bounds.getWest(), south: bounds.getSouth(), east: bounds.getEast(), north: bounds.getNorth() },
    );
  };

  onSettled(() => {
    const markers = untrack(() => props.markers);
    let bounds: LngLatBounds | undefined;
    if (!props.center && props.zoom === undefined && markers.length) {
      bounds = new LngLatBounds();
      for (const marker of markers) bounds.extend([marker.lon, marker.lat]);
    }
    map = new MapLibre({
      container,
      style: wanted ?? { version: 8, sources: {}, layers: [] },
      hash: props.hash ?? false,
      attributionControl: false,
      maxZoom: 18,
      bounds,
      fitBoundsOptions: { padding: 50, maxZoom: 15 },
      center: props.center ? [props.center.lon, props.center.lat] : undefined,
      zoom: props.zoom,
    });
    map.addControl(new NavigationControl({ showCompass: !props.simplified }), "top-left");
    if (!props.simplified) {
      map.addControl(new GlobeControl(), "top-left");
      map.addControl(new GeolocateControl({}), "top-left");
      if (props.onArea)
        map.addControl(buttons([{ title: "Show photos in this area", svg: PHOTOS_ICON, run: area }]), "top-left");
      map.addControl(new ScaleControl());
      map.addControl(new AttributionControl({ compact: false }));
    }
    const extra = [
      ...(props.onToggleTheme
        ? [{ title: "Light or dark map", svg: THEME_ICON, run: () => props.onToggleTheme?.() }]
        : []),
      ...(props.onOpenInMap ? [{ title: "Open in map view", svg: MAP_ICON, run: () => props.onOpenInMap?.() }] : []),
    ];
    if (extra.length) map.addControl(buttons(extra), "top-right");
    // the style swaps with the theme, the markers' source and layer are added back each time.
    map.on("style.load", () => {
      addSource();
      refresh();
    });
    map.on("sourcedata", (event) => event.sourceId === SOURCE && refresh());
    map.on("moveend", refresh);
    map.on("zoomend", refresh);
    map.on("click", (event) => props.onClickPoint?.({ lat: event.lngLat.lat, lon: event.lngLat.lng }));
    const start = untrack(() => props.point);
    if (start) picked = new Marker({ color: "#8e44d4" }).setLngLat([start.lon, start.lat]).addTo(map);
    return () => {
      for (const marker of shown.values()) marker.remove();
      shown.clear();
      map?.remove();
      map = undefined;
    };
  });

  createEffect(styleUrl, (url) => {
    if (!url || url === wanted) return;
    wanted = url;
    map?.setStyle(url);
  });

  createEffect(
    () => props.markers,
    (markers) => {
      const source = map?.getSource(SOURCE) as GeoJSONSource | undefined;
      if (!source) return;
      for (const marker of shown.values()) marker.remove();
      shown.clear();
      source.setData(features(markers));
    },
  );

  createEffect(
    () => props.point,
    (point) => {
      if (!map || !point) return;
      if (picked) picked.setLngLat([point.lon, point.lat]);
      else picked = new Marker({ color: "#8e44d4" }).setLngLat([point.lon, point.lat]).addTo(map);
    },
  );

  createEffect(
    () => (props.center ? ([props.center.lat, props.center.lon, props.zoom] as const) : undefined),
    (view) => {
      if (view && map) map.jumpTo({ center: [view[1], view[0]], zoom: view[2] ?? map.getZoom() });
    },
  );

  return <div ref={container} class={["size-full", props.class]} />;
}
