// gallery's storage template settings: presets, the template and a preview of where a photo lands.
// `minified` is the onboarding version, a choice between no template, the date one and a custom one.

import { createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";

import { api } from "../api";
import Toggle from "../components/Toggle";

export type TemplateOptions = {
  secondOptions: string[];
  minuteOptions: string[];
  dayOptions: string[];
  weekOptions: string[];
  hourOptions: string[];
  yearOptions: string[];
  monthOptions: string[];
  presetOptions: string[];
};

export const templateOptions = () => api<TemplateOptions>("GET", "/system-config/storage-template-options");

const MONTHS = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December",
];

/** the iso week number, luxon's `W`. */
function isoWeek(date: Date) {
  const day = new Date(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()));
  const weekday = day.getUTCDay() || 7;
  day.setUTCDate(day.getUTCDate() + 4 - weekday);
  const yearStart = new Date(Date.UTC(day.getUTCFullYear(), 0, 1));
  return Math.ceil(((day.getTime() - yearStart.getTime()) / 86_400_000 + 1) / 7);
}

const pad = (value: number, size = 2) => String(value).padStart(size, "0");

/** luxon's `toFormat` for the tokens storage templates offer, in the browser's time zone. */
export function formatToken(date: Date, token: string): string {
  const hour12 = date.getHours() % 12 || 12;
  switch (token) {
    case "y":
      return String(date.getFullYear());
    case "yy":
      return pad(date.getFullYear() % 100);
    case "M":
      return String(date.getMonth() + 1);
    case "MM":
      return pad(date.getMonth() + 1);
    case "MMM":
      return MONTHS[date.getMonth()].slice(0, 3);
    case "MMMM":
      return MONTHS[date.getMonth()];
    case "W":
      return String(isoWeek(date));
    case "WW":
      return pad(isoWeek(date));
    case "d":
      return String(date.getDate());
    case "dd":
      return pad(date.getDate());
    case "h":
      return String(hour12);
    case "hh":
      return pad(hour12);
    case "H":
      return String(date.getHours());
    case "HH":
      return pad(date.getHours());
    case "m":
      return String(date.getMinutes());
    case "mm":
      return pad(date.getMinutes());
    case "s":
      return String(date.getSeconds());
    case "ss":
      return pad(date.getSeconds());
    case "SSS":
      return pad(date.getMilliseconds(), 3);
    default:
      return token;
  }
}

/** luxon's `toISO`, with the browser's offset. */
function localIso(date: Date) {
  const offset = -date.getTimezoneOffset();
  const sign = offset >= 0 ? "+" : "-";
  const zone = `${sign}${pad(Math.floor(Math.abs(offset) / 60))}:${pad(Math.abs(offset) % 60)}`;
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}.${pad(date.getMilliseconds(), 3)}${zone}`;
}

const ESCAPES: Record<string, string> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#x27;",
  "`": "&#x60;",
  "=": "&#x3D;",
};

/**
 * the handlebars storage templates use, without the `new Function` the content security policy
 * forbids: `{{name}}`, `{{{name}}}`, comments, and `#if` and `#unless` blocks with `else`. the server
 * renders the full syntax, anything else here throws.
 */
export function renderTemplate(template: string, values: Record<string, string>): string {
  const parts = template.split(/(\{\{\{[^{}]*\}\}\}|\{\{[^{}]*\}\})/);
  let at = 0;
  const name = (text: string) => {
    if (!/^[\w.-]+$/.test(text)) throw new Error(`unsupported {{${text}}}`);
    return values[text] ?? "";
  };
  // renders up to `{{else}}` or the end of `block`, or only skips when `render` is false.
  const run = (block: string | undefined, render: boolean): { out: string; stop?: "else" | "end" } => {
    let out = "";
    while (at < parts.length) {
      const text = at % 2 === 0;
      const part = parts[at++];
      if (text) {
        if (render) out += part;
        continue;
      }
      if (part.startsWith("{{{")) {
        if (render) out += name(part.slice(3, -3).trim());
        continue;
      }
      const tag = part.slice(2, -2).trim();
      if (tag.startsWith("!")) continue;
      const open = /^#(if|unless)\s+([\w.-]+)$/.exec(tag);
      if (open) {
        const [, kind, key] = open;
        const truthy = (values[key] ?? "") !== "";
        const pass = kind === "if" ? truthy : !truthy;
        const first = run(kind, render && pass);
        let second = "";
        if (first.stop === "else") {
          const rest = run(kind, render && !pass);
          if (rest.stop !== "end") throw new Error(`a second {{else}} in {{#${kind}}}`);
          second = rest.out;
        }
        if (render) out += pass ? first.out : second;
        continue;
      }
      if (tag === "else") {
        if (!block) throw new Error("{{else}} outside a block");
        return { out, stop: "else" };
      }
      if (tag.startsWith("/")) {
        if (tag.slice(1).trim() !== block) throw new Error(`unexpected {{${tag}}}`);
        return { out, stop: "end" };
      }
      const value = name(tag);
      if (render) out += value.replace(/[&<>"'`=]/g, (c) => ESCAPES[c]);
    }
    if (block) throw new Error(`unclosed {{#${block}}}`);
    return { out };
  };
  return run(undefined, true).out;
}

/** the sample photo gallery previews every template with. */
function render(template: string, options: TemplateOptions): string {
  const substitutions: Record<string, string> = {
    filename: "IMAGE_56437",
    ext: "jpg",
    filetype: "IMG",
    filetypefull: "IMAGE",
    assetId: "a8312960-e277-447d-b4ea-56717ccba856",
    assetIdShort: "56717ccba856",
    album: "Album Name",
    make: "FUJIFILM",
    model: "X-T50",
    lensModel: "XF27mm F2.8 R WR",
  };
  const date = new Date("2022-02-03T04:56:05.250");
  const start = new Date("2021-12-31T05:32:41.750");
  const end = new Date("2023-05-06T09:15:17.100");
  const tokens = [
    ...options.yearOptions,
    ...options.monthOptions,
    ...options.weekOptions,
    ...options.dayOptions,
    ...options.hourOptions,
    ...options.minuteOptions,
    ...options.secondOptions,
  ];
  for (const token of tokens) {
    substitutions[token] = formatToken(date, token);
    substitutions[`album-startDate-${token}`] = formatToken(start, token);
    substitutions[`album-endDate-${token}`] = formatToken(end, token);
  }
  return renderTemplate(template, substitutions);
}

export type StorageTemplateValue = { enabled: boolean; hashVerificationEnabled: boolean; template: string };

const DATE_TEMPLATE = "{{y}}/{{MM}}/{{dd}}/{{filename}}";

type Choice = "none" | "date" | "custom";

export default function StorageTemplate(props: {
  value: StorageTemplateValue;
  onChange: (value: StorageTemplateValue) => void;
  options: TemplateOptions;
  /** the storage label, or the user id without one. */
  label: string;
  userId: string;
  minified?: boolean;
  /** turns a disabled template into the date one, for the first visit of the onboarding step. */
  preselectDate?: boolean;
}) {
  const preview = (template: string) => {
    try {
      return render(template, props.options);
    } catch {
      return "error";
    }
  };
  const parsed = createMemo(() => preview(props.value.template));
  const set = (patch: Partial<StorageTemplateValue>) => props.onChange({ ...props.value, ...patch });

  // the onboarding offers no template, the date one or a custom one, as gallery's does.
  const initial = untrack(() => props.value);
  let custom = initial.template;
  const [choice, setChoice] = createSignal<Choice>(
    !initial.enabled ? "none" : initial.template === DATE_TEMPLATE ? "date" : "custom",
  );
  const choose = (next: Choice) => {
    if (choice() === "custom") custom = props.value.template;
    setChoice(next);
    const template = next === "date" ? DATE_TEMPLATE : next === "custom" ? custom : props.value.template;
    set({ enabled: next !== "none", template });
  };
  onSettled(() => {
    if (props.minified && props.preselectDate && !props.value.enabled) choose("date");
  });
  const sample = new Date("2022-02-15T20:03:05.250Z");

  const examples: [string, keyof TemplateOptions][] = [
    ["Year", "yearOptions"],
    ["Month", "monthOptions"],
    ["Week", "weekOptions"],
    ["Day", "dayOptions"],
    ["Hour", "hourOptions"],
    ["Minute", "minuteOptions"],
    ["Second", "secondOptions"],
  ];

  const location = (template: () => string, extra?: string) => (
    <p class={["rounded-lg bg-black/5 px-4 py-2 text-[12px] break-all dark:bg-white/8", extra]}>
      <span class="faint">UPLOAD_LOCATION/library/{props.label}</span>/{template()}.jpg
    </p>
  );

  const editor = () => (
    <>
      <label class="mt-2 flex flex-col gap-1.5">
        <span class="text-[13px] font-medium">Preset</span>
        <select
          class="field"
          value={props.options.presetOptions.includes(props.value.template) ? props.value.template : ""}
          onChange={(e) => e.currentTarget.value && set({ template: e.currentTarget.value })}
        >
          <Show when={!props.options.presetOptions.includes(props.value.template)}>
            <option value="">Custom</option>
          </Show>
          <For each={props.options.presetOptions}>{(preset) => <option value={preset}>{preview(preset)}</option>}</For>
        </select>
      </label>
      <div class="flex gap-2">
        <label class="flex flex-1 flex-col gap-1.5">
          <span class="text-[13px] font-medium">Template</span>
          <input
            class="field"
            required
            value={props.value.template}
            onInput={(e) => set({ template: e.currentTarget.value })}
          />
        </label>
        <label class="flex w-20 flex-col gap-1.5">
          <span class="text-[13px] font-medium">Extension</span>
          <input class="field" value=".jpg" disabled />
        </label>
      </div>
    </>
  );

  const pathLength = () => (
    <>
      <p class="text-[13px]">
        Approximate path length limit:{" "}
        <b class="text-grape dark:text-wisteria">
          {(parsed().length + props.userId.length + "UPLOAD_LOCATION".length).toLocaleString()}
        </b>
        /260
      </p>
      <p class="text-[13px]">
        <code class="text-grape dark:text-wisteria">{props.label}</code> is the user's Storage Label
      </p>
    </>
  );

  if (props.minified) {
    const option = (value: Choice, title: string, hint: string, sample?: () => string) => (
      <div
        class={[
          "rounded-2xl border-2 p-4 transition-colors",
          choice() === value
            ? "border-grape bg-amethyst/6 dark:(border-wisteria bg-wisteria/8)"
            : "border-hairline hover:border-amethyst/40 dark:(border-hairline-dark hover:border-wisteria/40)",
        ]}
      >
        <label class="flex cursor-pointer items-center gap-3">
          <input
            type="radio"
            name="storage-template-choice"
            class="size-4 shrink-0 accent-amethyst"
            checked={choice() === value}
            onChange={() => choose(value)}
          />
          <span class="min-w-0">
            <span class="block text-[15px] font-medium">{title}</span>
            <span class="block text-[13px] muted">{hint}</span>
          </span>
        </label>
        <Show when={value === "custom" && choice() === "custom"}>
          <div class="mt-4 flex flex-col gap-2">
            {editor()}
            {pathLength()}
          </div>
        </Show>
        {sample && location(sample, "mt-3")}
      </div>
    );
    return (
      <div class="flex flex-col gap-2">
        {option("none", "No template", "Keep the folder structure Imora uses by default")}
        {option("date", "YYYY/MM/DD", "Sort files into year, month and day folders", () => preview(DATE_TEMPLATE))}
        {option("custom", "Custom", "Build your own folder structure with template variables", () =>
          choice() === "custom" ? parsed() : preview(custom),
        )}
      </div>
    );
  }

  return (
    <div class="flex flex-col gap-2">
      <Toggle
        label="Enable storage template engine"
        hint="Organizes new uploads into folders following the template."
        checked={props.value.enabled}
        onChange={(v) => set({ enabled: v })}
      />
      <Toggle
        label="Hash verification enabled"
        hint="Enables hash verification, don't disable this unless you're certain of the implications"
        checked={props.value.hashVerificationEnabled}
        onChange={(v) => set({ hashVerificationEnabled: v })}
      />

      <Show when={props.value.enabled}>
        <h3 class="section-label mt-3">Variables</h3>
        <div class="rounded-xl bg-black/4 p-4 text-[13px] dark:bg-white/6">
          <p>Date and time</p>
          <p class="muted">Use these date formats with any variable. Sample date and time: {localIso(sample)}</p>
          <div class="mt-3 grid grid-cols-2 gap-4 sm:grid-cols-4">
            <For each={examples}>
              {([title, key]) => (
                <div>
                  <p class="font-medium text-grape dark:text-wisteria">{title}</p>
                  <For each={props.options[key]}>
                    {(token) => (
                      <p>
                        {`{{${token}}}`} - {formatToken(sample, token)}
                      </p>
                    )}
                  </For>
                </div>
              )}
            </For>
          </div>
        </div>
        <div class="rounded-xl bg-black/4 p-4 text-[13px] dark:bg-white/6">
          <p>Other variables</p>
          <div class="mt-3 grid grid-cols-1 gap-4 sm:grid-cols-3">
            <div>
              <p class="font-medium text-grape dark:text-wisteria">Filename</p>
              <p>{"{{filename}}"} - IMG_123</p>
              <p>{"{{ext}}"} - jpg</p>
            </div>
            <div>
              <p class="font-medium text-grape dark:text-wisteria">Filetype</p>
              <p>{"{{filetype}}"} - VID or IMG</p>
              <p>{"{{filetypefull}}"} - VIDEO or IMAGE</p>
            </div>
            <div>
              <p class="font-medium text-grape dark:text-wisteria">Camera</p>
              <p>{"{{make}}"} - FUJIFILM</p>
              <p>{"{{model}}"} - X-T50</p>
              <p>{"{{lensModel}}"} - XF27mm F2.8 R WR</p>
            </div>
            <div>
              <p class="font-medium text-grape dark:text-wisteria">Album</p>
              <p>{"{{album}}"} - Album Name</p>
              <p>
                {"{{album-startDate-x}}"} - Album Start Date and Time (e.g. album-startDate-yy). Sample date and time:
                2021-12-31T05:32:41.750
              </p>
              <p>
                {"{{album-endDate-x}}"} - Album End Date and Time (e.g. album-endDate-MM). Sample date and time:
                2023-05-06T09:15:17.100
              </p>
            </div>
            <div>
              <p class="font-medium text-grape dark:text-wisteria">Other</p>
              <p>{"{{assetId}}"} - Asset ID</p>
              <p>{"{{assetIdShort}}"} - Asset ID (last 12 characters)</p>
            </div>
          </div>
        </div>

        <h3 class="section-label mt-3">Template</h3>
        <p class="text-[13px] muted">Preview</p>
        {pathLength()}
        {location(parsed)}
        {editor()}

        <h3 class="section-label mt-3">Notes</h3>
        <p class="text-[13px] muted">
          The storage template will convert all extensions to lowercase. Template changes will only apply to new assets.
          To retroactively apply the template to previously uploaded assets, run the{" "}
          <a class="text-grape underline dark:text-wisteria" href="/admin/queues">
            Storage Template Migration Job
          </a>
          .
        </p>
      </Show>
    </div>
  );
}
