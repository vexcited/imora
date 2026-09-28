import presetWind4 from "@unocss/preset-wind4";
import { defineConfig, transformerVariantGroup } from "unocss";

const system = "-apple-system, BlinkMacSystemFont, 'Helvetica Neue', 'Segoe UI', Roboto, system-ui, sans-serif";

export default defineConfig({
  presets: [presetWind4({ dark: "class", preflights: { reset: true } })],
  transformers: [transformerVariantGroup()],
  theme: {
    font: {
      sans: `'SF Pro Text', ${system}`,
      display: `'SF Pro Display', ${system}`,
    },
    colors: {
      // imora tint, shared with the ios app and the website.
      lavender: "#d5b9f8",
      wisteria: "#c6a0f6",
      amethyst: "#ab73f2",
      grape: "#8a4fd8",
      ink: "#160b26",
      // apple neutrals, light surfaces then dark ones.
      canvas: "#f5f5f7",
      card: "#ffffff",
      well: "#ececf0",
      hairline: "#e3e3e8",
      graphite: "#86868b",
      steel: "#6e6e73",
      night: "#000000",
      panel: "#131316",
      "panel-raised": "#1c1c20",
      "hairline-dark": "#2a2a2f",
      snow: "#f5f5f7",
      silver: "#a1a1a6",
      danger: "#e0303e",
      "danger-dark": "#ff6b74",
    },
  },
  shortcuts: {
    page: "min-h-screen bg-canvas text-ink font-sans antialiased dark:(bg-night text-snow)",
    display: "font-display font-semibold tracking-tight",
    surface: "rounded-[22px] bg-card dark:bg-panel",
    muted: "text-steel dark:text-silver",
    faint: "text-graphite dark:text-steel",
    "section-label": "px-5 pb-2 text-[13px] font-medium muted",
    "list-card": "surface overflow-hidden divide-y divide-hairline dark:divide-hairline-dark",
    "list-row": "flex min-h-14 items-center gap-3.5 px-5 py-3.5",
    tile: "grid size-10 shrink-0 place-items-center rounded-xl",
    btn: "inline-flex items-center justify-center gap-2 rounded-full font-semibold whitespace-nowrap transition cursor-pointer disabled:(opacity-50 cursor-progress) focus-visible:(outline-none ring-2 ring-amethyst ring-offset-2 ring-offset-canvas) dark:focus-visible:ring-offset-night",
    "btn-primary": "btn bg-grape px-6 py-3 text-[15px] text-white hover:bg-amethyst dark:(bg-wisteria text-ink hover:bg-lavender)",
    "btn-secondary":
      "btn border border-amethyst/40 px-6 py-3 text-[15px] text-grape hover:(border-amethyst bg-amethyst/8) dark:(border-wisteria/50 text-wisteria hover:(border-wisteria bg-wisteria/10))",
    "btn-quiet": "btn px-3.5 py-1.5 text-sm text-grape hover:bg-amethyst/10 dark:(text-wisteria hover:bg-wisteria/10)",
    "btn-danger": "btn px-3.5 py-1.5 text-sm text-danger hover:bg-danger/8 dark:(text-danger-dark hover:bg-danger-dark/10)",
    field:
      "w-full rounded-xl border border-transparent bg-well px-4 py-3 text-[15px] outline-none transition placeholder:text-graphite focus:(border-amethyst bg-card ring-4 ring-amethyst/15) dark:(bg-panel-raised focus:bg-panel)",
    chip: "inline-flex items-center rounded-full bg-amethyst/12 px-2.5 py-0.5 text-xs font-semibold text-grape dark:(bg-wisteria/15 text-wisteria)",
    "menu-item":
      "flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-left text-sm transition hover:bg-well dark:hover:bg-panel-raised",
    stage: "fixed inset-x-0 bottom-0 top-14 lg:left-64",
    "side-link":
      "flex items-center gap-3 rounded-xl px-3 py-2 text-[14px] font-medium text-steel transition hover:(bg-black/4 text-ink) dark:(text-silver hover:(bg-white/6 text-snow)) data-[current]:(bg-amethyst/12 text-grape) dark:data-[current]:(bg-wisteria/15 text-wisteria)",
    "side-sublink":
      "flex items-center rounded-lg px-3 py-1.5 text-[13px] text-steel transition hover:(bg-black/4 text-ink) dark:(text-silver hover:(bg-white/6 text-snow)) data-[current]:(font-semibold text-grape) dark:data-[current]:text-wisteria",
    "nav-link":
      "flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[13px] font-medium text-steel transition hover:text-ink dark:(text-silver hover:text-snow) data-[current]:(bg-amethyst/12 text-grape) dark:data-[current]:(bg-wisteria/15 text-wisteria)",
  },
});
